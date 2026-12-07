//! A suggestion whose run is going stays in the lists: in progress while the run goes and done
//! when it ends, whatever the finder reads meanwhile (the run's own work usually shows the request
//! answered or done). The run is an in-memory agent that goes on until it is let end.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

mod suggest_support;

use async_trait::async_trait;
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::progress::Progress;
use construct_agent::suggest::run::{Agent, Context, Report};
use construct_agent::suggest::store::{RunStatus, State, Suggestions};
use construct_agent::suggest::{Config, Suggester};
use serde_json::{Value, json};
use suggest_support::{NAME, name_the_person, show_held};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The person's "now" in every test, as in the other suggest tests.
const NOW: &str = "2026-12-06T23:00:00+02:00";

fn ago(minutes: i64) -> String {
    (OffsetDateTime::parse(NOW, &Rfc3339).unwrap() - time::Duration::minutes(minutes))
        .format(&Rfc3339)
        .unwrap()
}

fn turn(session: &str, minutes_ago: i64, text: &str) -> Turn {
    Turn {
        tool: "claude-code".into(),
        session: session.into(),
        time: ago(minutes_ago),
        folder: "/w".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: text.into(),
        tools: Vec::new(),
    }
}

/// The scripted answerer of the finder: the answers in order, then nothing found.
#[derive(Default)]
struct Finder {
    says: Mutex<Vec<Value>>,
}

#[async_trait]
impl Ask for Finder {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
        let mut says = self.says.lock().unwrap();
        Answer::Text(if says.is_empty() {
            json!({}).to_string()
        } else {
            says.remove(0).to_string()
        })
    }
}

/// An agent that works until it is let end, or stopped.
struct Gate {
    started: Notify,
    release: Notify,
}

#[async_trait]
impl Agent for Gate {
    fn tool(&self) -> &'static str {
        "codex"
    }
    fn new_session(&self) -> String {
        "gate-1".into()
    }
    async fn start(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        stop: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        self.started.notify_one();
        tokio::select! {
            () = self.release.notified() => Ok("Fixed the export".into()),
            () = stop.cancelled() => Err("Stopped".into()),
        }
    }
    async fn resume(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        Ok("again".into())
    }
}

impl Gate {
    fn new() -> Self {
        Self {
            started: Notify::new(),
            release: Notify::new(),
        }
    }
}

struct Rig {
    root: PathBuf,
    finder: Arc<Finder>,
    suggest: Suggester,
    id: String,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Rig {
    /// A request of Anna that is open, found in a session of the person.
    async fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "cb-suggest-listed-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).unwrap();
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let finder = Arc::new(Finder::default());
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings,
            finder.clone(),
            Config::default(),
        );
        suggest.set_clock(Arc::new(|| {
            chrono::DateTime::parse_from_rfc3339(NOW).unwrap()
        }));
        name_the_person(&suggest);
        suggest.offer(&turn(
            "s1",
            30,
            "Anna: please fix the export, the CSV is empty",
        ));
        finder.says.lock().unwrap().push(json!({ "suggestions": [{
            "record": 0, "kind": "request", "from": "Anna", "to": NAME,
            "what": "Fix the export, the CSV is empty",
            "quote": "please fix the export",
            "line": "I would fix the export.",
            "options": [
                { "id": "do_it", "does": "Fixes the export." },
                { "id": "add_item", "does": "Adds it to your list." },
            ],
        }] }));
        suggest.pass().await;
        show_held(&suggest);
        let id = suggest.store().open_ones()[0].id.clone();
        Self {
            root,
            finder,
            suggest,
            id,
        }
    }

    fn context(&self) -> Context {
        Context {
            generic: Some(self.root.join("home")),
            ..Context::default()
        }
    }

    /// The finder reads a later record in another session and says `verdict` on the request.
    async fn finder_says(&self, verdict: &str, session: &str, minutes_ago: i64) -> usize {
        self.suggest.offer(&turn(
            session,
            minutes_ago,
            "I answered Anna: the export is fixed",
        ));
        self.finder
            .says
            .lock()
            .unwrap()
            .push(json!({ "done": [{ "id": self.id, "by": 0, "verdict": verdict }] }));
        self.suggest.pass().await.closed
    }

    /// The suggestion as the page's list shows it: its state and the status of its run.
    fn listed(&self) -> Vec<(String, Option<String>)> {
        let all: Value = serde_json::from_str(&self.suggest.all_line()).unwrap();
        all["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["state"].as_str().unwrap().to_owned(),
                    s["run"]["status"].as_str().map(str::to_owned),
                )
            })
            .collect()
    }
}

fn listed(state: &str, run: Option<&str>) -> Vec<(String, Option<String>)> {
    vec![(state.to_owned(), run.map(str::to_owned))]
}

#[tokio::test]
async fn a_verdict_of_the_finder_meanwhile_keeps_a_running_suggestion_in_progress_and_it_ends_as_done()
 {
    for word in ["done", "not_relevant"] {
        let rig = Rig::new().await;
        let (gate, context) = (Gate::new(), rig.context());
        let running = rig.suggest.run_option(&rig.id, "do_it", &context, &gate);
        let meanwhile = async {
            gate.started.notified().await;
            assert_eq!(rig.listed(), listed("open", Some("running")));
            // The run replied in the same chat: a later record shows the request answered.
            assert_eq!(rig.finder_says(word, "s2", 5).await, 0, "{word}");
            assert_eq!(rig.listed(), listed("open", Some("running")), "{word}");
            assert_eq!(rig.suggest.store().open_ones().len(), 1, "{word}");
            gate.release.notify_one();
        };
        let (run, ()) = tokio::join!(running, meanwhile);
        assert_eq!(run.unwrap().status, RunStatus::Done);
        // The run ended: it is listed, open with a finished run (the page groups it as done).
        assert_eq!(rig.listed(), listed("open", Some("done")), "{word}");
        // A later verdict closes it as the run left it: done by Construct, and listed so.
        assert_eq!(rig.finder_says(word, "s3", 1).await, 1, "{word}");
        assert_eq!(rig.listed(), listed("closed", Some("done")), "{word}");
        assert_eq!(rig.suggest.store().all()[0].state, State::Closed);
        assert!(rig.suggest.store().open_ones().is_empty());
    }
}

#[tokio::test]
async fn a_failed_run_is_open_again_and_a_later_verdict_closes_it_out_of_sight() {
    let rig = Rig::new().await;
    let (gate, context) = (Gate::new(), rig.context());
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &gate);
    let meanwhile = async {
        gate.started.notified().await;
        assert_eq!(rig.finder_says("done", "s2", 5).await, 0);
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (run, ()) = tokio::join!(running, meanwhile);
    assert_eq!(run.unwrap().status, RunStatus::Failed);
    assert_eq!(rig.listed(), listed("open", Some("failed")));
    // Nothing was done by the run: the verdict puts it in no list.
    assert_eq!(rig.finder_says("done", "s3", 1).await, 1);
    assert_eq!(rig.listed(), Vec::new());
    assert_eq!(rig.suggest.store().all()[0].state, State::Irrelevant);
}

#[tokio::test]
async fn the_persons_own_close_or_dismiss_still_ends_a_running_suggestion_and_its_run() {
    for (state, kept) in [
        (State::Closed, State::Irrelevant),
        (State::Dismissed, State::Dismissed),
    ] {
        let rig = Rig::new().await;
        let (gate, context) = (Gate::new(), rig.context());
        let running = rig.suggest.run_option(&rig.id, "do_it", &context, &gate);
        let meanwhile = async {
            gate.started.notified().await;
            let line = rig.suggest.settle_line(&rig.id, state);
            assert!(line.contains("\"suggestion\""), "{line}");
        };
        let (run, ()) = tokio::join!(running, meanwhile);
        let run = run.unwrap();
        assert_eq!(
            (run.status, run.message.as_str()),
            (RunStatus::Failed, "Stopped")
        );
        assert_eq!(rig.suggest.store().all()[0].state, kept);
        assert_eq!(rig.listed(), Vec::new());
    }
}

#[tokio::test]
async fn a_file_with_a_suggestion_closed_while_its_run_went_lists_it_as_done() {
    let rig = Rig::new().await;
    let (gate, context) = (Gate::new(), rig.context());
    gate.release.notify_one();
    rig.suggest
        .run_option(&rig.id, "do_it", &context, &gate)
        .await
        .unwrap();
    // The file of the person: the run finished, and the state is out of sight.
    let file = rig.root.join("data/suggestions.json");
    let mut list: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(list[0]["state"], "open");
    assert_eq!(list[0]["run"]["status"], "done");
    list[0]["state"] = json!("irrelevant");
    // Two more: its run was going when the agent stopped, and the person dismissed it.
    let mut cut = list[0].clone();
    cut["id"] = json!("cut");
    cut["run"]["status"] = json!("running");
    let mut dismissed = list[0].clone();
    dismissed["id"] = json!("dismissed");
    dismissed["state"] = json!("dismissed");
    list.as_array_mut().unwrap().extend([cut, dismissed]);
    std::fs::write(&file, serde_json::to_vec(&list).unwrap()).unwrap();

    let reopened = Suggester::new(
        Suggestions::open(&rig.root.join("data")),
        Settings::open(&rig.root.join("config")).unwrap(),
        Arc::new(Finder::default()),
        Config::default(),
    );
    let states: Vec<_> = reopened
        .store()
        .all()
        .iter()
        .map(|s| (s.id.clone(), s.state, s.run.as_ref().unwrap().status))
        .collect();
    assert_eq!(
        states,
        [
            (rig.id.clone(), State::Closed, RunStatus::Done),
            ("cut".to_owned(), State::Irrelevant, RunStatus::Failed),
            ("dismissed".to_owned(), State::Dismissed, RunStatus::Done),
        ]
    );
    let all: Value = serde_json::from_str(&reopened.all_line()).unwrap();
    let all = all["suggestions"].as_array().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0]["state"].as_str(), all[0]["run"]["status"].as_str()),
        (Some("closed"), Some("done"))
    );
}
