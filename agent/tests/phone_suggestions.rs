//! The suggestions a paired phone reads and acts on, over the sync commands of the channel: a real
//! suggester over real files behind the agent's own source (`Live`) and the engine the phone talks
//! to, with an in-memory agent that works until it is let end.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

mod suggest_support;
#[path = "common/typed.rs"]
mod typed;

use async_trait::async_trait;
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::chat::{Chat, Deadlines, Link};
use construct_agent::phone::MAX_LINE;
use construct_agent::phone::live::Live;
use construct_agent::phone::suggestions;
use construct_agent::phone::sync::{Data, Engine, Zone};
use construct_agent::phone::types::{ACTION_TYPE, CARD_TYPE, SuggestionActionV1, SuggestionCardV1};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::profile::{Profile, things_of};
use construct_agent::suggest::progress::Progress;
use construct_agent::suggest::run::{Agent, Report};
use construct_agent::suggest::store::{Link as Thing, RunStatus, State, Suggestion, Suggestions};
use construct_agent::suggest::{Config, Runner, Suggester};
use gts::GtsSchema;
use serde_json::{Value, json};
use suggest_support::{NAME, name_the_person, show_held};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use typed::wrong_with;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The words of the request, which no error and no log of the channel may hold.
const QUOTE: &str = "please fix the export";

/// The scripted answerer of the finder: one request that offers a run and Add as my item.
struct Finder {
    /// Whether the suggestion offers a run and Add as my item.
    options: bool,
}

#[async_trait]
impl Ask for Finder {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
        let options = if self.options {
            json!([
                { "id": "do_it", "does": "Fixes the export." },
                { "id": "add_item", "does": "Adds it to your list." },
            ])
        } else {
            json!([])
        };
        Answer::Text(
            json!({ "suggestions": [{
                "record": 0, "kind": "request", "from": "Anna", "to": NAME,
                "what": "Fix the export, the CSV is empty",
                "quote": QUOTE,
                "line": "I would fix the export.",
                "options": options,
            }] })
            .to_string(),
        )
    }
}

/// What the agent does when it starts.
enum Works {
    /// Works until it is let end, or stopped.
    UntilReleased,
    /// Fails as soon as it starts.
    Fails,
    /// Crashes as soon as it starts.
    Panics,
    /// Ends as soon as it starts, with the file of the suggestions made unwritable: the run is
    /// kept as going, and its end cannot be kept.
    BreaksTheFile,
    /// Works until it is let end, and then fails every reply.
    FailsReplies,
}

/// An agent that works as `works` says.
struct Gate {
    release: Notify,
    started: AtomicBool,
    /// How many runs were started.
    starts: AtomicUsize,
    stopped: AtomicBool,
    works: Works,
    /// The prompts of the replies the agent got.
    resumed: std::sync::Mutex<Vec<String>>,
    /// The transcript of the run that goes, for a test to put steps in.
    progress: std::sync::Mutex<Option<Progress>>,
    /// Where the store of the suggestions writes before it renames: a folder here stops it.
    tmp: PathBuf,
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
        progress: &Progress,
    ) -> Result<Report, String> {
        *self.progress.lock().unwrap() = Some(progress.clone());
        self.started.store(true, Ordering::SeqCst);
        self.starts.fetch_add(1, Ordering::SeqCst);
        match &self.works {
            Works::UntilReleased | Works::FailsReplies => {}
            Works::Fails => return Err("The agent could not start".into()),
            Works::Panics => panic!("the agent crashed"),
            Works::BreaksTheFile => {
                std::fs::create_dir(&self.tmp).unwrap();
                return Ok("Fixed the export".into());
            }
        }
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
        prompt: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        self.resumed.lock().unwrap().push(prompt.to_owned());
        if matches!(self.works, Works::FailsReplies) {
            return Err("The agent lost the session".into());
        }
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
        Self::build(runs, Works::UntilReleased, true).await
    }

    /// A computer whose agent does `works` as soon as it starts.
    async fn working(works: Works) -> Self {
        Self::build(true, works, true).await
    }

    /// A computer that knows no folder to run in.
    async fn without_a_folder() -> Self {
        Self::build(true, Works::UntilReleased, false).await
    }

    async fn build(runs: bool, works: Works, folder: bool) -> Self {
        Self::build_with(runs, works, folder, true).await
    }

    /// A computer whose one suggestion offers nothing to run: the phone sends words for it.
    async fn without_options() -> Self {
        Self::build_with(true, Works::UntilReleased, true, false).await
    }

    async fn build_with(runs: bool, works: Works, folder: bool, options: bool) -> Self {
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
            Arc::new(Finder { options }),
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
            starts: AtomicUsize::new(0),
            stopped: AtomicBool::new(false),
            works,
            resumed: std::sync::Mutex::default(),
            progress: std::sync::Mutex::default(),
            tmp: root.join("data").join("suggestions.tmp"),
        });
        if runs {
            suggest.set_runner(Runner {
                handle: tokio::runtime::Handle::current(),
                agent: Arc::clone(&gate) as Arc<dyn Agent>,
                data_dir: root.join("data"),
                claude_dir: None,
                generic_folder: folder.then(|| root.join("home")),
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

    /// The steps of the run after the one numbered `after`.
    async fn steps(&self, after: u64) -> Value {
        self.ask(json!({"cmd": "sync-suggestion-steps", "id": self.id, "after": after}))
            .await
    }

    /// The agent of the run that goes says `text`.
    fn says(&self, text: &str) {
        let line = json!({"type": "assistant", "message": {"content": [
            {"type": "text", "text": text}
        ]}});
        let progress = self.gate.progress.lock().unwrap();
        progress
            .as_ref()
            .unwrap()
            .read(&line.to_string(), Path::new("/w"));
    }

    /// The items of `sync-suggestions`.
    async fn listed(&self) -> Vec<Value> {
        let page = self.ask(json!({"cmd": "sync-suggestions"})).await;
        assert_eq!(page["ok"], true, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// Waits until the agent works.
    async fn until_started(&self) {
        for _ in 0..200 {
            if self.gate.progress.lock().unwrap().is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the agent never started");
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
        json!({"ok": true, "format": 9, "id": rig.id, "suggestion": null})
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
        json!({"ok": true, "format": 9, "id": rig.id, "suggestion": null})
    );
    assert!(rig.listed().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_goes_on_after_the_answer_and_its_end_is_in_the_list() {
    let rig = Rig::new(true).await;
    let answer = rig.run("do_it").await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["format"], 9);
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
    // The phone that did not hear the answer closes again: it is told the suggestion is not open,
    // and the Done list is as it was.
    assert_eq!(
        rig.settle("closed").await,
        json!({"error": "no open suggestion"})
    );
    assert_eq!(rig.listed().await, items);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_fails_at_once_is_an_answer_with_its_failure_and_not_an_error() {
    // The agent fails before the computer looks, or after: either way the run began, so the
    // answer is the suggestion as it is kept, never an error. Each go is a new run on the
    // suggestion that failed before.
    let rig = Rig::working(Works::Fails).await;
    for go in 0..10 {
        let answer = rig.run("do_it").await;
        assert_eq!(answer["ok"], true, "go {go}: {answer}");
        assert_eq!(answer["id"], rig.id);
        let status = answer["suggestion"]["run"]["status"].as_str().unwrap();
        assert!(["running", "failed"].contains(&status), "go {go}: {answer}");
        rig.run_is(RunStatus::Failed).await;
        let stored = rig.suggest.store().get(&rig.id).unwrap();
        assert_eq!(stored.state, State::Open);
        assert!(rig.gate.started.load(Ordering::SeqCst));
    }
    // The list has the failure, with the reason the agent gave and nothing else of the run.
    let items = rig.listed().await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["run"]["status"], "failed");
    assert_eq!(items[0]["run"]["message"], "The agent could not start");
    // The suggestion is open and takes the next run, or a close.
    let again = rig.run("do_it").await;
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(rig.settle("dismissed").await["ok"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_computer_that_knows_no_folder_refuses_the_run_and_changes_nothing() {
    let rig = Rig::without_a_folder().await;
    let before = rig.listed().await;
    assert_eq!(rig.run("do_it").await, json!({"error": "no folder"}));
    assert_eq!(rig.listed().await, before);
    assert!(!rig.gate.started.load(Ordering::SeqCst));
    // It still closes.
    assert_eq!(rig.settle("dismissed").await["ok"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_cannot_be_written_is_an_error_and_changes_nothing() {
    let rig = Rig::new(true).await;
    let before = rig.listed().await;
    // The store writes through `suggestions.tmp` and renames it; a folder there stops every write,
    // whoever runs the test.
    std::fs::create_dir(rig.root.join("data").join("suggestions.tmp")).unwrap();
    for request in [
        json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "do_it"}),
        json!({"cmd": "sync-suggestion-settle", "id": rig.id, "state": "dismissed"}),
        json!({"cmd": "sync-suggestion-settle", "id": rig.id, "state": "closed"}),
    ] {
        assert_eq!(
            rig.ask(request.clone()).await,
            json!({"error": "cannot write"}),
            "{request}"
        );
    }
    assert_eq!(rig.listed().await, before);
    assert!(!rig.gate.started.load(Ordering::SeqCst));
    // The file is writable again, and the same request goes through.
    std::fs::remove_dir(rig.root.join("data").join("suggestions.tmp")).unwrap();
    assert_eq!(rig.settle("dismissed").await["ok"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_crashes_at_once_is_an_answer_with_its_failure_and_not_an_error() {
    // The run is over before the computer looks, as the task of the run ends in a panic: the guard
    // of the run has kept it as failed, and that is what the phone is told.
    let rig = Rig::working(Works::Panics).await;
    let answer = rig.run("do_it").await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["id"], rig.id);
    let status = answer["suggestion"]["run"]["status"].as_str().unwrap();
    assert!(["running", "failed"].contains(&status), "{answer}");
    rig.run_is(RunStatus::Failed).await;
    let items = rig.listed().await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["run"]["status"], "failed");
    assert_eq!(items[0]["run"]["message"], "Stopped");
    if status == "failed" {
        assert_eq!(items[0], answer["suggestion"]);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_whose_end_cannot_be_written_is_an_answer_with_the_suggestion_as_kept() {
    // The run began, and the file then cannot take its end: the computer keeps the end in memory.
    // The phone is told what is kept, not that nothing was done, whether the computer looked
    // before or after the run ended.
    let rig = Rig::working(Works::BreaksTheFile).await;
    let answer = rig.run("do_it").await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["id"], rig.id);
    let status = answer["suggestion"]["run"]["status"].as_str().unwrap();
    assert!(["running", "done"].contains(&status), "{answer}");
    rig.run_is(RunStatus::Done).await;
    let items = rig.listed().await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["run"]["status"], "done");
    assert_eq!(items[0]["run"]["message"], "Fixed the export");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_goes_to_a_run_that_ended_and_not_before() {
    let rig = Rig::new(true).await;
    let reply = json!({"cmd": "sync-suggestion-reply", "id": rig.id, "reply": QUOTE});
    // No run yet: nothing to go on with.
    assert_eq!(
        rig.ask(reply.clone()).await,
        json!({"error": "no run to reply to"})
    );
    let started = rig.run("do_it").await;
    assert_eq!(started["ok"], true, "{started}");
    // While the run is going, a reply waits for its end.
    assert_eq!(rig.ask(reply.clone()).await, json!({"error": "busy"}));
    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;
    let answer = rig.ask(reply).await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["format"], 9);
    rig.run_is(RunStatus::Done).await;
    let items = rig.listed().await;
    assert_eq!(items[0]["run"]["message"], "again");
    // The words the person sent are what the agent got.
    {
        let resumed = rig.gate.resumed.lock().unwrap();
        assert_eq!(resumed.len(), 1);
        assert!(resumed[0].contains(QUOTE), "{resumed:?}");
    }
    // The words of the person are in no error.
    let refused = rig
        .ask(json!({"cmd": "sync-suggestion-reply", "id": "nobody", "reply": QUOTE}))
        .await;
    assert!(!refused.to_string().contains(QUOTE), "{refused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_for_a_suggestion_that_has_an_option_are_refused_and_change_nothing() {
    let rig = Rig::new(true).await;
    let before = rig.listed().await;
    let answer = rig
        .ask(json!({"cmd": "sync-suggestion-instruct", "id": rig.id, "instruction": QUOTE}))
        .await;
    assert_eq!(answer, json!({"error": "has option"}));
    assert_eq!(rig.listed().await, before);
    assert!(!rig.gate.started.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_for_a_suggestion_with_nothing_to_run_start_the_agent_and_end_as_finished() {
    let rig = Rig::without_options().await;
    let instruct = |words: &str| json!({"cmd": "sync-suggestion-instruct", "id": rig.id, "instruction": words});
    // Empty and too long words are an invalid request, and nothing starts.
    for words in ["  ".to_owned(), "x".repeat(10_000)] {
        assert_eq!(
            rig.ask(instruct(&words)).await,
            json!({"error": "invalid sync request"})
        );
    }
    assert!(!rig.gate.started.load(Ordering::SeqCst));
    let answer = rig.ask(instruct(QUOTE)).await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["format"], 9);
    assert_eq!(answer["id"], rig.id);
    assert_eq!(answer["suggestion"]["run"]["status"], "running", "{answer}");
    assert_eq!(
        answer["suggestion"]["run"]["option"], "instruct",
        "{answer}"
    );
    // A second go while it runs is refused, and the words are in no error.
    let busy = rig.ask(instruct(QUOTE)).await;
    assert_eq!(busy, json!({"error": "busy"}));
    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;
    let items = rig.listed().await;
    assert_eq!(items[0]["run"]["status"], "done");
    assert_eq!(items[0]["run"]["option"], "instruct");
    assert_eq!(items[0]["run"]["message"], "Fixed the export");
}

/// A run of the option as a phone of format 6 asks for it: with the id of the press.
fn pressed(rig: &Rig, press: &str) -> Value {
    json!({"cmd": "sync-suggestion-run", "id": rig.id, "option": "do_it", "press": press})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_press_sent_again_after_its_run_failed_does_not_run_again() {
    // The phone lost the answer and asks again, when the run is over already: a failed run takes
    // another one, so only the id of the press tells the two apart.
    let rig = Rig::working(Works::Fails).await;
    assert_eq!(rig.ask(pressed(&rig, "p1")).await["ok"], true);
    rig.run_is(RunStatus::Failed).await;
    let again = rig.ask(pressed(&rig, "p1")).await;
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["suggestion"]["run"]["status"], "failed", "{again}");
    assert_eq!(rig.gate.starts.load(Ordering::SeqCst), 1);
    // The person presses again: that is another press.
    assert_eq!(rig.ask(pressed(&rig, "p2")).await["ok"], true);
    rig.run_is(RunStatus::Failed).await;
    assert_eq!(rig.gate.starts.load(Ordering::SeqCst), 2);
    // What was taken is known to the computer that starts again, and is in no item.
    let reopened = Suggestions::open(&rig.root.join("data"));
    assert!(reopened.took_press(&rig.id, "p1"));
    assert!(reopened.took_press(&rig.id, "p2"));
    assert!(!reopened.took_press(&rig.id, "p3"));
    assert!(!rig.listed().await[0].to_string().contains("p1"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_sent_again_after_it_ended_is_not_sent_to_the_agent_again() {
    let rig = Rig::new(true).await;
    rig.run("do_it").await;
    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;
    let reply =
        json!({"cmd": "sync-suggestion-reply", "id": rig.id, "reply": QUOTE, "press": "p1"});
    assert_eq!(rig.ask(reply.clone()).await["ok"], true);
    rig.run_is(RunStatus::Done).await;
    let again = rig.ask(reply).await;
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["suggestion"]["run"]["message"], "again", "{again}");
    // The answer does not wait for the agent, so a second go would show only after a moment.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rig.gate.resumed.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_press_that_comes_twice_at_once_runs_once() {
    let rig = Rig::new(true).await;
    let (one, two) = tokio::join!(rig.ask(pressed(&rig, "p1")), rig.ask(pressed(&rig, "p1")));
    let taken = |answer: &Value| answer["ok"] == true;
    // The second is told that it is taken, or to ask again: never that it is refused.
    let later = |answer: &Value| *answer == json!({"error": "cannot act"});
    assert!(taken(&one) || taken(&two), "{one} {two}");
    assert!(taken(&one) || later(&one), "{one}");
    assert!(taken(&two) || later(&two), "{two}");
    assert_eq!(rig.gate.starts.load(Ordering::SeqCst), 1);
    assert_eq!(rig.ask(pressed(&rig, "p1")).await["ok"], true);
    assert_eq!(rig.gate.starts.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_press_that_was_refused_is_not_taken_and_may_be_sent_again() {
    // Another run is going: the words are not lost on it, and go once it has ended.
    let rig = Rig::new(true).await;
    rig.run("do_it").await;
    let reply =
        json!({"cmd": "sync-suggestion-reply", "id": rig.id, "reply": QUOTE, "press": "p1"});
    assert_eq!(rig.ask(reply.clone()).await, json!({"error": "busy"}));
    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;
    assert_eq!(rig.ask(reply).await["ok"], true);
    rig.run_is(RunStatus::Done).await;
    assert_eq!(rig.gate.resumed.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_that_fails_leaves_the_message_and_says_why_until_the_next_one() {
    let rig = Rig::working(Works::FailsReplies).await;
    rig.run("do_it").await;
    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;
    assert_eq!(rig.listed().await[0]["run"]["reply_failed"], Value::Null);
    let answer = rig
        .ask(json!({"cmd": "sync-suggestion-reply", "id": rig.id, "reply": QUOTE, "press": "p1"}))
        .await;
    assert_eq!(answer["ok"], true, "{answer}");
    let failed = || async { rig.listed().await[0]["run"]["reply_failed"].clone() };
    for _ in 0..200 {
        if failed().await != Value::Null {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let items = rig.listed().await;
    assert_eq!(items[0]["run"]["status"], "done");
    assert_eq!(items[0]["run"]["message"], "Fixed the export");
    assert_eq!(
        items[0]["run"]["reply_failed"],
        "The agent lost the session"
    );
    assert!(!items[0]["run"].to_string().contains(QUOTE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_reads_the_steps_of_a_run_as_it_goes() {
    let rig = Rig::new(true).await;
    // Nothing ran yet: that is no error, for the card is open before the press.
    let none = rig.steps(0).await;
    assert_eq!(none["ok"], true, "{none}");
    assert_eq!(none["running"], false, "{none}");
    assert_eq!(none["entries"], json!([]), "{none}");

    rig.run("do_it").await;
    rig.until_started().await;
    rig.says("Reading the notes.");
    rig.says("Writing the export.");
    let steps = rig.steps(0).await;
    assert_eq!(
        steps,
        json!({"ok": true, "format": 9, "id": rig.id, "running": true, "session": "gate-1",
        "last": 2, "more": false, "entries": [
            {"seq": 1, "kind": "text", "text": "Reading the notes."},
            {"seq": 2, "kind": "text", "text": "Writing the export."},
        ]})
    );
    let later = rig.steps(1).await;
    assert_eq!(later["entries"].as_array().unwrap().len(), 1, "{later}");
    assert_eq!(later["entries"][0]["seq"], 2, "{later}");
    let same = rig.steps(2).await;
    assert_eq!(same["entries"], json!([]), "{same}");
    assert_eq!(same["last"], 2, "{same}");

    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;
    let ended = rig.steps(2).await;
    assert_eq!(ended["running"], false, "{ended}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_steps_come_in_answers_that_each_fit_a_line() {
    let rig = Rig::new(true).await;
    rig.run("do_it").await;
    rig.until_started().await;
    // Quotes and line ends take two bytes each on the wire, and the letters two in UTF-8.
    for n in 0..60 {
        rig.says(&format!("{n} {}", "\"\né".repeat(250)));
    }
    let (mut after, mut seen, mut answers) = (0, Vec::new(), 0);
    loop {
        let page = rig.steps(after).await;
        assert!(
            page.to_string().len() < MAX_LINE,
            "{}",
            page.to_string().len()
        );
        let entries = page["entries"].as_array().unwrap();
        assert!(!entries.is_empty());
        seen.extend(entries.iter().map(|e| e["seq"].as_u64().unwrap()));
        after = page["last"].as_u64().unwrap();
        assert_eq!(Some(&after), seen.last());
        answers += 1;
        if page["more"] == false {
            break;
        }
    }
    assert!(answers > 1);
    // The transcript keeps the latest ones, and they came once and in order.
    assert_eq!(after, 60);
    assert!(seen.windows(2).all(|two| two[0] + 1 == two[1]), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn steps_are_not_told_of_what_the_phone_has_no_card_of() {
    let rig = Rig::new(true).await;
    for wrong in [
        json!({"cmd": "sync-suggestion-steps"}),
        json!({"cmd": "sync-suggestion-steps", "id": rig.id}),
        json!({"cmd": "sync-suggestion-steps", "id": " ", "after": 0}),
        json!({"cmd": "sync-suggestion-steps", "id": rig.id, "after": -1}),
        json!({"cmd": "sync-suggestion-steps", "id": rig.id, "after": "0"}),
        json!({"cmd": "sync-suggestion-steps", "id": rig.id, "after": 0, "token": "t"}),
    ] {
        let answer = rig.ask(wrong.clone()).await;
        assert_eq!(answer, json!({"error": "invalid sync request"}), "{wrong}");
    }
    let unknown = rig
        .ask(json!({"cmd": "sync-suggestion-steps", "id": "none", "after": 0}))
        .await;
    assert_eq!(unknown, json!({"error": "no open suggestion"}));

    rig.erasing.store(true, Ordering::SeqCst);
    assert_eq!(rig.steps(0).await, json!({"error": "erasing"}));
    rig.erasing.store(false, Ordering::SeqCst);

    rig.settle("dismissed").await;
    assert_eq!(rig.steps(0).await, json!({"error": "no open suggestion"}));
}

fn card_error(object: &Value) -> Option<String> {
    wrong_with(&SuggestionCardV1::gts_schema_with_refs(), object)
}

impl Rig {
    /// The cards as objects of their type.
    async fn cards(&self) -> Vec<Value> {
        let page = self
            .ask(json!({"cmd": "sync-objects", "type": CARD_TYPE}))
            .await;
        assert_eq!(page["ok"], true, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// Sends the action `id` with this `body`, which must be of its type.
    async fn put(&self, id: &str, body: Value) -> Value {
        let object = json!({"type": ACTION_TYPE, "id": id, "body": body});
        let schema = SuggestionActionV1::gts_schema_with_refs();
        assert_eq!(wrong_with(&schema, &object), None, "{object}");
        let mut request = object;
        request["cmd"] = json!("sync-put");
        self.ask(request).await
    }
}

#[test]
fn the_types_of_a_suggestion_are_in_the_link_time_inventory() {
    let schemas = toolkit_gts::all_inventory_type_schemas().unwrap();
    for id in [CARD_TYPE, ACTION_TYPE] {
        let id = format!("gts://{id}");
        assert!(schemas.iter().any(|s| s["$id"] == id.as_str()), "{id}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_is_an_object_of_its_type_and_the_same_as_the_item_of_an_older_phone() {
    let rig = Rig::new(true).await;
    let mut bodies = Vec::new();
    for run in [false, true] {
        if run {
            rig.run("do_it").await;
        }
        let (items, cards) = (rig.listed().await, rig.cards().await);
        assert_eq!(cards.len(), 1);
        assert_eq!(card_error(&cards[0]), None);
        let mut item = cards[0]["body"].clone();
        item["kind"] = json!("suggestion");
        item["id"] = cards[0]["id"].clone();
        assert_eq!(item, items[0]);
        bodies.push(item);
    }
    assert_ne!(bodies[0], bodies[1]);
    // The two ways to ask have one token: it stands for the same list.
    let check = rig.ask(json!({"cmd": "sync-check"})).await;
    assert_eq!(check["types"][CARD_TYPE], check["tokens"]["suggestions"]);
    assert!(check["types"].get(ACTION_TYPE).is_none());
}

/// A card with every field the computer can send.
fn full_card() -> Suggestion {
    let run = json!({
        "option": "log_time", "tool": "claude-code", "session": "r1", "folder": "/w", "status": "done",
        "message": "Added a part.", "skills": ["review"], "began": true, "reply_failed": "It stopped.",
    });
    serde_json::from_value(json!({
        "id": "s1", "kind": "request", "from": "Anna", "what": "Fix the export", "line": "I would fix it.",
        "source": "claude-code", "session": "s", "time": "2026-12-05T09:00:00Z", "quote": QUOTE,
        "choices": [{"id": "log_time", "label": "Log my time", "does": "Adds it."}],
        "links": [{"id": "n1", "kind": "project", "name": "Export"}],
        "facts": [{"kind": "repository", "name": "exporter", "link": "https://example.com/exporter"}],
        "task": {"id": "EXP-1", "link": "https://example.com/EXP-1"},
        "time_log": {"since": "2026-12-05T00:00:00Z", "outcome": "partly", "unsure": true,
            "pending": [{"ticket": "EXP-1", "day": "2026-12-05", "minutes": 90}]},
        "state": "open", "run": run,
    }))
    .unwrap()
}

#[test]
fn a_card_with_every_field_and_the_ones_that_were_cut_are_of_the_type() {
    let full = full_card();
    let mut long = full.clone();
    long.quote = "q".repeat(MAX_LINE);
    let mut bare = full.clone();
    bare.choices = vec![full.choices[0].clone(); 2000];
    for (suggestion, fields, cut) in [(&full, 16, false), (&long, 17, true), (&bare, 2, true)] {
        let mut body = suggestions::item(suggestion);
        let keys = body.as_object_mut().unwrap();
        keys.remove("kind");
        keys.remove("id");
        // Every field of the type is in the full card, so a new one is not left out here.
        assert_eq!(keys.len(), fields, "{keys:?}");
        assert_eq!(keys.contains_key("cut"), cut);
        let object = json!({"type": CARD_TYPE, "id": "s1", "body": body});
        assert_eq!(card_error(&object), None);
    }
}

#[test]
fn a_card_of_another_shape_is_not_of_the_type() {
    let card = |body: Value| json!({"type": CARD_TYPE, "id": "s1", "body": body});
    // A card that was cut down to its state is still one.
    assert_eq!(
        card_error(&card(json!({"state": "open", "cut": true}))),
        None
    );
    for body in [
        json!({}),
        json!({"state": "other"}),
        json!({"state": "open", "what": 5}),
    ] {
        assert!(card_error(&card(body.clone())).is_some(), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_action_does_what_its_command_does_and_answers_the_card() {
    let rig = Rig::new(true).await;
    let id = rig.id.clone();
    let run = rig
        .put(
            "p1",
            json!({"suggestion": id, "act": "run", "option": "do_it"}),
        )
        .await;
    assert_eq!(
        (&run["ok"], &run["type"]),
        (&json!(true), &json!(CARD_TYPE)),
        "{run}"
    );
    assert_eq!(run["id"], json!(id));
    assert_eq!(run["object"]["run"]["status"], "running");
    rig.gate.release.notify_one();
    rig.run_is(RunStatus::Done).await;

    // The same action again (its answer was lost) runs nothing, and says how the card is now.
    let again = rig
        .put(
            "p1",
            json!({"suggestion": id, "act": "run", "option": "do_it"}),
        )
        .await;
    assert_eq!(again["object"]["run"]["status"], "done", "{again}");
    assert_eq!(rig.gate.starts.load(Ordering::SeqCst), 1);

    let reply = rig
        .put(
            "p2",
            json!({"suggestion": id, "act": "reply", "words": "Yes"}),
        )
        .await;
    assert_eq!(reply["ok"], true, "{reply}");
    rig.run_is(RunStatus::Done).await;
    assert_eq!(rig.cards().await[0]["body"]["run"]["message"], "again");
    assert_eq!(rig.gate.resumed.lock().unwrap().len(), 1);

    let closed = rig
        .put("p3", json!({"suggestion": id, "act": "close"}))
        .await;
    assert_eq!(closed["object"]["state"], "closed", "{closed}");
    let refused = rig
        .put("p4", json!({"suggestion": id, "act": "dismiss"}))
        .await;
    assert_eq!(refused, json!({"error": "no open suggestion"}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dismissed_card_is_no_object_any_more() {
    let rig = Rig::new(true).await;
    let gone = rig
        .put("p1", json!({"suggestion": rig.id, "act": "dismiss"}))
        .await;
    assert_eq!(gone["ok"], true, "{gone}");
    assert_eq!(gone["object"], Value::Null);
    assert!(rig.cards().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_action_of_another_shape_is_refused_and_changes_nothing() {
    let rig = Rig::new(true).await;
    let id = &rig.id;
    for (action, body) in [
        ("p1", json!({"act": "close"})),
        ("p1", json!({"suggestion": id})),
        ("p1", json!({"suggestion": id, "act": "open"})),
        ("p1", json!({"suggestion": " ", "act": "close"})),
        ("p1", json!({"suggestion": id, "act": "run"})),
        (
            "p1",
            json!({"suggestion": id, "act": "run", "words": "do_it"}),
        ),
        ("p1", json!({"suggestion": id, "act": "run", "option": ""})),
        (
            "p1",
            json!({"suggestion": id, "act": "close", "option": "do_it"}),
        ),
        (
            "p1",
            json!({"suggestion": id, "act": "reply", "option": "do_it"}),
        ),
        ("p1", json!({"suggestion": id, "act": "close", "x": 1})),
        (
            &"p".repeat(65),
            json!({"suggestion": id, "act": "run", "option": "do_it"}),
        ),
    ] {
        let request = json!({"cmd": "sync-put", "type": ACTION_TYPE, "id": action, "body": body});
        let answer = rig.ask(request.clone()).await;
        assert_eq!(
            answer,
            json!({"error": "invalid sync request"}),
            "{request}"
        );
    }
    assert_eq!(rig.gate.starts.load(Ordering::SeqCst), 0);
    assert_eq!(rig.cards().await[0]["body"]["state"], "open");
}

/// The person's Memory: it keeps a commitment for a statement once it is let.
struct Memory {
    /// Whether it answers at once; a statement waits here until it does.
    answers: Mutex<bool>,
    let_go: Condvar,
    /// Whether a statement becomes a commitment.
    keeps: AtomicBool,
    asked: AtomicUsize,
    commitments: Mutex<Vec<Value>>,
}

impl Memory {
    /// Lets every statement that waits, and every later one, be answered.
    fn answer(&self) {
        *self.answers.lock().unwrap() = true;
        self.let_go.notify_all();
    }

    fn times_asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl Profile for Memory {
    fn things(&self) -> Option<Vec<Thing>> {
        let facts = self.commitments.lock().unwrap().clone();
        Some(things_of(&json!({ "categories": [{ "facts": facts }] })))
    }

    fn remember(&self, _: &[String], _: &dyn Fn() -> bool) -> Result<u64, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let answers = self.answers.lock().unwrap();
        drop(
            self.let_go
                .wait_while(answers, |answers| !*answers)
                .unwrap(),
        );
        if !self.keeps.load(Ordering::SeqCst) {
            return Err(format!("The model could not plan: {QUOTE}"));
        }
        self.commitments.lock().unwrap().push(json!({
            "fact_id": "n-commitment", "entity_kind": "commitment", "property": "commitment",
            "value": { "text": "Fix the export, the CSV is empty" },
        }));
        Ok(1)
    }
}

impl Rig {
    /// Gives the computer a Memory that answers at once, or not until it is let.
    fn with_memory(&self, answers: bool) -> Arc<Memory> {
        let memory = Arc::new(Memory {
            answers: Mutex::new(answers),
            let_go: Condvar::new(),
            keeps: AtomicBool::new(true),
            asked: AtomicUsize::new(0),
            commitments: Mutex::default(),
        });
        self.suggest
            .set_profile(Arc::clone(&memory) as Arc<dyn Profile>);
        memory
    }

    /// The press `press` of Add as my item.
    async fn add(&self, press: &str) -> Value {
        self.put(
            press,
            json!({"suggestion": self.id, "act": "run", "option": "add_item"}),
        )
        .await
    }

    /// The answer to the press `press` once the computer is no longer adding the item.
    async fn added(&self, press: &str) -> Value {
        for _ in 0..200 {
            let answer = self.add(press).await;
            if answer["error"] != "adding" {
                return answer;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the item is still being added");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_as_my_item_from_a_phone_keeps_it_in_memory_and_the_card_is_done() {
    let rig = Rig::new(true).await;
    let memory = rig.with_memory(true);
    let answer = rig.add("p1").await;
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["object"]["state"], "closed", "{answer}");
    let cards = rig.cards().await;
    assert_eq!(cards[0]["body"]["state"], "closed");
    assert_eq!(cards[0]["body"]["links"][0]["id"], "n-commitment");
    // The phone lost the answer and sends the press again: it is told the same, and nothing is added twice.
    assert_eq!(rig.add("p1").await, answer);
    // Another press comes too late.
    assert_eq!(rig.add("p2").await, json!({"error": "no open suggestion"}));
    assert_eq!(memory.times_asked(), 1);
    assert_eq!(rig.gate.starts.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_is_told_that_the_item_is_being_added_and_asks_again_for_the_end() {
    let rig = Rig::new(true).await;
    let memory = rig.with_memory(false);
    let adding = json!({"error": "adding"});
    assert_eq!(rig.add("p1").await, adding);
    // The same press again, one of another phone, and the page of the computer start nothing more.
    assert_eq!(rig.add("p1").await, adding);
    assert_eq!(rig.add("p2").await, adding);
    let suggest = rig.suggest.clone();
    let id = rig.id.clone();
    let page = tokio::task::spawn_blocking(move || suggest.add_item(&id));
    assert!(page.await.unwrap().is_err());
    assert_eq!(memory.times_asked(), 1);
    assert_eq!(rig.cards().await[0]["body"]["state"], "open");

    memory.answer();
    for press in ["p1", "p2"] {
        let answer = rig.added(press).await;
        assert_eq!(answer["object"]["state"], "closed", "{answer}");
    }
    assert_eq!(memory.times_asked(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_memory_did_not_keep_is_refused_for_that_press_and_tried_again_for_a_new_one() {
    let rig = Rig::new(true).await;
    let memory = rig.with_memory(false);
    memory.keeps.store(false, Ordering::SeqCst);
    for press in ["p1", "p2"] {
        assert_eq!(rig.add(press).await, json!({"error": "adding"}));
    }
    memory.answer();
    // Each press that waited is told once more when its answer was lost, and the model is not asked again.
    for press in ["p1", "p2", "p1", "p2"] {
        assert_eq!(rig.added(press).await, json!({"error": "not kept"}));
    }
    assert_eq!(memory.times_asked(), 1);
    assert_eq!(rig.cards().await[0]["body"]["state"], "open");

    memory.keeps.store(true, Ordering::SeqCst);
    let answer = rig.added("p3").await;
    assert_eq!(answer["object"]["state"], "closed", "{answer}");
    assert_eq!(memory.times_asked(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_computer_without_a_memory_refuses_to_add_an_item() {
    let rig = Rig::new(true).await;
    assert_eq!(rig.add("p1").await, json!({"error": "not kept"}));
    assert_eq!(rig.cards().await[0]["body"]["state"], "open");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_is_not_added_while_the_agent_works_on_the_suggestion() {
    let rig = Rig::new(true).await;
    let memory = rig.with_memory(true);
    rig.run("do_it").await;
    rig.until_started().await;
    assert_eq!(rig.add("p1").await, json!({"error": "busy"}));
    assert_eq!(memory.times_asked(), 0);
}
