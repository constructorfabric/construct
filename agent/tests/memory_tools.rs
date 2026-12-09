//! The memory reads for the tools outside the app, through the agent's socket: a server with the
//! memory of a fake host, Claude Code and Codex commands with neither on the computer, and the
//! Claude app commands on a home of its own.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use construct_agent::chat::Link;
use construct_agent::claude_app_mcp::ClaudeAppMemory;
use construct_agent::claude_code::Search;
use construct_agent::claude_mcp::ClaudeMemory;
use construct_agent::codex_mcp::CodexMemory;
use construct_agent::ipc::Server;
use construct_agent::memory_tools::Memory;
use construct_agent::settings::Settings;
use serde_json::{Value, json};

mod common;

use common::fake_host::{FakeHost, TOKEN};
use common::stand::{connect, set_collection};

static NEXT: AtomicU32 = AtomicU32::new(0);

const PROFILE: &str = r#"{"categories":[{"entity_kind":"project","facts":[
    {"fact_id":"j1","entity_kind":"project","property":"project",
     "value":{"title":"Northwind pilot"},"stored_at":"2026-12-01T10:00:00Z"}]}]}"#;

const NODE: &str = r#"{"node":{"fact_id":"j1","entity_kind":"project","property":"project",
    "value":{"title":"Northwind pilot"}},"owned":[],"neighbours":[],"learned_from":[]}"#;

struct Stand {
    base: PathBuf,
    settings: Settings,
    host: FakeHost,
    socket: PathBuf,
}

impl Stand {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!(
            "cb-memory-tools-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let socket = base.join("run").join("agent.sock");
        let settings = Settings::open(&base.join("config")).unwrap();
        common::stand::answer(&settings);
        let host = FakeHost::start();
        let link = Link::default();
        link.set(host.connection());
        // No `claude` and no `codex` anywhere: an empty folder is the whole search.
        let nowhere = base.join("no-claude");
        std::fs::create_dir_all(&nowhere).unwrap();
        let search = Search {
            path: Some(nowhere.into()),
            home: None,
            system: false,
            env: Vec::new(),
        };
        // A home where the Claude app has run, with no settings file of its own yet.
        let home = base.join("home");
        std::fs::create_dir_all(home.join("Library/Application Support/Claude")).unwrap();
        let server = Server::bind(&socket)
            .unwrap()
            .with_memory(Memory::new(link, settings.clone()))
            .with_claude_memory(ClaudeMemory::new(search.clone(), "/Apps/C/agent".into()))
            .with_codex_memory(CodexMemory::new(search, "/Apps/C/agent".into(), None))
            .with_claude_app_memory(ClaudeAppMemory::new(
                connectors::claude_app_dir(&home),
                "/Apps/C/agent".into(),
                None,
            ));
        thread::spawn(move || server.serve());
        Self {
            base,
            settings,
            host,
            socket,
        }
    }

    fn ask(&self, request: &str) -> Value {
        connect(&self.socket, request).remove(0)
    }

    fn paths(&self) -> Vec<String> {
        let calls = self.host.calls.lock().unwrap();
        assert!(
            calls
                .iter()
                .all(|c| c.authorization == format!("Bearer {TOKEN}"))
        );
        calls.iter().map(|c| c.path.clone()).collect()
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn a_search_reads_the_profile_route_and_answers_its_entries() {
    let stand = Stand::new();
    stand.host.answer(200, PROFILE);
    let reply = stand.ask(&format!(
        "memory-search {}",
        json!({ "query": "northwind" })
    ));
    assert_eq!(reply["entries"][0]["id"], "j1");
    assert_eq!(reply["entries"][0]["fields"]["title"], "Northwind pilot");
    let paths = stand.paths();
    assert_eq!(paths.len(), 1);
    assert!(paths[0].ends_with("/profile"), "{paths:?}");
}

#[test]
fn an_entry_read_asks_for_the_id_as_one_segment_and_a_missing_one_is_an_error() {
    let stand = Stand::new();
    stand.host.answer(200, NODE);
    let reply = stand.ask(&format!(
        "memory-entry {}",
        json!({ "id": "construct:a/b c" })
    ));
    assert_eq!(reply["entry"]["id"], "j1");
    stand.host.answer(404, "{}");
    let missing = stand.ask(&format!("memory-entry {}", json!({ "id": "gone" })));
    assert_eq!(missing["error"], "there is no entry with this id");
    let paths = stand.paths();
    assert!(
        paths[0].ends_with("/profile/nodes/construct:a%2Fb%20c"),
        "{paths:?}"
    );
    assert!(paths[1].ends_with("/profile/nodes/gone"), "{paths:?}");
}

#[test]
fn an_entry_id_that_a_url_would_drop_is_not_read() {
    let stand = Stand::new();
    for id in [".", ".."] {
        let reply = stand.ask(&format!("memory-entry {}", json!({ "id": id })));
        assert_eq!(reply["error"], "there is no entry with this id");
    }
    assert!(stand.paths().is_empty());
}

#[test]
fn nothing_is_read_while_collection_is_off() {
    let stand = Stand::new();
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    for request in [
        format!("memory-search {}", json!({ "query": "northwind" })),
        format!("memory-entry {}", json!({ "id": "j1" })),
    ] {
        let reply = stand.ask(&request);
        assert_eq!(
            reply["error"],
            "memory is off: collection is turned off in Construct"
        );
    }
    assert!(stand.paths().is_empty());
}

#[test]
fn the_claude_code_and_codex_commands_answer_their_state_and_take_no_argument() {
    let stand = Stand::new();
    for command in [
        "claude-memory-get",
        "claude-memory-connect",
        "claude-memory-disconnect",
        "codex-memory-get",
        "codex-memory-connect",
        "codex-memory-disconnect",
    ] {
        assert_eq!(
            stand.ask(command),
            json!({ "state": "not_installed" }),
            "{command}"
        );
        assert!(
            stand.ask(&format!("{command} x"))["error"].is_string(),
            "{command}"
        );
    }
}

#[test]
fn the_claude_app_commands_change_its_settings_file_in_the_home_and_take_no_argument() {
    let stand = Stand::new();
    for (command, state) in [
        ("claude-app-memory-get", "not_connected"),
        ("claude-app-memory-connect", "connected"),
        ("claude-app-memory-get", "connected"),
        ("claude-app-memory-disconnect", "not_connected"),
    ] {
        assert_eq!(stand.ask(command), json!({ "state": state }), "{command}");
        assert!(
            stand.ask(&format!("{command} x"))["error"].is_string(),
            "{command}"
        );
    }
    let file = stand
        .base
        .join("home/Library/Application Support/Claude/claude_desktop_config.json");
    let written: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(written, json!({ "mcpServers": {} }));
}
