//! Claude Code on this computer: where the `claude` the person installed is, its version, and
//! whether it is signed in and with what. The chat can run on it (the `claude-code` harness).
//!
//! Two calls are made here, both without tokens: `claude --version` and `claude auth status`
//! (JSON, exit 0 when signed in, 1 when not); `claude_mcp` runs `claude mcp` through [`run`] too,
//! and `codex_mcp` runs `codex mcp`.
//! Claude Code's credential files and the keychain are
//! never opened. The program starts without any key (`ANTHROPIC_*`), so the answer is the
//! person's own sign-in and not the key of this process's environment, and without the variables
//! a parent Claude Code session passes on (`CLAUDECODE`, `CLAUDE_CODE_*`); `CLAUDE_CONFIG_DIR`
//! stays, since it says where the person's Claude Code keeps its state. No `--bare`. What it
//! writes to stderr is dropped, and a log line says only how a call ended.
//!
//! The agent starts at login without the person's shell `PATH`, so besides `PATH` the usual
//! install places are searched, and the answer says which one held the program.
//!
//! The calls run with the limited runner of `browser_tabs`, which gives the exit status too.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The limit for one call of `claude` in a Test.
pub const CALL_LIMIT: Duration = Duration::from_secs(8);
/// The limit for one call of `claude` in `status`, whose caller waits a few seconds at most. On a
/// real install `--version` takes 0.06 s and `auth status` 0.9 s.
pub const STATUS_LIMIT: Duration = Duration::from_millis(2500);
/// How long `status` reuses an earlier check before it asks again.
pub const CACHE_TTL: Duration = Duration::from_secs(15);
/// The text the answer gives a person who is not signed in.
pub const SIGN_IN_HINT: &str = "Sign in by running `claude` in a terminal";

/// Where `claude` was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    /// `PATH` or the name of the install place.
    pub place: &'static str,
}

/// The install places searched after `PATH`: under the home directory, and the system's own when
/// `system` is set.
fn places(home: Option<&Path>, system: bool) -> Vec<(&'static str, PathBuf)> {
    let mut list = Vec::new();
    if let Some(home) = home {
        list.push(("~/.local/bin", home.join(".local/bin")));
        list.push(("~/.claude/local", home.join(".claude/local")));
        list.push(("~/.npm-global/bin", home.join(".npm-global/bin")));
        list.push(("~/.volta/bin", home.join(".volta/bin")));
        list.push(("~/.bun/bin", home.join(".bun/bin")));
    }
    if system {
        list.push(("Homebrew", PathBuf::from("/opt/homebrew/bin")));
        list.push(("/usr/local/bin", PathBuf::from("/usr/local/bin")));
        list.push(("/usr/bin", PathBuf::from("/usr/bin")));
    }
    list
}

pub(crate) fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Where to look for `claude`, and the environment it starts with. The agent's own are
/// [`Search::from_env`]; the tests give theirs, so no program of the machine they run on counts.
#[derive(Clone, Debug)]
pub struct Search {
    pub path: Option<OsString>,
    pub home: Option<PathBuf>,
    /// Whether the system's own places (Homebrew, `/usr/local/bin`, `/usr/bin`) are searched.
    pub system: bool,
    /// The environment `claude` starts with, before the keys and the variables of a parent
    /// Claude Code session are taken out.
    pub env: Vec<(OsString, OsString)>,
}

impl Search {
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            path: std::env::var_os("PATH"),
            home: crate::ipc::absolute_env_path("HOME"),
            system: true,
            env: std::env::vars_os().collect(),
        }
    }
}

/// Find `claude`: the directories of the `PATH` first, then the usual install places.
#[must_use]
pub fn find(search: &Search) -> Option<Found> {
    find_program(search, "claude")
}

/// Find the program `name`, as [`find`] finds `claude`.
#[must_use]
pub fn find_program(search: &Search, name: &str) -> Option<Found> {
    let on_path = search
        .path
        .as_deref()
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .filter(|d| d.is_absolute())
        .map(|d| ("PATH", d));
    on_path
        .chain(places(search.home.as_deref(), search.system))
        .map(|(place, dir)| (place, dir.join(name)))
        .find(|(_, candidate)| is_program(candidate))
        .map(|(place, path)| Found { path, place })
}

/// How what Claude Code uses is paid for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Billing {
    /// A subscription, whose name is what the person is signed in with.
    Plan,
    /// Each call: an API key, or another provider.
    PerCall,
    /// `claude` does not say.
    Unknown,
}

/// What a check of Claude Code came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    /// Signed in. `with` says how: a plan such as `Max`, an API key, or another provider.
    Works {
        found: Found,
        version: String,
        with: String,
        billing: Billing,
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
            "harness": crate::settings::Harness::ClaudeCode.as_str(),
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
pub(crate) struct Done {
    pub(crate) success: bool,
    pub(crate) out: String,
}

/// Whether the variable `name` is not passed on: a key, or what a parent Claude Code session set.
fn is_scrubbed(name: &OsStr) -> bool {
    let upper = name.to_string_lossy().to_ascii_uppercase();
    upper.starts_with("ANTHROPIC_")
        || upper == "CLAUDECODE"
        || upper.starts_with("CLAUDE_CODE_")
        // Would make an Electron app that `claude` starts run as Node.
        || upper == "ELECTRON_RUN_AS_NODE"
}

/// The memory check's scratch agent gets the sign-in for `claude` under these names, which
/// nothing else reads: the agent's own scans must not follow the person's real config folder, and
/// the token a parent session passes on stays scrubbed.
pub const CHECK_TOKEN_VAR: &str = "CONSTRUCT_CHECK_CLAUDE_CODE_OAUTH_TOKEN";
/// See [`CHECK_TOKEN_VAR`]: the person's real Claude config folder, for the child only.
pub const CHECK_CONFIG_DIR_VAR: &str = "CONSTRUCT_CHECK_CLAUDE_CONFIG_DIR";

/// The environment `claude` starts with: that of `search` less what [`is_scrubbed`] names, plus
/// the sign-in the memory check hands over ([`CHECK_TOKEN_VAR`], [`CHECK_CONFIG_DIR_VAR`]). For the
/// chat turn, which starts `claude` itself.
pub(crate) fn scrubbed_env(search: &Search) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = search
        .env
        .iter()
        .filter(|(name, _)| {
            !is_scrubbed(name) && name != CHECK_TOKEN_VAR && name != CHECK_CONFIG_DIR_VAR
        })
        .cloned()
        .collect();
    for (from, to) in [
        (CHECK_TOKEN_VAR, "CLAUDE_CODE_OAUTH_TOKEN"),
        (CHECK_CONFIG_DIR_VAR, "CLAUDE_CONFIG_DIR"),
    ] {
        if let Some((_, value)) = search.env.iter().find(|(name, _)| name == from)
            && !value.is_empty()
        {
            env.retain(|(name, _)| name != to);
            env.push((to.into(), value.clone()));
        }
    }
    env
}

/// Runs `program` with `args` and the environment of `search` less what [`is_scrubbed`] names;
/// `None` when it cannot start, outlives `limit`, or writes too much.
pub(crate) fn run(search: &Search, program: &Path, args: &[&str], limit: Duration) -> Option<Done> {
    let mut command = Command::new(program);
    command.args(args).env_clear();
    command.envs(scrubbed_env(search));
    let ran = crate::browser_tabs::run_command(command, limit)?;
    Some(Done {
        success: ran.status.success(),
        out: String::from_utf8_lossy(&ran.out).into_owned(),
    })
}

#[cfg(test)]
mod check_env_tests {
    use super::*;

    fn search(env: &[(&str, &str)]) -> Search {
        Search {
            path: None,
            home: None,
            system: false,
            env: env.iter().map(|(k, v)| (k.into(), v.into())).collect(),
        }
    }

    fn get(env: &[(OsString, OsString)], name: &str) -> Option<String> {
        env.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.to_string_lossy().into_owned())
    }

    #[test]
    fn the_checks_sign_in_reaches_claude_and_a_planted_token_does_not() {
        let env = scrubbed_env(&search(&[
            ("CLAUDE_CODE_OAUTH_TOKEN", "planted"),
            (CHECK_TOKEN_VAR, "given"),
            (CHECK_CONFIG_DIR_VAR, "/real/claude"),
        ]));
        assert_eq!(
            get(&env, "CLAUDE_CODE_OAUTH_TOKEN").as_deref(),
            Some("given")
        );
        assert_eq!(
            get(&env, "CLAUDE_CONFIG_DIR").as_deref(),
            Some("/real/claude")
        );
        assert!(get(&env, CHECK_TOKEN_VAR).is_none());
    }

    #[test]
    fn without_the_checks_variables_the_token_stays_scrubbed() {
        let env = scrubbed_env(&search(&[("CLAUDE_CODE_OAUTH_TOKEN", "planted")]));
        assert!(get(&env, "CLAUDE_CODE_OAUTH_TOKEN").is_none());
    }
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

/// How the calls are paid for, by the same answer.
fn billing_of(v: &Value) -> Billing {
    let text = |key: &str| v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
    let key = text("authMethod").is_some_and(|m| m.to_ascii_lowercase().contains("api"));
    let other = text("apiProvider").is_some_and(|p| p != "firstParty");
    // A key or another provider is what is charged, whatever plan the person has besides.
    if key || other {
        Billing::PerCall
    } else if text("subscriptionType").is_some() {
        Billing::Plan
    } else {
        Billing::Unknown
    }
}

/// Check Claude Code: find it, ask its version, ask its sign-in.
#[must_use]
pub fn check(search: &Search, limit: Duration) -> Health {
    let Some(found) = find(search) else {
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
    let Some(v) = run(search, &found.path, &["--version"], limit) else {
        return does_not_start("it did not answer in time or could not be started");
    };
    if !v.success {
        return does_not_start("`claude --version` failed");
    }
    let Some(version) = version_of(&v.out) else {
        return does_not_start("its version could not be read");
    };
    let Some(auth) = run(search, &found.path, &["auth", "status"], limit) else {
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
                billing: billing_of(&j),
            }
        }
        Some(j) if j.get("loggedIn").and_then(Value::as_bool) == Some(false) => {
            eprintln!("claude code: not signed in");
            Health::NotSignedIn { found, version }
        }
        _ => does_not_start("`claude auth status` gave no readable answer"),
    }
}

/// The last check, kept for `status`: the app asks it often, and a check starts `claude` twice.
/// A Test always checks anew, and its answer is kept here too.
#[derive(Clone, Debug)]
pub struct Cache {
    search: Search,
    last: std::sync::Arc<std::sync::Mutex<Option<(Instant, Health)>>>,
}

impl Default for Cache {
    fn default() -> Self {
        Self::new(Search::from_env())
    }
}

impl Cache {
    #[must_use]
    pub fn new(search: Search) -> Self {
        Self {
            search,
            last: std::sync::Arc::default(),
        }
    }

    /// The last check when it is younger than [`CACHE_TTL`], else a new one. The lock is held
    /// while `claude` runs, so callers that come together share one check.
    #[must_use]
    pub fn get(&self) -> Health {
        self.get_with(|| check(&self.search, STATUS_LIMIT))
    }

    fn get_with(&self, check: impl FnOnce() -> Health) -> Health {
        let mut last = crate::sync::lock(&self.last);
        if let Some((at, health)) = &*last
            && at.elapsed() < CACHE_TTL
        {
            return health.clone();
        }
        let health = check();
        *last = Some((Instant::now(), health.clone()));
        health
    }

    /// Check now, with the longer limit of a Test, and keep the answer. The lock is not held
    /// while `claude` runs, so a `status` that comes meanwhile is not kept waiting for a Test.
    #[must_use]
    pub fn refresh(&self) -> Health {
        let health = check(&self.search, CALL_LIMIT);
        *crate::sync::lock(&self.last) = Some((Instant::now(), health.clone()));
        health
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    pub(crate) fn scratch(name: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("cb-claude-{name}-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A fake `claude` in `dir`, the shell `body` as its program.
    pub(crate) fn fake(dir: &Path, body: &str) {
        fake_program(dir, "claude", body);
    }

    /// A fake program `name` in `dir`, the shell `body` as its program.
    pub(crate) fn fake_program(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A search that sees `dir` as its `PATH` and nothing else of this machine.
    pub(crate) fn on_path(dir: &Path) -> Search {
        Search {
            path: Some(dir.into()),
            home: None,
            system: false,
            env: Vec::new(),
        }
    }

    const LIMIT: Duration = Duration::from_secs(3);

    fn run_fake(body: &str) -> Health {
        let dir = scratch("run");
        fake(&dir, body);
        let h = check(&on_path(&dir), LIMIT);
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
            ..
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
        let mut search = on_path(&dir);
        search.home = Some(dir.clone());
        let h = check(&search, LIMIT);
        assert_eq!(h, Health::NotInstalled);
        let j = h.to_json();
        assert_eq!(
            (j["result"].clone(), j["installed"].clone()),
            ("not installed".into(), false.into())
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hung_claude_does_not_start_whichever_call_hangs() {
        for body in [
            "exec sleep 30",
            r#"case "$1" in --version) echo 2.1.0;; auth) exec sleep 30;; esac"#,
        ] {
            let started = Instant::now();
            let dir = scratch("hang");
            fake(&dir, body);
            let h = check(&on_path(&dir), Duration::from_millis(300));
            let _ = fs::remove_dir_all(dir);
            assert!(matches!(h, Health::DoesNotStart { .. }), "{body}: {h:?}");
            assert!(started.elapsed() < Duration::from_secs(5), "{body}");
            assert_eq!(h.to_json()["result"], "does not start");
        }
    }

    #[test]
    fn an_answer_over_the_cap_does_not_start() {
        let cap = crate::browser_tabs::MAX_OUTPUT;
        // One that is still writing when the limit comes, and one that wrote a little over the cap
        // and exited at once.
        for bytes in [cap * 6, cap + 8 * 1024] {
            let body = format!(
                r#"case "$1" in --version) echo 2.1.0;; auth) head -c {bytes} /dev/zero | tr '\0' x;; esac"#
            );
            let dir = scratch("flood");
            fake(&dir, &body);
            let started = Instant::now();
            let h = check(&on_path(&dir), Duration::from_secs(2));
            let _ = fs::remove_dir_all(dir);
            assert!(matches!(h, Health::DoesNotStart { .. }), "{bytes}: {h:?}");
            if bytes < cap * 2 {
                assert!(started.elapsed() < Duration::from_secs(1), "{bytes}");
            }
        }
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
        // No PATH at all, as a LaunchAgent has it.
        for (place, relative) in [
            ("~/.local/bin", ".local/bin"),
            ("~/.claude/local", ".claude/local"),
            ("~/.npm-global/bin", ".npm-global/bin"),
            ("~/.volta/bin", ".volta/bin"),
            ("~/.bun/bin", ".bun/bin"),
        ] {
            let home = scratch("home");
            let bin = home.join(relative);
            fs::create_dir_all(&bin).unwrap();
            fake(&bin, SIGNED_IN);
            let mut search = on_path(&home);
            search.path = None;
            search.home = Some(home.clone());
            let found = find(&search).unwrap();
            assert_eq!((found.place, found.path), (place, bin.join("claude")));
            // A `claude` on PATH wins.
            let other = scratch("onpath");
            fake(&other, SIGNED_IN);
            search.path = Some(other.clone().into());
            assert_eq!(find(&search).unwrap().place, "PATH");
            let _ = fs::remove_dir_all(home);
            let _ = fs::remove_dir_all(other);
        }
    }

    #[test]
    fn a_check_is_reused_within_the_ttl_and_made_again_after_it() {
        let cache = Cache::new(on_path(&scratch("cache")));
        let calls = std::cell::Cell::new(0);
        let check = || {
            calls.set(calls.get() + 1);
            Health::NotInstalled
        };
        let _ = cache.get_with(check);
        let _ = cache.get_with(check);
        assert_eq!(calls.get(), 1);
        crate::sync::lock(&cache.last).as_mut().unwrap().0 -= CACHE_TTL;
        let _ = cache.get_with(check);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn the_answer_of_a_test_is_what_status_reuses() {
        let dir = scratch("refresh");
        fake(&dir, SIGNED_IN);
        let cache = Cache::new(on_path(&dir));
        assert!(cache.refresh().works());
        let reused = cache.get_with(|| panic!("`status` checked again"));
        assert!(reused.works());
    }

    #[test]
    fn keys_and_the_variables_of_a_parent_session_do_not_reach_claude() {
        let body = r#"if [ -n "$ANTHROPIC_API_KEY$ANTHROPIC_AUTH_TOKEN$CLAUDECODE$CLAUDE_CODE_SESSION_ID" ]; then exit 9; fi
[ "$CLAUDE_CONFIG_DIR" = /somewhere ] || exit 8
case "$1" in --version) echo 2.1.0;; auth) echo '{"loggedIn":true}';; esac"#;
        let dir = scratch("env");
        fake(&dir, body);
        let mut search = on_path(&dir);
        search.env = [
            ("ANTHROPIC_API_KEY", "sk-test-secret"),
            ("ANTHROPIC_AUTH_TOKEN", "t"),
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_SESSION_ID", "abc"),
            ("CLAUDE_CONFIG_DIR", "/somewhere"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .to_vec();
        let h = check(&search, LIMIT);
        let _ = fs::remove_dir_all(dir);
        assert!(h.works(), "{h:?}");
        assert!(!format!("{:?}", h.to_json()).contains("sk-test-secret"));
    }
}
