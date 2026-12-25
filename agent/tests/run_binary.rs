//! The `construct-agent run` binary follows the logs: its `status` shows the turns it read.

#![cfg(unix)]

#[path = "common/service.rs"]
mod service;

use std::process::{Child, Stdio};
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
        service::command(&dir)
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
        service::command(&dir)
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
        service::command(&dir)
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

/// Stops the agent as the supervisor of the memory does, and waits for it to end. The limit only
/// ends a test that hangs: a first start unpacks PostgreSQL, which took over a minute on a busy
/// disk, and the signal is seen only when that is done.
#[allow(clippy::unwrap_used)]
fn terminate(agent: &mut Agent) {
    let pid = rustix::process::Pid::from_child(&agent.0);
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(240);
    while agent.0.try_wait().unwrap().is_none() {
        assert!(std::time::Instant::now() < end, "the agent did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_setup_that_goes_when_the_agent_is_stopped_goes_on_at_its_next_start() {
    let dir = std::env::temp_dir().join(format!("agent-setup-{}", std::process::id()));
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
    let socket = dir.join("run/construct/agent.sock");
    let ask = |line: &str| -> serde_json::Value {
        let reply = construct_agent::ipc::request(&socket, line, Duration::from_secs(5)).unwrap();
        serde_json::from_str(&reply).unwrap()
    };
    // Only the first agent reads the turn; those after it go on from where it was.
    let start = |ready: &dyn Fn(&serde_json::Value) -> bool| {
        let agent = Agent(
            service::command(&dir)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        for _ in 0..400 {
            if query_status(&socket)
                .is_ok_and(|reply| ready(&serde_json::from_str(&reply).unwrap()))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        agent
    };
    let state = || -> serde_json::Value {
        let file = dir
            .join("data/construct")
            .join(construct_agent::dashboard_setup::STATE_FILE);
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    };

    // The database and the host of an agent that has just started are not up, and the setup waits
    // for them: it is stopped there, twice, and is never `failed`. Nothing listens at the model.
    let mut agent = start(&|status| status["connectors"]["claude-code"]["turns"] == 1);
    let set = ask(
        r#"settings-set {"model":{"base_url":"http://127.0.0.1:1/v1","model":"m","api_key":"k"}}"#,
    );
    assert!(set.get("error").is_none(), "{set}");
    let started = ask(r#"dashboard-setup-start {"days":3000}"#);
    assert_eq!(started["state"], "writing_files", "{started}");
    for _ in 0..2 {
        terminate(&mut agent);
        let left = state();
        assert_eq!(left["step"], "writing_files", "{left}");
        assert_eq!(left["interrupted"], true, "{left}");
        assert_eq!(left["resumes"], 0, "{left}");
        agent = start(&|_| true);
        let again = ask("dashboard-setup-status");
        assert_eq!(again["state"], "writing_files", "{again}");
    }
    drop(agent);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_setup_started_right_after_the_first_answer_waits_for_the_sessions() {
    let dir = std::env::temp_dir().join(format!("agent-first-{}", std::process::id()));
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
    let agent = Agent(
        service::command(&dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let socket = dir.join("run/construct/agent.sock");
    let ask = |line: &str| -> serde_json::Value {
        let reply = construct_agent::ipc::request(&socket, line, Duration::from_secs(5)).unwrap();
        serde_json::from_str(&reply).unwrap()
    };
    let wait_for = |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..400 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for {what}");
    };
    // The reader has looked once, and read nothing: the person has not answered.
    wait_for("the first look", &|| {
        query_status(&socket).is_ok_and(|reply| {
            let status: serde_json::Value = serde_json::from_str(&reply).unwrap();
            status["connectors"]["claude-code"]["off"] == true
        })
    });

    // The answer, and the setup at once, as the window does. Nothing listens at the model.
    let set = ask(concat!(
        r#"settings-set {"answered":true,"collection":{"enabled":true,"claude_code":true},"#,
        r#""model":{"base_url":"http://127.0.0.1:1/v1","model":"m","api_key":"k"}}"#
    ));
    assert!(set.get("error").is_none(), "{set}");
    let started = ask(r#"dashboard-setup-start {"days":3000}"#);
    assert_eq!(started["state"], "writing_files", "{started}");
    wait_for("the session in the run", &|| {
        let status = ask("dashboard-setup-status");
        assert_ne!(status["state"], "failed", "{status}");
        status["sessions"] == 1
    });
    drop(agent);
    let _ = std::fs::remove_dir_all(&dir);
}
