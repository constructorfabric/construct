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
//! The model is either an API or Claude Code on this computer. With an API the agent's calls go
//! through a local relay that counts the tokens of the planner; the judge is the same model with
//! the same key, and its tokens are counted too. With Claude Code the agent runs on the
//! `claude-code` harness, the setting the app uses (its sign-in is copied into the scratch home),
//! and the judge is `claude -p` on the same model; the table counts the judge's tokens, and the
//! planner's are in the host's own log.
//!
//! `CONSTRUCT_EVAL_JOBS` runs that many cases at once (one when unset), each on its own scratch
//! agent; the report is the same as one at a time. A planner call that fails for good is counted
//! and fails the run: many cases on one account can reach its rate limit.
//!
//! `CONSTRUCT_EVAL_CASES_DIR` names a local folder of case files (the format of `eval/memory.json`)
//! that the run adds to the committed cases: real data, never committed. `scripts/memory-cases`
//! makes the cases of a labelled project set there.
//!
//! The test that calls a model is ignored. By default it runs on Claude Code, signed in on this
//! computer, with no key; `CONSTRUCT_EVAL_CLAUDE_CODE` names the model (`sonnet`, `opus` or
//! `haiku`; `sonnet` when unset). For an API instead set `CONSTRUCT_EVAL_URL` (a chat completions
//! address), `CONSTRUCT_EVAL_MODEL` and `CONSTRUCT_EVAL_API_KEY`, and `CONSTRUCT_EVAL_API_KEY_HEADER`
//! when the key goes in a header of its own instead of `Authorization: Bearer`. `CONSTRUCT_EVAL_PRICE_IN` and
//! `CONSTRUCT_EVAL_PRICE_OUT` (dollars for a million tokens) make the run print its cost. A planner
//! call costs about $0.2 on Sonnet and $0.36 on Opus, so the set stays small.
//!
//! On macOS the scratch `claude` does not find a keychain login under the scratch home, so set
//! `CLAUDE_CODE_OAUTH_TOKEN` (from `claude setup-token`).
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use construct_agent::activity::label;
use construct_agent::claude_model::ClaudeModel;
use construct_agent::ipc::request;
use construct_agent::memory_check::judge::{self, Count, Held, Model, Wanted};
use construct_agent::memory_check::real::{
    add_facts, apply_claude_sign_in, claude_sign_in, links_text, sweep_old_scratch,
};
use construct_agent::memory_check::{Case, log};
use construct_agent::model::{ClaudeModelName, Flow};
use serde_json::{Value, json};

use common::Agent;

fn cases() -> Vec<Case> {
    construct_agent::memory_check::cases().expect("the cases of the memory check")
}

/// The setting that names the local folder of cases made from real data. The folder is never
/// committed (`agent/tests/eval/local/` is ignored by git); `scripts/memory-cases` fills it.
const LOCAL_CASES: &str = "CONSTRUCT_EVAL_CASES_DIR";

/// The cases of every `*.json` file of a folder, in the order of the file names. Each file has the
/// format of `eval/memory.json`. A name that two cases share, or a case that says nothing, is an
/// error that names the file.
fn local_cases(dir: &Path) -> Result<Vec<Case>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    let mut names = BTreeSet::new();
    let mut all = Vec::new();
    for file in files {
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let cases: Vec<Case> =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        for mut case in cases {
            if let Some(records) = case.records.as_mut() {
                // A relative file is read from the folder of the case files.
                let path = dir.join(&records.file);
                records.file = path.to_string_lossy().into_owned();
                let ok = std::fs::read_to_string(&path)
                    .is_ok_and(|t| construct_agent::memory_check::records_lines(&t, false).is_ok());
                if !ok || !case.steps.is_empty() {
                    return Err(format!(
                        "{}: the case {} is not usable",
                        file.display(),
                        case.name
                    ));
                }
            }
            if !names.insert(case.name.clone()) {
                return Err(format!(
                    "{}: the case {} is twice",
                    file.display(),
                    case.name
                ));
            }
            if (case.steps.is_empty() && case.records.is_none())
                || case.steps.iter().any(|s| {
                    s.messages.is_empty()
                        || s.messages.iter().any(|m| m.trim().is_empty())
                        || !s.turns_match()
                })
                || (case.expect.is_empty() && case.forbid.is_empty() && case.kinds.is_empty())
            {
                return Err(format!(
                    "{}: the case {} is not usable",
                    file.display(),
                    case.name
                ));
            }
            all.push(case);
        }
    }
    Ok(all)
}

/// Which part of the generated set (`tests/eval/generated/`) a run takes: `smoke` (the default: about
/// fifty cases, the nightly run), `full` (all of them) or `none`.
const SET: &str = "CONSTRUCT_EVAL_SET";

/// Takes only the generated cases of one persona (`developer`, `pm`, `learner`, `designer`), so a full run
/// can be split into runs short enough for one sitting. Unset takes every persona.
/// `none` leaves the committed cases out of a run, so a run of local cases alone does not pay for them.
const COMMITTED: &str = "CONSTRUCT_EVAL_COMMITTED";

const PERSONA: &str = "CONSTRUCT_EVAL_PERSONA";

/// A file the run appends one line to for each case it finishes, and reads again at the start: a run
/// that is stopped (a session that ends, a machine that restarts) goes on from the cases it has not done,
/// and runs a case again when one of its model calls failed.
const PROGRESS: &str = "CONSTRUCT_EVAL_PROGRESS";

fn generated_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/eval/generated")
}

/// A case and where it comes from, for the report.
struct Labelled {
    case: Case,
    /// `committed` (`memory.json`), `generated` or `local` (real data, never committed).
    set: &'static str,
    /// The persona of a generated case; empty for the others.
    persona: String,
    /// The ways each expected entity is mentioned, `(type, value)` to ways: only generated cases have them.
    ways: BTreeMap<(String, String), Vec<String>>,
}

/// The lines of `meta.jsonl` of the generated set, by case name.
fn generated_meta(dir: &Path) -> Result<BTreeMap<String, Value>, String> {
    let file = dir.join("meta.jsonl");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut meta = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let row: Value =
            serde_json::from_str(line).map_err(|e| format!("{}: {e}", file.display()))?;
        let name = row["case"]
            .as_str()
            .ok_or("a line of meta.jsonl has no case")?
            .to_owned();
        meta.insert(name, row);
    }
    Ok(meta)
}

/// The names of the smoke cases.
fn smoke_names(dir: &Path) -> Result<BTreeSet<String>, String> {
    let file = dir.join("smoke.txt");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The cases of the generated set: all of them, or the smoke subset.
fn generated_cases(dir: &Path, smoke_only: bool) -> Result<Vec<Labelled>, String> {
    let meta = generated_meta(dir)?;
    let smoke = smoke_names(dir)?;
    let only = std::env::var(PERSONA).ok();
    let mut out = Vec::new();
    for case in local_cases(dir)? {
        let row = meta
            .get(&case.name)
            .ok_or_else(|| format!("{}: no line in meta.jsonl", case.name))?;
        if smoke_only && !smoke.contains(&case.name) {
            continue;
        }
        if only
            .as_deref()
            .is_some_and(|p| row["persona"].as_str() != Some(p))
        {
            continue;
        }
        let mut ways = BTreeMap::new();
        for m in row["mentions"].as_array().into_iter().flatten() {
            let ways_of: Vec<String> = m["ways"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| w.as_str().map(str::to_owned))
                .collect();
            ways.insert(
                (
                    m["type"].as_str().unwrap_or_default().to_owned(),
                    m["value"].as_str().unwrap_or_default().to_owned(),
                ),
                ways_of,
            );
        }
        out.push(Labelled {
            persona: row["persona"].as_str().unwrap_or_default().to_owned(),
            case,
            set: "generated",
            ways,
        });
    }
    Ok(out)
}

/// The committed cases, the generated set (the smoke subset unless `CONSTRUCT_EVAL_SET` says `full` or
/// `none`), and the local ones when the setting names a folder.
fn cases_of_the_run() -> Vec<Labelled> {
    let plain = |case, set| Labelled {
        case,
        set,
        persona: String::new(),
        ways: BTreeMap::new(),
    };
    let mut all: Vec<Labelled> = if std::env::var(COMMITTED).as_deref() == Ok("none") {
        Vec::new()
    } else {
        cases().into_iter().map(|c| plain(c, "committed")).collect()
    };
    match std::env::var(SET).as_deref() {
        Err(_) | Ok("smoke") => all.extend(
            generated_cases(&generated_dir(), true).unwrap_or_else(|e| panic!("{SET}: {e}")),
        ),
        Ok("full") => all.extend(
            generated_cases(&generated_dir(), false).unwrap_or_else(|e| panic!("{SET}: {e}")),
        ),
        Ok("none") => {}
        Ok(other) => panic!("{SET} is smoke, full or none, not {other:?}"),
    }
    if let Ok(dir) = std::env::var(LOCAL_CASES) {
        all.extend(
            local_cases(Path::new(&dir))
                .unwrap_or_else(|e| panic!("{LOCAL_CASES}: {e}"))
                .into_iter()
                .map(|c| plain(c, "local")),
        );
    }
    all
}

#[test]
fn the_generated_set_has_the_spread_it_promises() {
    let dir = generated_dir();
    let all = generated_cases(&dir, false).expect("the generated set");
    let smoke = generated_cases(&dir, true).expect("its smoke subset");
    let version: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("VERSION")).expect("VERSION"))
            .expect("VERSION is JSON");
    assert_eq!(
        version["cases"].as_u64(),
        Some(all.len() as u64),
        "VERSION counts the cases"
    );
    assert_eq!(
        version["smoke"].as_u64(),
        Some(smoke.len() as u64),
        "VERSION counts the smoke cases"
    );
    assert_eq!(
        smoke_names(&dir).unwrap().len(),
        smoke.len(),
        "a smoke name has no case"
    );
    let committed: BTreeSet<String> = cases().into_iter().map(|c| c.name).collect();
    let mut names = BTreeSet::new();
    for l in &all {
        assert!(names.insert(&l.case.name), "{}: twice", l.case.name);
        assert!(
            !committed.contains(&l.case.name),
            "{}: also in memory.json",
            l.case.name
        );
        assert!(Path::new(&l.case.folder).is_absolute(), "{}", l.case.name);
    }
    // Every type has at least 20 cases, and each persona at least 5 for each type it has.
    let personas: BTreeSet<&str> = all.iter().map(|l| l.persona.as_str()).collect();
    assert_eq!(personas.len(), 4, "four personas: {personas:?}");
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_persona_type: BTreeMap<(&str, String), usize> = BTreeMap::new();
    for l in &all {
        for kind in l.case.covers() {
            *by_type.entry(kind.clone()).or_default() += 1;
            *by_persona_type
                .entry((l.persona.as_str(), kind))
                .or_default() += 1;
        }
    }
    for kind in [
        "project",
        "product",
        "activity",
        "ticket",
        "person",
        "team",
        "customer",
        "competitor",
        "commitment",
    ] {
        assert!(
            by_type.get(kind).copied().unwrap_or(0) >= 20,
            "{kind}: under 20 cases: {by_type:?}"
        );
    }
    for ((persona, kind), n) in &by_persona_type {
        assert!(*n >= 5, "{persona} has {n} cases of {kind}, under 5");
    }
    // Each persona has about a quarter of the cases, and a third at least are the interesting ones.
    for persona in &personas {
        let n = all.iter().filter(|l| l.persona == *persona).count();
        #[allow(clippy::cast_precision_loss)]
        let share = n as f64 / all.len() as f64;
        assert!(
            (0.2..=0.3).contains(&share),
            "{persona} has {n} of {} cases",
            all.len()
        );
        let in_smoke = smoke.iter().filter(|l| l.persona == *persona).count();
        assert!(
            (8..=16).contains(&in_smoke),
            "{persona} has {in_smoke} smoke cases"
        );
    }
    let interesting = all
        .iter()
        .filter(|l| {
            l.ways
                .values()
                .flatten()
                .any(|w| ["short", "ticket_id", "request", "context"].contains(&w.as_str()))
        })
        .count();
    assert!(
        interesting * 3 >= all.len(),
        "{interesting} of {} cases are interesting",
        all.len()
    );
    assert!(
        all.iter().any(|l| l.case.steps.len() > 1),
        "no case with several messages in steps"
    );
    assert!(
        all.iter().any(|l| l.case.expect.is_empty()),
        "no case that states none"
    );
}

#[test]
fn local_cases_are_read_from_a_folder_and_a_case_with_no_entity_is_scored() {
    let dir = std::env::temp_dir().join(format!("cb-me-local-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "not a case file").unwrap();
    std::fs::write(
        dir.join("b.json"),
        r#"[{"name":"none","folder":"/home/x","kinds":["project"],"steps":[{"messages":["hi"]}],"expect":[]}]"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("a.json"),
        r#"[{"name":"one","folder":"/home/x","steps":[{"messages":["hi"]}],"expect":[{"type":"project","value":"P"}]}]"#,
    )
    .unwrap();
    let cases = local_cases(&dir).unwrap();
    assert_eq!(
        cases.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["one", "none"]
    );
    assert_eq!(cases[1].kinds, ["project"]);
    // A name used twice, and a case that says nothing, are refused.
    std::fs::write(dir.join("c.json"), r#"[{"name":"one","folder":"/f","steps":[{"messages":["x"]}],"expect":[{"type":"project","value":"Q"}]}]"#).unwrap();
    assert!(local_cases(&dir).err().unwrap().contains("twice"));
    std::fs::remove_file(dir.join("c.json")).unwrap();
    std::fs::write(
        dir.join("c.json"),
        r#"[{"name":"empty","folder":"/f","steps":[{"messages":["x"]}],"expect":[]}]"#,
    )
    .unwrap();
    assert!(local_cases(&dir).err().unwrap().contains("not usable"));
    // Turns carry the same prompts as the messages, in the same order, or the case is refused.
    std::fs::write(
        dir.join("c.json"),
        r#"[{"name":"turns","folder":"/f","format":"codex","steps":[{"messages":["x"],"turns":[{"role":"user","text":"x"},{"role":"assistant","text":"ok"},{"role":"tool","name":"Bash","input":{"command":"ls"},"result":"a"}]}],"expect":[{"type":"project","value":"Q"}]}]"#,
    )
    .unwrap();
    let cases = local_cases(&dir).unwrap();
    assert_eq!(cases.iter().filter(|c| c.name == "turns").count(), 1);
    std::fs::write(
        dir.join("c.json"),
        r#"[{"name":"turns","folder":"/f","steps":[{"messages":["x"],"turns":[{"role":"user","text":"y"}]}],"expect":[{"type":"project","value":"Q"}]}]"#,
    )
    .unwrap();
    assert!(local_cases(&dir).err().unwrap().contains("not usable"));
    std::fs::remove_file(dir.join("c.json")).unwrap();
    // A case of a stored session names a file of the folder; a file that is no session is refused.
    std::fs::write(
        dir.join("s.jsonl"),
        r#"{"kind":"turn","tool":"claude-code","session":"s-1","time":"2026-01-01T10:00:01Z","folder":"/f","role":"user","author":"person","text":"hi"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("c.json"),
        r#"[{"name":"stored","folder":"/f","records":{"file":"s.jsonl"},"expect":[{"type":"project","value":"Q"}]}]"#,
    )
    .unwrap();
    let cases = local_cases(&dir).unwrap();
    let stored = cases.iter().find(|c| c.name == "stored").unwrap();
    assert!(stored.records.as_ref().unwrap().file.ends_with("/s.jsonl"));
    std::fs::write(dir.join("s.jsonl"), "no record").unwrap();
    assert!(local_cases(&dir).err().unwrap().contains("not usable"));
    std::fs::remove_file(dir.join("c.json")).unwrap();
    assert!(local_cases(&dir.join("missing")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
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
            assert!(
                step.turns_match(),
                "{}: the turns and the messages differ",
                case.name
            );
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
        "one-name-is-a-project-and-a-product",
    ] {
        assert!(names.contains(name), "no case {name}");
    }
    // Each other type a text can state has a case that finds it, one that says it again and must
    // still hold it once, and one that states none.
    for kind in [
        "product",
        "activity",
        "ticket",
        "person",
        "team",
        "customer",
        "competitor",
        "commitment",
    ] {
        let found = cases.iter().find(|c| c.name == format!("{kind}-found"));
        assert!(
            found.is_some_and(|c| c.expect.iter().any(|e| e.kind == kind)),
            "{kind}: no case that finds it"
        );
        let again = cases
            .iter()
            .find(|c| c.name == format!("{kind}-said-again-is-one"));
        assert!(
            again.is_some_and(|c| c.steps.len() >= 2
                && !c.expect.is_empty()
                && c.expect.iter().all(|e| e.kind == kind)),
            "{kind}: no case that says it again"
        );
        let none = cases
            .iter()
            .find(|c| c.name == format!("{kind}-stated-none"));
        assert!(
            none.is_some_and(|c| c.expect.is_empty()
                && !c.forbid.is_empty()
                && c.forbid.iter().all(|e| e.kind == kind)),
            "{kind}: no case that states none"
        );
    }
    let both = cases
        .iter()
        .find(|c| c.name == "one-name-is-a-project-and-a-product");
    assert!(both.is_some_and(|c| {
        let kinds: BTreeSet<_> = c.expect.iter().map(|e| e.kind.as_str()).collect();
        c.expect.len() == 2 && c.expect[0].value == c.expect[1].value && kinds.len() == 2
    }));
    let said_again = cases.iter().find(|c| c.name == "project-said-again-is-one");
    assert!(said_again.is_some_and(|c| c.steps.len() >= 2 && c.expect.len() == 1));
    let promoted = cases
        .iter()
        .find(|c| c.name == "candidate-is-promoted-by-a-later-message");
    assert!(promoted.is_some_and(|c| c.steps[0].absent.len() == 1));
}

/// Where the model is, and what it costs, from the environment.
struct Eval {
    /// Set when the model is Claude Code: its name (`sonnet`, `opus`, `haiku`).
    claude: Option<String>,
    url: String,
    model: String,
    key: String,
    key_header: Option<String>,
}

impl Eval {
    fn from_env() -> Self {
        // Claude Code on this computer is the default; an API address picks the key route.
        if std::env::var("CONSTRUCT_EVAL_URL").is_err() {
            let model =
                std::env::var("CONSTRUCT_EVAL_CLAUDE_CODE").unwrap_or_else(|_| "sonnet".into());
            assert!(
                ["sonnet", "opus", "haiku"].contains(&model.as_str()),
                "CONSTRUCT_EVAL_CLAUDE_CODE is sonnet, opus or haiku"
            );
            return Self {
                claude: Some(model.clone()),
                url: String::new(),
                model,
                key: String::new(),
                key_header: None,
            };
        }
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
        Self {
            claude: None,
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
    /// The dollars Claude Code reports, in millionths.
    cost: AtomicU64,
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

    /// Adds the `model: usage` lines of the host's log: one for each Claude Code attempt.
    fn add_host_log(&self, log: &str) {
        for line in log.lines().filter(|l| l.starts_with("model: usage ")) {
            let field = |name: &str| {
                line.split(' ')
                    .find_map(|w| w.strip_prefix(name))
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0)
            };
            self.calls.fetch_add(1, Ordering::SeqCst);
            let prompt = field("in=") + field("cache_write=") + field("cache_read=");
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                self.prompt.fetch_add(prompt as u64, Ordering::SeqCst);
                self.answer
                    .fetch_add(field("out=") as u64, Ordering::SeqCst);
                self.cost
                    .fetch_add((field("cost=") * 1e6) as u64, Ordering::SeqCst);
            }
        }
    }

    fn all(&self) -> [u64; 4] {
        [
            self.calls.load(Ordering::SeqCst),
            self.prompt.load(Ordering::SeqCst),
            self.answer.load(Ordering::SeqCst),
            self.cost.load(Ordering::SeqCst),
        ]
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
    /// The gateway of the host's Claude Code route, the one the planner uses: with it the judge
    /// runs with the same isolation flags and the same retries.
    claude: Option<ClaudeModel>,
}

impl Judge {
    fn new(eval: &Arc<Eval>, tokens: &Arc<Tokens>) -> Self {
        let claude = eval.claude.as_ref().map(|_| {
            let folder = std::env::temp_dir().join(format!("cb-me-judge-{}", std::process::id()));
            ClaudeModel::new(folder)
        });
        Self::with_claude(eval, tokens, claude)
    }

    fn with_claude(eval: &Arc<Eval>, tokens: &Arc<Tokens>, claude: Option<ClaudeModel>) -> Self {
        Self {
            eval: Arc::clone(eval),
            agent: http_agent(),
            tokens: Arc::clone(tokens),
            claude,
        }
    }

    /// The text of a chat completion of the judge's model, from the API or from Claude Code.
    fn complete(&self, body: &Value) -> Option<(u16, String)> {
        let Some(claude) = &self.claude else {
            return self.eval.post(&self.agent, &body.to_string());
        };
        let model = match self.eval.model.as_str() {
            "opus" => ClaudeModelName::Opus,
            "haiku" => ClaudeModelName::Haiku,
            _ => ClaudeModelName::Sonnet,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let (status, answer) = runtime.block_on(claude.complete(
            body.to_string().as_bytes(),
            Flow::MemoryMatch,
            model,
            3,
            Duration::from_mins(5),
            Duration::from_millis(500),
        ))?;
        Some((
            status.as_u16(),
            String::from_utf8_lossy(&answer).into_owned(),
        ))
    }
}

impl Model for Judge {
    fn ask(&mut self, system: &str, user: &str) -> Option<String> {
        let body = label::request_body(&self.eval.model, system, user);
        let (code, text) = self.complete(&body)?;
        self.tokens.add(&text);
        if code != 200 {
            return None;
        }
        let reply: Value = serde_json::from_str(&text).ok()?;
        label::reply_text(&reply).map(str::to_owned)
    }
}

#[test]
fn the_judge_on_claude_code_goes_through_the_hosts_gateway() {
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::temp_dir().join(format!("cb-me-fake-claude-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let program = base.join("claude");
    let result = json!({
        "type": "result", "subtype": "success", "is_error": false,
        "result": "{\"ok\": true}",
        "usage": { "input_tokens": 7, "output_tokens": 3 },
    });
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}/args.txt'\ncat > /dev/null\nprintf '%s' '{result}'\n",
            base.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let eval = Arc::new(Eval {
        claude: Some("sonnet".into()),
        url: String::new(),
        model: "sonnet".into(),
        key: String::new(),
        key_header: None,
    });
    let tokens = Arc::new(Tokens::default());
    let claude = ClaudeModel::new(base.join("folder")).with_program(program);
    let mut judge = Judge::with_claude(&eval, &tokens, Some(claude));
    let answer = judge.ask("the system text", "the user text").unwrap();
    assert!(answer.contains("\"ok\""));
    let args = std::fs::read_to_string(base.join("args.txt")).unwrap();
    for flag in [
        "--permission-mode",
        "--strict-mcp-config",
        "--setting-sources",
        "--disable-slash-commands",
    ] {
        assert!(args.contains(flag), "{flag} missing in {args}");
    }
    assert_eq!(tokens.get(), (1, 7, 3));
    let _ = std::fs::remove_dir_all(&base);
}

/// A scratch user: a home with the tools' logs, and the agent's data, config and runtime directories.
struct Stand {
    root: PathBuf,
    /// The log of the session, started with its first step.
    session: std::sync::Mutex<Option<log::Log>>,
}

impl Stand {
    /// `index` is the case's place in the run: two cases never share a folder, whatever their names.
    fn new(index: usize) -> Self {
        sweep_old_scratch("cb-me-");
        let root = std::env::temp_dir().join(format!("cb-me-{index}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("run")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::set_permissions(
            root.join("run"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        Self {
            root,
            session: std::sync::Mutex::new(None),
        }
    }

    fn agent(&self) -> Agent {
        let mut command = Command::new(env!("CARGO_BIN_EXE_construct-agent"));
        apply_claude_sign_in(&mut command, &claude_sign_in());
        Agent(
            command
                .arg("run")
                .env("HOME", self.root.join("home"))
                .env("XDG_DATA_HOME", self.root.join("data"))
                .env("XDG_CONFIG_HOME", self.root.join("config"))
                .env("XDG_RUNTIME_DIR", self.root.join("run"))
                .env("TMPDIR", self.root.join("run"))
                .env_remove("CODEX_HOME")
                .stdout(Stdio::null())
                .stderr(std::fs::File::create(self.root.join("agent.log")).unwrap())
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

    /// Starts the agent on the model of the run: through the relay, or on the `claude-code`
    /// harness the app has, with the sign-in of this computer read in place (never copied).
    fn start(&self, eval: &Eval, relay_url: &str) -> Agent {
        let agent = self.agent();
        self.wait("the socket", Duration::from_secs(60), |_| true);
        // Nothing is collected before the person answers the first-start question.
        let update = match &eval.claude {
            Some(model) => json!({
                "chat": { "harness": "claude-code", "models": { "planner": model } },
                "answered": true,
            }),
            None => json!({
                "model": { "base_url": relay_url, "model": "eval", "api_key": "relay" },
                "answered": true,
            }),
        };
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

    /// The turns of a step as a log of the format of the case has them, written one at a time
    /// and typed now, in the folder of the session. A step with no turns is its prompts alone.
    fn play(&self, case: &Case, step: &construct_agent::memory_check::Step) {
        let turns = log::turns_of(&step.messages, &step.turns);
        let mut session = self.session.lock().unwrap();
        let session =
            session.get_or_insert_with(|| log::Log::new(case.format, &case.folder, "eval"));
        for turn in &turns {
            session
                .append(&self.root.join("home"), std::slice::from_ref(turn))
                .unwrap();
            if matches!(turn, log::Turn::User { .. }) {
                // The prompts of one session that wait together go to the host in one call; one
                // message at a time keeps the unit of extraction as the app has it.
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// Puts a stored session where the host keeps its records and has it planned by a backfill, the
    /// way a person's earlier sessions are. The lines are already past the connector.
    fn play_records(&self, lines: &[String], session: &str) {
        let dir = self.root.join("data/construct/records/claude-code");
        std::fs::create_dir_all(&dir).unwrap();
        let name: String = session
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        std::fs::write(dir.join(format!("{name}.jsonl")), lines.join("\n") + "\n").unwrap();
        let reply = self.ask(r#"backfill {"days":20000}"#);
        assert!(reply.get("error").is_none(), "{reply}");
        self.wait("the backfill", Duration::from_mins(60), |s| {
            let backfill = &s["facts"]["backfill"];
            assert_ne!(backfill["state"], "stopped", "{backfill}");
            // A backfill whose last prompt failed stays `running` in the host; every prompt is out
            // of the queue and counted as sent or failed then, which is the end of the run.
            let counted =
                backfill["sent"].as_u64().unwrap_or(0) + backfill["failed"].as_u64().unwrap_or(0);
            backfill["left"] == 0
                && (backfill["state"] == "done"
                    || counted >= backfill["total"].as_u64().unwrap_or(0))
        });
        let status = self.status().unwrap();
        let backfill = &status["facts"]["backfill"];
        eprintln!(
            "backfill: total {} sent {} stored {} failed {}",
            backfill["total"], backfill["sent"], backfill["stored"], backfill["failed"]
        );
    }

    /// Waits until the host has handled `total` prompts (sent to the planner or failed).
    fn wait_taken(&self, total: u64) {
        self.wait("the prompts", Duration::from_mins(15), |s| {
            let live = &s["facts"]["live"];
            let taken = live["sent"].as_u64().unwrap_or(0) + live["failed"].as_u64().unwrap_or(0);
            live["queued"] == 0 && taken >= total
        });
    }

    /// The prompts whose planner call failed: the host has taken them, and nothing came of them.
    /// A case's typed prompts are counted as live, its stored session as a backfill.
    fn failed(&self) -> u64 {
        let status = self.ask("status");
        ["live", "backfill"]
            .iter()
            .map(|source| {
                status["facts"][source]["failed"]
                    .as_u64()
                    .expect("the status counts the failed prompts")
            })
            .sum()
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
                let links = links_text(&self.root, fact["fact_id"].as_str().unwrap_or_default());
                held.push(Held {
                    kind: fact["property"].as_str().unwrap_or_default().to_owned(),
                    value: value["name"]
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned),
                    text: format!("{value} {links}").trim_end().to_owned(),
                });
            }
        }
        held
    }

    /// What the memory holds back: the candidates the gear keeps in the root of the profile until a
    /// second message says them or one is sure. The gear has no call that lists them, so they are
    /// read from the root node in the agent's own PostgreSQL.
    fn candidates(&self) -> Vec<Held> {
        use sqlx::{Connection, Row};
        let options = sqlx::postgres::PgConnectOptions::new()
            .socket(self.root.join("run/construct/pg"))
            .port(construct_agent::database::SOCKET_PORT)
            .username(construct_agent::database::SUPERUSER)
            .database(construct_agent::host::GRAPH_DBNAME);
        let rows = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut connection = sqlx::PgConnection::connect_with(&options).await.unwrap();
                let rows = sqlx::query(
                    "SELECT payload -> 'candidates' AS candidates FROM node \
                     WHERE payload ? 'subject_id' AND jsonb_typeof(payload -> 'candidates') = 'array'",
                )
                .fetch_all(&mut connection)
                .await
                .unwrap();
                rows.iter()
                    .map(|row| row.get::<Value, _>("candidates"))
                    .collect::<Vec<_>>()
            });
        let mut held = Vec::new();
        for candidate in rows.iter().filter_map(Value::as_array).flatten() {
            let value = &candidate["value"];
            held.push(Held {
                kind: candidate["kind"].as_str().unwrap_or_default().to_owned(),
                value: value["name"]
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned),
                text: value.to_string(),
            });
        }
        held
    }

    /// What the memory has: what the person sees and what it holds back. A held candidate counts as
    /// found; the checks of "not shown yet" read [`Stand::memory`] alone.
    fn memory_and_candidates(&self) -> Vec<Held> {
        let mut held = self.memory();
        held.extend(self.candidates());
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

/// What a case came to: what the report adds up, and its line of the progress file.
#[derive(Debug, Default, PartialEq)]
struct CaseResult {
    own: BTreeMap<String, Count>,
    /// For each expected entity of a generated case: its way of mention, and whether the memory holds it.
    hits: Vec<(String, bool)>,
    /// The calls of the judge that gave no verdict.
    no_verdict: usize,
    planner_failed: u64,
    /// The case's own tokens: calls, prompt, answer, cost.
    planner: [u64; 4],
    judge: [u64; 4],
    /// The HELD, MISSING and EXTRA lines; a case read from the progress file has none.
    lines: String,
}

/// The facts of a case's starting profile that no expected entity names (the earlier ticket of a
/// tracker key), as (kind, value): the case's own setting, not something the memory learned, so
/// it is not an extra.
fn seeded_but_not_expected(case: &Case, wanted: &[Wanted]) -> Vec<(String, String)> {
    case.profile
        .iter()
        .map(|fact| {
            let name = fact.value["name"]
                .as_str()
                .map_or_else(|| fact.value.to_string(), str::to_owned);
            (fact.property.clone(), name)
        })
        .filter(|(kind, name)| {
            !wanted
                .iter()
                .any(|w| w.kind == *kind && name.contains(&w.value))
        })
        .collect()
}

/// The memory a case ends with, in the kinds it scores, without the facts it started with.
fn final_held(stand: &Stand, scored: &BTreeSet<String>, seeded: &[(String, String)]) -> Vec<Held> {
    stand
        .memory_and_candidates()
        .into_iter()
        .filter(|h| scored.contains(&h.kind))
        .filter(|h| {
            !seeded
                .iter()
                .any(|(kind, name)| *kind == h.kind && *name == h.value)
        })
        .collect()
}

impl CaseResult {
    fn from_row(row: &Value) -> Self {
        let number = |v: &Value| v.as_u64().unwrap_or(0);
        let count = |v: &Value| usize::try_from(number(v)).unwrap();
        Self {
            own: row["own"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(kind, n)| {
                    let own = Count {
                        right: count(&n[0]),
                        said: count(&n[1]),
                        wanted: count(&n[2]),
                    };
                    (kind.clone(), own)
                })
                .collect(),
            hits: row["hits"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|h| {
                    let way = h[0].as_str().unwrap_or_default().to_owned();
                    (way, h[1].as_bool().unwrap_or(false))
                })
                .collect(),
            no_verdict: count(&row["no_verdict"]),
            planner_failed: number(&row["planner_failed"]),
            planner: std::array::from_fn(|i| number(&row["planner"][i])),
            judge: std::array::from_fn(|i| number(&row["judge"][i])),
            lines: String::new(),
        }
    }

    fn row(&self, key: &str) -> Value {
        json!({
            "name": key,
            "own": self.own.iter().map(|(k, c)| (k.clone(), [c.right, c.said, c.wanted])).collect::<BTreeMap<_, _>>(),
            "hits": self.hits,
            "no_verdict": self.no_verdict,
            "planner_failed": self.planner_failed,
            "planner": self.planner,
            "judge": self.judge,
        })
    }
}

/// What a thread that runs cases has of its own, so the cases that run at once share no counter.
struct Worker {
    /// Empty on Claude Code.
    relay_url: String,
    planner: Arc<Tokens>,
    judge: Judge,
}

impl Worker {
    fn new(eval: &Arc<Eval>) -> Self {
        let planner = Arc::new(Tokens::default());
        let relay_url = if eval.claude.is_some() {
            String::new()
        } else {
            relay(Arc::clone(eval), Arc::clone(&planner))
        };
        Self {
            relay_url,
            planner,
            judge: Judge::new(eval, &Arc::new(Tokens::default())),
        }
    }
}

/// Runs a case to its final memory. `index` is its place in the run, which names its scratch folder.
#[allow(clippy::too_many_lines)]
fn run_case(labelled: &Labelled, index: usize, eval: &Eval, worker: &mut Worker) -> CaseResult {
    let case = &labelled.case;
    let planner_before = worker.planner.all();
    let judge_before = worker.judge.tokens.all();
    let mut result = CaseResult::default();
    let scored = case.covers();
    let stand = Stand::new(index);
    let _agent = stand.start(eval, &worker.relay_url);
    add_facts(&stand.root, &case.profile).expect("the facts of the starting profile");
    let mut sent = 0;
    if let Some(records) = &case.records {
        let text = std::fs::read_to_string(&records.file).unwrap();
        let (lines, id) =
            construct_agent::memory_check::records_lines(&text, records.user_only).unwrap();
        stand.play_records(&lines, &id);
        for h in stand.memory().iter().filter(|h| scored.contains(&h.kind)) {
            writeln!(
                result.lines,
                "SHOWN {}: {} {:?}",
                case.name, h.kind, h.value
            )
            .unwrap();
        }
    }
    for step in &case.steps {
        stand.play(case, step);
        sent += log::prompts(&log::turns_of(&step.messages, &step.turns)).len() as u64;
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
            let outcome = judge::judge(&mut worker.judge, &held, &wanted);
            result.no_verdict += outcome.no_verdict;
            for note in &outcome.extra {
                if note.reason.starts_with("the case forbids") {
                    result
                        .own
                        .entry(note.what.split(' ').next().unwrap().to_owned())
                        .or_default()
                        .said += 1;
                    writeln!(
                        result.lines,
                        "EXTRA {} (too early): {} - {}",
                        case.name, note.what, note.reason
                    )
                    .unwrap();
                }
            }
        }
    }
    let wanted = case.wanted();
    let seeded = seeded_but_not_expected(case, &wanted);
    let held = final_held(&stand, &scored, &seeded);
    let outcome = judge::judge(&mut worker.judge, &held, &wanted);
    result.no_verdict += outcome.no_verdict;
    judge::score(&mut result.own, &outcome, &held, &wanted);
    for h in &held {
        writeln!(result.lines, "HELD {}: {} {:?}", case.name, h.kind, h.value).unwrap();
    }
    for (label, notes) in [("MISSING", &outcome.missing), ("EXTRA", &outcome.extra)] {
        for note in notes {
            writeln!(
                result.lines,
                "{label} {}: {} - {}",
                case.name, note.what, note.reason
            )
            .unwrap();
        }
    }
    result.planner_failed = stand.failed();
    // The host's own log of what each Claude Code attempt used (an API run has the relay instead).
    if eval.claude.is_some() {
        worker.planner.add_host_log(
            &std::fs::read_to_string(stand.root.join("agent.log")).unwrap_or_default(),
        );
    }
    for w in wanted.iter().filter(|w| !w.forbidden) {
        let Some(ways) = labelled.ways.get(&(w.kind.clone(), w.value.clone())) else {
            continue;
        };
        let tail = format!(" ~ {:?}", w.value);
        let right = outcome
            .right
            .iter()
            .any(|n| n.what.starts_with(&format!("{} ", w.kind)) && n.what.ends_with(&tail));
        // The way that makes the entity interesting counts; an entity only named plainly is `named`.
        let way = ["context", "request", "ticket_id", "short"]
            .into_iter()
            .find(|w| ways.iter().any(|x| x == w))
            .map_or("named", |w| match w {
                "short" => "short form",
                "ticket_id" => "ticket id",
                "request" => "request",
                _ => "implied by context",
            });
        result.hits.push((way.to_owned(), right));
    }
    let since = |now: [u64; 4], before: [u64; 4]| std::array::from_fn(|i| now[i] - before[i]);
    result.planner = since(worker.planner.all(), planner_before);
    result.judge = since(worker.judge.tokens.all(), judge_before);
    result
}

/// The setting that says how many cases run at once; unset is one.
const JOBS: &str = "CONSTRUCT_EVAL_JOBS";

fn jobs(setting: Option<&str>) -> usize {
    match setting.unwrap_or_default() {
        "" => 1,
        n => n
            .parse()
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or_else(|| panic!("{JOBS} is a whole number from 1, not {n:?}")),
    }
}

/// Runs `run` for each index of `todo` on `jobs` threads, each with a state of its own from
/// `worker`, and hands each result to `done` on this thread as it comes.
fn in_parallel<W, T: Send>(
    jobs: usize,
    todo: Vec<usize>,
    worker: impl Fn() -> W + Sync,
    run: impl Fn(usize, &mut W) -> T + Sync,
    mut done: impl FnMut(usize, T),
) {
    let queue = Mutex::new(todo.into_iter());
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..jobs {
            let sender = sender.clone();
            let (queue, worker, run) = (&queue, &worker, &run);
            scope.spawn(move || {
                let mut own = worker();
                loop {
                    let next = queue.lock().unwrap().next();
                    let Some(index) = next else { break };
                    if sender.send((index, run(index, &mut own))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        for (index, result) in receiver {
            done(index, result);
        }
    });
}

/// Runs the cases and gives their results in the order of the cases. A case that the progress file
/// holds has its numbers from there, unless one of its model calls failed.
fn run_cases<W>(
    cases: &[Labelled],
    jobs: usize,
    progress: Option<&Path>,
    worker: impl Fn() -> W + Sync,
    run: impl Fn(usize, &mut W) -> CaseResult + Sync,
) -> Vec<CaseResult> {
    let key = |labelled: &Labelled| format!("{}/{}", labelled.set, labelled.case.name);
    let mut finished: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(path) = progress {
        for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
            if let Ok(row) = serde_json::from_str::<Value>(line)
                && let Some(name) = row["name"].as_str()
            {
                finished.insert(name.to_owned(), row.clone());
            }
        }
    }
    let mut results: Vec<Option<CaseResult>> = cases
        .iter()
        .map(|l| finished.get(&key(l)).map(CaseResult::from_row))
        .map(|result| result.filter(|r| r.planner_failed == 0 && r.no_verdict == 0))
        .collect();
    let todo = (0..cases.len()).filter(|&i| results[i].is_none()).collect();
    in_parallel(jobs, todo, worker, run, |index, result| {
        if let Some(path) = progress {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap_or_else(|e| panic!("{PROGRESS}: {e}"));
            writeln!(file, "{}", result.row(&key(&cases[index]))).unwrap();
        }
        results[index] = Some(result);
    });
    results
        .into_iter()
        .map(|result| result.expect("every case has a result"))
        .collect()
}

/// A table of precision and recall: one row for each name.
fn quality_table(title: &str, rows: &BTreeMap<String, Count>) -> String {
    let mut out = format!(
        "{title:<28} {:>9} {:>7} {:>7}\n",
        "precision", "recall", "wanted"
    );
    for (name, count) in rows {
        let _ = writeln!(
            out,
            "{name:<28} {:>9.2} {:>7.2} {:>7}",
            count.precision(),
            count.recall(),
            count.wanted
        );
    }
    out
}

/// What a run came to.
struct Summary {
    report: String,
    /// The types under the level.
    under: Vec<String>,
    no_verdict: usize,
    planner_failed: u64,
}

/// Adds up the results of the cases, given in the order of the cases.
#[allow(clippy::too_many_lines)]
fn summarise(cases: &[Labelled], results: &[CaseResult], claude: bool) -> Summary {
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    let mut by_set: BTreeMap<String, Count> = BTreeMap::new();
    let mut by_persona: BTreeMap<String, Count> = BTreeMap::new();
    let mut by_set_type: BTreeMap<String, Count> = BTreeMap::new();
    let mut by_persona_type: BTreeMap<String, Count> = BTreeMap::new();
    // Only the recall: a memory entity that no case expects has no way of mention.
    let mut by_way: BTreeMap<String, Count> = BTreeMap::new();
    let mut report: String = results.iter().map(|r| r.lines.as_str()).collect();
    let mut no_verdict = 0;
    let mut planner_failed = 0;
    let (mut planner, mut judge_used) = ([0; 4], [0; 4]);
    for (labelled, result) in cases.iter().zip(results) {
        no_verdict += result.no_verdict;
        planner_failed += result.planner_failed;
        planner = std::array::from_fn(|i| planner[i] + result.planner[i]);
        judge_used = std::array::from_fn(|i| judge_used[i] + result.judge[i]);
        let add = |into: &mut BTreeMap<String, Count>, key: String, count: Count| {
            let sum = into.entry(key).or_default();
            sum.right += count.right;
            sum.said += count.said;
            sum.wanted += count.wanted;
        };
        for (kind, count) in &result.own {
            add(&mut counts, kind.clone(), *count);
            add(&mut by_set, labelled.set.to_owned(), *count);
            add(
                &mut by_set_type,
                format!("{}: {kind}", labelled.set),
                *count,
            );
            if !labelled.persona.is_empty() {
                add(&mut by_persona, labelled.persona.clone(), *count);
                add(
                    &mut by_persona_type,
                    format!("{}: {kind}", labelled.persona),
                    *count,
                );
            }
        }
        for (way, right) in &result.hits {
            let count = Count {
                right: usize::from(*right),
                said: 0,
                wanted: 1,
            };
            add(&mut by_way, way.clone(), count);
        }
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
    writeln!(
        report,
        "\nBy set (committed cases, the generated set, real data kept local)"
    )
    .unwrap();
    report.push_str(&quality_table("set", &by_set));
    report.push_str(&quality_table("set: type", &by_set_type));
    if !by_persona.is_empty() {
        writeln!(
            report,
            "\nGenerated set, by persona and by way of mention (recall only)"
        )
        .unwrap();
        report.push_str(&quality_table("persona", &by_persona));
        report.push_str(&quality_table("persona: type", &by_persona_type));
        report.push_str(&quality_table("way of mention", &by_way));
    }
    writeln!(
        report,
        "no verdict (a judge call that failed or could not be read; never a pass): {no_verdict}"
    )
    .unwrap();
    writeln!(
        report,
        "failed planner calls (prompts the agent gave up on): {planner_failed}"
    )
    .unwrap();
    let [pc, pp, pa, planner_cost] = planner;
    let [jc, jp, ja, _] = judge_used;
    writeln!(
        report,
        "tokens: planner {pc} calls, {pp} in, {pa} out; judge {jc} calls, {jp} in, {ja} out"
    )
    .unwrap();
    if claude {
        #[allow(clippy::cast_precision_loss)]
        let cost = planner_cost as f64 / 1e6;
        writeln!(report, "planner cost as Claude Code reports it: ${cost:.4}").unwrap();
    }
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
    let under = counts
        .into_iter()
        .filter(|(_, count)| !count.meets(judge::LEVEL))
        .map(|(kind, _)| kind)
        .collect();
    Summary {
        report,
        under,
        no_verdict,
        planner_failed,
    }
}

#[test]
#[ignore = "starts PostgreSQL and the Construct host and calls a model: Claude Code signed in, or CONSTRUCT_EVAL_URL, CONSTRUCT_EVAL_MODEL and CONSTRUCT_EVAL_API_KEY"]
fn the_memory_meets_the_level_of_each_type() {
    let eval = Arc::new(Eval::from_env());
    let jobs = jobs(std::env::var(JOBS).ok().as_deref());
    let cases = cases_of_the_run();
    let progress = std::env::var(PROGRESS).ok();
    let results = run_cases(
        &cases,
        jobs,
        progress.as_deref().map(Path::new),
        || Worker::new(&eval),
        |index, worker| run_case(&cases[index], index, &eval, worker),
    );
    let Summary {
        report,
        under,
        no_verdict,
        planner_failed,
    } = summarise(&cases, &results, eval.claude.is_some());
    println!("{report}");
    assert!(under.is_empty(), "under the level: {under:?}\n{report}");
    assert!(
        no_verdict == 0,
        "{no_verdict} answers of the judge could not be read\n{report}"
    );
    assert!(
        planner_failed == 0,
        "{planner_failed} planner calls failed\n{report}"
    );
}

/// A case of one message that states one project, under `name`.
fn one_message_case(name: &str) -> Labelled {
    let case = json!({
        "name": name,
        "folder": "/home/eval/atlas",
        "steps": [{ "messages": ["I started a project called Atlas."] }],
        "expect": [{ "type": "project", "value": "Atlas" }],
    });
    Labelled {
        case: serde_json::from_value(case).unwrap(),
        set: "committed",
        persona: String::new(),
        ways: BTreeMap::new(),
    }
}

/// A progress file that does not exist yet, in a folder of its own.
fn new_progress_file(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("cb-me-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder.join("progress.jsonl")
}

/// The names in a progress file, in the order the cases finished.
fn finished_cases(progress: &Path) -> Vec<String> {
    std::fs::read_to_string(progress)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_report_is_in_case_order_whatever_order_the_cases_finish_in() {
    let cases: Vec<Labelled> = ["a", "b", "c"].map(one_message_case).into();
    let progress = new_progress_file("order");
    let started = Instant::now();
    let results = run_cases(
        &cases,
        3,
        Some(&progress),
        || (),
        |index, ()| {
            // The last case finishes first: each waits for the lines of the cases after it.
            while finished_cases(&progress).len() < 2 - index {
                assert!(started.elapsed() < Duration::from_mins(1), "case {index}");
                thread::sleep(Duration::from_millis(5));
            }
            let count = Count {
                right: 1,
                said: 1,
                wanted: 1,
            };
            CaseResult {
                own: BTreeMap::from([("project".to_owned(), count)]),
                planner_failed: u64::from(index == 1),
                planner: [1, 10, 2, 0],
                lines: format!("HELD case {index}\n"),
                ..CaseResult::default()
            }
        },
    );
    assert_eq!(
        finished_cases(&progress),
        ["committed/c", "committed/b", "committed/a"]
    );
    let summary = summarise(&cases, &results, false);
    assert!(
        summary
            .report
            .starts_with("HELD case 0\nHELD case 1\nHELD case 2\ntype"),
        "{}",
        summary.report
    );
    assert!(summary.report.contains("planner 3 calls, 30 in, 6 out"));
    assert_eq!(summary.planner_failed, 1);
    assert!(summary.under.is_empty());
    let _ = std::fs::remove_dir_all(progress.parent().unwrap());
}

#[test]
fn a_resumed_run_runs_again_only_the_cases_whose_calls_failed() {
    let cases: Vec<Labelled> = ["a", "b", "c"].map(one_message_case).into();
    let progress = new_progress_file("resume");
    // Case b loses a planner call and case c a verdict while `failing`.
    let run = |failing: bool| {
        let ran = Mutex::new(Vec::new());
        let results = run_cases(
            &cases,
            1,
            Some(&progress),
            || (),
            |index, ()| {
                ran.lock().unwrap().push(index);
                CaseResult {
                    planner_failed: u64::from(failing && index == 1),
                    no_verdict: usize::from(failing && index == 2),
                    planner: [1, 10, 2, 0],
                    ..CaseResult::default()
                }
            },
        );
        let failed = results
            .iter()
            .filter(|r| r.planner_failed > 0 || r.no_verdict > 0);
        (ran.into_inner().unwrap(), failed.count())
    };
    assert_eq!(run(true), (vec![0, 1, 2], 2));
    assert_eq!(run(false), (vec![1, 2], 0));
    assert_eq!(run(false), (vec![], 0));
    let _ = std::fs::remove_dir_all(progress.parent().unwrap());
}

#[test]
fn a_progress_line_gives_back_the_result_of_its_case() {
    let count = Count {
        right: 1,
        said: 2,
        wanted: 3,
    };
    let result = CaseResult {
        own: BTreeMap::from([("team".to_owned(), count)]),
        hits: vec![("named".to_owned(), true)],
        no_verdict: 1,
        planner_failed: 2,
        planner: [1, 2, 3, 4],
        judge: [5, 6, 7, 8],
        lines: String::new(),
    };
    assert_eq!(CaseResult::from_row(&result.row("committed/a")), result);
}

#[test]
fn two_cases_get_two_scratch_folders() {
    let first = Stand::new(20_001);
    std::fs::write(first.root.join("mine"), "").unwrap();
    let second = Stand::new(20_002);
    assert_ne!(first.root, second.root);
    assert_ne!(first.socket(), second.socket());
    assert!(first.root.join("mine").is_file());
}

#[test]
fn the_number_of_jobs_is_one_when_unset() {
    assert_eq!(jobs(None), 1);
    assert_eq!(jobs(Some("")), 1);
    assert_eq!(jobs(Some("4")), 4);
}

#[test]
#[should_panic(expected = "is a whole number from 1")]
fn zero_jobs_are_refused() {
    jobs(Some("0"));
}

#[test]
#[ignore = "starts three PostgreSQL servers and Construct hosts; it calls no model"]
fn three_stands_run_at_once_and_count_their_failed_planner_calls() {
    // Nothing listens there: the relay answers 502, so every planner call fails.
    let eval = Arc::new(Eval {
        claude: None,
        url: "http://127.0.0.1:9".into(),
        model: "none".into(),
        key: String::new(),
        key_header: None,
    });
    let case = one_message_case("atlas").case;
    // Each agent comes before its stand, so it is stopped first.
    let running: Vec<(Worker, Agent, Stand)> = thread::scope(|scope| {
        let starting = [10_000, 10_001, 10_002].map(|index| {
            let eval = &eval;
            scope.spawn(move || {
                let worker = Worker::new(eval);
                let stand = Stand::new(index);
                let agent = stand.start(eval, &worker.relay_url);
                (worker, agent, stand)
            })
        });
        starting.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let folders: BTreeSet<&PathBuf> = running.iter().map(|(_, _, s)| &s.root).collect();
    let sockets: BTreeSet<PathBuf> = running.iter().map(|(_, _, s)| s.socket()).collect();
    let databases: BTreeSet<Option<u32>> =
        running.iter().map(|(_, _, s)| s.postmaster_pid()).collect();
    assert_eq!((folders.len(), sockets.len(), databases.len()), (3, 3, 3));
    for (_, _, stand) in &running {
        assert!(stand.status().is_some(), "{}", stand.root.display());
        stand.play(&case, &case.steps[0]);
    }
    for (_, _, stand) in &running {
        stand.wait_taken(1);
        assert_eq!(stand.failed(), 1, "{}", stand.root.display());
    }
}
