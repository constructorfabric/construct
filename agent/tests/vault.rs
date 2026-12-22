//! Exercise a real locked supervisor without authenticating or touching the user's agent.
#![cfg(target_os = "macos")]
use construct_agent::ipc;
use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

struct Stop(Child);
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn starts_locked_with_no_database_memory_or_client_access() -> io::Result<()> {
    let root = std::path::PathBuf::from("/private/tmp")
        .join(format!("construct-locked-{}", std::process::id()));
    fs::create_dir(&root)?;
    let run = root.join("run");
    let runtime = run.join("construct");
    let control = runtime.join("vault.sock");
    let agent = Stop(
        Command::new(env!("CARGO_BIN_EXE_construct-agent"))
            .arg("run")
            .env_clear()
            .env("HOME", root.join("home"))
            .env("TMPDIR", &run)
            .env("XDG_DATA_HOME", root.join("data"))
            .stdout(Stdio::null())
            .spawn()?,
    );
    let ask = |line| ipc::request(&control, line, Duration::from_secs(3));
    for _ in 0..100 {
        if control.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let status: serde_json::Value = serde_json::from_str(&ask("memory-lock-status")?)?;
    assert_eq!(status["state"], "locked");
    for field in [
        "space",
        "migration",
        "archive",
        "archivePath",
        "routes",
        "owners",
    ] {
        assert!(status.get(field).is_none());
    }
    assert_eq!(fs::metadata(&control)?.permissions().mode() & 0o777, 0o600);
    assert!(ask("memory-search {}").is_err());
    for retired in [
        r#"memory-unlock {"space":"work"}"#,
        "memory-migrate",
        "memory-review",
        "memory-routes {}",
    ] {
        assert!(ask(retired).is_err());
    }
    assert!(ask("memory-lock")?.contains("\"locked\""));
    assert!(ask("status")?.contains("\"running\""));
    assert!(!root.join("data/construct").exists());
    assert!(!runtime.join("agent.sock").exists());
    assert!(!runtime.join("pg").exists());
    drop(agent);
    fs::remove_dir_all(root)
}
