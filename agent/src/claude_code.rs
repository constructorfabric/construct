//! Claude Code on this computer: where the `claude` the person installed is, its version, and
//! whether it is signed in and with what. The chat can run on it (the `claude-code` harness).
//!
//! Only two calls are made, both without tokens: `claude --version` and `claude auth status`
//! (JSON, exit 0 when signed in, 1 when not). Claude Code's credential files and the keychain are
//! never opened. The program starts without `ANTHROPIC_*` keys and without the `CLAUDE*`
//! variables a parent Claude Code session passes on, and without `--bare`. What it writes to
//! stderr is dropped, and a log line says only how a call ended.
//!
//! The agent starts at login without the person's shell `PATH`, so besides `PATH` the usual
//! install places are searched, and the answer says which one held the program.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

/// The limit for one call of `claude`.
pub const CALL_LIMIT: Duration = Duration::from_secs(8);
/// How long a `status` reuses an earlier check before it asks again.
pub const CACHE_TTL: Duration = Duration::from_secs(60);
/// Most bytes read from either pipe.
const MAX_OUTPUT: u64 = 64 * 1024;
/// The text the answer gives a person who is not signed in.
pub const SIGN_IN_HINT: &str = "Sign in by running `claude` in a terminal";

/// Where `claude` was found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub path: PathBuf,
    /// `PATH` or the name of the install place.
    pub place: &'static str,
}

/// The install places searched after `PATH`, under the home directory or absolute.
fn places(home: Option<&Path>) -> Vec<(&'static str, PathBuf)> {
    let mut list = Vec::new();
    if let Some(home) = home {
        list.push(("~/.local/bin", home.join(".local/bin")));
        list.push(("~/.claude/local", home.join(".claude/local")));
        list.push(("~/.npm-global/bin", home.join(".npm-global/bin")));
        list.push(("~/.volta/bin", home.join(".volta/bin")));
        list.push(("~/.bun/bin", home.join(".bun/bin")));
    }
    list.push(("Homebrew", PathBuf::from("/opt/homebrew/bin")));
    list.push(("/usr/local/bin", PathBuf::from("/usr/local/bin")));
    list.push(("/usr/bin", PathBuf::from("/usr/bin")));
    list
}

fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Find `claude`: the directories of `path_var` first, then the usual install places.
#[must_use]
pub fn find(path_var: Option<&std::ffi::OsStr>, home: Option<&Path>) -> Option<Found> {
    let on_path = path_var
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .filter(|d| d.is_absolute())
        .map(|d| ("PATH", d));
    on_path
        .chain(places(home))
        .map(|(place, dir)| (place, dir.join("claude")))
        .find(|(_, candidate)| is_program(candidate))
        .map(|(place, path)| Found { path, place })
}

/// What a check of Claude Code came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    /// Signed in. `with` says how: a plan such as `Max`, an API key, or another provider.
    Works {
        found: Found,
        version: String,
        with: String,
    },
    NotInstalled,
    NotSignedIn {
        found: Found,
        version: String,
    },
    /// `claude` is there and does not run, or its answer cannot be read.
    DoesNotStart {
        found: Found,
        reason: &'static str,
    },
}

impl Health {
    /// The `result` of a Test.
    #[must_use]
    pub fn result(&self) -> &'static str {
        match self {
            Self::Works { .. } => "works",
            Self::NotInstalled => "not installed",
            Self::NotSignedIn { .. } => "not signed in",
            Self::DoesNotStart { .. } => "does not start",
        }
    }

    /// The text a person reads next to the result.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::Works { with, .. } => format!("Signed in with {with}"),
            Self::NotInstalled => "Claude Code is not installed".to_owned(),
            Self::NotSignedIn { .. } => SIGN_IN_HINT.to_owned(),
            Self::DoesNotStart { reason, .. } => format!("Claude Code does not start: {reason}"),
        }
    }

    #[must_use]
    pub fn works(&self) -> bool {
        matches!(self, Self::Works { .. })
    }

    /// The JSON of a Test answer and of the `status` field.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut v = serde_json::json!({
            "harness": "claude-code",
            "result": self.result(),
            "text": self.text(),
            "installed": !matches!(self, Self::NotInstalled),
            "signed_in": self.works(),
        });
        let (found, version) = match self {
            Self::Works { found, version, .. } | Self::NotSignedIn { found, version } => {
                (Some(found), Some(version))
            }
            Self::DoesNotStart { found, .. } => (Some(found), None),
            Self::NotInstalled => (None, None),
        };
        if let Some(f) = found {
            v["found_in"] = f.place.into();
            v["path"] = f.path.to_string_lossy().into();
        }
        if let Some(version) = version {
            v["version"] = version.as_str().into();
        }
        if let Self::Works { with, .. } = self {
            v["signed_in_with"] = with.as_str().into();
        }
        v
    }

    /// For `status`: "Claude Code (Max)".
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Works { with, .. } => format!("Claude Code ({with})"),
            _ => format!("Claude Code ({})", self.result()),
        }
    }
}

/// The output of one finished call.
struct Done {
    success: bool,
    out: String,
}

/// Whether the variable `name` is a key or a Claude Code variable that is not passed on.
pub(crate) fn is_inherited(name: &std::ffi::OsStr) -> bool {
    let upper = name.to_string_lossy().to_ascii_uppercase();
    upper.starts_with("ANTHROPIC_") || upper.starts_with("CLAUDE")
}

/// Remove from `command` every variable of `names` that is a key or a Claude Code variable.
fn scrub(command: &mut Command, names: impl Iterator<Item = std::ffi::OsString>) {
    for name in names.filter(|n| is_inherited(n)) {
        command.env_remove(&name);
    }
}

/// Runs `program` with `args`, killing it after `limit`; `None` when it cannot start, hangs, or
/// writes too much. The environment is cleaned of keys and of inherited Claude Code variables.
fn run(program: &Path, args: &[&str], limit: Duration) -> Option<Done> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    scrub(&mut command, std::env::vars_os().map(|(name, _)| name));
    let mut child = command.spawn().ok()?;
    let (tx, rx) = mpsc::channel();
    for (index, pipe) in [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .enumerate()
    {
        let tx = tx.clone();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(MAX_OUTPUT + 1).read_to_end(&mut bytes);
            }
            let _ = tx.send((index, bytes));
        });
    }
    drop(tx);
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut out = Vec::new();
    for _ in 0..2 {
        // stderr is read to keep the pipe empty, and dropped.
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok((0, bytes)) => out = bytes,
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    (out.len() as u64 <= MAX_OUTPUT).then(|| Done {
        success: status.success(),
        out: String::from_utf8_lossy(&out).into_owned(),
    })
}

/// The version out of `claude --version` ("2.1.0 (Claude Code)").
fn version_of(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?;
    first
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
        .then(|| first.to_owned())
}

/// How the person is signed in, as `claude auth status` says: the plan, or the method.
fn signed_in_with(v: &Value) -> String {
    let text = |key: &str| v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
    let method = text("authMethod");
    let provider = text("apiProvider");
    if let Some(plan) = text("subscriptionType") {
        let mut plan = plan.to_owned();
        if let Some(first) = plan.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        return plan;
    }
    match (method, provider) {
        (Some(m), _) if m.to_ascii_lowercase().contains("api") => "an API key".to_owned(),
        (_, Some(p)) if p != "firstParty" => format!("another provider ({p})"),
        (Some(m), _) => m.to_owned(),
        _ => "Claude Code".to_owned(),
    }
}

/// Check Claude Code: find it, ask its version, ask its sign-in.
#[must_use]
pub fn check(path_var: Option<&std::ffi::OsStr>, home: Option<&Path>, limit: Duration) -> Health {
    let Some(found) = find(path_var, home) else {
        eprintln!("claude code: not found");
        return Health::NotInstalled;
    };
    let does_not_start = |reason| {
        eprintln!("claude code: {reason}");
        Health::DoesNotStart {
            found: found.clone(),
            reason,
        }
    };
    let Some(v) = run(&found.path, &["--version"], limit) else {
        return does_not_start("it did not answer in time or could not be started");
    };
    if !v.success {
        return does_not_start("`claude --version` failed");
    }
    let Some(version) = version_of(&v.out) else {
        return does_not_start("its version could not be read");
    };
    let Some(auth) = run(&found.path, &["auth", "status"], limit) else {
        return does_not_start("`claude auth status` did not answer in time");
    };
    let json: Option<Value> = serde_json::from_str(auth.out.trim()).ok();
    match json {
        Some(j) if j.get("loggedIn").and_then(Value::as_bool) == Some(true) => {
            eprintln!("claude code: signed in");
            Health::Works {
                found,
                version,
                with: signed_in_with(&j),
            }
        }
        Some(j) if j.get("loggedIn").and_then(Value::as_bool) == Some(false) => {
            eprintln!("claude code: not signed in");
            Health::NotSignedIn { found, version }
        }
        _ => does_not_start("`claude auth status` gave no readable answer"),
    }
}

/// The last check, kept for `status` so it does not start `claude` on every call.
#[derive(Clone, Debug, Default)]
pub struct Cache(std::sync::Arc<std::sync::Mutex<Option<(Instant, Health)>>>);

impl Cache {
    /// The last check when it is younger than [`CACHE_TTL`], else a new one.
    #[must_use]
    pub fn get(&self) -> Health {
        if let Some((at, h)) = &*crate::sync::lock(&self.0)
            && at.elapsed() < CACHE_TTL
        {
            return h.clone();
        }
        self.refresh()
    }

    /// Check now and keep the answer.
    #[must_use]
    pub fn refresh(&self) -> Health {
        let health = check_here(CALL_LIMIT);
        *crate::sync::lock(&self.0) = Some((Instant::now(), health.clone()));
        health
    }
}

/// [`check`] with this process's own `PATH` and home.
#[must_use]
pub fn check_here(limit: Duration) -> Health {
    let home = crate::ipc::absolute_env_path("HOME");
    check(std::env::var_os("PATH").as_deref(), home.as_deref(), limit)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("cb-claude-{name}-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A fake `claude` in `dir`, the shell `body` as its program.
    fn fake(dir: &Path, body: &str) {
        let path = dir.join("claude");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    const LIMIT: Duration = Duration::from_secs(3);

    fn run_fake(body: &str) -> Health {
        let dir = scratch("run");
        fake(&dir, body);
        let h = check(Some(dir.as_os_str()), None, LIMIT);
        let _ = fs::remove_dir_all(dir);
        h
    }

    const SIGNED_IN: &str = r#"case "$1" in
  --version) echo "2.1.0 (Claude Code)";;
  auth) echo '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max"}';;
esac"#;

    #[test]
    fn signed_in_gives_the_plan_and_the_version() {
        let h = run_fake(SIGNED_IN);
        let Health::Works {
            version,
            with,
            found,
        } = &h
        else {
            panic!("{h:?}");
        };
        assert_eq!((version.as_str(), with.as_str()), ("2.1.0", "Max"));
        assert_eq!(found.place, "PATH");
        assert_eq!(h.label(), "Claude Code (Max)");
        assert_eq!(h.to_json()["result"], "works");
    }

    #[test]
    fn an_api_key_and_another_provider_are_told_apart() {
        let key = run_fake(
            r#"case "$1" in --version) echo 2.1.0;; auth) echo '{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty"}';; esac"#,
        );
        assert_eq!(key.to_json()["signed_in_with"], "an API key");
        let other = run_fake(
            r#"case "$1" in --version) echo 2.1.0;; auth) echo '{"loggedIn":true,"authMethod":"third_party","apiProvider":"bedrock"}';; esac"#,
        );
        assert_eq!(
            other.to_json()["signed_in_with"],
            "another provider (bedrock)"
        );
    }

    #[test]
    fn signed_out_says_how_to_sign_in() {
        let h = run_fake(
            r#"case "$1" in --version) echo 2.1.0;; auth) echo '{"loggedIn":false}'; exit 1;; esac"#,
        );
        assert!(matches!(h, Health::NotSignedIn { .. }), "{h:?}");
        let j = h.to_json();
        assert_eq!(j["result"], "not signed in");
        assert_eq!(j["text"], SIGN_IN_HINT);
        assert_eq!(j["installed"], true);
    }

    #[test]
    fn missing_is_not_installed() {
        let dir = scratch("missing");
        let h = check(Some(dir.as_os_str()), Some(&dir), LIMIT);
        assert_eq!(h, Health::NotInstalled);
        let j = h.to_json();
        assert_eq!(
            (j["result"].clone(), j["installed"].clone()),
            ("not installed".into(), false.into())
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hung_claude_does_not_start() {
        let started = Instant::now();
        let dir = scratch("hang");
        fake(&dir, "exec sleep 30");
        let h = check(Some(dir.as_os_str()), None, Duration::from_millis(300));
        let _ = fs::remove_dir_all(dir);
        assert!(matches!(h, Health::DoesNotStart { .. }), "{h:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(h.to_json()["result"], "does not start");
    }

    #[test]
    fn a_failing_or_garbled_claude_does_not_start() {
        for body in [
            "exit 3",
            r#"echo 2.1.0; case "$1" in auth) echo not json;; esac"#,
            r#"case "$1" in --version) echo hello;; esac"#,
        ] {
            let h = run_fake(body);
            assert!(matches!(h, Health::DoesNotStart { .. }), "{body}: {h:?}");
        }
    }

    #[test]
    fn the_install_places_are_searched_and_named() {
        let home = scratch("home");
        let bin = home.join(".local/bin");
        fs::create_dir_all(&bin).unwrap();
        fake(&bin, SIGNED_IN);
        // No PATH at all, as a LaunchAgent has it.
        let found = find(None, Some(&home)).unwrap();
        assert_eq!(found.place, "~/.local/bin");
        // A `claude` on PATH wins.
        let other = scratch("onpath");
        fake(&other, SIGNED_IN);
        assert_eq!(
            find(Some(other.as_os_str()), Some(&home)).unwrap().place,
            "PATH"
        );
        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(other);
    }

    #[test]
    fn keys_and_inherited_claude_variables_are_not_passed_on() {
        let mut command = Command::new("claude");
        let names = [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDECODE",
            "CLAUDE_CODE_SESSION_ID",
            "HOME",
            "PATH",
        ];
        scrub(&mut command, names.iter().map(Into::into));
        let removed: Vec<_> = command
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            removed,
            [
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDECODE",
                "CLAUDE_CODE_SESSION_ID"
            ]
        );
    }
}
