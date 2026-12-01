//! The `construct-agent run` binary follows the logs: its `status` shows the turns it read.

#![cfg(unix)]

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use construct_agent::ipc::query_status;

/// Kills the agent when the test ends, however it ends.
struct Agent(Child);

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Saves that the person has answered the first-start question, in the settings of an agent run
/// with `HOME` and `XDG_CONFIG_HOME` under `dir`: before that the agent reads nothing.
#[allow(clippy::unwrap_used)] // a failed setup is a failed test
fn answer(dir: &std::path::Path) {
    let config = construct_agent::settings::config_dir_from(
        Some(dir.join("config")),
        Some(dir.join("home")),
        cfg!(target_os = "macos"),
    )
    .unwrap();
    construct_agent::settings::Settings::open(&config)
        .unwrap()
        .apply(construct_agent::settings::Update::parse(r#"{"answered":true}"#).unwrap())
        .unwrap();
}

#[test]
fn the_agent_follows_the_claude_logs_of_its_home() {
    let dir = std::env::temp_dir().join(format!("agent-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let project = dir.join("home/.claude/projects/p");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("s-1.jsonl"),
        concat!(
            r#"{"type":"user","timestamp":"2026-11-11T10:15:30.123Z","cwd":"/w","#,
            r#""sessionId":"s-1","message":{"role":"user","content":"hello"}}"#,
            "\n"
        ),
    )
    .unwrap();
    answer(&dir);

    let agent = Agent(
        Command::new(env!("CARGO_BIN_EXE_construct-agent"))
            .arg("run")
            .env("HOME", dir.join("home"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_RUNTIME_DIR", dir.join("run"))
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("TMPDIR", dir.join("run"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let socket = dir.join("run/construct/agent.sock");
    let mut turns = None;
    for _ in 0..400 {
        if let Ok(reply) = query_status(&socket) {
            let status: serde_json::Value = serde_json::from_str(&reply).unwrap();
            turns = status["connectors"]["claude-code"]["turns"].as_u64();
            if turns == Some(1) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(agent);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(turns, Some(1), "the agent did not read the log");
}

#[test]
fn the_agent_leaves_out_the_claude_sessions_it_runs_itself() {
    let dir = std::env::temp_dir().join(format!("agent-run-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let projects = dir.join("home/.claude/projects");
    // Claude Code names a project folder after the working folder: every character that is not
    // a letter or a digit becomes `-`.
    let name = |folder: std::path::PathBuf| -> String {
        folder
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect()
    };
    let data = dir.join("data/construct");
    // Each project holds a session of its own, with its own file name, session id and text: the
    // follower stores one turn for a session and a time and a text it has stored already, so
    // sessions that look alike would be counted once, with or without the skip.
    let sessions = [
        ("p".to_string(), "s-ordinary", "ordinary"),
        (name(data.join("workspace")), "s-chat", "from the chat"),
        (
            name(data.join("model-gateway")),
            "s-gateway",
            "from the gateway",
        ),
    ];
    for (project, session, text) in &sessions {
        let line = format!(
            r#"{{"type":"user","timestamp":"2026-11-11T10:15:30.123Z","cwd":"/w","sessionId":"{session}","message":{{"role":"user","content":"{text}"}}}}"#
        ) + "\n";
        std::fs::create_dir_all(projects.join(project)).unwrap();
        std::fs::write(
            projects.join(project).join(format!("{session}.jsonl")),
            line,
        )
        .unwrap();
    }

    answer(&dir);

    let agent = Agent(
        Command::new(env!("CARGO_BIN_EXE_construct-agent"))
            .arg("run")
            .env("HOME", dir.join("home"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_RUNTIME_DIR", dir.join("run"))
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("TMPDIR", dir.join("run"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let socket = dir.join("run/construct/agent.sock");
    let mut turns = None;
    // The first pass has gone through every file when `scanning` turns false.
    for _ in 0..400 {
        if let Ok(reply) = query_status(&socket) {
            let status: serde_json::Value = serde_json::from_str(&reply).unwrap();
            let tool = &status["connectors"]["claude-code"];
            if tool["scanning"] == false {
                turns = tool["turns"].as_u64();
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(agent);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(turns, Some(1), "only the ordinary project is read");
}

#[test]
fn the_agent_opens_no_phone_port_and_answers_the_phone_commands() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    fn ask(socket: &std::path::Path, line: &str) -> Option<serde_json::Value> {
        let mut stream = UnixStream::connect(socket).ok()?;
        stream.write_all(format!("{line}\n").as_bytes()).ok()?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).ok()?;
        serde_json::from_str(&reply).ok()
    }

    let dir = std::env::temp_dir().join(format!("agent-phones-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("home")).unwrap();
    let agent = Agent(
        Command::new(env!("CARGO_BIN_EXE_construct-agent"))
            .arg("run")
            .env("HOME", dir.join("home"))
            .env("XDG_RUNTIME_DIR", dir.join("run"))
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("TMPDIR", dir.join("run"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let socket = dir.join("run/construct/agent.sock");
    let mut listed = None;
    for _ in 0..400 {
        listed = ask(&socket, "phone-list");
        if listed.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(agent);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(listed, Some(serde_json::json!({"phones": []})));
}
