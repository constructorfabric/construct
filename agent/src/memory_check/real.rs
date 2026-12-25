//! The memory check on this computer: the sessions and the judge of [`super::run`] as they are for
//! a person, and `memory-check` as the socket serves it.
//!
//! A session is a second agent, this program started with `scratch-run` on a scratch home with its own
//! PostgreSQL, its own settings and its own socket, so the person's memory, logs and settings are
//! never read or changed. It gets the model the person connected: the same Claude Code (the
//! sign-in is read in place when available) or the same address, name and
//! key. The messages of a case are written as the lines of a Claude Code log in the scratch home,
//! and the memory is read back as the app reads it. The scratch home goes when the session ends.
//!
//! A run is many model calls on the person's own quota, so one run goes at a time. The key goes
//! only into the settings file of the scratch home, which is private and removed with it. Nothing
//! of a case, of the memory or of a model answer is logged.

use std::ffi::OsString;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use chat_core::model::{ANSWER_LIMIT, Target, read_capped};
use serde_json::{Value, json};

use super::judge::{self, Held};
use super::{Case, Fact, Judging, Session, Sessions, Step, Tokens, log};
use crate::activity::label;
use crate::claude_code::{CHECK_CONFIG_DIR_VAR, CHECK_TOKEN_VAR};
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

/// A worker's temporary home is on the encrypted volume, often too deep for macOS Unix
/// sockets. Give the scratch agent a short name in the private runtime directory. Its
/// sockets and connection file still live in the scratch tree, separate from the live agent.
#[cfg(target_os = "macos")]
struct RuntimeAlias(PathBuf);

#[cfg(target_os = "macos")]
impl RuntimeAlias {
    fn create(parent: &Path, root: &Path, random: [u8; 8]) -> std::io::Result<Self> {
        let target = root.join("run/construct");
        crate::ipc::create_private_dir(&target)?;
        let path = parent.join(format!("m{}", hex::encode(random)));
        std::os::unix::fs::symlink(target, &path)?;
        Ok(Self(path))
    }
}

#[cfg(target_os = "macos")]
impl Drop for RuntimeAlias {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A scratch agent and the home it runs on.
struct Live {
    root: PathBuf,
    #[cfg(target_os = "macos")]
    runtime: Option<RuntimeAlias>,
    child: Child,
    sent: u64,
    /// The log of the session, started with its first step.
    log: Option<log::Log>,
}

/// A fixed text for a run that cannot go on.
type Failure = String;

impl Live {
    fn start(exe: &Path, setup: &Setup) -> Result<Self, Failure> {
        // A short name: the socket's path has a small limit on a Mac. Eight random bytes make it
        // unguessable, and the folder is made with no recursion, so a name that is taken fails.
        sweep_old_scratch("cb-mc-");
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
        let log = std::fs::File::create(root.join("agent.log")).map_err(gone)?;
        let mut command = Command::new(exe);
        if matches!(setup, Setup::ClaudeCode(_)) {
            apply_claude_sign_in(&mut command, &claude_sign_in());
        }
        #[cfg(target_os = "macos")]
        let runtime = {
            command.env_remove("CONSTRUCT_WORKER_SOCKET");
            let alias = crate::ipc::absolute_env_path("CONSTRUCT_RUNTIME")
                .map(|parent| RuntimeAlias::create(&parent, &root, random))
                .transpose()
                .map_err(gone)?;
            if let Some(alias) = &alias {
                command.env("CONSTRUCT_RUNTIME", &alias.0);
            }
            alias
        };
        let child = command
            .arg("scratch-run")
            .env("HOME", root.join("home"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("TMPDIR", root.join("run"))
            // The agent that runs the check may be a worker of the encrypted volume, and a
            // worker's variables point at the person's runtime folder and at its own socket.
            .env_remove("CONSTRUCT_RUNTIME")
            .env_remove("CONSTRUCT_WORKER_SOCKET")
            .env_remove("CODEX_HOME")
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(gone)?;
        // From here the guard removes the home and stops the agent, however this ends.
        let mut live = Self {
            root,
            #[cfg(target_os = "macos")]
            runtime,
            child,
            sent: 0,
            log: None,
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
        #[cfg(target_os = "macos")]
        if let Some(alias) = &self.runtime {
            return alias.0.join(crate::ipc::SOCKET_NAME);
        }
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

    /// Writes `turns` to the log of the session, one turn at a time, and waits until the host
    /// has taken the prompts among them.
    fn play(
        &mut self,
        format: log::Format,
        folder: &str,
        turns: &[log::Turn],
    ) -> Result<(), String> {
        let io = |e: std::io::Error| e.kind().to_string();
        let home = self.root.join("home");
        let session = self
            .log
            .get_or_insert_with(|| log::Log::new(format, folder, "check"));
        for turn in turns {
            session
                .append(&home, std::slice::from_ref(turn))
                .map_err(io)?;
            if matches!(turn, log::Turn::User { .. }) {
                // The prompts of one session that wait together go to the host in one call; one
                // message at a time keeps the unit of extraction as the app has it.
                thread::sleep(Duration::from_millis(50));
            }
        }
        self.sent += log::prompts(turns).len() as u64;
        let total = self.sent;
        self.wait("the prompts", Duration::from_mins(15), |s| {
            let live = &s["facts"]["live"];
            let taken = live["sent"].as_u64().unwrap_or(0) + live["failed"].as_u64().unwrap_or(0);
            live["queued"] == 0 && taken >= total
        })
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

/// What the memory says of the links of one fact, as the app shows them on the fact's card: each
/// neighbour one link away, with the way the link goes. Empty when the fact has none.
#[must_use]
pub fn links_text(root: &Path, fact_id: &str) -> String {
    let read = || -> Option<String> {
        let connection: Value = serde_json::from_str(
            &std::fs::read_to_string(root.join("run/construct/connection.json")).ok()?,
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
                "http://127.0.0.1:{}/construct/v1/subjects/{subject}/profile/nodes/{fact_id}",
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
        let node: Value = serde_json::from_str(&response.body_mut().read_to_string().ok()?).ok()?;
        let mut said = Vec::new();
        for group in node["neighbours"].as_array().into_iter().flatten() {
            let link = group["link"].as_str().unwrap_or_default();
            for neighbour in group["neighbours"].as_array().into_iter().flatten() {
                let value = &neighbour["node"]["value"];
                let name = value["name"]
                    .as_str()
                    .or_else(|| value["id"].as_str())
                    .map_or_else(|| value.to_string(), str::to_owned);
                said.push(if neighbour["direction"] == "in" {
                    format!("{name} {link} it")
                } else {
                    format!("it {link} {name}")
                });
            }
        }
        Some(said.join("; "))
    };
    read().unwrap_or_default()
}

/// The owner of a fact as the judge reads it: the name of the fact that owns it, and its summary
/// when it has one. Empty when the fact has no owner, or the owner is not in the profile.
fn owner_text(profile: &Value, owner_id: &str) -> String {
    for category in profile["categories"].as_array().into_iter().flatten() {
        for fact in category["facts"].as_array().into_iter().flatten() {
            if fact["fact_id"].as_str() != Some(owner_id) {
                continue;
            }
            let value = &fact["value"];
            let parts: Vec<&str> = ["name", "summary"]
                .iter()
                .filter_map(|field| value[*field].as_str())
                .collect();
            return if parts.is_empty() {
                String::new()
            } else {
                format!(
                    "belongs to {} {}",
                    fact["property"].as_str().unwrap_or("fact"),
                    parts.join(": ")
                )
            };
        }
    }
    String::new()
}

/// The facts of a profile as the judge holds them: kind, value, and the whole fact as text with
/// its links (`links_of` reads them by fact id) and the activity or fact that owns it.
#[must_use]
pub fn held_of_profile(profile: &Value, links_of: impl Fn(&str) -> String) -> Vec<Held> {
    let mut held = Vec::new();
    for category in profile["categories"].as_array().into_iter().flatten() {
        for fact in category["facts"].as_array().into_iter().flatten() {
            let value = &fact["value"];
            let links = links_of(fact["fact_id"].as_str().unwrap_or_default());
            let owner = fact["owner"]
                .as_str()
                .map(|id| owner_text(profile, id))
                .unwrap_or_default();
            held.push(Held {
                kind: fact["property"].as_str().unwrap_or_default().to_owned(),
                value: value["name"]
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned),
                text: format!("{value} {links} {owner}").trim_end().to_owned(),
                owner,
            });
        }
    }
    held
}

/// Adds the facts of a starting profile to the memory of the scratch agent whose files are
/// under `root`, in order; a link of a fact points to one added before it, and a fact with an
/// `owner` goes under the earlier fact of that name.
///
/// # Errors
/// A fixed text with the status the host answered, never a fact.
pub fn add_facts(root: &Path, facts: &[Fact]) -> Result<(), String> {
    let mut ids: Vec<String> = Vec::with_capacity(facts.len());
    let mut named: Vec<(String, String)> = Vec::new();
    for fact in facts {
        let links = fact
            .links
            .iter()
            .map(|link| {
                ids.get(link.to)
                    .map(|id| json!({ "kind": link.kind, "to": id }))
                    .ok_or_else(|| {
                        "a link of the starting profile points to a later fact".to_owned()
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let owner = match &fact.owner {
            None => None,
            Some(name) => Some(
                named
                    .iter()
                    .find(|(held, _)| held == name)
                    .map(|(_, id)| id.clone())
                    .ok_or("a fact of the starting profile names an owner that is not before it")?,
            ),
        };
        let id = add_fact(root, fact, &links, owner.as_deref())?;
        if let Some(name) = fact.value["name"].as_str() {
            named.push((name.to_owned(), id.clone()));
        }
        ids.push(id);
    }
    Ok(())
}

/// The body of the administrator's add: the fact, with its links and its owner when it has them.
fn fact_body(fact: &Fact, links: &[Value], owner: Option<&str>) -> Value {
    let mut body = json!({ "property": fact.property, "value": fact.value });
    if !links.is_empty() {
        body["links"] = Value::Array(links.to_vec());
    }
    if let Some(owner) = owner {
        body["owner"] = json!(owner);
    }
    body
}

/// Adds `fact` with `links` (`{kind, to}`, `to` the id of a fact held already) and under the
/// stored fact `owner`, when it has one, to the memory of the scratch agent whose files are under
/// `root`, as an administrator does through the host's own port and token. Nothing is sent to a
/// model. Gives the id of the new fact.
///
/// # Errors
/// A fixed text with the status the host answered, never the fact.
fn add_fact(
    root: &Path,
    fact: &Fact,
    links: &[Value],
    owner: Option<&str>,
) -> Result<String, String> {
    let connection: Value = std::fs::read_to_string(root.join("run/construct/connection.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or("the scratch agent has no connection file")?;
    let token = connection["token"]
        .as_str()
        .ok_or("the connection file has no token")?;
    let subject = toolkit_security::constants::DEFAULT_SUBJECT_ID;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .into();
    let body = fact_body(fact, links, owner);
    let mut response = agent
        .post(&format!(
            "http://127.0.0.1:{}/construct/v1/admin/subjects/{subject}/facts",
            connection["port"]
        ))
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(|_| "the starting profile could not be sent".to_owned())?;
    match response.status().as_u16() {
        201 => response
            .body_mut()
            .read_to_string()
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|stored| stored["fact_id"].as_str().map(str::to_owned))
            .ok_or_else(|| "the host gave no id for a fact of the starting profile".to_owned()),
        status => Err(format!(
            "the host refused a fact of the starting profile: {status}"
        )),
    }
}

impl Session for Live {
    fn seed(&mut self, facts: &[Fact]) -> Result<(), String> {
        add_facts(&self.root, facts)
    }

    fn say(&mut self, folder: &str, messages: &[String]) -> Result<(), String> {
        let turns = log::turns_of(messages, &[]);
        self.play(log::Format::ClaudeCode, folder, &turns)
    }

    fn say_step(&mut self, case: &Case, step: &Step) -> Result<(), String> {
        let turns = log::turns_of(&step.messages, &step.turns);
        self.play(case.format, &case.folder, &turns)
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
            Some(held_of_profile(&profile, |fact_id| {
                links_text(&self.root, fact_id)
            }))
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

/// Where the scratch `claude` finds the person's one Claude Code login.
#[derive(Debug, PartialEq, Eq)]
pub enum SignIn {
    /// `CLAUDE_CODE_OAUTH_TOKEN` is set: the scratch agent hands it to `claude` and nothing else.
    Token(OsString),
    /// The config folder of the person's login, read in place by the scratch `claude`.
    ConfigDir(PathBuf),
    /// No folder is known (on a Mac the login is in the keychain, which the scratch home does not hide).
    Keychain,
}

/// Finds the login a scratch `claude` should use, from the environment of this process.
///
/// No login file is ever copied: a refresh token is single use, so a copy that refreshes first
/// kills the person's own login. The scratch `claude` gets the token, or reads the real config
/// folder in place.
#[must_use]
pub fn claude_sign_in() -> SignIn {
    sign_in_from(
        std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN"),
        std::env::var_os("CLAUDE_CONFIG_DIR"),
        std::env::var_os("HOME"),
    )
}

fn sign_in_from(
    token: Option<OsString>,
    config_dir: Option<OsString>,
    home: Option<OsString>,
) -> SignIn {
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        return SignIn::Token(token);
    }
    // A folder the person named stays named, file or not: on a Mac the keychain entry is named
    // after it.
    if let Some(dir) = config_dir.filter(|d| !d.is_empty()) {
        return SignIn::ConfigDir(PathBuf::from(dir));
    }
    match home.map(|h| PathBuf::from(h).join(".claude")) {
        Some(dir) if dir.join(".credentials.json").is_file() => SignIn::ConfigDir(dir),
        _ => SignIn::Keychain,
    }
}

/// Hands a scratch agent the person's login for its `claude`. The agent starts `claude` without
/// `CLAUDE_CODE_*` and reads `CLAUDE_CONFIG_DIR` for its own scans of the person's files, so the
/// login goes under names only the `claude` child maps back ([`crate::claude_code::CHECK_TOKEN_VAR`]):
/// the agent's own scans keep reading the scratch home.
pub fn apply_claude_sign_in(cmd: &mut Command, sign_in: &SignIn) {
    cmd.env_remove("CLAUDE_CODE_OAUTH_TOKEN")
        .env_remove("CLAUDE_CONFIG_DIR");
    match sign_in {
        SignIn::Token(token) => {
            cmd.env(CHECK_TOKEN_VAR, token);
        }
        SignIn::ConfigDir(dir) => {
            cmd.env(CHECK_CONFIG_DIR_VAR, dir);
        }
        SignIn::Keychain => {}
    }
}

/// Removes the scratch folders that start with `prefix` in the temporary folder and that nobody
/// has touched for a day: a run that was killed cannot clean up after itself.
pub fn sweep_old_scratch(prefix: &str) {
    let old = Duration::from_hours(24);
    for entry in std::fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        let stale = entry.file_name().to_string_lossy().starts_with(prefix)
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > old));
        if stale {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::os::unix::net::UnixStream;

    #[cfg(target_os = "macos")]
    #[test]
    fn scratch_socket_is_short_and_keeps_the_live_socket_intact() -> std::io::Result<()> {
        use std::os::unix::net::UnixListener;

        let parent = Path::new("/private/tmp").join(uuid::Uuid::new_v4().to_string());
        let root = parent.join("data/construct-vaults/profile/memory/tmp/cb-mc-0123456789abcdef");
        crate::ipc::create_private_dir(&parent)?;
        let public = parent.join(crate::ipc::SOCKET_NAME);
        let live = UnixListener::bind(&public)?;
        let alias = RuntimeAlias::create(&parent, &root, [1; 8])?;
        let link = alias.0.clone();
        let scratch = link.join(crate::ipc::SOCKET_NAME);
        let listener = UnixListener::bind(&scratch)?;
        assert!(root.join("run/construct/agent.sock").exists());
        assert!(UnixStream::connect(&scratch).is_ok());
        drop(listener);
        drop(alias);
        assert!(!link.is_symlink());
        assert!(UnixStream::connect(&public).is_ok());
        drop(live);
        std::fs::remove_dir_all(parent)
    }

    #[test]
    fn the_add_body_carries_the_owner_with_or_without_links() {
        let facts: Vec<Fact> = serde_json::from_value(json!([
            { "property": "commitment", "value": { "kind": "action", "text": "x" }, "owner": "Plan" }
        ]))
        .unwrap();
        let body = fact_body(&facts[0], &[], Some("owner-id"));
        assert_eq!(body["owner"], "owner-id");
        assert!(body.get("links").is_none());
        let linked = fact_body(
            &facts[0],
            &[json!({ "kind": "belongs_to", "to": "t" })],
            Some("owner-id"),
        );
        assert_eq!(linked["owner"], "owner-id");
        assert_eq!(linked["links"][0]["to"], "t");
        assert!(fact_body(&facts[0], &[], None).get("owner").is_none());
    }

    #[test]
    fn the_held_view_of_an_owned_fact_shows_its_owner() {
        let profile = json!({ "categories": [
            { "entity_kind": "activity", "facts": [
                { "fact_id": "a1", "property": "activity", "owner": null,
                  "value": { "name": "Plan", "summary": "Biology course" } } ] },
            { "entity_kind": "commitment", "facts": [
                { "fact_id": "c1", "property": "commitment", "owner": "a1",
                  "value": { "text": "hand in the essay" } },
                { "fact_id": "c2", "property": "commitment", "owner": "gone",
                  "value": { "text": "call" } } ] } ] });
        let held = held_of_profile(&profile, |id| {
            if id == "c1" {
                "it follows X".into()
            } else {
                String::new()
            }
        });
        let owned = held.iter().find(|h| h.kind == "commitment").unwrap();
        assert!(owned.text.contains("hand in the essay"), "{}", owned.text);
        assert!(owned.text.contains("it follows X"), "{}", owned.text);
        assert!(
            owned
                .text
                .ends_with("belongs to activity Plan: Biology course"),
            "{}",
            owned.text
        );
        assert!(!held[0].text.contains("belongs to"));
        assert!(!held[2].text.contains("belongs to"));
    }

    #[test]
    fn a_fact_names_its_owner_and_the_owner_must_come_first() {
        let facts: Vec<Fact> = serde_json::from_value(json!([
            { "property": "commitment", "value": { "kind": "action", "text": "x" }, "owner": "Plan" },
            { "property": "activity", "value": { "name": "Plan" } }
        ]))
        .unwrap();
        assert_eq!(facts[0].owner.as_deref(), Some("Plan"));
        assert_eq!(facts[1].owner, None);

        let refused = add_facts(Path::new("/nonexistent"), &facts).unwrap_err();
        assert!(refused.contains("owner that is not before it"), "{refused}");
    }

    fn os(s: &str) -> OsString {
        s.into()
    }

    fn value(cmd: &Command, name: &str) -> Option<OsString> {
        cmd.get_envs()
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| v.map(OsString::from))
    }

    fn removed(cmd: &Command, name: &str) -> bool {
        cmd.get_envs().any(|(k, v)| k == name && v.is_none())
    }

    #[test]
    fn a_token_is_handed_over_for_claude_only_and_no_login_is_copied() {
        let sign_in = sign_in_from(Some(os("t")), Some(os("/real/claude")), Some(os("/home/p")));
        assert_eq!(sign_in, SignIn::Token(os("t")));
        let mut cmd = Command::new("true");
        apply_claude_sign_in(&mut cmd, &sign_in);
        assert_eq!(value(&cmd, CHECK_TOKEN_VAR), Some(os("t")));
        // The agent's own variables for the login are removed, so its scans stay in the scratch home.
        assert!(removed(&cmd, "CLAUDE_CODE_OAUTH_TOKEN"));
        assert!(removed(&cmd, "CLAUDE_CONFIG_DIR"));
        assert!(value(&cmd, CHECK_CONFIG_DIR_VAR).is_none());
    }

    #[test]
    fn without_a_token_the_real_config_folder_is_handed_over_in_place() {
        let dir = std::env::temp_dir().join(format!("cb-si-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".credentials.json"), "{}").unwrap();
        let sign_in = sign_in_from(None, None, Some(dir.parent().unwrap().into()));
        // `$HOME/.claude` has no file here, so the keychain is assumed ...
        assert_eq!(sign_in, SignIn::Keychain);
        // ... and a named folder stays named, with or without a file in it.
        let named = sign_in_from(
            None,
            Some(dir.clone().into_os_string()),
            Some(os("/home/p")),
        );
        assert_eq!(named, SignIn::ConfigDir(dir.clone()));
        let mut cmd = Command::new("true");
        apply_claude_sign_in(&mut cmd, &named);
        assert_eq!(
            value(&cmd, CHECK_CONFIG_DIR_VAR),
            Some(dir.clone().into_os_string())
        );
        assert!(removed(&cmd, "CLAUDE_CONFIG_DIR"));
        // Nothing was written: the folder is the original.
        assert_eq!(
            std::fs::read_to_string(dir.join(".credentials.json")).unwrap(),
            "{}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_token_and_no_folder_means_the_keychain() {
        let sign_in = sign_in_from(Some(os("")), None, Some(os("/nonexistent-home")));
        assert_eq!(sign_in, SignIn::Keychain);
    }

    #[test]
    fn an_old_scratch_folder_is_swept_and_a_new_one_is_not() {
        let old = std::env::temp_dir().join(format!("cb-sweeptest-old-{}", std::process::id()));
        let new = std::env::temp_dir().join(format!("cb-sweeptest-new-{}", std::process::id()));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        let back = std::time::SystemTime::now() - Duration::from_hours(48);
        std::fs::File::open(&old)
            .unwrap()
            .set_modified(back)
            .unwrap();
        sweep_old_scratch("cb-sweeptest-");
        assert!(!old.exists());
        assert!(new.exists());
        let _ = std::fs::remove_dir_all(&new);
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
