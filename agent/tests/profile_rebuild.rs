//! A full read wipes the profile and builds it again from the notes, the patterns and the rules.
//! The host of Construct is a small stateful stand-in on a local port (it erases in the
//! background, resets the schema, keeps facts, takes schema changes), the model is a fake
//! answerer that reads the call by its instruction, and the sessions are made up.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::net::TcpListener;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use async_trait::async_trait;
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::dashboard_setup::SetupJob;
use construct_agent::host::Connection;
use construct_agent::session_guesses::{self, id_of};
use construct_agent::{profile_build, session_notes};
use serde_json::{Value, json};

mod common;

use common::setup_rig::{Rig, dashboard, run_of};
use common::stand::wait_for;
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
    /// What the host saw, in order.
    events: Vec<String>,
    /// Fact lines refused because an erasure ran or personalization was off.
    refused: u32,
    /// The `add_node_kind` changes taken, by kind name.
    added: Vec<String>,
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

fn answer(shared: &Mutex<State>, request: &common::Request) -> (u16, String) {
    let mut state = shared.lock().unwrap();
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    let route = request
        .path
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
                    // The erasure ends: no fact, the default schema, personalization off.
                    state.facts.clear();
                    state.kinds = DEFAULT_KINDS.iter().map(ToString::to_string).collect();
                    state.personalization = false;
                    state.events.push("erased".into());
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
            (200, json!({ "subject_id": "s", "schema": { "nodes": nodes, "links": [] }, "version": 1 }).to_string())
        }
        ("PATCH", _, "schema") => {
            state.events.push("schema changed".into());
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
            let lines: Vec<String> = message.lines().map(str::to_owned).collect();
            state.events.push("facts".into());
            let added = lines.len();
            state.facts.extend(lines);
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

/// The model: it answers each of the three calls of a read by their instructions.
struct Model {
    guesses: String,
    profile: String,
    asked: Mutex<Vec<(String, String)>>,
}

#[async_trait]
impl Ask for Model {
    async fn ask(&self, system: &str, user: &str) -> Answer {
        self.asked
            .lock()
            .unwrap()
            .push((system.to_owned(), user.to_owned()));
        Answer::Text(if system == session_notes::INSTRUCTION {
            "notes on the sessions".into()
        } else if system == session_guesses::INSTRUCTION {
            self.guesses.clone()
        } else {
            assert_eq!(system, profile_build::INSTRUCTION);
            self.profile.clone()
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
            run_of(&dashboard(&[], &json!({}))),
            None,
            |_| {},
            |_| None,
            None,
        );
        let host = Host::start();
        rig.link.set(host.connection());
        let model = Arc::new(Model {
            guesses: json!({ "answers": [], "new": guesses }).to_string(),
            profile: profile.to_string(),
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
        });
    }

    /// Runs a full read to its end and returns the status.
    fn read(&self) -> Value {
        let started: Value = serde_json::from_str(&self.job.start("")).unwrap();
        assert!(started.get("error").is_none(), "{started}");
        let mut last = Value::Null;
        wait_for("the end of the read", || {
            last = self.job.status();
            last["state"] == "done" || last["state"] == "failed"
        });
        last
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
        "statements": ["I work in the repository shop.", review],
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
    assert!(state.facts.contains(&review.to_string()));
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
fn a_history_that_proposes_no_kind_adds_no_kind_whatever_the_model_names() {
    let short = "I like short answers.";
    let guesses = [
        seen(short, "work on the shop", None),
        seen(short, "work on the blog", None),
    ];
    let profile = json!({
        "statements": [short],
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
