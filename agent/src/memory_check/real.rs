//! The memory check on this computer: the sessions and the judge of [`super::run`] as they are for
//! a person, and `memory-check` as the socket serves it.
//!
//! A session is a second agent, this program started with `run` on a scratch home with its own
//! PostgreSQL, its own settings and its own socket, so the person's memory, logs and settings are
//! never read or changed. It gets the model the person connected: the same Claude Code (the
//! sign-in file is copied into the scratch home when there is one) or the same address, name and
//! key. The messages of a case are written as the lines of a Claude Code log in the scratch home,
//! and the memory is read back as the app reads it. The scratch home goes when the session ends.
//!
//! A run is many model calls on the person's own quota, so one run goes at a time. The key goes
//! only into the settings file of the scratch home, which is private and removed with it. Nothing
//! of a case, of the memory or of a model answer is logged.

use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use chat_core::model::{ANSWER_LIMIT, Target, read_capped};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::judge::{self, Held};
use super::{Case, Judging, Session, Sessions, Tokens};
use crate::activity::label;
use crate::claude_model::ClaudeModel;
use crate::ipc::request;
use crate::model::{ClaudeModelName, Flow};
use crate::settings::{Harness, Settings};

/// Whether a run is going. Only one at a time: each is many calls on the person's quota.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// The place of the one run; given back when it is dropped.
struct Running;

impl Running {
    fn take() -> Option<Self> {
        RUNNING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// How long a model call of the judge may take.
const JUDGE_LIMIT: Duration = Duration::from_mins(5);

/// What the session agents and the judge run on.
#[derive(Clone)]
enum Setup {
    ClaudeCode(ClaudeModelName),
    Api(chat_core::model::Model),
}

impl Setup {
    /// The model the person connected; `None` when it is not set up.
    fn of(settings: &Settings) -> Option<Self> {
        if settings.harness() == Harness::ClaudeCode {
            return Some(Self::ClaudeCode(settings.claude_model(Flow::Planner)));
        }
        let model = settings.model();
        Target::from_settings(&model).map(|_| Self::Api(model))
    }

    /// The `settings-set` body that gives a scratch agent this model.
    fn update(&self) -> Value {
        match self {
            Self::ClaudeCode(model) => json!({
                "chat": { "harness": "claude-code", "models": { "planner": model.as_str() } },
                "answered": true,
            }),
            Self::Api(model) => json!({
                "model": {
                    "base_url": model.base_url,
                    "model": model.model,
                    "api_key": model.api_key,
                    "key_header": model.key_header,
                },
                "answered": true,
            }),
        }
    }
}

/// Serves `memory-check`: runs the committed cases on the model of `settings` and gives each line
/// to `line`, which answers `false` once the reader is gone. Never logs, or returns, a text of a
/// case or of the memory.
pub fn serve(settings: &Settings, line: &mut dyn FnMut(&str) -> bool) {
    let mut say = |v: Value| line(&v.to_string());
    let Some(_running) = Running::take() else {
        say(json!({ "error": "a memory check is already running" }));
        return;
    };
    let Some(setup) = Setup::of(settings) else {
        say(json!({ "error": "the model is not set up: connect one first" }));
        return;
    };
    let Ok(cases) = super::cases() else {
        say(json!({ "error": "the cases in this program cannot be read" }));
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        say(json!({ "error": "this program cannot be found" }));
        return;
    };
    let Some(mut judging) = RealJudge::new(&setup) else {
        say(json!({ "error": "the judge cannot be started" }));
        return;
    };
    let mut sessions = Scratch { exe, setup };
    super::run(&mut sessions, &mut judging, &cases, &mut say);
}

/// The judge: the model of the run, asked directly.
struct RealJudge {
    runtime: tokio::runtime::Runtime,
    model: Judge,
    tokens: Tokens,
}

enum Judge {
    Claude {
        claude: ClaudeModel,
        model: ClaudeModelName,
    },
    Api {
        target: Target,
        client: reqwest::Client,
    },
}

impl RealJudge {
    fn new(setup: &Setup) -> Option<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let model = match setup {
            Setup::ClaudeCode(model) => {
                // The folder of the host's own gateway, which the readers of the logs skip.
                let folder = crate::records::data_dir()
                    .ok()?
                    .join(crate::workspace::GATEWAY_DIR_NAME);
                Judge::Claude {
                    claude: ClaudeModel::new(folder),
                    model: *model,
                }
            }
            Setup::Api(model) => Judge::Api {
                target: Target::from_settings(model)?,
                client: reqwest::Client::builder()
                    .timeout(JUDGE_LIMIT)
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .ok()?,
            },
        };
        Some(Self {
            runtime,
            model,
            tokens: Tokens::default(),
        })
    }

    /// The status and the text of a chat completion of the model of the run.
    fn complete(&self, system: &str, user: &str) -> Option<(u16, String)> {
        match &self.model {
            Judge::Claude { claude, model } => {
                let body = label::request_body(model.as_str(), system, user).to_string();
                let (status, answer) = self.runtime.block_on(claude.complete(
                    body.as_bytes(),
                    Flow::MemoryMatch,
                    *model,
                    3,
                    JUDGE_LIMIT,
                    Duration::from_millis(500),
                ))?;
                Some((
                    status.as_u16(),
                    String::from_utf8_lossy(&answer).into_owned(),
                ))
            }
            Judge::Api { target, client } => {
                let body = label::request_body(&target.model, system, user).to_string();
                self.runtime.block_on(async {
                    let response = target
                        .request(client, "application/json", body)
                        .send()
                        .await
                        .ok()?;
                    let status = response.status().as_u16();
                    let answer = read_capped(response, ANSWER_LIMIT).await.ok()?;
                    Some((status, String::from_utf8_lossy(&answer).into_owned()))
                })
            }
        }
    }
}

impl judge::Model for RealJudge {
    fn ask(&mut self, system: &str, user: &str) -> Option<String> {
        let (code, text) = self.complete(system, user)?;
        self.tokens.add_reply(&text);
        if code != 200 {
            return None;
        }
        let reply: Value = serde_json::from_str(&text).ok()?;
        label::reply_text(&reply).map(str::to_owned)
    }
}

impl Judging for RealJudge {
    fn used(&self) -> Tokens {
        self.tokens
    }
}

/// Starts a session agent for each case.
struct Scratch {
    exe: PathBuf,
    setup: Setup,
}

impl Sessions for Scratch {
    fn open(&mut self, _case: &Case) -> Result<Box<dyn Session>, String> {
        let live = Live::start(&self.exe, &self.setup)
            .map_err(|e| format!("a scratch agent could not be started: {e}"))?;
        Ok(Box::new(live))
    }
}

/// A scratch agent and the home it runs on.
struct Live {
    root: PathBuf,
    child: Child,
    sent: u64,
}

/// A fixed text for a run that cannot go on.
type Failure = String;

impl Live {
    fn start(exe: &Path, setup: &Setup) -> Result<Self, Failure> {
        // A short name: the socket's path has a small limit on a Mac. Eight random bytes make it
        // unguessable, and the folder is made with no recursion, so a name that is taken fails.
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|_| "no random source".to_owned())?;
        let root = std::env::temp_dir().join(format!("cb-mc-{}", hex::encode(random)));
        let private = |path: &Path| std::fs::DirBuilder::new().mode(0o700).create(path);
        private(&root).map_err(|e| e.kind().to_string())?;
        for dir in ["run", "home"] {
            if let Err(e) = private(&root.join(dir)) {
                let _ = std::fs::remove_dir_all(&root);
                return Err(e.kind().to_string());
            }
        }
        let gone = |e: std::io::Error| {
            let _ = std::fs::remove_dir_all(&root);
            e.kind().to_string()
        };
        if matches!(setup, Setup::ClaudeCode(_))
            && let Err(e) = copy_claude_sign_in(&root.join("home"), SIGN_IN_MIN_LEFT)
        {
            let _ = std::fs::remove_dir_all(&root);
            return Err(e);
        }
        let log = std::fs::File::create(root.join("agent.log")).map_err(gone)?;
        let child = Command::new(exe)
            .arg("run")
            .env("HOME", root.join("home"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("TMPDIR", root.join("run"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(gone)?;
        // From here the guard removes the home and stops the agent, however this ends.
        let mut live = Self {
            root,
            child,
            sent: 0,
        };
        live.wait("the socket", Duration::from_secs(60), |_| true)?;
        // Nothing is collected before the person answers the first-start question.
        let reply = live.ask(&format!("settings-set {}", setup.update()))?;
        if reply.get("error").is_some() {
            return Err("the scratch agent refused the model".into());
        }
        live.wait("construct", Duration::from_mins(5), |s| {
            s["construct"]["state"] == "ready"
        })?;
        live.wait("the first scan", Duration::from_mins(5), |s| {
            ["claude-code", "codex"]
                .iter()
                .all(|tool| s["connectors"][tool]["scanning"] == false)
        })?;
        Ok(live)
    }

    fn socket(&self) -> PathBuf {
        self.root.join("run/construct/agent.sock")
    }

    fn ask(&self, line: &str) -> Result<Value, Failure> {
        let reply = request(&self.socket(), line, Duration::from_secs(60))
            .map_err(|_| "the scratch agent did not answer".to_owned())?;
        serde_json::from_str(&reply).map_err(|_| "the scratch agent's answer is not JSON".into())
    }

    fn status(&self) -> Option<Value> {
        let reply = request(&self.socket(), "status", Duration::from_secs(5)).ok()?;
        serde_json::from_str(&reply).ok()
    }

    /// Waits until `done` holds for the scratch agent's status; `what` is a fixed text.
    fn wait(
        &mut self,
        what: &str,
        limit: Duration,
        mut done: impl FnMut(&Value) -> bool,
    ) -> Result<(), Failure> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return Err("the scratch agent stopped".into());
            }
            if let Some(status) = self.status()
                && done(&status)
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(250));
        }
        Err(format!("timed out waiting for {what}"))
    }

    fn log(&self) -> PathBuf {
        self.root.join("home/.claude/projects/p/check.jsonl")
    }

    fn postmaster_pid(&self) -> Option<u32> {
        std::fs::read_to_string(self.root.join("data/construct/postgres/postmaster.pid"))
            .ok()?
            .lines()
            .next()?
            .parse()
            .ok()
    }
}

impl Session for Live {
    fn say(&mut self, folder: &str, messages: &[String]) -> Result<(), String> {
        let path = self.log();
        let io = |e: std::io::Error| e.kind().to_string();
        std::fs::create_dir_all(path.parent().ok_or("no folder")?).map_err(io)?;
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(io)?;
        for message in messages {
            let now = OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .map_err(|_| "no time".to_owned())?;
            let line = json!({
                "type": "user", "timestamp": now, "sessionId": "check", "cwd": folder,
                "message": { "role": "user", "content": message },
            });
            writeln!(log, "{line}").map_err(io)?;
            // The prompts of one session that wait together go to the host in one call; one
            // message at a time keeps the unit of extraction as the app has it.
            thread::sleep(Duration::from_millis(50));
        }
        self.sent += messages.len() as u64;
        let total = self.sent;
        self.wait("the prompts", Duration::from_mins(15), |s| {
            let live = &s["facts"]["live"];
            let taken = live["sent"].as_u64().unwrap_or(0) + live["failed"].as_u64().unwrap_or(0);
            live["queued"] == 0 && taken >= total
        })
    }

    fn memory(&mut self) -> Result<Vec<Held>, String> {
        let read = || -> Option<Vec<Held>> {
            let connection: Value = serde_json::from_str(
                &std::fs::read_to_string(self.root.join("run/construct/connection.json")).ok()?,
            )
            .ok()?;
            let subject = toolkit_security::constants::DEFAULT_SUBJECT_ID;
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .proxy(None)
                .http_status_as_error(false)
                .build()
                .into();
            let mut response = agent
                .get(&format!(
                    "http://127.0.0.1:{}/construct/v1/subjects/{subject}/profile",
                    connection["port"]
                ))
                .header(
                    "Authorization",
                    format!("Bearer {}", connection["token"].as_str()?),
                )
                .call()
                .ok()?;
            if response.status().as_u16() != 200 {
                return None;
            }
            let profile: Value =
                serde_json::from_str(&response.body_mut().read_to_string().ok()?).ok()?;
            let mut held = Vec::new();
            for category in profile["categories"].as_array().into_iter().flatten() {
                for fact in category["facts"].as_array().into_iter().flatten() {
                    let value = &fact["value"];
                    held.push(Held {
                        kind: fact["property"].as_str().unwrap_or_default().to_owned(),
                        value: value["name"]
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned),
                        text: value.to_string(),
                    });
                }
            }
            Some(held)
        };
        read().ok_or_else(|| "the memory of the scratch agent could not be read".into())
    }

    fn planner_tokens(&mut self) -> Tokens {
        let mut tokens = Tokens::default();
        tokens.add_host_log(
            &std::fs::read_to_string(self.root.join("agent.log")).unwrap_or_default(),
        );
        tokens
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(pid) = self.postmaster_pid() {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// What [`copy_claude_sign_in`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum SignIn {
    /// `CLAUDE_CODE_OAUTH_TOKEN` is set: the scratch `claude` inherits it and nothing is copied.
    Inherited,
    /// The sign-in file was copied with its refresh token emptied.
    Copied,
    /// There is no sign-in file (on a Mac it is in the keychain, which the scratch home does not hide).
    Missing,
}

/// How long the access token of a copied sign-in has to last, at the least.
pub const SIGN_IN_MIN_LEFT: Duration = Duration::from_mins(60);

/// Gives the scratch home the sign-in of Claude Code.
///
/// A refresh token is single use: when a copy refreshes the access token first, the token of the
/// person's own login is dead and Claude Code asks them to sign in again. So the copy carries no
/// refresh token. It cannot refresh, only work until the access token ends, and a run that would
/// outlive it is refused here, before it starts, and not half way. With `CLAUDE_CODE_OAUTH_TOKEN`
/// set nothing is copied.
///
/// # Errors
///
/// The sign-in file cannot be read or written, or its access token ends in less than `min_left`.
pub fn copy_claude_sign_in(to_home: &Path, min_left: Duration) -> Result<SignIn, String> {
    if std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN").is_some_and(|t| !t.is_empty()) {
        return Ok(SignIn::Inherited);
    }
    let Some(from) = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")))
        .map(|dir| dir.join(".credentials.json"))
    else {
        return Ok(SignIn::Missing);
    };
    copy_sign_in_file(&from, to_home, min_left)
}

fn copy_sign_in_file(from: &Path, to_home: &Path, min_left: Duration) -> Result<SignIn, String> {
    let Ok(text) = std::fs::read_to_string(from) else {
        return Ok(SignIn::Missing);
    };
    let mut file: Value =
        serde_json::from_str(&text).map_err(|_| "the Claude Code sign-in file is not JSON")?;
    let login = match file.get_mut("claudeAiOauth") {
        Some(inner) => inner,
        None => &mut file,
    };
    let ends = login["expiresAt"].as_i64().unwrap_or(0);
    let now = OffsetDateTime::now_utc().unix_timestamp() * 1000;
    let left = u64::try_from(ends - now).unwrap_or(0);
    if Duration::from_millis(left) < min_left {
        return Err(format!(
            "the Claude Code sign-in ends in {} minutes, a run needs {}: sign in again first",
            left / 60_000,
            min_left.as_secs() / 60
        ));
    }
    login["refreshToken"] = Value::String(String::new());
    let to = to_home.join(".claude/.credentials.json");
    let dir = to.parent().ok_or("no folder for the sign-in")?;
    std::fs::create_dir_all(dir).map_err(|e| e.kind().to_string())?;
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&to)
        .map_err(|e| e.kind().to_string())?;
    out.write_all(file.to_string().as_bytes())
        .map_err(|e| e.kind().to_string())?;
    Ok(SignIn::Copied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_copied_sign_in_has_no_refresh_token_and_is_private() {
        let dir = std::env::temp_dir().join(format!("cb-si-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("from.json");
        let ends = OffsetDateTime::now_utc().unix_timestamp() * 1000 + 3 * 3_600_000;
        let file =
            json!({"claudeAiOauth": {"accessToken": "a", "refreshToken": "r", "expiresAt": ends}});
        std::fs::write(&from, file.to_string()).unwrap();
        let home = dir.join("home");
        let done = copy_sign_in_file(&from, &home, Duration::from_mins(60));
        assert_eq!(done, Ok(SignIn::Copied));
        let to = home.join(".claude/.credentials.json");
        let copy: Value = serde_json::from_str(&std::fs::read_to_string(&to).unwrap()).unwrap();
        assert_eq!(copy["claudeAiOauth"]["refreshToken"], "");
        assert_eq!(copy["claudeAiOauth"]["accessToken"], "a");
        let mode =
            std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&to).unwrap().permissions())
                & 0o777;
        assert_eq!(mode, 0o600);
        // The original keeps its refresh token.
        assert!(std::fs::read_to_string(&from).unwrap().contains("\"r\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sign_in_that_ends_too_soon_is_refused() {
        let dir = std::env::temp_dir().join(format!("cb-si-soon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("from.json");
        let ends = OffsetDateTime::now_utc().unix_timestamp() * 1000 + 10 * 60_000;
        std::fs::write(
            &from,
            json!({"claudeAiOauth": {"refreshToken": "r", "expiresAt": ends}}).to_string(),
        )
        .unwrap();
        let done = copy_sign_in_file(&from, &dir.join("home"), Duration::from_mins(60));
        assert!(done.is_err_and(|e| e.contains("sign in again")));
        assert!(!dir.join("home").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the socket answers to `memory-check`, as the lines it sends.
    fn ask_over_the_socket(socket: &Path) -> Vec<Value> {
        let mut stream = UnixStream::connect(socket).expect("the socket");
        stream.write_all(b"memory-check\n").expect("the request");
        let mut reply = String::new();
        stream.read_to_string(&mut reply).expect("the answer");
        reply
            .lines()
            .map(|l| serde_json::from_str(l).expect("a line of JSON"))
            .collect()
    }

    // One test, because the place is one for the whole process: two tests would race for it.
    #[test]
    fn only_one_run_holds_the_place_and_a_second_request_is_refused_over_the_socket() {
        let first = Running::take().expect("the place is free");
        assert!(Running::take().is_none());

        let dir = std::env::temp_dir().join(format!("cb-mc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = Settings::open(&dir.join("config")).expect("settings");
        let socket = dir.join("run").join("agent.sock");
        let server = crate::ipc::Server::bind(&socket)
            .expect("the socket is bound")
            .with_settings(settings);
        std::thread::spawn(move || server.serve());

        // A run holds the place: the second request is refused, and spends nothing.
        let lines = ask_over_the_socket(&socket);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0]["error"], "a memory check is already running");

        // The place is free again once that run ends: now the request reaches the next check.
        drop(first);
        let lines = ask_over_the_socket(&socket);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(
            lines[0]["error"],
            "the model is not set up: connect one first"
        );
        assert!(Running::take().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
