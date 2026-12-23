//! The installed agent, started as launchd starts it, takes over a memory server that the app
//! left under its old name. The supervisor does it while memory is locked, and writes the runtime
//! directory it was given, not the `TMPDIR` of its own process.
#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Agent {
    child: Child,
    root: PathBuf,
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_supervisor_repoints_a_server_of_the_old_app() {
    // Short, so that the sockets under it fit a socket address.
    let root = PathBuf::from(format!("/tmp/cb-repoint-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let agent = root.join("Construct.app/Contents/Resources/construct-agent");
    let claude_app = root.join("home/Library/Application Support/Claude");
    for dir in [
        agent.parent().unwrap(),
        &claude_app,
        &root.join("data"),
        &root.join("held"),
        &root.join("own"),
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::copy(env!("CARGO_BIN_EXE_construct-agent"), &agent).unwrap();
    let config = claude_app.join("claude_desktop_config.json");
    let old = root.join("Construct Browser.app/Contents/Resources/construct-agent");
    let entry = json!({ "command": old, "args": ["mcp"], "env": { "TMPDIR": "/gone" } });
    fs::write(
        &config,
        json!({ "mcpServers": { "construct": entry } }).to_string(),
    )
    .unwrap();

    // No helper app is beside this copy, so nothing asks the keychain and no volume is mounted.
    let child = Command::new(&agent)
        .arg("run")
        .env_clear()
        .env("HOME", root.join("home"))
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_DATA_HOME", root.join("data"))
        .env("TMPDIR", root.join("own"))
        .env("CONSTRUCT_RUNTIME", root.join("held/construct"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _agent = Agent {
        child,
        root: root.clone(),
    };

    let wanted = json!({
        "command": agent,
        "args": ["mcp"],
        "env": { "TMPDIR": format!("{}/", root.join("held").display()) },
    });
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let written: Option<Value> = fs::read(&config)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let server = written.map(|config| config["mcpServers"]["construct"].clone());
        if server.as_ref() == Some(&wanted) {
            break;
        }
        assert!(Instant::now() < deadline, "not repointed: {server:?}");
        thread::sleep(Duration::from_millis(100));
    }
}
