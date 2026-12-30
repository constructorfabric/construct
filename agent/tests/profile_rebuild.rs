//! A full read wipes the profile and builds it again from the notes, the patterns and the rules;
//! a read after it takes only the sessions that are new and tells the profile what changed. The
//! host of Construct is a small stateful stand-in on a local port (it erases in the background,
//! resets the schema, keeps facts, replaces and removes the fact a correction names, takes schema
//! changes), the model is a fake answerer that reads the call by its instruction, and the
//! sessions are made up.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use async_trait::async_trait;
use connectors::{Author, Record, Role, Turn as Prompt};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::dashboard_setup::SetupJob;
use construct_agent::erase::OwnStore;
use construct_agent::host::Connection;
use construct_agent::manage::Manager;
use construct_agent::records::{FileSink, Sink};
use construct_agent::session_guesses::id_of;
use construct_agent::{pattern_calls, profile_build, session_notes};
use serde_json::{Value, json};

mod common;

use common::setup_rig::{Rig, at, dashboard, run_of};
use common::stand::{timing, use_provider, wait_for};
use common::{read_http, status};

static NEXT: AtomicU32 = AtomicU32::new(0);

const DEFAULT_KINDS: [&str; 3] = ["me", "person", "project"];
/// How many reads of the settings an erasure stays in progress for.
const ERASING_READS: u32 = 3;

#[derive(Default)]
struct State {
    personalization: bool,
    erasing: u32,
    facts: Vec<String>,
    kinds: Vec<String>,
    /// The version of the profile; none while the person has none. A profile whose facts are all
    /// removed still has one.
    version: Option<u64>,
    /// How many times the schema was changed, an erasure included.
    schema_version: u64,
    /// The list of the facts is answered with a failure.
    facts_unreadable: bool,
    /// What the host saw, in order.
    events: Vec<String>,
    /// Fact lines refused because an erasure ran or personalization was off.
    refused: u32,
    /// The `add_node_kind` changes taken, by kind name.
    added: Vec<String>,
    /// A message that holds this text is answered as the host does when its model ran out of time:
    /// nothing is stored, and the reason is `timeout`.
    timeout_on: Option<String>,
    /// How many of the next messages are refused as the host refuses one body for itself: `422`.
    refuse_next: u32,
    /// Every message the route got, in order, the ones that timed out or were refused included.
    messages: Vec<String>,
}

impl State {
    /// The erasure ends: no profile, the default schema, personalization off.
    fn erased(&mut self) {
        self.facts.clear();
        self.kinds = DEFAULT_KINDS.iter().map(ToString::to_string).collect();
        self.personalization = false;
        self.version = None;
        self.schema_version += 1;
        self.events.push("erased".into());
    }
}

/// A host that holds a profile.
struct Host {
    state: Arc<Mutex<State>>,
    port: u16,
}

impl Host {
    fn start() -> Self {
        let state = Arc::new(Mutex::new(State {
            personalization: true,
            facts: vec![
                "a fact the person deleted by hand".into(),
                "an old fact".into(),
            ],
            kinds: DEFAULT_KINDS
                .iter()
                .map(ToString::to_string)
                .chain(["old_kind".to_string()])
                .collect(),
            version: Some(7),
            schema_version: 1,
            ..State::default()
        }));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = read_http(&mut stream);
                let (code, body) = answer(&shared, &request);
                status(&mut stream, code, &body);
            }
        });
        Self { state, port }
    }

    fn connection(&self) -> Connection {
        Connection {
            port: self.port,
            token: common::fake_host::TOKEN.into(),
            connector_token: String::new(),
        }
    }
}

fn settings(state: &State) -> String {
    json!({
        "subject_id": "s",
        "personalization_enabled": state.personalization,
        "erasure_in_progress": state.erasing > 0,
    })
    .to_string()
}

/// What the planner of the route does with a correction: the fact it names is replaced, or
/// removed. `None` when the message is not a correction.
fn correct(state: &mut State, message: &str) -> Option<&'static str> {
    let (old, new) = if let Some(old) = message.strip_prefix("Not anymore: ") {
        (old, None)
    } else {
        let (old, new) = message
            .strip_prefix("Correction. I said: \"")?
            .split_once("\" That is not how it is any more. Now: ")?;
        (old, Some(new))
    };
    let Some(at) = state.facts.iter().position(|f| f.starts_with(old)) else {
        return Some("nothing_changed");
    };
    if let Some(new) = new {
        new.clone_into(&mut state.facts[at]);
        state.events.push("replaced".into());
    } else {
        state.facts.remove(at);
        state.events.push("removed".into());
    }
    Some("stored")
}

/// The first page of the facts, with the version of the profile.
fn facts_page(state: &State) -> (u16, String) {
    if state.facts_unreadable {
        return (503, "{}".into());
    }
    let items: Vec<Value> = state.facts.iter().map(|f| json!({ "value": f })).collect();
    let page = json!({ "items": items, "page_info": {}, "version": state.version });
    (200, page.to_string())
}

fn answer(shared: &Mutex<State>, request: &common::Request) -> (u16, String) {
    let mut state = shared.lock().unwrap();
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    let route = request
        .path
        .split('?')
        .next()
        .unwrap_or_default()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    match (
        request.method.as_str(),
        request.path.ends_with("/facts/manage"),
        route.as_str(),
    ) {
        ("GET", _, "settings") => {
            let out = settings(&state);
            if state.erasing > 0 {
                state.erasing -= 1;
                if state.erasing == 0 {
                    state.erased();
                }
            }
            (200, out)
        }
        ("PUT", _, "settings") => {
            state.personalization = true;
            state.events.push("personalization on".into());
            (200, settings(&state))
        }
        ("POST", _, "erasure") => {
            state.erasing = ERASING_READS;
            state.events.push("erasure requested".into());
            (202, settings(&state))
        }
        ("GET", _, "schema") => {
            let nodes: Vec<Value> = state.kinds.iter().map(|k| json!({ "name": k })).collect();
            (200, json!({ "subject_id": "s", "schema": { "nodes": nodes, "links": [] }, "version": state.schema_version }).to_string())
        }
        ("GET", _, "facts") => facts_page(&state),
        ("PATCH", _, "schema") => {
            state.events.push("schema changed".into());
            state.schema_version += 1;
            let changes = body["changes"].as_array().unwrap().clone();
            for change in &changes {
                assert_eq!(change["op"], "add_node_kind", "{change}");
                let name = change["kind"]["name"].as_str().unwrap().to_owned();
                if state.kinds.contains(&name) {
                    return (400, "{}".into());
                }
                state.kinds.push(name.clone());
                state.added.push(name);
            }
            (200, "{}".into())
        }
        ("POST", true, _) => {
            if state.erasing > 0 || !state.personalization {
                state.refused += 1;
                return (409, "{}".into());
            }
            let message = body["message"].as_str().unwrap_or_default().to_owned();
            state.messages.push(message.clone());
            if state.refuse_next > 0 {
                state.refuse_next -= 1;
                return (422, "{}".into());
            }
            if state
                .timeout_on
                .as_deref()
                .is_some_and(|text| message.contains(text))
            {
                return (
                    200,
                    r#"{"outcome":"nothing_changed","reason":"timeout","added":0,"replaced":0,"removed":0}"#
                        .into(),
                );
            }
            if let Some(outcome) = correct(&mut state, &message) {
                return (
                    200,
                    format!(
                        r#"{{"outcome":"{outcome}","reason":"no_change","added":0,"replaced":0,"removed":0}}"#
                    ),
                );
            }
            let lines: Vec<String> = message.lines().map(str::to_owned).collect();
            state.events.push("facts".into());
            let added = lines.len();
            state.facts.extend(lines);
            state.version = Some(state.version.unwrap_or(0) + 1);
            (
                200,
                format!(
                    r#"{{"outcome":"stored","reason":null,"added":{added},"replaced":0,"removed":0}}"#
                ),
            )
        }
        other => panic!("a call the host does not know: {other:?} {}", request.path),
    }
}

/// The model: it answers each call of a read by its instruction.
struct Model {
    guesses: Mutex<String>,
    profile: Mutex<String>,
    /// The pattern a call writes for a guess, by the text of the guess; the guess's own text when
    /// there is none.
    sentences: Mutex<BTreeMap<String, String>>,
    asked: Mutex<Vec<(String, String)>>,
}

impl Model {
    fn calls(&self, instruction: &str) -> usize {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|(system, _)| system == instruction)
            .count()
    }
}

#[async_trait]
impl Ask for Model {
    async fn ask(&self, system: &str, user: &str) -> Answer {
        self.asked
            .lock()
            .unwrap()
            .push((system.to_owned(), user.to_owned()));
        let sentence = |guess: &str| {
            let own = self.sentences.lock().unwrap().get(guess).cloned();
            own.unwrap_or_else(|| guess.to_owned())
        };
        Answer::Text(if system == session_notes::BOTH_INSTRUCTION {
            format!(
                "notes on the sessions\n{}\n{}",
                session_notes::GUESSES_LINE,
                self.guesses.lock().unwrap()
            )
        } else if system == pattern_calls::INSTRUCTION {
            let guess = user
                .strip_prefix("Guess: ")
                .and_then(|rest| rest.lines().next())
                .unwrap();
            json!({ "pattern": sentence(guess), "quotes": [] }).to_string()
        } else if system == pattern_calls::GROUP_INSTRUCTION {
            let patterns: Vec<Value> = user
                .lines()
                .filter_map(|line| line.strip_prefix("Guess [")?.split_once("]: "))
                .map(|(id, guess)| json!({ "guess": id, "pattern": sentence(guess), "quotes": [] }))
                .collect();
            json!({ "patterns": patterns }).to_string()
        } else {
            assert_eq!(system, profile_build::INSTRUCTION);
            self.profile.lock().unwrap().clone()
        })
    }
}

/// A new guess of the model, seen in the session that holds `quote`.
fn seen(text: &str, quote: &str, kind: Option<&str>) -> Value {
    let mut guess = json!({ "text": text, "quote": quote, "session": "" });
    if let Some(kind) = kind {
        guess["kind"] = json!(kind);
    }
    guess
}

struct Stand {
    host: Host,
    model: Arc<Model>,
    job: SetupJob,
    rig: Rig,
    base: std::path::PathBuf,
    _runtime: tokio::runtime::Runtime,
}

impl Stand {
    fn new(guesses: &[Value], profile: &Value) -> Self {
        let base = std::env::temp_dir().join(format!(
            "cb-profile-rebuild-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let rig = Rig::new(
            &base,
            runtime.handle().clone(),
            // The session of each run the tests start.
            (0..4)
                .flat_map(|_| run_of(&dashboard(&[], &json!({}))))
                .collect(),
            None,
            |_| {},
            |_| None,
            None,
        );
        let host = Host::start();
        rig.link.set(host.connection());
        let model = Arc::new(Model {
            guesses: Mutex::new(json!({ "answers": [], "new": guesses }).to_string()),
            profile: Mutex::new(profile.to_string()),
            sentences: Mutex::new(BTreeMap::new()),
            asked: Mutex::new(Vec::new()),
        });
        let job = rig.open_job(None).with_notes(model.clone());
        Self {
            host,
            model,
            job,
            rig,
            base,
            _runtime: runtime,
        }
    }

    /// Points the job at a port where nothing listens.
    fn job_link_to_nothing(&self) {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        self.rig.link.set(Connection {
            port,
            token: common::fake_host::TOKEN.into(),
            connector_token: String::new(),
        });
    }

    /// Runs a read to its end and returns the status.
    fn read(&self) -> Value {
        self.read_as("")
    }

    /// As [`Stand::read`], started with `argument`.
    fn read_as(&self, argument: &str) -> Value {
        let started: Value = serde_json::from_str(&self.job.start(argument)).unwrap();
        assert!(started.get("error").is_none(), "{started}");
        let mut last = Value::Null;
        wait_for("the end of the read", || {
            last = self.job.status();
            last["state"] == "done" || last["state"] == "failed"
        });
        last
    }
}

impl Stand {
    /// A new session of the person, in the lab repository, since the last read.
    fn new_session(&self, id: &str) {
        let lab = self.rig.repos.iter().find(|(n, _)| *n == "lab").unwrap();
        let mut sink = FileSink::new(&self.rig.data);
        for (n, role) in [(0, Role::User), (1, Role::Assistant), (2, Role::User)] {
            sink.append(&Record::Turn(Prompt {
                tool: "claude-code".into(),
                session: id.into(),
                time: at(10 - n),
                folder: lab.1.to_string_lossy().into_owned(),
                branch: "main".into(),
                role,
                author: Author::Person,
                text: "work on the lab, once more".into(),
                tools: Vec::new(),
            }))
            .unwrap();
        }
    }

    /// What the last read left, as the file holds it.
    fn kept(&self) -> Option<String> {
        self.rig.read(pattern_calls::FILE)
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn a_full_read_leaves_only_what_it_found_and_adds_a_kind_proposed_in_many_sessions_once() {
    let rule = "I keep my code in git repositories.";
    let review = "I review changes before they are merged.";
    let tea = "I drink tea while I read.";
    let guesses = [
        // Two sessions each, with two names for one kind.
        seen(rule, "work on the shop", Some("repo")),
        seen(rule, "work on the blog", Some("repo")),
        seen(review, "work on the shop", Some("repository")),
        seen(review, "work on the lab", Some("repository")),
        // One session: seen once.
        seen(tea, "work on the lab", Some("pull_request")),
    ];
    let (rule_id, review_id, tea_id) = (id_of(rule), id_of(review), id_of(tea));
    let profile = json!({
        "statements": ["I work in the repository shop."],
        "kinds": [
            { "name": "Repository", "description": "A repository I work in.",
              "patterns": [rule_id, review_id] },
            { "name": "pull_request", "description": "invented", "patterns": [tea_id] },
        ],
    });
    let stand = Stand::new(&guesses, &profile);

    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    assert!(done["facts"].get("error").is_none(), "{done}");

    let state = stand.host.state.lock().unwrap();
    // The host erased first and was written only afterwards, and personalization is on again.
    let first = |event: &str| state.events.iter().position(|e| e == event).unwrap();
    assert!(first("erasure requested") < first("erased"));
    assert!(first("erased") < first("personalization on"));
    assert!(first("personalization on") < first("schema changed"));
    assert!(first("schema changed") < first("facts"));
    assert_eq!(state.refused, 0);
    assert!(state.personalization);
    // Only what the read found is in the profile.
    assert!(
        !state
            .facts
            .iter()
            .any(|f| f.contains("by hand") || f.contains("old fact"))
    );
    assert!(
        state
            .facts
            .contains(&"I work in the repository shop.".to_string())
    );
    // A pattern is a fact as its own call wrote it, with the kind that covers it.
    assert!(
        state
            .facts
            .contains(&format!("{review} [kind: repository]"))
    );
    assert!(state.facts.contains(&format!("{rule} [kind: repository]")));
    assert!(state.facts.iter().any(|f| f.contains("task tracker alpha")));
    // The kinds went back to the default, and the one kind came once, named for the group.
    assert_eq!(state.added, ["repository"]);
    assert_eq!(
        state.kinds,
        [DEFAULT_KINDS.as_slice(), &["repository"]].concat()
    );
    assert_eq!(
        state
            .events
            .iter()
            .filter(|e| *e == "schema changed")
            .count(),
        1
    );
    // A guess seen once never reached the call that builds the profile or the profile.
    let asked = stand.model.asked.lock().unwrap();
    let built = asked
        .iter()
        .find(|(system, _)| system == profile_build::INSTRUCTION)
        .unwrap();
    assert!(built.1.contains(&format!("[{rule_id}]")));
    assert!(!built.1.contains(tea) && !built.1.contains(&tea_id));
    assert!(!state.facts.iter().any(|f| f.contains("drink tea")));
}

#[test]
fn the_profile_is_written_by_the_model_chosen_for_it_and_the_sessions_are_read_by_the_other() {
    let short = "I like short answers.";
    let guesses = [
        seen(short, "work on the shop", None),
        seen(short, "work on the blog", None),
    ];
    let stand = Stand::new(
        &guesses,
        &json!({ "statements": ["Not this one."], "kinds": [] }),
    );
    let writer = Arc::new(Model {
        guesses: Mutex::new(String::new()),
        profile: Mutex::new(
            json!({ "statements": ["I work on the shop."], "kinds": [] }).to_string(),
        ),
        sentences: Mutex::new(BTreeMap::new()),
        asked: Mutex::new(Vec::new()),
    });
    let job = stand
        .rig
        .open_job(None)
        .with_notes(stand.model.clone())
        .with_profile(writer.clone());
    let _ = job.start("");
    let mut last = Value::Null;
    wait_for("the end of the read", || {
        last = job.status();
        last["state"] == "done" || last["state"] == "failed"
    });
    assert_eq!(last["state"], "done", "{last}");

    // The profile is one call, and the only one of its model.
    assert_eq!(writer.asked.lock().unwrap().len(), 1);
    assert_eq!(writer.calls(profile_build::INSTRUCTION), 1);
    assert_eq!(stand.model.calls(profile_build::INSTRUCTION), 0);
    assert!(stand.model.calls(session_notes::BOTH_INSTRUCTION) > 0);
    assert_eq!(stand.model.calls(pattern_calls::INSTRUCTION), 1);
    let state = stand.host.state.lock().unwrap();
    assert!(state.facts.contains(&"I work on the shop.".to_string()));
    assert!(!state.facts.contains(&"Not this one.".to_string()));
}

#[test]
fn a_history_that_proposes_no_kind_adds_no_kind_whatever_the_model_names() {
    let short = "I like short answers.";
    let guesses = [
        seen(short, "work on the shop", None),
        seen(short, "work on the blog", None),
    ];
    let profile = json!({
        "statements": ["I work on the shop."],
        "kinds": [
            { "name": "repository", "description": "", "patterns": [id_of(short)] },
            { "name": "pull_request", "description": "", "patterns": [] },
        ],
    });
    let stand = Stand::new(&guesses, &profile);

    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");

    let state = stand.host.state.lock().unwrap();
    assert!(state.added.is_empty(), "{:?}", state.added);
    assert!(!state.events.iter().any(|e| e == "schema changed"));
    assert_eq!(state.kinds, DEFAULT_KINDS);
    assert!(state.facts.contains(&short.to_string()));
}

#[test]
fn a_host_that_cannot_erase_stops_the_read_before_anything_is_written() {
    let stand = Stand::new(&[], &json!({ "statements": [], "kinds": [] }));
    // Nothing listens: the host is gone.
    stand.job_link_to_nothing();
    let failed = stand.read();
    assert_eq!(failed["state"], "failed", "{failed}");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("could not be wiped"),
        "{failed}"
    );
    assert!(stand.model.asked.lock().unwrap().is_empty());
}

#[test]
fn a_first_read_started_again_by_a_new_worker_waits_for_the_host_to_be_up() {
    let stand = Stand::new(&[], &json!({ "statements": [], "kinds": [] }));
    // The worker before this one was stopped in the middle of the first read.
    let state = json!({
        "step": "reading_and_building",
        "request": { "days": 30, "full": false },
    });
    std::fs::write(
        stand
            .rig
            .data
            .join(construct_agent::dashboard_setup::STATE_FILE),
        state.to_string(),
    )
    .unwrap();
    // The host of a worker that has just started is not up yet.
    stand.rig.link.clear();
    let job = stand.rig.open_job(None).with_notes(stand.model.clone());
    assert!(job.resume());
    thread::sleep(std::time::Duration::from_millis(700));
    let going = job.status();
    assert_eq!(going["state"], "writing_files", "{going}");

    stand.rig.link.set(stand.host.connection());
    let mut last = Value::Null;
    wait_for("the end of the read", || {
        last = job.status();
        last["state"] == "done" || last["state"] == "failed"
    });
    assert_eq!(last["state"], "done", "{last}");
}

#[test]
fn the_status_says_that_the_profile_is_not_whole_from_the_wipe_until_a_read_has_built_it_again() {
    let stand = patterns_stand();
    assert!(stand.job.status().get("memory").is_none());
    // The profile is wiped and the sessions are read, and then the session cannot be reached.
    let model = stand.rig.settings.model();
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    use_provider(&stand.rig.settings, closed);
    let failed = stand.read();
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(failed["memory"], "incomplete", "{failed}");
    // The next worker still knows.
    let next = stand.rig.open_job(None);
    assert_eq!(next.status()["memory"], "incomplete");

    let address = model.base_url.trim_start_matches("http://");
    let address = address.split('/').next().unwrap().parse().unwrap();
    use_provider(&stand.rig.settings, address);
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    assert!(done.get("memory").is_none(), "{done}");
}

#[test]
fn a_host_that_cannot_be_asked_to_erase_leaves_the_profile_whole() {
    let stand = Stand::new(&[], &json!({ "statements": [], "kinds": [] }));
    stand.job_link_to_nothing();
    let failed = stand.read();
    assert_eq!(failed["state"], "failed", "{failed}");
    assert!(failed.get("memory").is_none(), "{failed}");
}

const RULE: &str = "I keep my code in git repositories.";
const REVIEW: &str = "I review changes before they are merged.";
const TEA: &str = "I drink tea while I read.";

/// A stand whose first read finds two patterns (`RULE` and `REVIEW`) and one guess seen once (`TEA`).
fn patterns_stand() -> Stand {
    let guesses = [
        seen(RULE, "work on the shop", None),
        seen(RULE, "work on the blog", None),
        seen(REVIEW, "work on the shop", None),
        seen(REVIEW, "work on the lab", None),
        seen(TEA, "work on the lab", None),
    ];
    Stand::new(&guesses, &json!({ "statements": [], "kinds": [] }))
}

/// Makes the host one that nobody has written to: no profile, and the schema it starts with.
fn never_written(stand: &Stand) {
    let mut state = stand.host.state.lock().unwrap();
    state.facts.clear();
    state.kinds = DEFAULT_KINDS.iter().map(ToString::to_string).collect();
    state.version = None;
    state.schema_version = 0;
}

#[test]
fn a_first_read_does_not_wait_for_an_erasure_when_there_is_no_profile() {
    let stand = patterns_stand();
    never_written(&stand);
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["read"]["full"], true, "{done}");
    assert!(done.get("memory").is_none(), "{done}");
    assert_eq!(erasures(&stand), 0);
    let state = stand.host.state.lock().unwrap();
    assert!(state.personalization);
    assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
}

#[test]
fn a_first_read_that_fails_without_a_wipe_does_not_say_that_memory_was_emptied() {
    let stand = patterns_stand();
    never_written(&stand);
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    use_provider(&stand.rig.settings, closed);
    let failed = stand.read();
    assert_eq!(failed["state"], "failed", "{failed}");
    assert!(failed.get("memory").is_none(), "{failed}");
}

/// A host that is not known to be without a profile is erased, as before every full read.
fn is_wiped(change: impl FnOnce(&Stand)) {
    let stand = patterns_stand();
    never_written(&stand);
    change(&stand);
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(erasures(&stand), 1);
}

#[test]
fn a_profile_that_lost_its_last_fact_is_still_wiped() {
    // The host keeps what it waits to hear again with the profile, though it lists no fact.
    is_wiped(|stand| stand.host.state.lock().unwrap().version = Some(3));
}

#[test]
fn a_schema_that_was_changed_is_wiped_though_there_is_no_profile() {
    is_wiped(|stand| stand.host.state.lock().unwrap().schema_version = 1);
}

#[test]
fn a_host_that_does_not_say_whether_it_holds_a_profile_is_wiped() {
    is_wiped(|stand| stand.host.state.lock().unwrap().facts_unreadable = true);
}

#[test]
fn a_host_that_was_sent_something_is_wiped_as_it_may_still_be_writing_it() {
    is_wiped(|stand| {
        let manager = Manager::open_with(
            &stand.base.join("other"),
            stand.rig.settings.clone(),
            stand.rig.link.clone(),
            timing(),
        )
        .unwrap();
        let said = manager.remember(&["I drink water.".into()], &|| true);
        assert_eq!(said.error, None);
        // The host has not written it yet.
        never_written(stand);
    });
}

#[test]
fn a_read_after_the_full_one_takes_only_the_new_sessions_and_replaces_the_fact_of_a_pattern_it_wrote_again()
 {
    let stand = patterns_stand();
    let first = stand.read();
    assert_eq!(first["state"], "done", "{first}");
    assert_eq!(first["read"]["full"], true, "{first}");
    assert_eq!(first["read"]["new_sessions"], 3, "{first}");
    assert_eq!(first["read"]["patterns_written"], 2, "{first}");
    let kept = stand.kept().unwrap();
    {
        let state = stand.host.state.lock().unwrap();
        assert!(state.facts.contains(&RULE.to_string()));
        assert!(state.facts.contains(&REVIEW.to_string()));
        assert!(!state.facts.contains(&TEA.to_string()));
    }

    // A read with no new session asks nothing and changes no fact of a pattern.
    let asked = stand.model.asked.lock().unwrap().len();
    let patterns_held = |stand: &Stand| {
        let state = stand.host.state.lock().unwrap();
        let changes = state
            .events
            .iter()
            .filter(|e| *e == "replaced" || *e == "removed")
            .count();
        let facts: Vec<String> = state
            .facts
            .iter()
            .filter(|f| [RULE, REVIEW, TEA].contains(&f.as_str()))
            .cloned()
            .collect();
        (changes, facts)
    };
    let held = patterns_held(&stand);
    let idle = stand.read();
    assert_eq!(idle["state"], "done", "{idle}");
    assert_eq!(idle["read"]["full"], false, "{idle}");
    assert_eq!(idle["read"]["new_sessions"], 0, "{idle}");
    assert_eq!(stand.model.asked.lock().unwrap().len(), asked);
    assert_eq!(patterns_held(&stand), held);
    assert_eq!(stand.kept().unwrap(), kept);

    // A new session in the lab holds the second guess of the tea, and one more of the review,
    // which the call writes again in new words.
    stand.new_session("labsess-02");
    let rewritten = "I review every change before it is merged.";
    stand
        .model
        .sentences
        .lock()
        .unwrap()
        .insert(REVIEW.into(), rewritten.into());
    let notes = stand.model.calls(session_notes::BOTH_INSTRUCTION);
    let patterns = stand.model.calls(pattern_calls::GROUP_INSTRUCTION);
    let second = stand.read();
    assert_eq!(second["state"], "done", "{second}");
    assert_eq!(second["read"]["new_sessions"], 1, "{second}");
    assert_eq!(second["read"]["patterns_written"], 2, "{second}");
    assert!(second["facts"].get("error").is_none(), "{second}");
    // One session was read, not the four.
    assert_eq!(
        stand.model.calls(session_notes::BOTH_INSTRUCTION),
        notes + 1
    );
    // Both patterns are written by one call.
    assert_eq!(
        stand.model.calls(pattern_calls::GROUP_INSTRUCTION),
        patterns + 1
    );
    let state = stand.host.state.lock().unwrap();
    // The profile was not wiped again, and the fact of the review is the new sentence, once.
    assert_eq!(
        state
            .events
            .iter()
            .filter(|e| *e == "erasure requested")
            .count(),
        1
    );
    assert_eq!(state.events.iter().filter(|e| *e == "replaced").count(), 1);
    assert!(!state.facts.contains(&REVIEW.to_string()));
    assert_eq!(state.facts.iter().filter(|f| *f == rewritten).count(), 1);
    // The rule was not touched, and the tea is a pattern now: a fact, once.
    assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
    assert_eq!(state.facts.iter().filter(|f| *f == TEA).count(), 1);
    assert_ne!(stand.kept().unwrap(), kept);
}

#[test]
fn a_pattern_written_again_is_kept_as_a_fact_when_the_profile_no_longer_holds_the_old_one() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    // The person deleted the fact of the review by hand: the route has nothing to replace.
    stand
        .host
        .state
        .lock()
        .unwrap()
        .facts
        .retain(|fact| fact != REVIEW);
    let rewritten = "I review every change before it is merged.";
    stand
        .model
        .sentences
        .lock()
        .unwrap()
        .insert(REVIEW.into(), rewritten.into());
    stand.new_session("labsess-02");
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    assert!(done["facts"].get("error").is_none(), "{done}");
    let state = stand.host.state.lock().unwrap();
    assert!(!state.events.iter().any(|e| e == "replaced"));
    assert_eq!(state.facts.iter().filter(|f| *f == rewritten).count(), 1);
    assert!(!state.facts.contains(&REVIEW.to_string()));
    // The read is kept: the next one starts from it.
    assert!(stand.kept().is_some());
}

#[test]
fn a_pattern_that_no_longer_holds_is_removed_from_the_profile() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    // One more session says the rule is broken.
    *stand.model.guesses.lock().unwrap() = json!({
        "answers": [{
            "guess": id_of(RULE),
            "verdict": "broken",
            "quote": "work on the lab, once more",
            "session": "",
        }],
        "new": [],
    })
    .to_string();
    stand.new_session("labsess-02");
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    let host = stand.host.state.lock().unwrap();
    assert_eq!(host.events.iter().filter(|e| *e == "removed").count(), 1);
    assert!(!host.facts.contains(&RULE.to_string()));
    assert!(host.facts.contains(&REVIEW.to_string()));
}

#[test]
fn a_read_that_is_not_done_leaves_the_state_of_the_read_before_it() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    let kept = stand.kept().unwrap();
    stand.new_session("labsess-02");
    // The setup session of the run cannot be reached: the run is `failed` after the sessions
    // were read, and the read must not have been kept.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    use_provider(&stand.rig.settings, closed);
    let failed = stand.read();
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(stand.kept().unwrap(), kept);
}

#[test]
fn a_full_read_asked_for_wipes_the_profile_and_reads_every_session_again() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    let again = stand.read_as(r#"{"full": true}"#);
    assert_eq!(again["state"], "done", "{again}");
    assert_eq!(again["read"]["full"], true, "{again}");
    assert_eq!(again["read"]["new_sessions"], 3, "{again}");
    let state = stand.host.state.lock().unwrap();
    assert_eq!(
        state
            .events
            .iter()
            .filter(|e| *e == "erasure requested")
            .count(),
        2
    );
    // The patterns are in the profile once: it was wiped before they were written again.
    assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
}

#[test]
fn a_full_read_without_facts_reads_every_session_again() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    assert!(stand.kept().is_some());
    // The job of an agent that has no route to the facts: nothing to wipe, but a full read is
    // still a read of every session, not of the new ones.
    let rig = &stand.rig;
    let job = SetupJob::open(
        rig.settings.clone(),
        rig.chat.clone(),
        Arc::clone(&rig.workspace),
        &rig.data,
    )
    .with_notes(stand.model.clone());
    let started: Value = serde_json::from_str(&job.start(r#"{"full": true}"#)).unwrap();
    assert!(started.get("error").is_none(), "{started}");
    let mut last = Value::Null;
    wait_for("the end of the read", || {
        last = job.status();
        last["state"] == "done" || last["state"] == "failed"
    });
    assert_eq!(last["state"], "done", "{last}");
    assert_eq!(last["read"]["full"], true, "{last}");
    assert_eq!(last["read"]["new_sessions"], 3, "{last}");
}

/// How many facts the status of a run says wait for a later run.
fn waiting(status: &Value) -> u64 {
    status["facts"]["waiting"].as_u64().unwrap()
}

/// A read of the stand while its host times out on every fact; how many facts wait after it. The
/// session of the stand also finds trackers and repositories, which are facts of the same read.
fn read_that_times_out(stand: &Stand) -> u64 {
    time_out(stand);
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    let waiting = waiting(&done);
    assert!(waiting >= 2, "{done}");
    waiting
}

/// The file of the facts that wait, in the data directory.
fn waiting_file(stand: &Stand) -> std::path::PathBuf {
    stand.rig.data.join("setup-facts-waiting.json")
}

/// A host whose model runs out of time on every fact it is sent.
fn time_out(stand: &Stand) {
    stand.host.state.lock().unwrap().timeout_on = Some("I ".into());
}

fn take_again(stand: &Stand) {
    stand.host.state.lock().unwrap().timeout_on = None;
}

fn erasures(stand: &Stand) -> usize {
    let state = stand.host.state.lock().unwrap();
    state
        .events
        .iter()
        .filter(|e| *e == "erasure requested")
        .count()
}

#[test]
fn a_full_read_whose_facts_time_out_keeps_the_read_and_the_next_run_sends_them_without_the_model() {
    let stand = patterns_stand();
    time_out(&stand);
    let first = stand.read();
    assert_eq!(first["state"], "done", "{first}");
    assert_eq!(first["read"]["full"], true, "{first}");
    assert_eq!(first["facts"]["stored"], 0, "{first}");
    assert!(
        first["facts"]["error"]
            .as_str()
            .unwrap()
            .contains("timeout"),
        "{first}"
    );
    let waited = waiting(&first);
    assert!(waited >= 2, "{first}");
    // The read stays, and the host has stored nothing.
    let kept = stand.kept().unwrap();
    assert!(waiting_file(&stand).exists());
    {
        let state = stand.host.state.lock().unwrap();
        assert!(!state.facts.contains(&RULE.to_string()));
        assert!(!state.facts.contains(&REVIEW.to_string()));
    }

    take_again(&stand);
    let asked = stand.model.asked.lock().unwrap().len();
    let next = stand.read();
    assert_eq!(next["state"], "done", "{next}");
    assert_eq!(next["read"]["full"], false, "{next}");
    assert_eq!(next["read"]["new_sessions"], 0, "{next}");
    // No call of the model: the facts that waited are all that is sent.
    assert_eq!(stand.model.asked.lock().unwrap().len(), asked);
    assert_eq!(next["facts"]["stored"], waited, "{next}");
    assert!(next["facts"].get("error").is_none(), "{next}");
    assert_eq!(waiting(&next), 0, "{next}");
    assert!(!waiting_file(&stand).exists());
    assert_eq!(stand.kept().unwrap(), kept);
    // The profile was not wiped again, and each fact is there once.
    assert_eq!(erasures(&stand), 1);
    {
        let state = stand.host.state.lock().unwrap();
        assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
        assert_eq!(state.facts.iter().filter(|f| *f == REVIEW).count(), 1);
    }

    // Nothing waits any more: a run after it does not send the patterns again.
    let idle = stand.read();
    assert_eq!(idle["state"], "done", "{idle}");
    assert_eq!(waiting(&idle), 0, "{idle}");
    let state = stand.host.state.lock().unwrap();
    assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
    assert_eq!(state.facts.iter().filter(|f| *f == REVIEW).count(), 1);
}

#[test]
fn a_fact_the_host_did_not_take_waits_and_the_ones_it_took_are_not_sent_again() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    let kept = stand.kept().unwrap();
    // The review is written again, and the tea is a pattern now. The host takes the correction of
    // the review and runs out of time on the tea.
    let rewritten = "I review every change before it is merged.";
    stand
        .model
        .sentences
        .lock()
        .unwrap()
        .insert(REVIEW.into(), rewritten.into());
    stand.new_session("labsess-02");
    stand.host.state.lock().unwrap().timeout_on = Some(TEA.into());
    let second = stand.read();
    assert_eq!(second["state"], "done", "{second}");
    assert!(
        second["facts"]["error"]
            .as_str()
            .unwrap()
            .contains("timeout"),
        "{second}"
    );
    assert!(waiting(&second) >= 1, "{second}");
    assert_ne!(stand.kept().unwrap(), kept);
    {
        let state = stand.host.state.lock().unwrap();
        assert_eq!(state.events.iter().filter(|e| *e == "replaced").count(), 1);
        assert!(!state.facts.contains(&TEA.to_string()));
    }

    take_again(&stand);
    let asked = stand.model.asked.lock().unwrap().len();
    let third = stand.read();
    assert_eq!(third["state"], "done", "{third}");
    assert_eq!(third["read"]["new_sessions"], 0, "{third}");
    assert_eq!(stand.model.asked.lock().unwrap().len(), asked);
    assert!(third["facts"]["stored"].as_u64().unwrap() >= 1, "{third}");
    assert!(third["facts"].get("error").is_none(), "{third}");
    assert_eq!(waiting(&third), 0, "{third}");
    let state = stand.host.state.lock().unwrap();
    // The correction the host took went once; the tea is a fact, once.
    assert_eq!(state.events.iter().filter(|e| *e == "replaced").count(), 1);
    assert_eq!(
        state
            .messages
            .iter()
            .filter(|m| m.starts_with("Correction"))
            .count(),
        1
    );
    assert!(!state.facts.contains(&REVIEW.to_string()));
    assert_eq!(state.facts.iter().filter(|f| *f == rewritten).count(), 1);
    assert_eq!(state.facts.iter().filter(|f| *f == TEA).count(), 1);
    assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
}

/// The messages the host got that are corrections.
fn corrections(stand: &Stand) -> usize {
    let state = stand.host.state.lock().unwrap();
    state
        .messages
        .iter()
        .filter(|m| m.starts_with("Correction"))
        .count()
}

#[test]
fn a_correction_the_host_refuses_for_itself_is_dropped_and_the_facts_behind_it_are_sent() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    let kept = stand.kept().unwrap();
    // The review is written again, and the tea is a pattern now. The host refuses the correction
    // of the review, which is the first message of the run.
    let rewritten = "I review every change before it is merged.";
    stand
        .model
        .sentences
        .lock()
        .unwrap()
        .insert(REVIEW.into(), rewritten.into());
    stand.new_session("labsess-02");
    stand.host.state.lock().unwrap().refuse_next = 1;
    let second = stand.read();
    assert_eq!(second["state"], "done", "{second}");
    assert_eq!(corrections(&stand), 1);
    // The tea behind the refused correction is sent, and nothing waits.
    assert!(second["facts"]["stored"].as_u64().unwrap() >= 1, "{second}");
    assert_eq!(waiting(&second), 0, "{second}");
    let error = second["facts"]["error"].as_str().unwrap();
    assert!(error.contains("refused 1 of the facts"), "{second}");
    assert!(!waiting_file(&stand).exists());
    // The read stays: the refusal is no reason to read everything again.
    assert_ne!(stand.kept().unwrap(), kept);
    {
        let state = stand.host.state.lock().unwrap();
        assert_eq!(state.facts.iter().filter(|f| *f == TEA).count(), 1);
        assert!(!state.facts.contains(&rewritten.to_string()));
    }

    // The next run does not send the refused correction again.
    let third = stand.read();
    assert_eq!(third["state"], "done", "{third}");
    assert_eq!(third["read"]["full"], false, "{third}");
    assert_eq!(third["read"]["new_sessions"], 0, "{third}");
    assert_eq!(corrections(&stand), 1);
    assert_eq!(waiting(&third), 0, "{third}");
    assert!(third["facts"].get("error").is_none(), "{third}");
}

#[test]
fn a_statement_the_host_refuses_for_itself_does_not_hold_back_the_ones_behind_it() {
    let stand = patterns_stand();
    // Two patterns, each too long to share a message with the other.
    let long = |tag: &str| format!("{tag} {}", "and so on ".repeat(30));
    {
        let mut sentences = stand.model.sentences.lock().unwrap();
        sentences.insert(RULE.into(), long("I keep my code in git repositories"));
        sentences.insert(
            REVIEW.into(),
            long("I review changes before they are merged"),
        );
    }
    // The host refuses the first message of the full read, which holds what the findings say.
    stand.host.state.lock().unwrap().refuse_next = 1;
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["read"]["full"], true, "{done}");
    {
        let state = stand.host.state.lock().unwrap();
        // The refused message, then at least one for each pattern.
        assert!(state.messages.len() >= 3, "{:?}", state.messages);
        for tag in ["I keep my code in git", "I review changes before"] {
            let held = state.facts.iter().filter(|f| f.starts_with(tag)).count();
            assert_eq!(held, 1, "{tag}: {:?}", state.facts);
        }
    }
    assert!(done["facts"]["stored"].as_u64().unwrap() >= 2, "{done}");
    assert_eq!(waiting(&done), 0, "{done}");
    assert!(
        done["facts"]["error"]
            .as_str()
            .unwrap()
            .contains("were dropped"),
        "{done}"
    );
    assert!(!waiting_file(&stand).exists());
    // The read stays, and the next run does not send the patterns again.
    let next = stand.read();
    assert_eq!(next["read"]["full"], false, "{next}");
    assert_eq!(next["read"]["new_sessions"], 0, "{next}");
    assert_eq!(waiting(&next), 0, "{next}");
    let state = stand.host.state.lock().unwrap();
    for tag in ["I keep my code in git", "I review changes before"] {
        assert_eq!(state.facts.iter().filter(|f| f.starts_with(tag)).count(), 1);
    }
}

#[test]
fn a_pattern_written_again_while_its_fact_waits_is_changed_where_it_waits() {
    let stand = patterns_stand();
    let waited = read_that_times_out(&stand);
    // The host is still out of time when the review is written again and the tea is a pattern.
    let rewritten = "I review every change before it is merged.";
    stand
        .model
        .sentences
        .lock()
        .unwrap()
        .insert(REVIEW.into(), rewritten.into());
    stand.new_session("labsess-02");
    let second = stand.read();
    assert_eq!(second["state"], "done", "{second}");
    // The review waits as it was written last, and the tea waits too.
    assert_eq!(waiting(&second), waited + 1, "{second}");

    take_again(&stand);
    let third = stand.read();
    assert_eq!(third["read"]["new_sessions"], 0, "{third}");
    assert_eq!(waiting(&third), 0, "{third}");
    let state = stand.host.state.lock().unwrap();
    // The host never held the first sentence of the review: it gets the last one, and no change.
    assert!(!state.facts.contains(&REVIEW.to_string()));
    assert_eq!(state.facts.iter().filter(|f| *f == rewritten).count(), 1);
    assert_eq!(state.facts.iter().filter(|f| *f == TEA).count(), 1);
    assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
    assert!(
        !state
            .events
            .iter()
            .any(|e| e == "replaced" || e == "removed")
    );
}

#[test]
fn a_host_that_refuses_the_facts_keeps_the_read_and_gets_them_when_it_takes_them() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    let kept = stand.kept().unwrap();
    stand.new_session("labsess-02");
    // Personalization is off in the host: it refuses every fact.
    stand.host.state.lock().unwrap().personalization = false;
    let done = stand.read();
    assert_eq!(done["state"], "done", "{done}");
    assert!(done["facts"]["error"].is_string(), "{done}");
    assert!(waiting(&done) >= 1, "{done}");
    assert_ne!(stand.kept().unwrap(), kept);
    // The host takes facts again: the next read is not a full one, and sends the tea.
    stand.host.state.lock().unwrap().personalization = true;
    let next = stand.read();
    assert_eq!(next["read"]["full"], false, "{next}");
    assert_eq!(next["read"]["new_sessions"], 0, "{next}");
    assert!(next["facts"]["stored"].as_u64().unwrap() >= 1, "{next}");
    assert_eq!(waiting(&next), 0, "{next}");
    let state = stand.host.state.lock().unwrap();
    assert_eq!(state.facts.iter().filter(|f| *f == TEA).count(), 1);
    assert_eq!(
        state
            .events
            .iter()
            .filter(|e| *e == "erasure requested")
            .count(),
        1
    );
}

#[test]
fn the_facts_that_wait_stay_in_the_status_of_a_run_that_fails_before_it_sends_them() {
    let stand = patterns_stand();
    let waited = read_that_times_out(&stand);
    let kept = stand.kept().unwrap();
    // The setup session of the next run cannot be reached.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    use_provider(&stand.rig.settings, closed);
    let failed = stand.read();
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(waiting(&failed), waited, "{failed}");
    assert!(
        failed["facts"]["error"]
            .as_str()
            .unwrap()
            .contains("timeout"),
        "{failed}"
    );
    assert!(waiting_file(&stand).exists());
    assert_eq!(stand.kept().unwrap(), kept);
}

#[test]
fn a_full_read_drops_the_facts_that_wait_and_builds_the_profile_from_what_it_finds() {
    let stand = patterns_stand();
    read_that_times_out(&stand);
    take_again(&stand);
    let again = stand.read_as(r#"{"full": true}"#);
    assert_eq!(again["state"], "done", "{again}");
    assert_eq!(again["read"]["full"], true, "{again}");
    assert_eq!(again["read"]["new_sessions"], 3, "{again}");
    assert_eq!(waiting(&again), 0, "{again}");
    assert!(!waiting_file(&stand).exists());
    assert_eq!(erasures(&stand), 2);
    let state = stand.host.state.lock().unwrap();
    assert_eq!(state.facts.iter().filter(|f| *f == RULE).count(), 1);
    assert_eq!(state.facts.iter().filter(|f| *f == REVIEW).count(), 1);
}

#[test]
fn an_erase_removes_the_state_of_the_read() {
    let stand = patterns_stand();
    assert_eq!(stand.read()["state"], "done");
    assert!(stand.kept().is_some());
    stand.job.erase().unwrap();
    assert!(stand.kept().is_none());
}

#[test]
fn an_erase_removes_the_facts_that_wait() {
    let stand = patterns_stand();
    read_that_times_out(&stand);
    assert!(waiting_file(&stand).exists());
    stand.job.erase().unwrap();
    assert!(!waiting_file(&stand).exists());
    assert!(stand.kept().is_none());
    assert!(stand.job.status().get("facts").is_none());
}
