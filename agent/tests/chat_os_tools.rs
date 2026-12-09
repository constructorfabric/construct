//! The chat's tools for the other apps open on a computer reach the chat on Claude Code the way the
//! chat on the model API has them: the agent holds the tools (`ax_tools::tools`), its socket lists
//! and runs them (`chat-tools`, `chat-tool-call`), and the app's own MCP server
//! (`construct-agent mcp --chat`, the real binary) lists and forwards them by name.
//!
//! The socket serves them to the app's own server alone: a call carries the token that server is
//! started with, and is refused without it, with another, and while the chat is not on Claude Code.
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
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use construct_agent::ax_tools::{self, Job, NO_GRANT, Reach, Target};
use construct_agent::ipc::{RUNTIME_VAR, Server, ToolAccess};
use construct_agent::mcp::TOKEN_VAR;
use serde_json::{Value, json};

mod common;

use common::stand::connect;

static NEXT: AtomicU32 = AtomicU32::new(0);

const AGENT: &str = env!("CARGO_BIN_EXE_construct-agent");

/// A reader that has the front window grant refused, does a press and takes a text.
#[derive(Default)]
struct Stand(Mutex<Vec<Job>>);

impl Reach for Stand {
    fn run(&self, job: Job) -> Result<String, String> {
        self.0.lock().unwrap().push(job.clone());
        match job {
            Job::Press { element, .. } => Ok(format!("Did AXPress on {element}.")),
            Job::Type { text, .. } => Ok(format!("Typed {} characters.", text.chars().count())),
            _ => Err(NO_GRANT.to_owned()),
        }
    }
}

struct Rig {
    base: PathBuf,
    stand: Arc<Stand>,
    /// What the agent wants in a command: the token the app's server is started with.
    token: String,
    /// Whether the chat runs on Claude Code now.
    on_claude_code: Arc<AtomicBool>,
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
        let on_claude_code = Arc::new(AtomicBool::new(true));
        let open = Arc::clone(&on_claude_code);
        let access = ToolAccess::random(move || open.load(Ordering::SeqCst));
        let token = access.token().to_owned();
        let server = Server::bind(&base.join("run/construct/agent.sock"))
            .unwrap()
            .with_chat_tools(ax_tools::tools(&reach), access);
        thread::spawn(move || server.serve());
        Self {
            base,
            stand,
            token,
            on_claude_code,
        }
    }

    /// A command of the app's server: `command` with the token and `fields` in its JSON.
    fn command(&self, command: &str, mut fields: Value) -> String {
        fields["token"] = json!(self.token);
        format!("{command} {fields}")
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
    /// The server as `claude` starts it: the runtime directory and the token in its environment.
    fn start(run: &Path, token: &str) -> Self {
        let mut child = Command::new(AGENT)
            .args(["mcp", "--chat"])
            .env_clear()
            .env(RUNTIME_VAR, run)
            .env(TOKEN_VAR, token)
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
    let listed = connect(&rig.socket(), &rig.command("chat-tools", json!({})));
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

    let call = |name: &str, arguments: Value| {
        rig.command(
            "chat-tool-call",
            json!({ "name": name, "arguments": arguments }),
        )
    };
    let pressed = connect(&rig.socket(), &call("ax_press", json!({ "ref": "e1.2" })));
    assert_eq!(pressed[0]["text"], "Did AXPress on e1.2.");
    // Arguments the tool does not take are refused by the tool, before the reader is asked.
    let bad = connect(&rig.socket(), &call("ax_press", json!({})));
    assert!(bad[0]["error"].as_str().unwrap().contains("needs `ref`"));
    assert_eq!(rig.stand.0.lock().unwrap().len(), 1);
}

#[test]
fn a_call_without_the_token_or_with_another_is_refused_and_nothing_is_listed_or_done() {
    let rig = Rig::new();
    let socket = rig.socket();
    let press = json!({ "name": "ax_press", "arguments": { "ref": "e1.2" } });
    let refused = "the tools of the chat are for its own server only";
    for line in [
        "chat-tools".to_owned(),
        "chat-tools {}".to_owned(),
        r#"chat-tools {"token":"guess"}"#.to_owned(),
        format!("chat-tool-call {press}"),
        r#"chat-tool-call {"token":"guess","name":"ax_press","arguments":{"ref":"e1.2"}}"#
            .to_owned(),
        // The token of another agent's start, with its length right.
        format!(
            r#"chat-tool-call {{"token":"{}","name":"ax_press","arguments":{{}}}}"#,
            "0".repeat(rig.token.len())
        ),
    ] {
        let reply = connect(&socket, &line);
        assert_eq!(reply[0]["error"], refused, "{line}");
        assert!(reply[0].get("tools").is_none() && reply[0].get("text").is_none());
    }
    assert!(rig.stand.0.lock().unwrap().is_empty());
    // The server started with a token that is not the agent's is refused the same way.
    let mut server = McpServer::start(&rig.base.join("run"), "guess");
    let answer = server.call(1, "ax_press", &json!({ "ref": "e1.2" }));
    assert_eq!(answer["result"]["isError"], true);
    assert_eq!(text_of(&answer), refused);
    let listed = server.ask(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    assert_eq!(listed["error"]["message"], refused);
    // So is one started with none.
    let mut server = McpServer::start(&rig.base.join("run"), "");
    let answer = server.call(1, "ax_press", &json!({ "ref": "e1.2" }));
    assert_eq!(text_of(&answer), refused);
    assert!(rig.stand.0.lock().unwrap().is_empty());
}

#[test]
fn the_tools_are_served_only_while_the_chat_runs_on_claude_code() {
    let rig = Rig::new();
    let press = rig.command(
        "chat-tool-call",
        json!({ "name": "ax_press", "arguments": { "ref": "e1.2" } }),
    );
    rig.on_claude_code.store(false, Ordering::SeqCst);
    let reason = "the chat does not run on Claude Code now, so it has no tools here";
    let reply = connect(&rig.socket(), &press);
    assert_eq!(reply[0]["error"], reason);
    let reply = connect(&rig.socket(), &rig.command("chat-tools", json!({})));
    assert_eq!(reply[0]["error"], reason);
    assert!(rig.stand.0.lock().unwrap().is_empty());
    rig.on_claude_code.store(true, Ordering::SeqCst);
    let reply = connect(&rig.socket(), &press);
    assert_eq!(reply[0]["text"], "Did AXPress on e1.2.");
}

#[test]
fn a_long_text_to_type_is_taken_and_one_over_the_chat_limit_is_refused() {
    let rig = Rig::new();
    // 9,000 characters of three bytes each: the line is over the 16 KiB of an ordinary command.
    let text = "\u{20ac}".repeat(9_000);
    let call = |text: &str| {
        rig.command(
            "chat-tool-call",
            json!({ "name": "ax_type", "arguments": { "ref": "e1.2", "text": text } }),
        )
    };
    let line = call(&text);
    assert!(line.len() > 16 * 1024);
    let reply = connect(&rig.socket(), &line);
    assert_eq!(reply[0]["text"], "Typed 9000 characters.", "{reply:?}");
    // A line over the limit of a message of the chat is refused whole, with a plain reason.
    let reply = connect(&rig.socket(), &call(&"a".repeat(1024 * 1024)));
    assert_eq!(reply[0]["error"], "request too large");
    // Any other command keeps the shorter limit.
    let reply = connect(&rig.socket(), &format!("status {}", "a".repeat(20 * 1024)));
    assert_eq!(reply[0]["error"], "request too long");
}

#[test]
fn the_mcp_server_of_the_chat_lists_and_forwards_the_tools_by_name() {
    let rig = Rig::new();
    let mut server = McpServer::start(&rig.base.join("run"), &rig.token);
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
