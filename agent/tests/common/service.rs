//! Launch the memory service with a synthetic home. The real Mac binary starts
//! a locked supervisor (covered in tests/vault.rs), so only the test executable
//! can run the underlying services without interactive authentication.

use std::path::Path;
use std::process::Command;

#[cfg(not(target_os = "macos"))]
fn launcher() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_construct-agent"));
    command.arg("run");
    command
}

#[cfg(target_os = "macos")]
#[allow(clippy::unwrap_used)]
fn launcher() -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "--ignored",
            "--nocapture",
            "service::worker::fixture",
        ])
        .env_clear()
        .env("CONSTRUCT_FIXTURE_TMP", std::env::temp_dir())
        .env("RUST_MIN_STACK", "8388608");
    command
}

pub fn command(dir: &Path) -> Command {
    let mut command = launcher();
    command
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("TMPDIR", dir.join("run"))
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME");
    command
}

#[cfg(target_os = "macos")]
#[allow(dead_code)] // Only the service entry point is exercised by this fixture.
mod worker {
    include!("../../src/main.rs");

    #[test]
    #[ignore = "service process started by the integration test"]
    fn fixture() -> std::io::Result<()> {
        use std::{env, path::PathBuf};
        // Running the ignored test by itself must never start an agent with
        // the developer's settings. Check the parent test's private paths.
        let Some(temp) = env::var_os("CONSTRUCT_FIXTURE_TMP") else {
            return Ok(());
        };
        let parent = rustix::process::getppid().unwrap().as_raw_nonzero();
        let home = PathBuf::from(env::var_os("HOME").unwrap());
        let root = home.parent().unwrap();
        assert!(root.is_absolute() && root.parent() == Some(std::path::Path::new(&temp)));
        let name = root.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("agent-") && name.ends_with(&format!("-{parent}")));
        assert!(!root.is_symlink() && home.is_dir() && !home.is_symlink());
        for (var, folder) in [
            ("HOME", "home"),
            ("TMPDIR", "run"),
            ("XDG_RUNTIME_DIR", "run"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
        ] {
            let dir = root.join(folder);
            assert_eq!(env::var_os(var).as_deref(), Some(dir.as_os_str()));
            assert!(!dir.is_symlink());
        }
        run()
    }
}
