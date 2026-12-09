//! The suggestions a paired phone reads and acts on, over the sync commands of the channel: a real
//! suggester over real files behind the agent's own source (`Live`) and the engine the phone talks
//! to, with an in-memory agent that works until it is let end.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

mod suggest_support;

use async_trait::async_trait;
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::chat::{Chat, Deadlines, Link};
use construct_agent::phone::live::Live;
use construct_agent::phone::sync::{Data, Engine, Zone};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::progress::Progress;
use construct_agent::suggest::run::{Agent, Report};
use construct_agent::suggest::store::{RunStatus, State, Suggestions};
use construct_agent::suggest::{Config, Runner, Suggester};
use serde_json::{Value, json};
use suggest_support::{NAME, name_the_person, show_held};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The words of the request, which no error and no log of the channel may hold.
const QUOTE: &str = "please fix the export";

/// The scripted answerer of the finder: one request that offers a run and Add as my item.
struct Finder;

#[async_trait]
impl Ask for Finder {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
        Answer::Text(
            json!({ "suggestions": [{
                "record": 0, "kind": "request", "from": "Anna", "to": NAME,
                "what": "Fix the export, the CSV is empty",
                "quote": QUOTE,
                "line": "I would fix the export.",
                "options": [
                    { "id": "do_it", "does": "Fixes the export." },
                    { "id": "add_item", "does": "Adds it to your list." },
                ],
            }] })
            .to_string(),
        )
    }
}

/// An agent that works until it is let end, or stopped.
struct Gate {
    release: Notify,
    started: AtomicBool,
    stopped: AtomicBool,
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
        self.started.store(true, Ordering::SeqCst);
        tokio::select! {
            () = self.release.notified() => Ok("Fixed the export".into()),
            () = stop.cancelled() => {
                self.stopped.store(true, Ordering::SeqCst);
                Err("Stopped".into())
            }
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

struct Rig {
    root: PathBuf,
    suggest: Suggester,
    gate: Arc<Gate>,
    engine: Arc<Engine>,
    id: String,
    /// What the computer says about an erasure: whether one runs, and how many have begun.
    erasing: Arc<AtomicBool>,
    erasures: Arc<AtomicU64>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Rig {
    /// A computer with one open request, and a phone's engine over it. `runs` says whether the
    /// suggester has a runner for the agent.
    async fn new(runs: bool) -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "cb-phone-suggestions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).unwrap();
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings.clone(),
            Arc::new(Finder),
            Config::default(),
        );
        name_the_person(&suggest);
        suggest.offer(&Turn {
            tool: "claude-code".into(),
            session: "s1".into(),
            time: OffsetDateTime::now_utc()
                .replace_nanosecond(0)
                .unwrap()
                .format(&Rfc3339)
                .unwrap(),
            folder: "/w".into(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: format!("Anna: {QUOTE}, the CSV is empty"),
            tools: Vec::new(),
        });
        suggest.pass().await;
        show_held(&suggest);
        let id = suggest.store().open_ones()[0].id.clone();
        let gate = Arc::new(Gate {
            release: Notify::new(),
            started: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
        });
        if runs {
            suggest.set_runner(Runner {
                handle: tokio::runtime::Handle::current(),
                agent: Arc::clone(&gate) as Arc<dyn Agent>,
                data_dir: root.join("data"),
                claude_dir: None,
                generic_folder: Some(root.join("home")),
            });
        }
        let chat = Chat::new(
            settings,
            &root.join("data"),
            tokio::runtime::Handle::current(),
            Deadlines::default(),
        )
        .unwrap();
        let live = Live {
            chat,
            link: Link::default(),
            dashboard: None,
            numbers: None,
            suggest: Some(suggest.clone()),
        };
        let erasing = Arc::new(AtomicBool::new(false));
        let erasures = Arc::new(AtomicU64::new(0));
        let engine = Engine::new(
            Arc::new(live) as Arc<dyn Data>,
            Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".into())),
        )
        .with_erasing(
            {
                let erasing = Arc::clone(&erasing);
                Arc::new(move || erasing.load(Ordering::SeqCst))
            },
            {
                let erasures = Arc::clone(&erasures);
                Arc::new(move || erasures.load(Ordering::SeqCst))
            },
        );
        Self {
            root,
            suggest,
            gate,
            engine: Arc::new(engine),
            id,
            erasing,
            erasures,
        }
    }

    /// The answer of the computer to one request of the phone. The engine blocks, as it does
    /// where the channel calls it.
    async fn ask(&self, request: Value) -> Value {
        let engine = Arc::clone(&self.engine);
        tokio::task::spawn_blocking(move || engine.answer(&request))
            .await
            .unwrap()
    }

    async fn settle(&self, state: &str) -> Value {
        self.ask(json!({"cmd": "sync-suggestion-settle", "id": self.id, "state": state}))
            .await
    }

    async fn run(&self, option: &str) -> Value {
        self.ask(json!({"cmd": "sync-suggestion-run", "id": self.id, "option": option}))
            .await
    }

    /// The items of `sync-suggestions`.
    async fn listed(&self) -> Vec<Value> {
        let page = self.ask(json!({"cmd": "sync-suggestions"})).await;
        assert_eq!(page["ok"], true, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// Waits until the run of the suggestion is `status`.
    async fn run_is(&self, status: RunStatus) {
        for _ in 0..200 {
            let run = self.suggest.store().get(&self.id).and_then(|s| s.run);
            if run.is_some_and(|r| r.status == status) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the run never was {status:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_suggestions_the_computer_lists_are_the_items_a_phone_reads() {
    let rig = Rig::new(true).await;
    let items = rig.listed().await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "suggestion");
    assert_eq!(items[0]["id"], rig.id);
    assert_eq!(items[0]["state"], "open");
    assert_eq!(items[0]["ask"], "request");
    assert_eq!(items[0]["quote"], QUOTE);
    let options: Vec<&str> = items[0]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    // The suggester ends every list of options with Dismiss; the phone settles instead of running it.
    assert_eq!(options, ["do_it", "add_item", "dismiss"]);
    // The check has the token of the same list, and the pages are of the same state.
    let check = rig.ask(json!({"cmd": "sync-check"})).await;
    assert!(check["tokens"]["suggestions"].is_string(), "{check}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_computer_without_a_suggester_gives_no_list_and_takes_no_action() {
    let rig = Rig::new(true).await;
    let engine = Engine::new(
        Arc::new(Live {
            chat: Chat::new(
                Settings::open(&rig.root.join("config")).unwrap(),
                &rig.root.join("data"),
                tokio::runtime::Handle::current(),
                Deadlines::default(),
            )
            .unwrap(),
            link: Link::default(),
            dashboard: None,
            numbers: None,
            suggest: None,
        }) as Arc<dyn Data>,
        Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".into())),
    );
    let off = json!({"error": "suggestions unavailable"});
    for request in [
        json!({"cmd": "sync-suggestions"}),
        json!({"cmd": "sync-suggestion-settle", "id": rig.id, "state": "closed"}),
        json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "do_it"}),
    ] {
        assert_eq!(engine.answer(&request), off, "{request}");
    }
    let check = engine.answer(&json!({"cmd": "sync-check"}));
    assert!(check["tokens"]["suggestions"].is_null(), "{check}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dismissing_takes_a_suggestion_out_of_every_list() {
    let rig = Rig::new(true).await;
    let before = rig.ask(json!({"cmd": "sync-check"})).await["tokens"]["suggestions"].clone();

    let answer = rig.settle("dismissed").await;
    assert_eq!(
        answer,
        json!({"ok": true, "format": 4, "id": rig.id, "suggestion": null})
    );
    assert!(rig.listed().await.is_empty());
    assert!(rig.suggest.store().open_ones().is_empty());
    let after = rig.ask(json!({"cmd": "sync-check"})).await["tokens"]["suggestions"].clone();
    assert_ne!(before, after);
    // The phone that did not hear the answer asks again, and is told it is not open.
    assert_eq!(
        rig.settle("dismissed").await,
        json!({"error": "no open suggestion"})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_suggestion_that_did_nothing_takes_it_out_of_every_list() {
    let rig = Rig::new(true).await;
    let answer = rig.settle("closed").await;
    assert_eq!(
        answer,
        json!({"ok": true, "format": 4, "id": rig.id, "suggestion": null})
    );
    assert!(rig.listed().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_goes_on_after_the_answer_and_its_end_is_in_the_list() {
    let rig = Rig::new(true).await;
    let answer = rig.run("do_it").await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["format"], 4);
    assert_eq!(answer["id"], rig.id);
    // The answer came while the agent works, with the run going and none of the computer's own
    // bookkeeping of it.
    let suggestion = &answer["suggestion"];
    assert_eq!(suggestion["id"], rig.id);
    assert_eq!(suggestion["run"]["status"], "running");
    assert_eq!(suggestion["run"]["option"], "do_it");
    assert!(suggestion["run"].get("session").is_none(), "{suggestion}");
    assert!(suggestion["run"].get("folder").is_none(), "{suggestion}");
    assert_eq!(rig.listed().await[0]["run"]["status"], "running");

    // A second run on it is refused while the first goes.
    assert_eq!(rig.run("do_it").await, json!({"error": "busy"}));

    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;
    let item = rig.listed().await.remove(0);
    assert_eq!(item["run"]["status"], "done");
    assert_eq!(item["run"]["message"], "Fixed the export");

    // A finished run takes a reply and no second run.
    assert_eq!(rig.run("do_it").await, json!({"error": "finished"}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_suggestion_stops_its_run_and_a_finished_one_stays_listed_as_done() {
    let rig = Rig::new(true).await;
    assert_eq!(rig.run("do_it").await["ok"], true);
    rig.run_is(RunStatus::Running).await;

    // Nothing was done by the run, so the close puts the suggestion out of sight; the agent is
    // stopped.
    let answer = rig.settle("closed").await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert!(answer["suggestion"].is_null(), "{answer}");
    for _ in 0..200 {
        if rig.gate.stopped.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(rig.gate.stopped.load(Ordering::SeqCst));
    assert!(rig.listed().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_after_a_run_is_done_leaves_the_suggestion_in_the_done_list() {
    let rig = Rig::new(true).await;
    assert_eq!(rig.run("do_it").await["ok"], true);
    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;

    let answer = rig.settle("closed").await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["suggestion"]["state"], "closed");
    assert_eq!(answer["suggestion"]["run"]["status"], "done");
    let items = rig.listed().await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0], answer["suggestion"]);
    assert_eq!(
        rig.suggest.store().get(&rig.id).unwrap().state,
        State::Closed
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_cannot_be_done_is_an_error_with_a_fixed_reason_and_changes_nothing() {
    let rig = Rig::new(true).await;
    let before = rig.listed().await;
    for (request, reason) in [
        (
            json!({"cmd": "sync-suggestion-run", "id": "nobody", "option": "do_it"}),
            "no open suggestion",
        ),
        (
            json!({"cmd": "sync-suggestion-settle", "id": QUOTE, "state": "closed"}),
            "no open suggestion",
        ),
        // Options that are not a run of the agent: Add as my item, and the page's own dismiss.
        (
            json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "add_item"}),
            "no run",
        ),
        (
            json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "dismiss"}),
            "no run",
        ),
        (
            json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "nothing"}),
            "no run",
        ),
        // Not the shape of the commands.
        (
            json!({"cmd": "sync-suggestion-settle", "id": rig.id, "state": "open"}),
            "invalid sync request",
        ),
        (
            json!({"cmd": "sync-suggestion-run", "id": rig.id}),
            "invalid sync request",
        ),
        (
            json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "do_it", "x": 1}),
            "invalid sync request",
        ),
    ] {
        assert_eq!(
            rig.ask(request.clone()).await,
            json!({"error": reason}),
            "{request}"
        );
    }
    assert_eq!(rig.listed().await, before);
    assert!(!rig.gate.started.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_computer_that_cannot_run_an_agent_still_closes_and_dismisses() {
    let rig = Rig::new(false).await;
    assert_eq!(
        rig.run("do_it").await,
        json!({"error": "suggestions unavailable"})
    );
    assert_eq!(rig.settle("dismissed").await["ok"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn while_everything_is_erased_nothing_is_done() {
    let rig = Rig::new(true).await;
    rig.erasing.store(true, Ordering::SeqCst);
    rig.erasures.store(1, Ordering::SeqCst);
    for request in [
        json!({"cmd": "sync-suggestion-settle", "id": rig.id, "state": "dismissed"}),
        json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "do_it"}),
    ] {
        assert_eq!(
            rig.ask(request.clone()).await,
            json!({"error": "erasing"}),
            "{request}"
        );
    }
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
    assert!(!rig.gate.started.load(Ordering::SeqCst));
}
