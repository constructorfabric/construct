//! The agent labels the sessions itself: one model call for each session of the person that has
//! no label. The Time tracker's numbers from these labels are tested with the store, in
//! `activity_findings.rs`.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use async_trait::async_trait;
use connectors::{Author, Record, Role, Turn};
use construct_agent::activity::label::{
    Answer, Ask, Known, LABELS_FILE, LIST_VERSION, Labeller, MAX_FAILURES, MAX_SESSION, Outcome,
    PER_PASS, Profile, profile_known, read_answer, system_text,
};
use construct_agent::activity::rules::{
    Day, Grouping, Kind, PARTS_PER_MINUTE, SessionMinutes, calculate_named, minute_number,
};
use construct_agent::records::{FileSink, Sink};
use construct_agent::settings::{Settings, Update};
use construct_agent::spend::{Spend, WINDOW};
use construct_agent::workspace::Workspace;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

mod common;

use common::step_clock::StepClock;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A model that answers by what the session says, keeps what it was asked, and can fail.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<(String, String)>>,
    /// What it answers, to every call, instead of the usual.
    then: Mutex<Option<Answer>>,
    running: AtomicUsize,
    most_at_once: AtomicUsize,
}

impl Fake {
    fn answers(&self, reply: Answer) {
        *self.then.lock().unwrap() = Some(reply);
    }

    fn users(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(_, user)| user.clone())
            .collect()
    }
}

#[async_trait]
impl Ask for Fake {
    async fn ask(&self, system: &str, user: &str) -> Answer {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_at_once.fetch_max(now, Ordering::SeqCst);
        self.asked
            .lock()
            .unwrap()
            .push((system.to_owned(), user.to_owned()));
        tokio::task::yield_now().await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        if let Some(other) = self.then.lock().unwrap().clone() {
            return other;
        }
        Answer::Text(if user.contains("competitors") {
            // The model names another tool and session: they are not trusted.
            r#"Here: [{"tool":"codex","session":"other","name":"Compare the rivals","product":"Atlas","activity":"Market analysis"}]"#
        } else if user.contains("weekly") {
            r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#
        } else {
            "[]"
        }
        .to_owned())
    }
}

struct Rig {
    root: PathBuf,
    workspace: Arc<Workspace>,
    sink: FileSink,
    settings: Settings,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cb-labels-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("repo").join(".git")).unwrap();
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        Self {
            workspace: Arc::new(Workspace::open(&root.join("data")).unwrap()),
            sink: FileSink::new(&root.join("data")),
            settings,
            root,
        }
    }

    fn say(&mut self, session: &str, time: &str, author: Author, text: &str) {
        self.say_on(session, time, author, text, "");
    }

    fn say_on(&mut self, session: &str, time: &str, author: Author, text: &str, branch: &str) {
        // A repository of the rig's own: a folder that names its project.
        let repo = self.root.join("repo");
        self.say_in(session, time, author, text, branch, repo.to_str().unwrap());
    }

    fn say_in(
        &mut self,
        session: &str,
        time: &str,
        author: Author,
        text: &str,
        branch: &str,
        folder: &str,
    ) {
        self.sink
            .append(&Record::Turn(Turn {
                tool: "claude-code".into(),
                session: session.into(),
                time: time.into(),
                folder: folder.into(),
                branch: branch.into(),
                role: Role::User,
                author,
                text: text.into(),
                tools: Vec::new(),
            }))
            .unwrap();
        self.sink.flush_session("claude-code", session).unwrap();
    }

    /// A turn of the assistant.
    fn answer(&mut self, session: &str, time: &str, text: &str) {
        self.sink
            .append(&Record::Turn(Turn {
                tool: "claude-code".into(),
                session: session.into(),
                time: time.into(),
                folder: self.root.join("repo").to_str().unwrap().into(),
                branch: String::new(),
                role: Role::Assistant,
                author: Author::Unknown,
                text: text.into(),
                tools: Vec::new(),
            }))
            .unwrap();
        self.sink.flush_session("claude-code", session).unwrap();
    }

    /// A turn the person wrote in the app's own chat.
    fn say_in_chat(&mut self, session: &str, time: &str, text: &str) {
        self.sink
            .append(&Record::Turn(Turn {
                tool: "chat".into(),
                session: session.into(),
                time: time.into(),
                folder: String::new(),
                branch: String::new(),
                role: Role::User,
                author: Author::Unknown,
                text: text.into(),
                tools: Vec::new(),
            }))
            .unwrap();
        self.sink.flush_session("chat", session).unwrap();
    }

    fn labeller(&self, model: Arc<Fake>) -> Labeller {
        Labeller::new(
            self.workspace.clone(),
            FileSink::new(&self.root.join("data")),
            self.settings.clone(),
            model,
        )
    }

    /// The tool and session of each task in `labels.json`.
    fn labelled(&self) -> Vec<(String, String, String)> {
        let text = self
            .workspace
            .read_whole(LABELS_FILE, 1 << 20)
            .unwrap_or_default();
        let root: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        root["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                (
                    t["tool"].as_str().unwrap().to_owned(),
                    t["session"].as_str().unwrap().to_owned(),
                    t["name"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::parse("2026-11-12T12:00:00Z", &Rfc3339).unwrap()
}

#[tokio::test]
async fn each_session_is_asked_on_its_own_with_the_setups_instruction_and_the_label_is_the_sessions()
 {
    let mut rig = Rig::new();
    rig.say(
        "rivals",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "look at the competitors of Atlas",
    );
    rig.say(
        "plan",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(
        outcome,
        Outcome {
            labelled: 2,
            ..Outcome::default()
        }
    );
    // One call for each session, one at a time, with the setup's instruction and the list.
    let asked = model.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert_eq!(model.most_at_once.load(Ordering::SeqCst), 1);
    assert!(asked[0].0.contains("`tasks`") && asked[0].0.contains("Market analysis"));
    assert!(model.users().iter().any(|u| u.contains("competitors")));
    assert!(model.users().iter().any(|u| u.contains("weekly")));
    assert!(
        model
            .users()
            .iter()
            .all(|u| !(u.contains("competitors") && u.contains("weekly")))
    );
    // The tool and the session of a label are the session's, whatever the answer said.
    let mut got = rig.labelled();
    got.sort();
    assert_eq!(
        got,
        [
            (
                "claude-code".to_owned(),
                "plan".to_owned(),
                "Plan the weekly review".to_owned()
            ),
            (
                "claude-code".to_owned(),
                "rivals".to_owned(),
                "Compare the rivals".to_owned()
            ),
        ]
    );
}

#[tokio::test]
async fn a_session_labelled_already_is_not_asked_again() {
    let mut rig = Rig::new();
    rig.say(
        "setup",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "mine",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say("blank", "2026-11-10T11:00:00Z", Author::Person, "hello");
    rig.workspace
        .write(
            "findings.json",
            r#"{"tasks":[{"tool":"claude-code","session":"setup","name":"Rivals","activity":"Market analysis"}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    let first = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!((first.labelled, first.empty), (1, 1));
    assert_eq!(model.users().len(), 2);
    assert!(model.users().iter().all(|u| !u.contains("competitors")));
    // Another pass, also in a new process: the labelled and the answered-for are not asked again.
    let again = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(again, Outcome::default());
    assert_eq!(model.users().len(), 2);
}

/// A labeller of a rig with one session to label, and the record of a spend of `dollars` dollars in
/// the last hour that it is held by, with the clock that tells its time.
fn labeller_with_spend(
    rig: &mut Rig,
    model: &Arc<Fake>,
    dollars: f64,
) -> (Labeller, Arc<StepClock>) {
    rig.say(
        "plan",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    let clock = Arc::new(StepClock(Mutex::new(SystemTime::UNIX_EPOCH + WINDOW)));
    let spend = Spend::with_clock(clock.clone());
    spend.add(dollars);
    (rig.labeller(model.clone()).with_spend(spend), clock)
}

#[tokio::test]
async fn a_pass_labels_nothing_over_the_cap_and_labels_once_the_hour_has_freed_it() {
    let mut rig = Rig::new();
    rig.settings
        .apply(Update::parse(r#"{"chat":{"spend_cap_usd_per_hour":1.5}}"#).unwrap())
        .unwrap();
    let model = Arc::new(Fake::default());
    let (mut labeller, clock) = labeller_with_spend(&mut rig, &model, 1.5);
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert!(model.users().is_empty(), "a pass asked over the cap");
    clock.advance(WINDOW);
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    assert_eq!(model.users().len(), 1);
}

#[tokio::test]
async fn with_no_cap_set_a_pass_labels_however_much_was_spent() {
    let mut rig = Rig::new();
    let model = Arc::new(Fake::default());
    let (mut labeller, _clock) = labeller_with_spend(&mut rig, &model, 500.0);
    assert_eq!(labeller.pass(now()).await.labelled, 1);
}

#[tokio::test]
async fn nothing_is_sent_when_findings_cannot_be_read() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    // Half written: it is not known what the setup labelled.
    rig.workspace
        .write("findings.json", "{\"tasks\": [")
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert!(model.users().is_empty());
}

#[tokio::test]
async fn an_unattended_session_one_still_running_and_an_old_one_are_never_sent() {
    let mut rig = Rig::new();
    rig.say(
        "bot",
        "2026-11-10T09:00:00Z",
        Author::Unattended,
        "the competitors",
    );
    rig.say(
        "live",
        "2026-11-12T11:55:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "old",
        "2026-10-01T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(
        outcome,
        Outcome {
            skipped: 1,
            ..Outcome::default()
        }
    );
    assert!(model.users().is_empty());
}

#[tokio::test]
async fn a_source_that_is_off_is_not_read() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.settings
        .apply(Update::parse(r#"{"collection":{"claude_code":false}}"#).unwrap())
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert!(model.users().is_empty());
}

#[tokio::test]
async fn a_chat_of_the_app_is_labelled_as_its_own_session_and_not_while_collection_is_off() {
    let mut rig = Rig::new();
    rig.say_in_chat("c", "2026-11-11T09:00:00Z", "prepare the weekly review");
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":false}}"#).unwrap())
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert!(model.users().is_empty());

    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
        .unwrap();
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(outcome.labelled, 1);
    assert_eq!(
        rig.labelled(),
        [(
            "chat".to_owned(),
            "c".to_owned(),
            "Plan the weekly review".to_owned()
        )]
    );
}

#[tokio::test]
async fn an_excerpt_is_the_persons_turns_spread_over_the_session_cut_to_the_size() {
    let mut rig = Rig::new();
    // Twenty-five turns of 700 characters each (a long session has more than thirty): more than
    // the excerpt may hold, and the last is about something the first are not.
    for minute in 0..25 {
        let topic = if minute == 24 {
            "the late topic"
        } else {
            "an early topic"
        };
        rig.say(
            "long",
            &format!("2026-11-10T09:{minute:02}:00Z"),
            Author::Person,
            &format!("{topic} {}", "x".repeat(700)),
        );
    }
    // An unattended turn is not in it.
    rig.say(
        "long",
        "2026-11-10T10:00:00Z",
        Author::Unattended,
        "a task notification",
    );
    // A key that stands across the cut of a turn (at 500 characters): it is hidden before the cut.
    rig.say(
        "key",
        "2026-11-10T09:00:00Z",
        Author::Person,
        &format!(
            "{} sk-abcdefghijklmnopqrstuvwxyz0123456789 {}",
            "y".repeat(490),
            "z".repeat(300)
        ),
    );
    let model = Arc::new(Fake::default());
    rig.labeller(model.clone()).pass(now()).await;
    let users = model.users();
    assert_eq!(users.len(), 2);
    let long = users.iter().find(|u| u.contains("session: long")).unwrap();
    let excerpt = long.split("\n\nAnswer with only").next().unwrap();
    // Ten turns, each cut to 500 characters, and the whole within the cap.
    let turns: Vec<&str> = excerpt.lines().filter(|l| l.contains("] user: ")).collect();
    assert_eq!(turns.len(), 10);
    for turn in &turns {
        let text = turn.split("] user: ").nth(1).unwrap();
        assert_eq!(text.chars().count(), 500, "{turn}");
    }
    assert!(
        excerpt.chars().count() <= MAX_SESSION,
        "{}",
        excerpt.chars().count()
    );
    // From the first to the last of the session.
    assert!(turns[0].contains("an early topic"));
    assert!(turns[9].contains("the late topic"));
    assert!(!excerpt.contains("task notification"));
    let key = users.iter().find(|u| u.contains("session: key")).unwrap();
    assert!(
        !key.contains("sk-abc") && !key.contains("abcdefghijkl"),
        "{key}"
    );
}

#[tokio::test]
async fn a_call_with_no_answer_ends_the_pass_and_does_not_count_against_the_session() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "b",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Unavailable);
    let mut labeller = rig.labeller(model.clone());
    // Far more passes than MAX_FAILURES: an outage parks no session. The second session is tried
    // too, to tell an outage from a session the model cannot take.
    for _ in 0..=MAX_FAILURES + 2 {
        let outcome = labeller.pass(now()).await;
        assert_eq!(
            outcome,
            Outcome {
                unanswered: 1,
                ..Outcome::default()
            }
        );
    }
    assert_eq!(
        model.users().len(),
        2 * (usize::try_from(MAX_FAILURES).unwrap() + 3)
    );
    // The model is back: both are labelled.
    *model.then.lock().unwrap() = None;
    let outcome = labeller.pass(now()).await;
    assert_eq!(outcome.labelled + outcome.empty, 2);
}

#[tokio::test]
async fn an_unreadable_answer_is_tried_again_and_the_third_leaves_the_session_alone() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text("I cannot tell.".to_owned()));
    let mut labeller = rig.labeller(model.clone());
    for _ in 0..MAX_FAILURES {
        assert_eq!(
            labeller.pass(now()).await,
            Outcome {
                unreadable: 1,
                ..Outcome::default()
            }
        );
    }
    // Left alone until the agent starts again, even when the model would answer now.
    *model.then.lock().unwrap() = None;
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert_eq!(model.users().len(), usize::try_from(MAX_FAILURES).unwrap());
    // A new process tries it again.
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
}

#[tokio::test]
async fn one_pass_asks_about_no_more_sessions_than_the_cap_and_the_next_asks_the_rest() {
    let mut rig = Rig::new();
    for n in 0..PER_PASS + 3 {
        rig.say(
            &format!("s{n:03}"),
            "2026-11-10T09:00:00Z",
            Author::Person,
            "the weekly review",
        );
    }
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await.labelled, PER_PASS);
    assert_eq!(model.users().len(), PER_PASS);
    assert_eq!(labeller.pass(now()).await.labelled, 3);
    assert_eq!(model.users().len(), PER_PASS + 3);
}

/// A model that refuses one session and labels the rest.
struct Picky;
#[async_trait]
impl Ask for Picky {
    async fn ask(&self, _: &str, user: &str) -> Answer {
        if user.contains("refuse me") {
            Answer::Refused
        } else {
            Answer::Text(
                r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#.to_owned(),
            )
        }
    }
}

#[tokio::test]
async fn a_refused_session_is_charged_to_itself_and_does_not_hold_back_the_others() {
    let mut rig = Rig::new();
    // Newest first: "b" leads every pass, and the model refuses it.
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say("b", "2026-11-10T10:00:00Z", Author::Person, "refuse me");
    let mut labeller = Labeller::new(
        rig.workspace.clone(),
        FileSink::new(&rig.root.join("data")),
        rig.settings.clone(),
        Arc::new(Picky),
    );
    // The refusal is counted and the pass goes on to the session behind.
    let first = labeller.pass(now()).await;
    assert_eq!((first.refused, first.labelled), (1, 1));
    for _ in 1..MAX_FAILURES {
        assert_eq!(
            labeller.pass(now()).await,
            Outcome {
                refused: 1,
                ..Outcome::default()
            }
        );
    }
    // After the third refusal it is left alone.
    assert_eq!(labeller.pass(now()).await, Outcome::default());
}

#[tokio::test]
async fn labels_of_old_sessions_stay_and_a_file_over_its_limit_drops_the_oldest_not_the_answer() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-08T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    // Three weeks on, the session is out of the window but its label is still there.
    rig.say(
        "b",
        "2026-11-30T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let later = now() + time::Duration::days(19);
    assert_eq!(rig.labeller(model.clone()).pass(later).await.labelled, 1);
    assert_eq!(rig.labelled().len(), 2);
    // With a limit that holds one entry, the answer just paid for is kept even when its session
    // is older than every other in the file, and the pass is not stuck.
    rig.say(
        "e",
        "2026-11-26T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let even_later = now() + time::Duration::days(20);
    let mut small = rig.labeller(model.clone()).with_file_limit(330);
    assert_eq!(small.pass(even_later).await.labelled, 1);
    let text = rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap();
    assert!(text.len() <= 330, "{}", text.len());
    let got = rig.labelled();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].1, "e");
    // Nothing that was dropped is asked about again in this process.
    let asked = model.users().len();
    assert_eq!(small.pass(even_later).await, Outcome::default());
    assert_eq!(model.users().len(), asked);
}

/// A model that is unavailable for one session and labels the others.
struct Moody(&'static str);

#[async_trait]
impl Ask for Moody {
    async fn ask(&self, _: &str, user: &str) -> Answer {
        if user.contains(self.0) {
            Answer::Unavailable
        } else {
            Answer::Text(
                r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#.to_owned(),
            )
        }
    }
}

#[tokio::test]
async fn a_session_the_model_fails_on_does_not_hold_back_the_ones_behind_it() {
    let mut rig = Rig::new();
    rig.say(
        "old",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "older",
        "2026-11-09T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    // The newest is first in every pass, and the model fails on it every time.
    rig.say(
        "bad",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "a session that makes it fail",
    );
    let mut labeller = Labeller::new(
        rig.workspace.clone(),
        FileSink::new(&rig.root.join("data")),
        rig.settings.clone(),
        Arc::new(Moody("makes it fail")),
    );
    let outcome = labeller.pass(now()).await;
    assert_eq!(outcome.labelled, 2);
    assert_eq!(rig.labelled().len(), 2);
}

/// A model that refuses every session until it is fixed.
struct WrongModel(Arc<std::sync::atomic::AtomicBool>);
#[async_trait]
impl Ask for WrongModel {
    async fn ask(&self, _: &str, _: &str) -> Answer {
        if self.0.load(Ordering::SeqCst) {
            Answer::Text(
                r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#.to_owned(),
            )
        } else {
            Answer::Refused
        }
    }
}

#[tokio::test]
async fn the_same_refusal_for_session_after_session_charges_none_and_ends_the_pass() {
    let mut rig = Rig::new();
    for n in 0..5 {
        rig.say(
            &format!("s{n}"),
            "2026-11-10T09:00:00Z",
            Author::Person,
            "the weekly review",
        );
    }
    let fixed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut labeller = Labeller::new(
        rig.workspace.clone(),
        FileSink::new(&rig.root.join("data")),
        rig.settings.clone(),
        Arc::new(WrongModel(fixed.clone())),
    );
    // Far more passes than MAX_FAILURES: three calls each, and no session is left alone.
    for _ in 0..=MAX_FAILURES + 2 {
        let outcome = labeller.pass(now()).await;
        assert_eq!(
            outcome,
            Outcome {
                refused: 3,
                unanswered: 1,
                ..Outcome::default()
            }
        );
    }
    // The setting is fixed: every session is labelled.
    fixed.store(true, Ordering::SeqCst);
    assert_eq!(labeller.pass(now()).await.labelled, 5);
}

#[tokio::test]
async fn a_secret_in_the_branch_is_hidden_and_a_long_header_does_not_pass_the_cap() {
    let mut rig = Rig::new();
    let branch = format!("fix/token=abcdef0123456789 {}", "b".repeat(MAX_SESSION));
    for minute in 0..12 {
        rig.say_on(
            "wide",
            &format!("2026-11-10T09:{minute:02}:00Z"),
            Author::Person,
            &"w".repeat(700),
            &branch,
        );
    }
    let model = Arc::new(Fake::default());
    rig.labeller(model.clone()).pass(now()).await;
    let users = model.users();
    let excerpt = users[0]
        .split("\n\nThe profile has no projects")
        .next()
        .unwrap();
    assert!(
        !excerpt.contains("abcdef0123456789"),
        "the branch is masked"
    );
    // The header and ten turns are over the cap: it is cut to exactly the cap.
    assert_eq!(excerpt.chars().count(), MAX_SESSION);
}

#[tokio::test]
async fn a_labels_file_that_cannot_be_written_labels_nothing_and_counts_nothing() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    // A folder where the file goes: the save fails.
    rig.workspace.write("labels.json/x", "x").unwrap();
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert_eq!(model.users().len(), 1);
}

#[test]
fn an_answer_keeps_every_task_also_several_of_one_activity() {
    let task =
        |name: &str, activity: &str| format!(r#"{{"name":"{name}","activity":"{activity}"}}"#);
    let answer = format!(
        "[{}]",
        [
            task("Interview the first buyer", "Customer interviews"),
            task("Interview the second buyer", "Customer interviews"),
            task("Plan the quarter", "Roadmap planning")
        ]
        .join(",")
    );
    let got = read_answer(&answer, "claude-code", "s1").unwrap();
    let names: Vec<&str> = got.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Interview the first buyer",
            "Interview the second buyer",
            "Plan the quarter"
        ]
    );
}

/// A file of the labels from before the list had versions: one answer in the window, one older.
const EARLIER_LABELS: &str = r#"{"tasks":[{"tool":"claude-code","session":"old","name":"Old plan","activity":"Planning"},{"tool":"claude-code","session":"mine","name":"Old review","activity":"Planning"}],"sessions":[{"tool":"claude-code","session":"old","last":"2026-09-01T09:00:00Z"},{"tool":"claude-code","session":"mine","last":"2026-11-10T09:00:00Z"}]}"#;

#[tokio::test]
async fn answers_under_an_earlier_list_and_dead_setup_labels_are_asked_again_in_the_window() {
    let mut rig = Rig::new();
    rig.say(
        "old",
        "2026-09-01T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "mine",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "dead",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "live",
        "2026-11-10T11:00:00Z",
        Author::Person,
        "the competitors",
    );
    let findings = r#"{"trackers":[{"name":"YouTrack"}],"tasks":[{"tool":"claude-code","session":"dead","name":"Rivals","activity":"Planning"},{"tool":"claude-code","session":"live","name":"Rivals","activity":"Market analysis"}]}"#;
    rig.workspace.write("findings.json", findings).unwrap();
    rig.workspace.write(LABELS_FILE, EARLIER_LABELS).unwrap();
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!((outcome.labelled, outcome.empty), (2, 0));
    // The earlier answer in the window and the setup's dead label are asked again; the older
    // answer and the setup's live label are not, and the setup's file is left as it is.
    let mut got: Vec<(String, String)> = rig
        .labelled()
        .into_iter()
        .map(|(_, session, name)| (session, name))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("dead".to_owned(), "Compare the rivals".to_owned()),
            ("mine".to_owned(), "Plan the weekly review".to_owned()),
            ("old".to_owned(), "Old plan".to_owned()),
        ]
    );
    assert_eq!(
        rig.workspace.read_whole("findings.json", 1 << 20).unwrap(),
        findings
    );
    let labels: serde_json::Value =
        serde_json::from_str(&rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap()).unwrap();
    let list_of = |session: &str| {
        labels["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["session"] == session)
            .unwrap()["list"]
            .clone()
    };
    assert_eq!(list_of("mine"), LIST_VERSION);
    assert_eq!(list_of("old"), 1);
    // Once is enough: the next pass, also in a new process, asks nothing.
    let asked = model.users().len();
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), asked);
}

#[tokio::test]
async fn a_paused_collection_asks_nothing_and_the_sessions_are_asked_when_it_is_on_again() {
    let mut rig = Rig::new();
    rig.say(
        "mine",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "dead",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the competitors",
    );
    // No file of the labels yet, and the setup's label is dead.
    rig.workspace
        .write(
            "findings.json",
            r#"{"tasks":[{"tool":"claude-code","session":"dead","name":"Rivals","activity":"Communication"}]}"#,
        )
        .unwrap();
    rig.workspace.write(LABELS_FILE, EARLIER_LABELS).unwrap();
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":false}}"#).unwrap())
        .unwrap();
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert!(model.users().is_empty());
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
        .unwrap();
    assert_eq!(labeller.pass(now()).await.labelled, 2);
}

#[tokio::test]
async fn an_answer_under_this_list_is_kept_even_with_no_activity_of_it() {
    let mut rig = Rig::new();
    rig.say(
        "mine",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text(
        r#"[{"name":"Plan the weekly review","activity":"Planning"}]"#.to_owned(),
    ));
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), 1);
}

#[tokio::test]
async fn a_dead_setup_label_with_no_labels_file_is_asked_and_a_live_one_is_not() {
    let mut rig = Rig::new();
    rig.say(
        "dead",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "live",
        "2026-11-10T11:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.workspace
        .write(
            "findings.json",
            r#"{"tasks":[{"tool":"claude-code","session":"dead","name":"Rivals","activity":"Documentation"},{"tool":"claude-code","session":"live","name":"Plan","activity":"Roadmap planning"}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    assert_eq!(model.users().len(), 1);
    assert!(model.users()[0].contains("competitors"));
}

#[test]
fn an_answer_is_read_as_the_setup_reads_its_labels() {
    let got = read_answer(
        r#"ok [{"name":"Size it","activity":"market analysis","tool":"x","session":"y"}] done"#,
        "claude-code",
        "s1",
    )
    .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].activity, "Market analysis");
    assert!(read_answer("no list here", "claude-code", "s1").is_none());
    assert_eq!(read_answer("[]", "claude-code", "s1").unwrap().len(), 0);
}

#[tokio::test]
async fn a_session_of_several_days_is_asked_day_by_day_within_the_window_and_each_task_holds_its_day()
 {
    let mut rig = Rig::new();
    rig.say(
        "long",
        "2026-10-01T12:00:00Z",
        Author::Person,
        "an old plan",
    );
    rig.say(
        "long",
        "2026-11-09T12:00:00Z",
        Author::Person,
        "look at the competitors of Atlas",
    );
    rig.say(
        "long",
        "2026-11-11T12:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(
        outcome,
        Outcome {
            labelled: 1,
            ..Outcome::default()
        }
    );
    let users = model.users();
    assert_eq!(users.len(), 2);
    assert!(users[0].contains("competitors") && !users[0].contains("weekly"));
    assert!(users[1].contains("weekly") && !users[1].contains("competitors"));
    assert!(users.iter().all(|u| !u.contains("an old plan")));
    let text = rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap();
    let root: serde_json::Value = serde_json::from_str(&text).unwrap();
    let days: Vec<(String, i64, i64)> = root["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["name"].as_str().unwrap().to_owned(),
                t["from"].as_i64().unwrap(),
                t["to"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(days.len(), 2);
    assert_eq!(days[0].0, "Compare the rivals");
    assert_eq!(days[1].0, "Plan the weekly review");
    assert!(days[0].2 <= days[1].1);
    assert!(
        days.iter()
            .all(|(_, from, to)| (23 * 60..=25 * 60).contains(&(to - from)))
    );
}

#[tokio::test]
async fn a_session_still_going_is_labelled_after_a_while_and_again_once_it_has_grown() {
    let mut rig = Rig::new();
    rig.say(
        "live",
        "2026-11-12T11:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    rig.say(
        "live",
        "2026-11-12T11:58:00Z",
        Author::Person,
        "and its agenda",
    );
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    let first = model.users().len();
    assert!(first >= 1);
    // Not grown enough yet: not asked again.
    rig.say(
        "live",
        "2026-11-12T12:20:00Z",
        Author::Person,
        "one more point",
    );
    let later = now() + time::Duration::minutes(22);
    assert_eq!(labeller.pass(later).await, Outcome::default());
    assert_eq!(model.users().len(), first);
    // An hour after the label it is asked again, with what it has grown by.
    rig.say(
        "live",
        "2026-11-12T13:00:00Z",
        Author::Person,
        "the weekly review notes",
    );
    let later = now() + time::Duration::minutes(62);
    assert_eq!(labeller.pass(later).await.labelled, 1);
    assert!(model.users().len() > first);
    assert!(model.users().last().unwrap().contains("notes"));
}

#[tokio::test]
async fn a_repository_session_still_going_keeps_its_answer_under_the_list_before_until_it_grows() {
    let mut rig = Rig::new();
    rig.say(
        "live",
        "2026-11-12T11:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    rig.say(
        "live",
        "2026-11-12T11:58:00Z",
        Author::Person,
        "and its agenda",
    );
    rig.say(
        "live",
        "2026-11-12T12:20:00Z",
        Author::Person,
        "one more point",
    );
    rig.workspace
        .write(
            LABELS_FILE,
            r#"{"tasks":[{"tool":"claude-code","session":"live","name":"Old review","activity":"Planning"}],"sessions":[{"tool":"claude-code","session":"live","last":"2026-11-12T11:58:00Z","list":4}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    // Not grown enough yet: the answer under the list before stands for a repository.
    let later = now() + time::Duration::minutes(22);
    assert_eq!(labeller.pass(later).await, Outcome::default());
    assert!(model.users().is_empty());
    // Once it has grown it is asked again.
    rig.say(
        "live",
        "2026-11-12T13:00:00Z",
        Author::Person,
        "the weekly review notes",
    );
    let later = now() + time::Duration::minutes(62);
    assert_eq!(labeller.pass(later).await.labelled, 1);
    assert!(model.users().last().unwrap().contains("notes"));
}

#[tokio::test]
async fn a_day_with_a_quiet_hour_is_asked_part_by_part_and_the_parts_cover_it() {
    let mut rig = Rig::new();
    rig.say(
        "day",
        "2026-11-10T08:00:00Z",
        Author::Person,
        "look at the competitors of Atlas",
    );
    rig.say(
        "day",
        "2026-11-10T11:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    let model = Arc::new(Fake::default());
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    let users = model.users();
    assert_eq!(users.len(), 2);
    assert!(users[0].contains("competitors") && !users[0].contains("weekly"));
    let text = rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap();
    let root: serde_json::Value = serde_json::from_str(&text).unwrap();
    let parts: Vec<(i64, i64)> = root["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["from"].as_i64().unwrap(), t["to"].as_i64().unwrap()))
        .collect();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].1, parts[1].0);
    assert!(parts.iter().all(|(from, to)| from < to));
}

#[tokio::test]
async fn a_session_labelled_again_asks_only_the_parts_that_had_not_ended() {
    let mut rig = Rig::new();
    rig.say(
        "long",
        "2026-11-09T12:00:00Z",
        Author::Person,
        "look at the competitors of Atlas",
    );
    rig.say(
        "long",
        "2026-11-12T11:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    rig.say(
        "long",
        "2026-11-12T11:58:00Z",
        Author::Person,
        "and its agenda",
    );
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    assert_eq!(model.users().len(), 2);
    rig.say(
        "long",
        "2026-11-12T12:30:00Z",
        Author::Person,
        "one more point",
    );
    rig.say(
        "long",
        "2026-11-12T13:00:00Z",
        Author::Person,
        "the weekly review notes",
    );
    assert_eq!(
        labeller
            .pass(now() + time::Duration::minutes(62))
            .await
            .labelled,
        1
    );
    // The day of the competitors had ended: only today is asked again, and it has run past an hour
    // and a half now, so in its two windows.
    let users = model.users();
    assert_eq!(users.len(), 4);
    assert!(users[2].contains("weekly") && !users[2].contains("notes"));
    assert!(users[3].contains("notes") && !users[3].contains("competitors"));
    let names: Vec<String> = rig
        .labelled()
        .into_iter()
        .map(|(_, _, name)| name)
        .collect();
    assert!(names.contains(&"Compare the rivals".to_owned()));
    assert!(names.contains(&"Plan the weekly review".to_owned()));
}

/// A session of six hours on one day with a turn every twenty-five minutes, never quiet for an
/// hour: eight turns about the competitors, then seven about the weekly review.
fn say_a_long_stretch(rig: &mut Rig, session: &str) {
    for step in 0..15 {
        let minute = 9 * 60 + step * 25;
        let topic = if step < 8 {
            "look at the competitors of Atlas"
        } else {
            "prepare the weekly review"
        };
        rig.say(
            session,
            &format!("2026-11-10T{:02}:{:02}:00Z", minute / 60, minute % 60),
            Author::Person,
            &format!("{topic} step{step:02}"),
        );
    }
}

#[tokio::test]
async fn a_stretch_of_many_hours_is_asked_window_by_window_and_the_time_follows_the_work() {
    let mut rig = Rig::new();
    say_a_long_stretch(&mut rig, "stretch");
    let model = Arc::new(Fake::default());
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    // Four windows, each asked with its own turns and no other.
    let users = model.users();
    assert_eq!(users.len(), 4);
    let steps: Vec<Vec<usize>> = users
        .iter()
        .map(|user| {
            (0..15)
                .filter(|step| user.contains(&format!("step{step:02}")))
                .collect()
        })
        .collect();
    assert_eq!(
        steps,
        [
            vec![0, 1, 2, 3],
            vec![4, 5, 6, 7],
            vec![8, 9, 10, 11],
            vec![12, 13, 14]
        ]
    );
    // The first knows of no window before it; each next one is told the names the one before gave.
    assert!(!users[0].contains("part of a longer session"));
    assert!(users[1].contains(r#"["Compare the rivals"]"#));
    assert!(users[2].contains(r#"["Compare the rivals"]"#));
    assert!(users[3].contains(r#"["Plan the weekly review"]"#));
    // Each window's task holds its window: the windows follow one another and cover the day.
    let tasks = label_tasks(&rig);
    let spans: Vec<(i64, i64)> = tasks
        .iter()
        .map(|t| (t["from"].as_i64().unwrap(), t["to"].as_i64().unwrap()))
        .collect();
    assert_eq!(spans.len(), 4);
    for pair in spans.windows(2) {
        assert_eq!(pair[0].1, pair[1].0);
    }
    assert!((23 * 60..=25 * 60).contains(&(spans[3].1 - spans[0].0)));
    // And the Time tracker's numbers: the first 200 minutes of the 351 active ones are the rivals'
    // and the last 151 the review's, not an equal half of each minute.
    let labels: serde_json::Value =
        serde_json::from_str(&rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap()).unwrap();
    let found = construct_agent::activity::tasks::parse(&labels);
    let first = minute_number("2026-11-10T09:00").unwrap();
    let session = SessionMinutes {
        tasks: found[&("claude-code".to_owned(), "stretch".to_owned())].clone(),
        tool: "claude-code".into(),
        session: "stretch".into(),
        project: "repo".into(),
        ticket: String::new(),
        ticket_url: String::new(),
        unattended: false,
        area: String::new(),
        collection: String::new(),
        minutes: (first..first + 351).collect(),
    };
    let days = [Day {
        label: "days".into(),
        start: minute_number("2026-11-09T00:00").unwrap(),
        end: minute_number("2026-11-12T00:00").unwrap(),
    }];
    let names = std::collections::BTreeMap::from([("repo".to_owned(), "repo".to_owned())]);
    let report = calculate_named(&[session], &days, Kind::Both, Grouping::Task, &names).unwrap();
    let minutes = |name: &str| {
        report
            .groups
            .iter()
            .find(|g| g.key.starts_with(name))
            .map(|g| g.parts / PARTS_PER_MINUTE)
    };
    assert_eq!(minutes("Compare the rivals"), Some(200));
    assert_eq!(minutes("Plan the weekly review"), Some(151));
}

#[tokio::test]
async fn a_session_the_setup_labelled_as_a_whole_is_labelled_by_parts_when_it_has_several() {
    let mut rig = Rig::new();
    rig.say(
        "wide",
        "2026-11-09T12:00:00Z",
        Author::Person,
        "look at the competitors of Atlas",
    );
    rig.say(
        "wide",
        "2026-11-11T12:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    rig.say(
        "narrow",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    let findings = r#"{"tasks":[{"tool":"claude-code","session":"wide","name":"Look at rivals","activity":"Market analysis"},{"tool":"claude-code","session":"narrow","name":"Plan","activity":"Roadmap planning"}]}"#;
    rig.workspace.write("findings.json", findings).unwrap();
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    // Only the session of several parts is asked, part by part; the one of one part keeps the
    // setup's label, and the setup's file is left as it is.
    let users = model.users();
    assert_eq!(users.len(), 2);
    assert!(users.iter().all(|u| u.contains("session: wide")));
    assert_eq!(
        rig.workspace.read_whole("findings.json", 1 << 20).unwrap(),
        findings
    );
    // What the Time tracker counts is the labeller's tasks for the one, the setup's for the other.
    let labels = rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap();
    let merged = construct_agent::activity::findings::Findings::try_parse(findings)
        .unwrap()
        .with_labels(construct_agent::activity::tasks::parse(
            &serde_json::from_str(&labels).unwrap(),
        ));
    let names = |session: &str| {
        merged.tasks()[&("claude-code".to_owned(), session.to_owned())]
            .iter()
            .map(|t| t.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names("wide"),
        ["Compare the rivals", "Plan the weekly review"]
    );
    assert_eq!(names("narrow"), ["Plan"]);
    // Once is enough, also in a new process.
    let asked = model.users().len();
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), asked);
}

#[tokio::test]
async fn a_setup_label_stands_for_a_session_of_one_part_until_it_has_grown_to_several() {
    let mut rig = Rig::new();
    rig.say(
        "live",
        "2026-11-12T11:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    rig.say(
        "live",
        "2026-11-12T11:30:00Z",
        Author::Person,
        "and its agenda",
    );
    rig.workspace
        .write(
            "findings.json",
            r#"{"tasks":[{"tool":"claude-code","session":"live","name":"Plan","activity":"Roadmap planning"}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert!(model.users().is_empty());
    // Hours later it has run on for much longer than a window: it is labelled by windows now.
    for hour in 12..15 {
        rig.say(
            "live",
            &format!("2026-11-12T{hour}:00:00Z"),
            Author::Person,
            "the weekly review notes",
        );
    }
    let later = now() + time::Duration::minutes(180);
    assert_eq!(labeller.pass(later).await.labelled, 1);
    assert!(model.users().len() >= 2);
}

#[tokio::test]
async fn answers_under_the_list_before_stand_for_a_session_with_no_window_and_not_for_one_with() {
    let mut rig = Rig::new();
    rig.say(
        "short",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    rig.say(
        "short",
        "2026-11-10T09:20:00Z",
        Author::Person,
        "and its agenda",
    );
    say_a_long_stretch(&mut rig, "stretch");
    rig.workspace
        .write(
            LABELS_FILE,
            r#"{"tasks":[{"tool":"claude-code","session":"short","name":"Old review","activity":"Roadmap planning"},{"tool":"claude-code","session":"stretch","name":"Old stretch","activity":"Roadmap planning"}],"sessions":[{"tool":"claude-code","session":"short","last":"2026-11-10T09:20:00Z","list":5},{"tool":"claude-code","session":"stretch","last":"2026-11-10T14:50:00Z","list":5}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    // The session of one part is as it was; the one cut into windows is asked in each of them.
    assert_eq!(model.users().len(), 4);
    assert!(model.users().iter().all(|u| u.contains("session: stretch")));
    let names: Vec<(String, String)> = rig
        .labelled()
        .into_iter()
        .map(|(_, session, name)| (session, name))
        .collect();
    assert!(names.contains(&("short".to_owned(), "Old review".to_owned())));
    assert!(!names.iter().any(|(_, name)| name == "Old stretch"));
    assert_eq!(names.iter().filter(|(s, _)| s == "stretch").count(), 4);
    let labels: serde_json::Value =
        serde_json::from_str(&rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap()).unwrap();
    let list_of = |session: &str| {
        labels["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["session"] == session)
            .unwrap()["list"]
            .clone()
    };
    assert_eq!(list_of("short"), 5);
    assert_eq!(list_of("stretch"), LIST_VERSION);
    // Once is enough, also in a new process.
    let asked = model.users().len();
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), asked);
}

#[tokio::test]
async fn a_session_whose_assistant_names_a_ticket_is_asked_again_and_gets_all_it_created() {
    let mut rig = Rig::new();
    for session in ["filed", "plain"] {
        rig.say(
            session,
            "2026-11-10T09:00:00Z",
            Author::Person,
            "write down what we found",
        );
    }
    rig.answer(
        "filed",
        "2026-11-10T09:05:00Z",
        "I created WEB-41 and WEB-42.",
    );
    rig.answer("plain", "2026-11-10T09:05:00Z", "I wrote the notes.");
    rig.workspace
        .write(
            LABELS_FILE,
            r#"{"tasks":[{"tool":"claude-code","session":"filed","name":"Old name","activity":"Development"},{"tool":"claude-code","session":"plain","name":"Old name","activity":"Development"}],"sessions":[{"tool":"claude-code","session":"filed","last":"2026-11-10T09:05:00Z","list":7},{"tool":"claude-code","session":"plain","last":"2026-11-10T09:05:00Z","list":7}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text(
        r#"[{"name":"File bugs","activity":"Development","ticket":["WEB-41","WEB-42"]}]"#.into(),
    ));
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    let users = model.users();
    assert_eq!(users.len(), 1);
    assert!(users[0].contains("session: filed"));
    assert!(users[0].contains("I created WEB-41 and WEB-42."));
    let labels: serde_json::Value =
        serde_json::from_str(&rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap()).unwrap();
    let ticket_of = |session: &str| {
        let tasks = labels["tasks"].as_array().unwrap();
        tasks.iter().find(|t| t["session"] == session).unwrap()["ticket"].clone()
    };
    assert_eq!(ticket_of("filed"), serde_json::json!(["WEB-41", "WEB-42"]));
    assert_eq!(ticket_of("plain"), "");
    // Once is enough, also in a new process.
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), 1);
}

#[test]
fn the_instruction_takes_the_tickets_a_session_made_and_none_it_only_mentions() {
    let system = system_text();
    for rule in [
        "created or updated in the session",
        "also when only the assistant names it",
        "a list of them",
        "only mentioned",
    ] {
        assert!(system.contains(rule), "{rule}");
    }
}

/// A profile, or none while it cannot be read; it can change between passes.
struct Fixed(Mutex<Option<Known>>);

impl Fixed {
    fn new(known: Option<Known>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(known)))
    }
}

#[async_trait]
impl Profile for Fixed {
    async fn read(&self) -> Option<Known> {
        self.0.lock().unwrap().clone()
    }
}

/// The tasks of `labels.json`, as JSON.
fn label_tasks(rig: &Rig) -> Vec<serde_json::Value> {
    let text = rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap();
    let root: serde_json::Value = serde_json::from_str(&text).unwrap();
    root["tasks"].as_array().unwrap().clone()
}

#[tokio::test]
async fn the_profiles_projects_reach_the_model_and_a_task_keeps_only_one_of_them() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text(
        r#"[{"name":"Plan the review","activity":"Roadmap planning","project":"client onboarding"},
            {"name":"Write the notes","activity":"Roadmap planning","project":"Made up"},
            {"name":"Check the numbers","activity":"Roadmap planning"}]"#
            .to_owned(),
    ));
    let profile = Fixed::new(Some(Known {
        projects: vec!["Client onboarding".to_owned(), "Pricing".to_owned()],
        products: Vec::new(),
        ..Known::default()
    }));
    let outcome = rig
        .labeller(model.clone())
        .with_profile(profile)
        .pass(now())
        .await;
    assert_eq!(outcome.labelled, 1);
    let asked = model.asked.lock().unwrap().clone();
    assert!(asked[0].0.contains("`project`"));
    assert!(asked[0].1.contains(r#"["Client onboarding","Pricing"]"#));
    let projects: Vec<Option<String>> = label_tasks(&rig)
        .iter()
        .map(|t| t["project"].as_str().map(str::to_owned))
        .collect();
    // As the profile spells it; a project the profile does not have is none.
    assert_eq!(projects, [Some("Client onboarding".to_owned()), None, None]);
}

#[tokio::test]
async fn an_answer_under_the_list_before_folder_names_stands_for_a_repository_only() {
    let mut rig = Rig::new();
    rig.say(
        "repo",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say_in(
        "plain",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the weekly review",
        "",
        "/w/notes",
    );
    // The list before this one is the one that began to label such a folder's work: it stands.
    rig.say_in(
        "plain5",
        "2026-11-10T11:00:00Z",
        Author::Person,
        "the weekly review",
        "",
        "/w/notes",
    );
    rig.workspace
        .write(
            LABELS_FILE,
            r#"{"tasks":[{"tool":"claude-code","session":"repo","name":"Old review","activity":"Planning"},{"tool":"claude-code","session":"plain","name":"Old notes","activity":"Planning"},{"tool":"claude-code","session":"plain5","name":"Notes five","activity":"Planning"}],"sessions":[{"tool":"claude-code","session":"repo","last":"2026-11-10T09:00:00Z","list":4},{"tool":"claude-code","session":"plain","last":"2026-11-10T10:00:00Z","list":4},{"tool":"claude-code","session":"plain5","last":"2026-11-10T11:00:00Z","list":5}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(outcome.labelled, 1);
    assert_eq!(model.users().len(), 1);
    assert!(model.users()[0].contains("The session ran in a folder that names no project."));
    let mut got: Vec<(String, String)> = rig
        .labelled()
        .into_iter()
        .map(|(_, session, name)| (session, name))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("plain".to_owned(), "Plan the weekly review".to_owned()),
            ("plain5".to_owned(), "Notes five".to_owned()),
            ("repo".to_owned(), "Old review".to_owned()),
        ]
    );
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), 1);
}

#[tokio::test]
async fn a_folder_that_names_no_project_gets_the_models_name_and_the_next_session_reuses_it() {
    let mut rig = Rig::new();
    // A folder that is gone is in no repository.
    rig.say_in(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
        "",
        "/w/notes",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text(
        r#"[{"name":"Plan the review","activity":"Roadmap planning","project":"Quarter plan"}]"#
            .to_owned(),
    ));
    let profile = Fixed::new(Some(Known {
        projects: vec!["Pricing".to_owned()],
        ..Known::default()
    }));
    let mut labeller = rig.labeller(model.clone()).with_profile(profile);
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    assert!(model.users()[0].contains("The session ran in a folder that names no project."));

    rig.say_in(
        "b",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "the weekly review",
        "",
        "/w/notes",
    );
    model.answers(Answer::Text(
        r#"[{"name":"Check the plan","activity":"Roadmap planning","project":"quarter PLAN"}]"#
            .to_owned(),
    ));
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    assert!(model.users()[1].contains(r#"as a JSON list: ["Quarter plan"]"#));
    let projects: Vec<String> = label_tasks(&rig)
        .iter()
        .map(|t| t["project"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(projects, ["Quarter plan", "Quarter plan"]);
}

#[tokio::test]
async fn a_product_is_written_as_the_profile_or_an_earlier_label_has_it_and_a_link_is_none() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text(
        r#"[{"name":"Plan the review","activity":"Roadmap planning","product":"Atlas"}]"#
            .to_owned(),
    ));
    let profile = Fixed::new(Some(Known {
        projects: Vec::new(),
        products: vec!["Glasshouse".to_owned()],
        ..Known::default()
    }));
    let mut labeller = rig.labeller(model.clone()).with_profile(profile);
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    assert!(model.users()[0].contains(r#"The known products, as a JSON list: ["Glasshouse"]"#));

    // The next session sees the product the first one was labelled with, and its answer takes
    // the known spellings; a link is no product.
    rig.say(
        "b",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    model.answers(Answer::Text(
        r#"[{"name":"One","activity":"Roadmap planning","product":"ATLAS"},
            {"name":"Two","activity":"Roadmap planning","product":"glasshouse"},
            {"name":"Three","activity":"Roadmap planning","product":"https://example.com/pull/7"},
            {"name":"Four","activity":"Roadmap planning","product":"Orbit"}]"#
            .to_owned(),
    ));
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    assert!(model.users()[1].contains(r#"["Glasshouse","Atlas"]"#));
    let products: Vec<(String, String)> = label_tasks(&rig)
        .iter()
        .filter(|t| t["session"] == "b")
        .map(|t| {
            (
                t["name"].as_str().unwrap().to_owned(),
                t["product"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        products,
        [
            ("One".to_owned(), "Atlas".to_owned()),
            ("Two".to_owned(), "Glasshouse".to_owned()),
            ("Three".to_owned(), String::new()),
            ("Four".to_owned(), "Orbit".to_owned()),
        ]
    );
}

#[tokio::test]
async fn a_pass_waits_for_the_profile_then_labels_without_it_and_asks_again_once_it_reads() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    let profile = Fixed::new(None);
    let mut labeller = rig.labeller(model.clone()).with_profile(profile.clone());
    for _ in 0..3 {
        assert_eq!(labeller.pass(now()).await, Outcome::default());
    }
    assert!(model.users().is_empty());
    assert_eq!(labeller.pass(now()).await.labelled, 1);
    assert!(model.users()[0].contains("The profile has no projects"));
    // Not asked again while the profile still cannot be read.
    labeller.pass(now()).await;
    assert_eq!(model.users().len(), 1);

    // Once it reads, the session is asked again with it, also by a labeller that starts anew.
    *profile.0.lock().unwrap() = Some(Known {
        projects: vec!["Pricing".to_owned()],
        products: Vec::new(),
        ..Known::default()
    });
    let mut fresh = rig.labeller(model.clone()).with_profile(profile);
    assert_eq!(fresh.pass(now()).await.labelled, 1);
    assert_eq!(model.users().len(), 2);
    assert!(model.users()[1].contains(r#"["Pricing"]"#));
    // And then it stands.
    fresh.pass(now()).await;
    assert_eq!(model.users().len(), 2);
}

#[test]
fn the_work_projects_and_products_of_a_profile_are_read_each_once() {
    let body = br#"{"categories":[
        {"entity_kind":"product","facts":[{"value":{"name":"Atlas"}},{"value":{"name":"atlas"}}]},
        {"entity_kind":"skill","facts":[{"value":{"name":"Rust"}}]},
        {"entity_kind":"project","facts":[
            {"value":{"name":"Pricing","space":"work"}},
            {"value":{"name":"Garden","space":"personal"}},
            {"value":{"name":" Pricing "}},
            {"value":{"name":"Launch\nplan"}},
            {"value":{"summary":"no name"}}]}]}"#;
    assert_eq!(
        profile_known(body).unwrap(),
        Known {
            projects: vec!["Pricing".to_owned(), "Launch plan".to_owned()],
            products: vec!["Atlas".to_owned()],
            ..Known::default()
        }
    );
    assert!(profile_known(b"nope").is_none());
}
