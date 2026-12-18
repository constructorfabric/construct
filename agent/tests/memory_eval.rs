//! The memory check: a case runs through the agent's host to the final memory, and the model that
//! is checked judges it.
//!
//! Each case in `eval/memory.json` is a person's messages in a session of a folder, and the
//! entities the memory must hold and must not hold at the end. The test starts the real agent on a
//! scratch home with its own PostgreSQL, writes the messages as the lines of a Claude Code log
//! (the folder is the `cwd` of each line; the gear never sees it, the agent does), waits until
//! the host has taken them, and reads the profile back as the app reads it. The judge in
//! `memory_eval/judge.rs` pairs the entities and scores them: the recall and the precision for each
//! type and for all, and it fails when a type is under [`judge::LEVEL`].
//!
//! The model is called through a local relay that counts the tokens of the planner. The judge is
//! the same model with the same key, and its tokens are counted too.
//!
//! The test that calls a model is ignored: set `CONSTRUCT_EVAL_URL` (a chat completions address),
//! `CONSTRUCT_EVAL_MODEL` and `CONSTRUCT_EVAL_API_KEY`, and `CONSTRUCT_EVAL_API_KEY_HEADER` when the
//! key goes in a header of its own instead of `Authorization: Bearer`. `CONSTRUCT_EVAL_PRICE_IN` and
//! `CONSTRUCT_EVAL_PRICE_OUT` (dollars for a million tokens) make the run print its cost. A planner
//! call costs about $0.2 on Sonnet and $0.36 on Opus, so the set stays small.
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;
#[path = "memory_eval/judge.rs"]
mod judge;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use construct_agent::ipc::request;
use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use common::Agent;
use judge::{Count, Held, Model, Wanted};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entity {
    #[serde(rename = "type")]
    kind: String,
    value: String,
    #[serde(default)]
    details: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    messages: Vec<String>,
    /// What the memory must not hold yet once the step is over.
    #[serde(default)]
    absent: Vec<Entity>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    folder: String,
    steps: Vec<Step>,
    /// What the memory must hold at the end.
    expect: Vec<Entity>,
    /// What it must not hold at the end.
    #[serde(default)]
    forbid: Vec<Entity>,
}

impl Case {
    /// What the case says about the memory at its end.
    fn wanted(&self) -> Vec<Wanted> {
        let of = |entities: &[Entity], forbidden| -> Vec<Wanted> {
            entities
                .iter()
                .map(|e| Wanted {
                    kind: e.kind.clone(),
                    value: e.value.clone(),
                    forbidden,
                    details: e.details.clone(),
                })
                .collect()
        };
        let mut wanted = of(&self.expect, false);
        wanted.extend(of(&self.forbid, true));
        wanted
    }
}

fn cases() -> Vec<Case> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/eval/memory.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the eval file"))
        .expect("the cases of the memory check")
}

#[test]
fn the_cases_are_well_formed_and_cover_the_first_set() {
    let cases = cases();
    let mut names = BTreeSet::new();
    for case in &cases {
        assert!(names.insert(case.name.clone()), "{}: twice", case.name);
        assert!(Path::new(&case.folder).is_absolute(), "{}", case.name);
        assert!(!case.steps.is_empty(), "{}", case.name);
        for step in &case.steps {
            assert!(!step.messages.is_empty(), "{}", case.name);
            assert!(step.messages.iter().all(|m| !m.trim().is_empty()));
        }
        assert!(
            !case.expect.is_empty() || !case.forbid.is_empty(),
            "{}: it says nothing",
            case.name
        );
    }
    for name in [
        "project-found",
        "project-said-again-is-one",
        "product-is-not-a-project",
        "routine-work-is-not-a-project",
        "one-off-task-is-not-a-project",
        "new-folder-alone-is-not-a-project",
        "candidate-is-promoted-by-a-later-message",
    ] {
        assert!(names.contains(name), "no case {name}");
    }
    let said_again = cases.iter().find(|c| c.name == "project-said-again-is-one");
    assert!(said_again.is_some_and(|c| c.steps.len() >= 2 && c.expect.len() == 1));
    let promoted = cases
        .iter()
        .find(|c| c.name == "candidate-is-promoted-by-a-later-message");
    assert!(promoted.is_some_and(|c| c.steps[0].absent.len() == 1));
}

/// Where the model is, and what it costs, from the environment.
struct Eval {
    url: String,
    model: String,
    key: String,
    key_header: Option<String>,
}

impl Eval {
    fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
        Self {
            url: var("CONSTRUCT_EVAL_URL"),
            model: var("CONSTRUCT_EVAL_MODEL"),
            key: var("CONSTRUCT_EVAL_API_KEY"),
            key_header: std::env::var("CONSTRUCT_EVAL_API_KEY_HEADER").ok(),
        }
    }

    /// Posts a chat completions body; the status and the text of the answer.
    fn post(&self, agent: &ureq::Agent, body: &str) -> Option<(u16, String)> {
        let mut request = agent
            .post(&self.url)
            .header("content-type", "application/json");
        request = match &self.key_header {
            Some(header) => request.header(header, &self.key),
            None => request.header("authorization", format!("Bearer {}", self.key)),
        };
        let mut response = request.send(body).ok()?;
        let status = response.status().as_u16();
        Some((status, response.body_mut().read_to_string().ok()?))
    }
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_mins(5)))
        .http_status_as_error(false)
        .build()
        .into()
}

#[derive(Default)]
struct Tokens {
    calls: AtomicU64,
    prompt: AtomicU64,
    answer: AtomicU64,
}

impl Tokens {
    fn add(&self, reply: &str) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Ok(reply) = serde_json::from_str::<Value>(reply) {
            let usage = &reply["usage"];
            self.prompt.fetch_add(
                usage["prompt_tokens"].as_u64().unwrap_or(0),
                Ordering::SeqCst,
            );
            self.answer.fetch_add(
                usage["completion_tokens"].as_u64().unwrap_or(0),
                Ordering::SeqCst,
            );
        }
    }

    fn get(&self) -> (u64, u64, u64) {
        (
            self.calls.load(Ordering::SeqCst),
            self.prompt.load(Ordering::SeqCst),
            self.answer.load(Ordering::SeqCst),
        )
    }
}

/// The body of a model call with its `model` set to the model of the run, so the planner is
/// checked on the model the run names and not on a placeholder the host saved.
fn with_model(body: &str, model: &str) -> String {
    let mut body: Value = serde_json::from_str(body).unwrap();
    body["model"] = json!(model);
    body.to_string()
}

#[test]
fn the_relay_forwards_the_model_of_the_run() {
    let sent = with_model(r#"{"model":"eval","messages":[]}"#, "the-real-one");
    let sent: Value = serde_json::from_str(&sent).unwrap();
    assert_eq!(sent["model"], "the-real-one");
    assert_eq!(sent["messages"], json!([]));
}

/// A relay on loopback: the agent talks to it as to its model, it forwards every call to the model
/// of the run and counts the tokens the answers report.
fn relay(eval: Arc<Eval>, tokens: Arc<Tokens>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        let agent = http_agent();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (eval, tokens, agent) = (Arc::clone(&eval), Arc::clone(&tokens), agent.clone());
            thread::spawn(move || {
                let request = common::read_http(&mut stream);
                let body = with_model(&String::from_utf8(request.body).unwrap(), &eval.model);
                match eval.post(&agent, &body) {
                    Some((code, text)) => {
                        tokens.add(&text);
                        common::status(&mut stream, code, &text);
                    }
                    None => common::status(&mut stream, 502, "{}"),
                }
            });
        }
    });
    url
}

/// The judge: the model that is checked, with the same key. Its tokens are counted apart.
struct Judge {
    eval: Arc<Eval>,
    agent: ureq::Agent,
    tokens: Arc<Tokens>,
}

impl Model for Judge {
    fn ask(&mut self, system: &str, user: &str) -> Option<String> {
        let body = json!({
            "model": self.eval.model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user },
            ],
        });
        let (code, text) = self.eval.post(&self.agent, &body.to_string())?;
        self.tokens.add(&text);
        if code != 200 {
            return None;
        }
        let reply: Value = serde_json::from_str(&text).ok()?;
        reply["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_owned)
    }
}

/// A scratch user: a home with the tools' logs, and the agent's data, config and runtime directories.
struct Stand {
    root: PathBuf,
}

impl Stand {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cb-me-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("run")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::set_permissions(
            root.join("run"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        Self { root }
    }

    fn agent(&self) -> Agent {
        Agent(
            Command::new(env!("CARGO_BIN_EXE_construct-agent"))
                .arg("run")
                .env("HOME", self.root.join("home"))
                .env("XDG_DATA_HOME", self.root.join("data"))
                .env("XDG_CONFIG_HOME", self.root.join("config"))
                .env("XDG_RUNTIME_DIR", self.root.join("run"))
                .env_remove("CLAUDE_CONFIG_DIR")
                .env_remove("CODEX_HOME")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn socket(&self) -> PathBuf {
        self.root.join("run/construct/agent.sock")
    }

    fn ask(&self, line: &str) -> Value {
        let reply = request(&self.socket(), line, Duration::from_secs(60)).unwrap();
        serde_json::from_str(&reply).unwrap()
    }

    fn status(&self) -> Option<Value> {
        let reply = request(&self.socket(), "status", Duration::from_secs(5)).ok()?;
        serde_json::from_str(&reply).ok()
    }

    fn wait(&self, what: &str, limit: Duration, mut done: impl FnMut(&Value) -> bool) {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Some(status) = self.status()
                && done(&status)
            {
                return;
            }
            thread::sleep(Duration::from_millis(250));
        }
        panic!("timed out waiting for {what}: {:?}", self.status());
    }

    fn start(&self, relay_url: &str) -> Agent {
        let agent = self.agent();
        self.wait("the socket", Duration::from_secs(60), |_| true);
        // Nothing is collected before the person answers the first-start question.
        let update = json!({
            "model": { "base_url": relay_url, "model": "eval", "api_key": "relay" },
            "answered": true,
        });
        let reply = self.ask(&format!("settings-set {update}"));
        assert!(reply.get("error").is_none(), "{reply}");
        self.wait("construct", Duration::from_mins(5), |s| {
            s["construct"]["state"] == "ready"
        });
        self.wait("the first scan", Duration::from_mins(5), |s| {
            ["claude-code", "codex"]
                .iter()
                .all(|tool| s["connectors"][tool]["scanning"] == false)
        });
        agent
    }

    fn log(&self) -> PathBuf {
        self.root.join("home/.claude/projects/p/eval.jsonl")
    }

    /// The messages as prompts typed now, in the folder of the session.
    fn type_messages(&self, folder: &str, messages: &[String]) {
        std::fs::create_dir_all(self.log().parent().unwrap()).unwrap();
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.log())
            .unwrap();
        for message in messages {
            let now = OffsetDateTime::now_utc().format(&Rfc3339).unwrap();
            let line = json!({
                "type": "user", "timestamp": now, "sessionId": "eval", "cwd": folder,
                "message": { "role": "user", "content": message },
            });
            writeln!(log, "{line}").unwrap();
            // The prompts of one session that wait together go to the host in one call; one
            // message at a time keeps the unit of extraction as the app has it.
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits until the host has handled `total` prompts (sent to the planner or failed).
    fn wait_taken(&self, total: u64) {
        self.wait("the prompts", Duration::from_mins(15), |s| {
            let live = &s["facts"]["live"];
            let taken = live["sent"].as_u64().unwrap_or(0) + live["failed"].as_u64().unwrap_or(0);
            live["queued"] == 0 && taken >= total
        });
    }

    /// The memory the person sees, as the app reads it.
    fn memory(&self) -> Vec<Held> {
        let connection: Value = serde_json::from_str(
            &std::fs::read_to_string(self.root.join("run/construct/connection.json")).unwrap(),
        )
        .unwrap();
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
                format!("Bearer {}", connection["token"].as_str().unwrap()),
            )
            .call()
            .unwrap();
        assert_eq!(response.status().as_u16(), 200);
        let profile: Value =
            serde_json::from_str(&response.body_mut().read_to_string().unwrap()).unwrap();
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
        held
    }

    fn postmaster_pid(&self) -> Option<u32> {
        let file = self.root.join("data/construct/postgres/postmaster.pid");
        std::fs::read_to_string(file)
            .ok()?
            .lines()
            .next()?
            .parse()
            .ok()
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        if let Some(pid) = self.postmaster_pid() {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Runs a case to its final memory. The memories at the checkpoints of the steps go in `notes`.
fn run_case(
    case: &Case,
    relay_url: &str,
    judge: &mut Judge,
    scored: &BTreeSet<String>,
    counts: &mut BTreeMap<String, Count>,
    report: &mut String,
) {
    let stand = Stand::new(&case.name.chars().take(12).collect::<String>());
    let _agent = stand.start(relay_url);
    let mut sent = 0;
    for step in &case.steps {
        stand.type_messages(&case.folder, &step.messages);
        sent += step.messages.len() as u64;
        stand.wait_taken(sent);
        if !step.absent.is_empty() {
            // What the memory must not hold yet: a held one counts against the precision.
            let held: Vec<Held> = stand
                .memory()
                .into_iter()
                .filter(|h| scored.contains(&h.kind))
                .collect();
            let wanted: Vec<Wanted> = step
                .absent
                .iter()
                .map(|e| Wanted {
                    kind: e.kind.clone(),
                    value: e.value.clone(),
                    forbidden: true,
                    details: Vec::new(),
                })
                .collect();
            let outcome = judge::judge(judge, &held, &wanted);
            for note in &outcome.extra {
                if note.reason.starts_with("the case forbids") {
                    counts
                        .entry(note.what.split(' ').next().unwrap().to_owned())
                        .or_default()
                        .said += 1;
                    writeln!(
                        report,
                        "EXTRA {} (too early): {} - {}",
                        case.name, note.what, note.reason
                    )
                    .unwrap();
                }
            }
        }
    }
    let held: Vec<Held> = stand
        .memory()
        .into_iter()
        .filter(|h| scored.contains(&h.kind))
        .collect();
    let wanted = case.wanted();
    let outcome = judge::judge(judge, &held, &wanted);
    judge::score(counts, &outcome, &held, &wanted);
    for (label, notes) in [("MISSING", &outcome.missing), ("EXTRA", &outcome.extra)] {
        for note in notes {
            writeln!(
                report,
                "{label} {}: {} - {}",
                case.name, note.what, note.reason
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "starts PostgreSQL and the Construct host and calls a model: set CONSTRUCT_EVAL_URL, CONSTRUCT_EVAL_MODEL and CONSTRUCT_EVAL_API_KEY"]
fn the_memory_meets_the_level_of_each_type() {
    let eval = Arc::new(Eval::from_env());
    let planner_tokens = Arc::new(Tokens::default());
    let judge_tokens = Arc::new(Tokens::default());
    let relay_url = relay(Arc::clone(&eval), Arc::clone(&planner_tokens));
    let mut judge = Judge {
        eval: Arc::clone(&eval),
        agent: http_agent(),
        tokens: Arc::clone(&judge_tokens),
    };
    let cases = cases();
    // The types the cases speak of are the ones the run scores.
    let scored: BTreeSet<String> = cases
        .iter()
        .flat_map(|c| c.expect.iter().chain(&c.forbid))
        .map(|e| e.kind.clone())
        .collect();
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    let mut report = String::new();
    for case in &cases {
        run_case(
            case,
            &relay_url,
            &mut judge,
            &scored,
            &mut counts,
            &mut report,
        );
    }
    writeln!(report, "{:<20} {:>9} {:>7}", "type", "precision", "recall").unwrap();
    let mut total = Count::default();
    for (kind, count) in &counts {
        writeln!(
            report,
            "{kind:<20} {:>9.2} {:>7.2}",
            count.precision(),
            count.recall()
        )
        .unwrap();
        total.right += count.right;
        total.said += count.said;
        total.wanted += count.wanted;
    }
    writeln!(
        report,
        "{:<20} {:>9.2} {:>7.2}   level {}",
        "all",
        total.precision(),
        total.recall(),
        judge::LEVEL
    )
    .unwrap();
    let (pc, pp, pa) = planner_tokens.get();
    let (jc, jp, ja) = judge_tokens.get();
    writeln!(
        report,
        "tokens: planner {pc} calls, {pp} in, {pa} out; judge {jc} calls, {jp} in, {ja} out"
    )
    .unwrap();
    let price = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<f64>().ok());
    if let (Some(price_in), Some(price_out)) = (
        price("CONSTRUCT_EVAL_PRICE_IN"),
        price("CONSTRUCT_EVAL_PRICE_OUT"),
    ) {
        #[allow(clippy::cast_precision_loss)]
        let cost = ((pp + jp) as f64 * price_in + (pa + ja) as f64 * price_out) / 1e6;
        writeln!(report, "cost: ${cost:.4}").unwrap();
    } else {
        writeln!(
            report,
            "cost: not printed, set CONSTRUCT_EVAL_PRICE_IN and CONSTRUCT_EVAL_PRICE_OUT"
        )
        .unwrap();
    }
    println!("{report}");
    let under: Vec<&String> = counts
        .iter()
        .filter(|(_, count)| !count.meets(judge::LEVEL))
        .map(|(kind, _)| kind)
        .collect();
    assert!(under.is_empty(), "under the level: {under:?}\n{report}");
}
