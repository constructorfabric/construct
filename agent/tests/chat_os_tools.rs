//! The chat's tools for the other apps open on a computer reach the chat on Claude Code the way the
//! chat on the model API has them: the agent holds the tools (`ax_tools::tools`), its socket lists
//! and runs them (`chat-tools`, `chat-tool-call`), and the app's own MCP server
//! (`construct-agent mcp --chat`, the real binary) lists and forwards them by name.
//!
//! The reader of the apps is a stand-in that records the jobs and answers a text: what the system
//! gives, and that the tools act through it only, is shown by the unit tests of `ax_tools` over a
//! fake reader, and by a real read on a Mac (see the PR).
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use construct_agent::ax_tools::{self, Job, NO_GRANT, Reach, Target};
use construct_agent::ipc::{RUNTIME_VAR, Server};
use serde_json::{Value, json};

mod common;

use common::stand::connect;

static NEXT: AtomicU32 = AtomicU32::new(0);

const AGENT: &str = env!("CARGO_BIN_EXE_construct-agent");

/// A reader that has the front window grant refused and does a press.
#[derive(Default)]
struct Stand(Mutex<Vec<Job>>);

impl Reach for Stand {
    fn run(&self, job: Job) -> Result<String, String> {
        self.0.lock().unwrap().push(job.clone());
        match job {
            Job::Press { element, .. } => Ok(format!("Did AXPress on {element}.")),
            _ => Err(NO_GRANT.to_owned()),
        }
    }
}

struct Rig {
    base: PathBuf,
    stand: Arc<Stand>,
}

impl Rig {
    /// An agent on a socket whose chat tools are the five tools for the other apps.
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!(
            "cb-os-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let stand = Arc::new(Stand::default());
        let reach: Arc<dyn Reach> = stand.clone();
        let server = Server::bind(&base.join("run/construct/agent.sock"))
            .unwrap()
            .with_chat_tools(ax_tools::tools(&reach));
        thread::spawn(move || server.serve());
        Self { base, stand }
    }

    fn socket(&self) -> PathBuf {
        self.base.join("run/construct/agent.sock")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// A server started as `claude` starts it, speaking to the agent of the runtime directory `run`.
struct McpServer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl McpServer {
    fn start(run: &Path) -> Self {
        let mut child = Command::new(AGENT)
            .args(["mcp", "--chat"])
            .env_clear()
            .env(RUNTIME_VAR, run)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
        }
    }

    fn ask(&mut self, request: &Value) -> Value {
        writeln!(self.input, "{request}").unwrap();
        self.input.flush().unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, id: u32, name: &str, arguments: &Value) -> Value {
        self.ask(&json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }))
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text_of(answer: &Value) -> &str {
    answer["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn the_agent_lists_and_runs_the_tools_for_the_other_apps_on_its_socket() {
    let rig = Rig::new();
    let listed = connect(&rig.socket(), "chat-tools");
    let tools = listed[0]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["ax_apps", "ax_read", "ax_press", "ax_type", "ax_scroll"]
    );
    for tool in tools {
        assert!(!tool["description"].as_str().unwrap().is_empty());
        assert_eq!(tool["inputSchema"]["type"], "object");
    }

    let pressed = connect(
        &rig.socket(),
        r#"chat-tool-call {"name":"ax_press","arguments":{"ref":"e1.2"}}"#,
    );
    assert_eq!(pressed[0]["text"], "Did AXPress on e1.2.");
    // Arguments the tool does not take are refused by the tool, before the reader is asked.
    let bad = connect(
        &rig.socket(),
        r#"chat-tool-call {"name":"ax_press","arguments":{}}"#,
    );
    assert!(bad[0]["error"].as_str().unwrap().contains("needs `ref`"));
    assert_eq!(rig.stand.0.lock().unwrap().len(), 1);
}

#[test]
fn the_mcp_server_of_the_chat_lists_and_forwards_the_tools_by_name() {
    let rig = Rig::new();
    let mut server = McpServer::start(&rig.base.join("run"));
    let init = server.ask(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {},
    }));
    assert_eq!(init["result"]["serverInfo"]["name"], "construct");
    let listed = server.ask(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["ax_apps", "ax_read", "ax_press", "ax_type", "ax_scroll"]
    );

    let pressed = server.call(3, "ax_press", &json!({ "ref": "e1.2" }));
    assert_eq!(pressed["result"]["isError"], false);
    assert_eq!(text_of(&pressed), "Did AXPress on e1.2.");

    // The reason of the reader, here the missing grant, is an error the model reads in full.
    let refused = server.call(4, "ax_read", &json!({}));
    assert_eq!(refused["result"]["isError"], true);
    assert_eq!(text_of(&refused), NO_GRANT);
    assert_eq!(
        rig.stand.0.lock().unwrap().last().unwrap(),
        &Job::Read {
            target: Target::Front,
            depth: 8
        }
    );

    // A tool the agent does not have is its refusal, not a hang.
    let unknown = server.call(5, "ax_click", &json!({}));
    assert_eq!(unknown["result"]["isError"], true);
    assert_eq!(text_of(&unknown), "there is no such tool");
}
