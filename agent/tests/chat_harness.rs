//! The chat harness over the socket: `status` names it, and `settings-test` answers for Claude
//! Code when it is chosen, with a fake `claude` on a `PATH` of the test's own.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;

use construct_agent::claude_code::Search;
use construct_agent::ipc::Server;
use construct_agent::model::ModelState;
use construct_agent::settings::Settings;
use serde_json::{Value, json};

const SIGNED_IN: &str = r#"case "$1" in
  --version) echo "2.1.0 (Claude Code)";;
  auth) echo '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max"}';;
esac"#;
const SIGNED_OUT: &str = r#"case "$1" in
  --version) echo "2.1.0 (Claude Code)";;
  auth) echo '{"loggedIn":false}'; exit 1;;
esac"#;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cah-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_claude(dir: &Path, body: &str) {
    let path = dir.join("claude");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A running agent with a `claude` that behaves as `body`, and a way to ask it.
fn agent(name: &str, body: Option<&str>) -> impl Fn(&str) -> Value {
    let dir = scratch(name);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    if let Some(body) = body {
        fake_claude(&bin, body);
    }
    let settings = Settings::open(&dir.join("config")).unwrap();
    let state = ModelState::with_claude_search(Search {
        path: Some(bin.into()),
        home: None,
        system: false,
        env: Vec::new(),
    });
    let socket = dir.join("run").join("agent.sock");
    let server = Server::bind(&socket)
        .unwrap()
        .with_settings(settings)
        .with_model(state);
    thread::spawn(move || server.serve());
    move |line: &str| {
        let mut s = UnixStream::connect(&socket).unwrap();
        s.write_all(format!("{line}\n").as_bytes()).unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        assert_eq!(reply.lines().count(), 1, "{reply}");
        serde_json::from_str(&reply).unwrap()
    }
}

fn choose(ask: &impl Fn(&str) -> Value, harness: &str) {
    let reply = ask(&format!(
        "settings-set {}",
        json!({ "chat": { "harness": harness } })
    ));
    assert!(reply.get("error").is_none(), "{reply}");
}

#[test]
fn status_names_the_model_until_claude_code_is_chosen() {
    let ask = agent("status", Some(SIGNED_IN));
    let status = ask("status");
    assert_eq!(status["chat"]["harness"], "model");
    assert_eq!(status["model"], "not set");
    assert_eq!(ask("settings-get")["chat"]["harness"], "model");

    choose(&ask, "claude-code");
    // The choice applies at once, without a restart.
    let status = ask("status");
    assert_eq!(status["chat"]["harness"], "claude-code");
    assert_eq!(status["chat"]["label"], "Claude Code (Max)");
    assert_eq!(status["chat"]["version"], "2.1.0");
    assert_eq!(status["chat"]["found_in"], "PATH");
    assert_eq!(status["model"], "Claude Code");
    assert_eq!(ask("settings-get")["chat"]["harness"], "claude-code");

    choose(&ask, "model");
    let status = ask("status");
    assert_eq!(status["chat"]["harness"], "model");
    assert_eq!(status["model"], "not set");
}

#[test]
fn a_test_with_claude_code_chosen_answers_for_claude_code() {
    let ask = agent("in", Some(SIGNED_IN));
    choose(&ask, "claude-code");
    let reply = ask("settings-test");
    assert_eq!(reply["result"], "works");
    assert_eq!(reply["harness"], "claude-code");
    assert_eq!(reply["signed_in_with"], "Max");
    assert_eq!(reply["version"], "2.1.0");
}

#[test]
fn a_test_says_not_signed_in_and_not_installed() {
    let ask = agent("out", Some(SIGNED_OUT));
    choose(&ask, "claude-code");
    let reply = ask("settings-test");
    assert_eq!(reply["result"], "not signed in");
    assert_eq!(reply["text"], "Sign in by running `claude` in a terminal");
    assert_eq!(ask("status")["model"], "not set");

    let ask = agent("none", None);
    choose(&ask, "claude-code");
    assert_eq!(ask("settings-test")["result"], "not installed");
}

#[test]
fn a_test_with_the_model_chosen_is_still_the_model_test() {
    let ask = agent("mdl", Some(SIGNED_IN));
    let reply = ask("settings-test");
    assert!(reply.get("harness").is_none(), "{reply}");
    assert_eq!(reply["error"], "no model address is set");
}
