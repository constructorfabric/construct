//! The chat on the `claude-code` harness against a fake `claude` that replays stream-json: the
//! event lines and the stored records are those of a model answer.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use construct_agent::chat::tool::{ChatTool, ChatTools};
use construct_agent::chat::{Chat, Deadlines};
use construct_agent::claude_chat::ClaudeChat;
use construct_agent::settings::{Settings, Update};
use serde_json::{Value, json};

/// A `Read` tool for the lines of the records; Claude Code runs the calls itself.
struct Read;

impl ChatTool for Read {
    fn name(&self) -> &'static str {
        "Read"
    }
    fn description(&self) -> &'static str {
        "Reads."
    }
    fn schema(&self) -> &'static str {
        r#"{"type":"object","properties":{"path":{"type":"string"}}}"#
    }
    fn line(&self, arguments: &str) -> String {
        let v: Value = serde_json::from_str(arguments).unwrap();
        format!("Read {}", v["path"].as_str().unwrap())
    }
    fn run(&self, _: &str) -> Result<String, String> {
        Err("never run".into())
    }
}

struct Rig {
    base: PathBuf,
    chat: Chat,
    _rt: tokio::runtime::Runtime,
}

impl Rig {
    /// A chat on Claude Code whose `claude` is the shell `script` (after the line that reads the
    /// message).
    fn new(script: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join(format!(
            "cb-claude-chat-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("bin")).unwrap();
        let program = base.join("bin/claude");
        let body = format!(
            "#!/bin/sh\nd=\"$(dirname \"$0\")\"\nprintf '%s\\n' \"$@\" > \"$d/args.txt\"\npwd > \"$d/cwd.txt\"\nenv > \"$d/env.txt\"\nread -r message\nprintf '%s\\n' \"$message\" > \"$d/message.txt\"\n{script}\n"
        );
        fs::write(&program, body).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let settings = Settings::open(&base.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"chat":{"harness":"claude-code"}}"#).unwrap())
            .unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let data = base.join("data");
        fs::create_dir_all(&data).unwrap();
        let workspace = data.join("workspace");
        let chat = Chat::new(
            settings.clone(),
            &data,
            rt.handle().clone(),
            Deadlines::default(),
        )
        .unwrap()
        .with_tools(ChatTools::new(vec![Arc::new(Read)]).unwrap())
        .with_claude_chat(ClaudeChat::new(settings, workspace).with_program(program));
        Self {
            base,
            chat,
            _rt: rt,
        }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.base.join("bin").join(name)).unwrap_or_default()
    }

    fn send(&self, conversation: &str, message: &str) -> Vec<Value> {
        let lines = Mutex::new(Vec::new());
        self.chat.send(
            &json!({ "conversation": conversation, "message": message }).to_string(),
            &mut |l| {
                lines.lock().unwrap().push(serde_json::from_str(l).unwrap());
                true
            },
        );
        lines.into_inner().unwrap()
    }

    fn records(&self, conversation: &str) -> Vec<Value> {
        self.chat
            .get(conversation)
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn conversation_of(events: &[Value]) -> String {
    events.iter().find(|e| e["event"] == "start").unwrap()["conversation"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn delta(text: &str) -> String {
    json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,
        "delta":{"type":"text_delta","text":text}}})
    .to_string()
}

fn echo(lines: &[String]) -> String {
    let mut script = String::new();
    for l in lines {
        let _ = writeln!(script, "printf '%s\\n' '{}'", l.replace('\'', "'\\''"));
    }
    script
}

fn success() -> String {
    json!({"type":"result","subtype":"success","is_error":false,"result":"ok"}).to_string()
}

const MESSAGE: &str = "my secret plan is the blue door";

#[test]
fn a_streamed_answer_is_told_and_stored_like_a_model_answer() {
    let tool_use = json!({"type":"assistant","message":{"content":[
        {"type":"tool_use","id":"toolu_1","name":"Read","input":{"file_path":"notes.txt"}}]}});
    let tool_result = json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"toolu_1","content":"1\thello"}]}});
    let script = echo(&[
        json!({"type":"system","subtype":"init"}).to_string(),
        json!({"type":"stream_event","event":{"type":"message_start"}}).to_string(),
        delta("Let me "),
        delta("look."),
        tool_use.to_string(),
        tool_result.to_string(),
        json!({"type":"stream_event","event":{"type":"message_start"}}).to_string(),
        delta("It says hello."),
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"It says hello."}]}})
            .to_string(),
        success(),
    ]);
    let rig = Rig::new(&script);
    let events = rig.send("", MESSAGE);
    assert_eq!(
        events[1..],
        [
            json!({"event":"delta","text":"Let me "}),
            json!({"event":"delta","text":"look."}),
            json!({"event":"tool","line":"Read notes.txt"}),
            json!({"event":"delta","text":"It says hello."}),
            json!({"event":"done"}),
        ],
        "{events:?}"
    );
    let id = conversation_of(&events);
    let records = rig.records(&id);
    let kinds: Vec<_> = records
        .iter()
        .map(|r| {
            (
                r["kind"].as_str().unwrap(),
                r["text"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("turn", MESSAGE),
            ("turn", "Let me look."),
            ("toolcall", ""),
            ("turn", "Read notes.txt"),
            ("toolresult", "1\thello"),
            ("turn", "It says hello."),
        ]
    );
    assert_eq!(records[2]["arguments"], r#"{"path":"notes.txt"}"#);
    // The list shows the conversation under its first message.
    assert!(rig.chat.list().contains(MESSAGE));
    // A new conversation starts the session with its id, in the workspace folder, with the
    // tools confined and without `--bare`.
    let args = rig.read("args.txt");
    let args: Vec<&str> = args.lines().collect();
    let at = args.iter().position(|a| *a == "--session-id").unwrap();
    assert_eq!(args[at + 1], id);
    assert!(!args.contains(&"--bare") && !args.contains(&"--resume"));
    for want in [
        "-p",
        "--input-format",
        "--include-partial-messages",
        "--permission-mode",
        "dontAsk",
        "Read,Glob,Grep,Write,Edit",
    ] {
        assert!(args.contains(&want), "{want} in {args:?}");
    }
    assert!(rig.read("cwd.txt").trim_end().ends_with("workspace"));
    let message: Value = serde_json::from_str(&rig.read("message.txt")).unwrap();
    assert_eq!(message["message"]["content"][0]["text"], MESSAGE);
}

#[test]
fn the_next_message_resumes_the_session() {
    let rig = Rig::new(&format!("{}\n{}", echo(&[delta("one"), success()]), ""));
    let id = conversation_of(&rig.send("", "first"));
    let events = rig.send(&id, "second");
    assert_eq!(events.last().unwrap(), &json!({"event":"done"}));
    let args = rig.read("args.txt");
    let args: Vec<&str> = args.lines().collect();
    let at = args.iter().position(|a| *a == "--resume").unwrap();
    assert_eq!(args[at + 1], id);
    assert!(!args.contains(&"--session-id"));
    let records = rig.records(&id);
    assert_eq!(records.len(), 4, "{records:?}");
}

#[test]
fn stop_ends_the_answer_within_two_seconds_and_keeps_the_text() {
    // After the first words it waits for the interrupt request, as Claude Code does.
    let script = format!(
        "sleep 300 &\necho $! > \"$d/child.txt\"\n{}read -r request\nprintf '%s\\n' \"$request\" > \"$d/request.txt\"\n{}\n",
        echo(&[delta("Half an")]),
        echo(&[
            json!({"type":"result","subtype":"error_during_execution","is_error":true,
            "result":"interrupted"})
            .to_string()
        ])
    );
    let rig = Arc::new(Rig::new(&script));
    let lines = Arc::new(Mutex::new(Vec::<Value>::new()));
    let worker = {
        let (rig, lines) = (Arc::clone(&rig), Arc::clone(&lines));
        thread::spawn(move || {
            rig.chat
                .send(&json!({"message": MESSAGE}).to_string(), &mut |l| {
                    lines.lock().unwrap().push(serde_json::from_str(l).unwrap());
                    true
                });
        })
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !lines.lock().unwrap().iter().any(|l| l["event"] == "delta") {
        assert!(Instant::now() < deadline, "no text came");
        thread::sleep(Duration::from_millis(10));
    }
    let id = conversation_of(&lines.lock().unwrap());
    let stopped = Instant::now();
    assert!(rig.chat.stop(&id));
    worker.join().unwrap();
    assert!(
        stopped.elapsed() < Duration::from_secs(2),
        "{:?}",
        stopped.elapsed()
    );
    assert_eq!(
        lines.lock().unwrap().last().unwrap(),
        &json!({"event":"done","stopped":true})
    );
    let request: Value = serde_json::from_str(&rig.read("request.txt")).unwrap();
    assert_eq!(request["type"], "control_request");
    assert_eq!(request["request"]["subtype"], "interrupt");
    let records = rig.records(&id);
    assert_eq!(records.last().unwrap()["text"], "Half an");
    // What the process started is gone with it.
    let child = rig.read("child.txt").trim().to_owned();
    assert!(!alive(&child), "child {child} still runs");
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn a_usage_limit_says_so_with_the_reset_time() {
    let script = echo(&[
        json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected",
            "resetsAt":1_800_000_000}})
        .to_string(),
        json!({"type":"result","subtype":"success","is_error":true,
            "result":"You've hit your limit"})
        .to_string(),
    ]);
    let rig = Rig::new(&script);
    let events = rig.send("", MESSAGE);
    assert_eq!(
        events.last().unwrap(),
        &json!({"event":"error","reason":"usage limit reached, resets 2027-01-15 08:00 UTC"})
    );
    // The user's turn stays, with no answer; the same text is a retry.
    let id = conversation_of(&events);
    assert_eq!(rig.records(&id).len(), 1);
}

#[test]
fn a_crash_gives_a_reason_and_leaves_nothing_running() {
    let rig = Rig::new("sleep 300 &\necho $! > \"$d/child.txt\"\nexit 3");
    let events = rig.send("", MESSAGE);
    assert_eq!(
        events.last().unwrap(),
        &json!({"event":"error","reason":"Claude Code stopped unexpectedly"})
    );
    let child = rig.read("child.txt").trim().to_owned();
    assert!(!alive(&child), "child {child} still runs");
}

#[test]
fn not_signed_in_and_not_installed_are_told_in_plain_words() {
    let rig = Rig::new(&echo(&[
        json!({"type":"result","subtype":"success","is_error":true,
        "result":"Not logged in · Please run /login"})
        .to_string(),
    ]));
    assert_eq!(
        rig.send("", MESSAGE).last().unwrap(),
        &json!({"event":"error","reason":"Sign in by running `claude` in a terminal"})
    );
    fs::remove_file(rig.base.join("bin/claude")).unwrap();
    // The program that cannot start is told as such.
    let events = rig.send("", MESSAGE);
    assert_eq!(events.last().unwrap()["event"], "error", "{events:?}");
}

#[test]
fn a_refused_tool_is_stored_as_an_error_result() {
    let tool_use = json!({"type":"assistant","message":{"content":[
        {"type":"tool_use","id":"toolu_9","name":"Bash","input":{"command":"ls"}}]}});
    let refused = json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"toolu_9","is_error":true,
         "content":"Permission to use Bash has been denied."}]}});
    let rig = Rig::new(&echo(&[
        tool_use.to_string(),
        refused.to_string(),
        delta("I cannot run a shell."),
        success(),
    ]));
    let events = rig.send("", MESSAGE);
    assert_eq!(events.last().unwrap(), &json!({"event":"done"}));
    let records = rig.records(&conversation_of(&events));
    assert!(records.iter().any(|r| r["kind"] == "toolresult"
        && r["text"].as_str().unwrap().starts_with("Error: Permission")));
}

#[test]
fn the_variables_of_a_parent_claude_code_are_not_passed_on() {
    let rig = Rig::new(&echo(&[success()]));
    let _ = rig.send("", MESSAGE);
    let env = rig.read("env.txt");
    assert!(env.lines().count() > 0);
    for name in ["ANTHROPIC_", "CLAUDECODE", "CLAUDE_CODE_SESSION_ID"] {
        assert!(
            !env.lines().any(|l| l.starts_with(name)),
            "{name} was passed on"
        );
    }
}
