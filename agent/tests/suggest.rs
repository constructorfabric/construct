//! The suggestions: the records that come in go to one call on the person's answerer, and what it
//! finds (a request to the person, an idea nobody did) is kept with its options. The answerer is
//! a fake that says what the test scripts.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use connectors::{Author, Role, SCREEN_TEXT, ScreenText, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::erase::{OwnStore, OwnStores};
use construct_agent::follow;
use construct_agent::ipc::{Server, request as socket_request};
use construct_agent::screen_text::ScreenTexts;
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::store::{Kind, State, Suggestions};
use construct_agent::suggest::{CALL_BYTES, Config, Outcome, Suggester};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

mod suggest_support;
use suggest_support::{NAME, name_the_person};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// An answerer that gives the scripted text, and keeps what it was asked.
#[derive(Default)]
struct Fake {
    says: Mutex<Vec<Answer>>,
    asked: Mutex<Vec<String>>,
    /// Run when a call comes in, before it answers.
    during: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Fake {
    fn says(&self, value: &Value) {
        self.says
            .lock()
            .unwrap()
            .push(Answer::Text(value.to_string()));
    }

    fn says_answer(&self, answer: Answer) {
        self.says.lock().unwrap().push(answer);
    }

    fn calls(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

#[async_trait]
impl Ask for Fake {
    async fn ask(&self, _system: &str, user: &str) -> Answer {
        self.asked.lock().unwrap().push(user.to_owned());
        if let Some(run) = self.during.lock().unwrap().as_ref() {
            run();
        }
        let mut says = self.says.lock().unwrap();
        if says.is_empty() {
            Answer::Text(json!({}).to_string())
        } else {
            says.remove(0)
        }
    }
}

struct Rig {
    root: PathBuf,
    settings: Settings,
    fake: Arc<Fake>,
    suggest: Suggester,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The person's "now" in every test: late in a day, so that the minutes the tests go back stay
/// on that day whatever the hour the suite runs at. The person's zone is UTC+2.
const NOW: &str = "2026-12-06T23:00:00+02:00";

fn clock() -> construct_agent::suggest::Clock {
    Arc::new(|| chrono::DateTime::parse_from_rfc3339(NOW).unwrap())
}

fn ago(minutes: i64) -> String {
    (OffsetDateTime::parse(NOW, &Rfc3339).unwrap() - time::Duration::minutes(minutes))
        .format(&Rfc3339)
        .unwrap()
}

fn turn(tool: &str, session: &str, minutes_ago: i64, text: &str) -> Turn {
    Turn {
        tool: tool.into(),
        session: session.into(),
        time: ago(minutes_ago),
        folder: "/w/atlas".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: text.into(),
        tools: Vec::new(),
    }
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cb-suggest-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let fake = Arc::new(Fake::default());
        let suggest = Self::suggester(&root, &settings, &fake);
        Self {
            root,
            settings,
            fake,
            suggest,
        }
    }

    fn suggester(root: &std::path::Path, settings: &Settings, fake: &Arc<Fake>) -> Suggester {
        let suggester = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings.clone(),
            fake.clone(),
            Config::default(),
        );
        suggester.set_clock(clock());
        name_the_person(&suggester);
        suggester
    }

    /// Switches on the reading of the windows, which is off until the person asks for it.
    fn windows_on(&self) {
        self.settings
            .apply(Update::parse(r#"{"collection":{"screen":true}}"#).unwrap())
            .unwrap();
    }

    /// The same data directory read again, as after a restart.
    fn reopened(&self) -> Suggester {
        Self::suggester(&self.root, &self.settings, &self.fake)
    }

    fn file(&self) -> PathBuf {
        self.root.join("data").join("suggestions.json")
    }
}

fn request(record: usize, from: &str, what: &str, quote: &str) -> Value {
    json!({
        "record": record, "kind": "request", "from": from, "to": NAME, "what": what,
        "quote": quote, "line": "I would draft the reply and send the numbers.",
        "options": [
            { "id": "do_it", "does": "Writes the numbers and drafts the reply." },
            { "id": "create_task", "does": "Creates a task in your tracker." },
            { "id": "add_item", "does": "Adds it to your list." },
            { "id": "not_an_option", "does": "Invented by the model." },
        ],
    })
}

fn idea(record: usize, what: &str, extra: &Value) -> Value {
    let mut v = json!({
        "record": record, "kind": "idea", "from": "you", "what": what,
        "quote": what, "line": "I would start it.",
        "options": [{ "id": "add_item", "does": "Adds it to your list." }],
    });
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

const ASK: &str = "Anna asks: can you send me the Q3 numbers by Friday?";

#[tokio::test]
async fn a_request_of_a_colleague_gives_one_suggestion_with_its_options() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    rig.fake.says(&json!({ "suggestions": [request(0, "Anna", "Send the Q3 numbers by Friday", "send me the Q3 numbers")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        outcome,
        Outcome {
            asked: 1,
            added: 1,
            ..Outcome::default()
        }
    );
    let list = rig.suggest.store().open_ones();
    assert_eq!(list.len(), 1);
    let s = &list[0];
    assert_eq!((s.kind, s.from.as_str()), (Kind::Request, "Anna"));
    assert_eq!(s.what, "Send the Q3 numbers by Friday");
    assert_eq!(
        (s.source.as_str(), s.session.as_str()),
        ("claude-code", "s1")
    );
    assert_eq!(s.quote, "send me the Q3 numbers");
    // The known options, each with its line, and Dismiss last; the invented one is dropped.
    let ids: Vec<&str> = s.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["do_it", "create_task", "add_item", "dismiss"]);
    assert_eq!(s.choices[0].label, "Do it");
    assert_eq!(
        s.choices[0].does,
        "Writes the numbers and drafts the reply."
    );
    // It is on the disk: a restart finds it.
    assert_eq!(rig.reopened().store().open_ones().len(), 1);
    // The asking was one call, and it held the record.
    assert_eq!(rig.fake.calls(), 1);
    assert!(rig.fake.asked.lock().unwrap()[0].contains("Q3 numbers"));
}

#[tokio::test]
async fn a_quote_that_is_not_in_the_record_is_replaced_by_the_start_of_the_record() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    rig.fake.says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "words the model made up")] }));
    rig.suggest.pass().await;
    assert_eq!(rig.suggest.store().open_ones()[0].quote, ASK);
}

#[tokio::test]
async fn the_same_request_in_a_second_source_gives_no_more() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake.says(&json!({ "suggestions": [request(0, "Anna", "Send the Q3 numbers by Friday", "Q3 numbers")] }));
    rig.suggest.pass().await;
    // The same ask in the Claude app, worded and cased differently.
    rig.suggest.offer(&turn(
        "claude-app",
        "c9",
        2,
        "Anna wrote: Q3 numbers please",
    ));
    rig.fake.says(&json!({ "suggestions": [request(0, "anna", "send the q3 numbers, by friday!", "Q3 numbers")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.known), (0, 1));
    let list = rig.suggest.store().all();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].also.len(), 1);
    assert_eq!(list[0].also[0].source, "claude-app");
}

#[tokio::test]
async fn a_request_the_answerer_names_as_a_known_one_is_the_same_suggestion() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake.says(
        &json!({ "suggestions": [request(0, "Anna", "Send the Q3 numbers by Friday", "Q3")] }),
    );
    rig.suggest.pass().await;
    let id = rig.suggest.store().all()[0].id.clone();
    rig.suggest.offer(&turn(
        "codex",
        "x1",
        1,
        "Reminder from Anna about the figures",
    ));
    let mut again = request(0, "A. Smith", "Give Anna the quarterly figures", "figures");
    again["same_as"] = id.clone().into();
    rig.fake.says(&json!({ "suggestions": [again] }));
    rig.suggest.pass().await;
    assert_eq!(rig.suggest.store().all().len(), 1);
    // The answerer was shown the known suggestion with its id.
    assert!(rig.fake.asked.lock().unwrap()[1].contains(&id));
}

#[tokio::test]
async fn an_idea_with_no_later_session_is_a_suggestion_and_with_one_it_is_none() {
    let rig = Rig::new();
    // "Let's do X tomorrow", and nothing after it on X.
    rig.suggest.offer(&turn(
        "claude-code",
        "s1",
        30,
        "Let's do the invoice export tomorrow",
    ));
    rig.fake
        .says(&json!({ "suggestions": [idea(0, "Do the invoice export", &json!({}))] }));
    rig.suggest.pass().await;
    let list = rig.suggest.store().open_ones();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].kind, list[0].from.as_str()), (Kind::Idea, "you"));

    // The same idea with a later session on it in the same batch: none.
    let other = Rig::new();
    other.suggest.offer(&turn(
        "claude-code",
        "s1",
        30,
        "Let's do the invoice export tomorrow",
    ));
    other.suggest.offer(&turn(
        "claude-code",
        "s2",
        5,
        "Start the invoice export module",
    ));
    other.fake.says(
        &json!({ "suggestions": [idea(0, "Do the invoice export", &json!({ "done_by": 1 }))] }),
    );
    other.suggest.pass().await;
    assert!(other.suggest.store().all().is_empty());

    // A "later" record that is not later does not count.
    let third = Rig::new();
    third.suggest.offer(&turn(
        "claude-code",
        "s2",
        50,
        "Start the invoice export module",
    ));
    third.suggest.offer(&turn(
        "claude-code",
        "s1",
        30,
        "Let's do the invoice export tomorrow",
    ));
    third.fake.says(
        &json!({ "suggestions": [idea(1, "Do the invoice export", &json!({ "done_by": 0 }))] }),
    );
    third.suggest.pass().await;
    assert_eq!(third.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn an_open_idea_is_closed_when_a_later_session_did_it() {
    let rig = Rig::new();
    rig.suggest.offer(&turn(
        "claude-code",
        "s1",
        60,
        "Let's do the invoice export tomorrow",
    ));
    rig.fake
        .says(&json!({ "suggestions": [idea(0, "Do the invoice export", &json!({}))] }));
    rig.suggest.pass().await;
    let id = rig.suggest.store().all()[0].id.clone();
    rig.suggest.offer(&turn(
        "claude-code",
        "s2",
        1,
        "Start the invoice export module",
    ));
    rig.fake.says(&json!({ "done": [{ "id": id, "by": 0 }] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.closed, 1);
    assert!(rig.suggest.store().open_ones().is_empty());
    // No run of Construct did it: it is out of every list.
    assert_eq!(rig.suggest.store().all()[0].state, State::Irrelevant);
}

#[tokio::test]
async fn a_dismissed_suggestion_does_not_come_back() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake.says(
        &json!({ "suggestions": [request(0, "Anna", "Send the Q3 numbers by Friday", "Q3")] }),
    );
    rig.suggest.pass().await;
    let id = rig.suggest.store().all()[0].id.clone();
    let line = rig.suggest.settle_line(&id, State::Dismissed);
    assert!(line.contains("\"dismissed\""), "{line}");
    assert!(rig.suggest.store().open_ones().is_empty());
    // Seen again, in any source and after a restart: still none.
    let again = rig.reopened();
    again.offer(&turn("codex", "x1", 1, "Anna: the Q3 numbers, Friday"));
    rig.fake.says(
        &json!({ "suggestions": [request(0, "Anna", "Send the Q3 numbers by Friday", "Q3")] }),
    );
    let outcome = again.pass().await;
    assert_eq!((outcome.added, outcome.known), (0, 1));
    assert!(again.store().open_ones().is_empty());
    // A dismissed one cannot be closed, and an unknown id is an error.
    assert!(
        rig.suggest
            .settle_line(&id, State::Closed)
            .contains("error")
    );
    assert!(
        rig.suggest
            .settle_line("nope", State::Dismissed)
            .contains("error")
    );
}

#[tokio::test]
async fn after_memory_erase_none_is_left() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rig.suggest.pass().await;
    // A turn that waits for the next pass goes too.
    rig.suggest
        .offer(&turn("claude-code", "s2", 3, "Waiting turn"));
    assert!(rig.file().exists());
    let stores = OwnStores::new(vec![Arc::new(rig.suggest.clone()) as Arc<dyn OwnStore>]);
    assert!(stores.erase().is_empty());
    assert!(!rig.file().exists());
    assert!(rig.suggest.store().all().is_empty());
    assert!(rig.reopened().store().all().is_empty());
    let calls = rig.fake.calls();
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    assert_eq!(rig.fake.calls(), calls);
}

#[tokio::test]
async fn a_pass_that_was_asking_when_the_erasure_came_keeps_nothing() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    let erasing = rig.suggest.clone();
    *rig.fake.during.lock().unwrap() = Some(Box::new(move || {
        erasing.erase().unwrap();
    }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.added, 0);
    assert!(rig.suggest.store().all().is_empty());
    assert!(!rig.file().exists());
}

#[tokio::test]
async fn the_agents_own_work_is_never_offered() {
    let rig = Rig::new();
    // A session of a run the agent started, marked by the code that starts it.
    rig.suggest.ignore("claude-code", "run-1");
    rig.suggest.offer(&turn("claude-code", "run-1", 3, ASK));
    // Typed by no person; an answer of the assistant; too old; a source whose switch is off.
    let mut unattended = turn("claude-code", "s2", 3, ASK);
    unattended.author = Author::Unattended;
    rig.suggest.offer(&unattended);
    let mut assistant = turn("claude-code", "s3", 3, ASK);
    assistant.role = Role::Assistant;
    rig.suggest.offer(&assistant);
    rig.suggest
        .offer(&turn("claude-code", "s4", 60 * 24 * 10, ASK));
    rig.settings
        .apply(Update::parse(r#"{"collection":{"codex":false}}"#).unwrap())
        .unwrap();
    rig.suggest.offer(&turn("codex", "s5", 3, ASK));
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    assert_eq!(rig.fake.calls(), 0);
    // A session marked after its turns were queued is dropped from the queue too.
    rig.suggest.offer(&turn("claude-code", "run-2", 3, ASK));
    rig.suggest.ignore("claude-code", "run-2");
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    assert_eq!(rig.fake.calls(), 0);
}

#[tokio::test]
async fn collection_turned_off_after_queueing_sends_nothing() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 3, ASK));
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":false}}"#).unwrap())
        .unwrap();
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    assert_eq!(rig.fake.calls(), 0);
}

#[tokio::test]
async fn an_unreachable_answerer_keeps_the_turns_for_the_next_pass() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 3, ASK));
    rig.fake.says_answer(Answer::Unavailable);
    let first = rig.suggest.pass().await;
    assert!(first.unavailable);
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    let second = rig.suggest.pass().await;
    assert_eq!((second.asked, second.added), (1, 1));
}

#[tokio::test]
async fn an_unreadable_answer_adds_nothing_and_the_good_items_of_a_mixed_one_stay() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 3, ASK));
    rig.fake
        .says_answer(Answer::Text("Sorry, I cannot help.".into()));
    assert!(rig.suggest.pass().await.unreadable);
    assert!(rig.suggest.store().all().is_empty());

    rig.suggest.offer(&turn("claude-code", "s1", 2, ASK));
    rig.fake.says_answer(Answer::Text(format!(
        "```json\n{}\n```",
        json!({ "suggestions": [
            { "record": "x" },
            { "record": 7, "kind": "request", "to": NAME, "what": "out of range" },
            { "record": 0, "kind": "other", "what": "unknown kind" },
            request(0, "Anna", "Send the numbers", "Q3"),
        ] })
    )));
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.added, 1);
}

#[tokio::test]
async fn the_commands_list_the_open_suggestions() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rig.suggest.pass().await;
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert_eq!(listed["suggestions"].as_array().unwrap().len(), 1);
    let id = listed["suggestions"][0]["id"].as_str().unwrap().to_owned();
    let closed: Value = serde_json::from_str(&rig.suggest.settle_line(&id, State::Closed)).unwrap();
    // Done by the person, with no run: out of sight, which the page reads as gone.
    assert_eq!(closed["suggestion"]["state"], "dismissed");
    assert_eq!(rig.suggest.store().all()[0].state, State::Irrelevant);
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert!(listed["suggestions"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn an_unreachable_answerer_after_an_erasure_or_a_marked_session_requeues_nothing() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 3, ASK));
    rig.fake.says_answer(Answer::Unavailable);
    let erasing = rig.suggest.clone();
    *rig.fake.during.lock().unwrap() = Some(Box::new(move || {
        erasing.erase().unwrap();
    }));
    assert!(rig.suggest.pass().await.unavailable);
    *rig.fake.during.lock().unwrap() = None;
    let calls = rig.fake.calls();
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    assert_eq!(rig.fake.calls(), calls);

    // A session marked while the call was out is not asked about again either.
    rig.suggest.offer(&turn("claude-code", "run-3", 3, ASK));
    rig.fake.says_answer(Answer::Unavailable);
    let marking = rig.suggest.clone();
    *rig.fake.during.lock().unwrap() =
        Some(Box::new(move || marking.ignore("claude-code", "run-3")));
    assert!(rig.suggest.pass().await.unavailable);
    *rig.fake.during.lock().unwrap() = None;
    let calls = rig.fake.calls();
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    assert_eq!(rig.fake.calls(), calls);
}

#[tokio::test]
async fn a_session_marked_while_the_call_was_out_keeps_no_suggestion() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "run-4", 3, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    let marking = rig.suggest.clone();
    *rig.fake.during.lock().unwrap() =
        Some(Box::new(move || marking.ignore("claude-code", "run-4")));
    rig.suggest.pass().await;
    assert!(rig.suggest.store().all().is_empty());
}

/// Two open suggestions (a request and an idea) and a dismissed idea, kept from three records.
async fn three_kept(rig: &Rig) -> (String, String, String) {
    rig.suggest.offer(&turn(
        "claude-code",
        "s1",
        90,
        "Let's do the invoice export tomorrow",
    ));
    rig.suggest.offer(&turn("chatgpt", "z1", 89, ASK));
    rig.suggest.offer(&turn(
        "claude-code",
        "s1",
        88,
        "Let's also do the report page",
    ));
    rig.fake.says(&json!({ "suggestions": [
        idea(0, "Do the invoice export", &json!({})),
        request(1, "Anna", "Send the Q3 numbers", "Q3"),
        idea(2, "Do the report page", &json!({})),
    ] }));
    rig.suggest.pass().await;
    let all = rig.suggest.store().all();
    assert_eq!(all.len(), 3);
    let ids = (all[0].id.clone(), all[1].id.clone(), all[2].id.clone());
    let _ = rig.suggest.settle_line(&ids.2, State::Dismissed);
    ids
}

fn states(rig: &Rig) -> Vec<State> {
    rig.suggest.store().all().iter().map(|s| s.state).collect()
}

#[tokio::test]
async fn a_verdict_needs_a_known_open_suggestion_a_known_verdict_and_a_later_record() {
    let rig = Rig::new();
    let (idea_id, request_id, dismissed) = three_kept(&rig).await;

    // An earlier record, a dismissed suggestion, an unknown id, an unknown verdict and a record
    // that is not in the batch close nothing.
    rig.suggest
        .offer(&turn("claude-code", "s0", 200, "Old note about the export"));
    rig.suggest.offer(&turn(
        "claude-code",
        "s2",
        1,
        "Start the invoice export module",
    ));
    rig.fake.says(&json!({ "done": [
        { "id": idea_id, "by": 0 },
        { "id": dismissed, "by": 1 },
        { "id": "no-such-id", "by": 1 },
        { "id": request_id, "by": 1, "verdict": "burn_it" },
        { "id": idea_id, "by": 9 },
    ] }));
    assert_eq!(rig.suggest.pass().await.closed, 0);
    assert_eq!(states(&rig), [State::Open, State::Open, State::Dismissed]);

    // A later record closes an idea.
    rig.suggest.offer(&turn(
        "claude-code",
        "s2",
        1,
        "Start the invoice export module",
    ));
    rig.fake
        .says(&json!({ "done": [{ "id": idea_id, "by": 0 }] }));
    assert_eq!(rig.suggest.pass().await.closed, 1);
    assert_eq!(rig.suggest.store().all()[0].state, State::Irrelevant);
}

#[tokio::test]
async fn a_request_is_closed_by_a_record_of_another_source_and_an_unrelated_one_changes_nothing() {
    let rig = Rig::new();
    let (idea_id, request_id, _) = three_kept(&rig).await;
    let before = rig.suggest.store().all();

    // A record that is about neither: nothing is said about it.
    rig.suggest
        .offer(&turn("codex", "c1", 2, "Fix the typo in the readme"));
    rig.fake.says(&json!({}));
    assert_eq!(rig.suggest.pass().await.closed, 0);
    assert_eq!(rig.suggest.store().all(), before);

    // A session of another tool sends the numbers: the request is closed, the idea stays.
    rig.suggest.offer(&turn(
        "codex",
        "c2",
        1,
        "I sent Anna the Q3 numbers just now",
    ));
    rig.fake
        .says(&json!({ "done": [{ "id": request_id, "by": 0, "verdict": "done" }] }));
    assert_eq!(rig.suggest.pass().await.closed, 1);
    let all = rig.suggest.store().all();
    assert_eq!(all[1].state, State::Irrelevant);
    assert_eq!(all[0], before[0]);
    assert_eq!(all[0].id, idea_id);
    assert!(
        rig.suggest
            .store()
            .open_ones()
            .iter()
            .all(|s| s.id == idea_id)
    );
}

#[tokio::test]
async fn a_request_replaced_or_refused_is_not_relevant_and_stays_out_of_every_list() {
    let rig = Rig::new();
    let (_, request_id, _) = three_kept(&rig).await;
    rig.suggest.offer(&turn(
        "chatgpt",
        "z1",
        1,
        "Anna: never mind the Q3 numbers, Boris has them",
    ));
    rig.fake.says(&json!({ "done": [
        { "id": request_id, "by": 0, "verdict": "not_relevant" },
    ] }));
    assert_eq!(rig.suggest.pass().await.closed, 1);
    assert_eq!(rig.suggest.store().all()[1].state, State::Irrelevant);
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert_eq!(listed["suggestions"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_changed_request_overwrites_the_suggestion_and_is_not_a_second_one() {
    let rig = Rig::new();
    let (_, request_id, _) = three_kept(&rig).await;
    let first = rig.suggest.store().all()[1].clone();
    rig.suggest.offer(&turn(
        "chatgpt",
        "z1",
        1,
        "Anna: the Q3 numbers are due on Monday instead",
    ));
    let mut changed = request(0, "Anna", "Send the Q3 numbers by Monday", "due on Monday");
    changed["same_as"] = json!(request_id);
    changed["changed"] = json!(true);
    rig.fake.says(&json!({ "suggestions": [changed] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.known), (0, 1));
    let all = rig.suggest.store().all();
    assert_eq!(all.len(), 3);
    let now = &all[1];
    assert_eq!(now.id, request_id);
    assert_eq!(now.what, "Send the Q3 numbers by Monday");
    assert_eq!(now.state, State::Open);
    assert_eq!(now.choices, first.choices);

    // A repeat that does not say it changed leaves the text as it is.
    rig.suggest.offer(&turn(
        "chatgpt",
        "z2",
        0,
        "Anna: reminder about the numbers",
    ));
    let mut repeat = request(0, "Anna", "Send the numbers, please", "reminder");
    repeat["same_as"] = json!(request_id);
    rig.fake.says(&json!({ "suggestions": [repeat] }));
    rig.suggest.pass().await;
    assert_eq!(
        rig.suggest.store().all()[1].what,
        "Send the Q3 numbers by Monday"
    );
}

#[tokio::test]
async fn an_item_the_text_shows_as_already_done_is_not_stored() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("chatgpt", "z1", 5, ASK));
    rig.suggest.offer(&turn(
        "chatgpt",
        "z1",
        1,
        "Anna: thanks, got the Q3 numbers",
    ));
    let mut item = request(0, "Anna", "Send the Q3 numbers", "Q3");
    item["done_by"] = json!(1);
    rig.fake.says(&json!({ "suggestions": [item] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.added, 0);
    assert!(rig.suggest.store().all().is_empty());
}

#[tokio::test]
async fn a_record_of_a_source_the_finder_has_no_code_for_closes_a_suggestion() {
    let rig = Rig::new();
    let (_, request_id, _) = three_kept(&rig).await;
    rig.suggest
        .offer(&turn("claude-app", "m1", 1, "Sent the Q3 numbers to Anna"));
    rig.fake
        .says(&json!({ "done": [{ "id": request_id, "by": 0 }] }));
    assert_eq!(rig.suggest.pass().await.closed, 1);
    assert_eq!(rig.suggest.store().all()[1].state, State::Irrelevant);
}

#[tokio::test]
async fn an_open_suggestion_nothing_came_about_stays_open() {
    let rig = Rig::new();
    let (_, _, _) = three_kept(&rig).await;
    let before = rig.suggest.store().all();
    rig.suggest
        .offer(&turn("claude-code", "s9", 1, "Rename the build script"));
    rig.fake.says(&json!({}));
    rig.suggest.pass().await;
    assert_eq!(rig.suggest.store().all(), before);
}

#[tokio::test]
async fn settling_what_is_not_open_is_an_error_and_counts_nothing() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rig.suggest.pass().await;
    let id = rig.suggest.store().all()[0].id.clone();
    assert!(
        rig.suggest
            .settle_line(&id, State::Dismissed)
            .contains("suggestion")
    );
    assert!(
        rig.suggest
            .settle_line(&id, State::Dismissed)
            .contains("no open suggestion")
    );
    assert!(
        rig.suggest
            .settle_line(&id, State::Closed)
            .contains("no open suggestion")
    );
    assert_eq!(rig.suggest.store().all()[0].state, State::Dismissed);
}

#[tokio::test]
async fn a_file_that_does_not_parse_is_kept_aside_and_erase_removes_it_and_a_failed_write_leftover()
{
    let rig = Rig::new();
    std::fs::create_dir_all(rig.root.join("data")).unwrap();
    std::fs::write(rig.file(), "{ not json").unwrap();
    let again = rig.reopened();
    assert!(again.store().all().is_empty());
    assert!(!rig.file().exists());
    let aside = rig.file().with_extension("broken");
    assert!(aside.exists(), "the unreadable file is not overwritten");
    let leftover = rig.file().with_extension("tmp");
    std::fs::write(&leftover, "quotes").unwrap();
    assert!(again.erase().is_ok());
    assert!(!aside.exists() && !leftover.exists());
}

#[tokio::test]
async fn a_suggestion_that_cannot_be_written_is_counted_as_not_kept() {
    let rig = Rig::new();
    // The data directory is a file, so the store cannot write.
    std::fs::write(rig.root.join("data"), "x").unwrap();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.dropped), (0, 1));
    assert!(rig.suggest.store().all().is_empty());
}

#[tokio::test]
async fn the_answerer_is_shown_every_open_suggestion_and_the_newest_settled_ones() {
    let rig = Rig::new();
    // 70 open requests, one pass each would be slow: one answer gives ten at most, so go in steps.
    for round in 0..7 {
        rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
        let items: Vec<Value> = (0..10)
            .map(|n| request(0, "Anna", &format!("Ask number {round} {n}"), "Q3"))
            .collect();
        rig.fake.says(&json!({ "suggestions": items }));
        rig.suggest.pass().await;
    }
    assert_eq!(rig.suggest.store().open_ones().len(), 70);
    let oldest = rig.suggest.store().all()[0].id.clone();
    rig.suggest.offer(&turn("claude-code", "s1", 1, "One more"));
    rig.suggest.pass().await;
    assert!(
        rig.fake
            .asked
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .contains(&oldest)
    );
}

#[tokio::test]
async fn all_gives_the_open_ones_newest_first_and_hides_the_dismissed_and_the_irrelevant() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake.says(&json!({ "suggestions": [
        request(0, "Anna", "First ask", "Q3"),
        request(0, "Anna", "Second ask", "Q3"),
        request(0, "Anna", "Third ask", "Q3"),
    ] }));
    rig.suggest.pass().await;
    let found: Vec<String> = rig
        .suggest
        .store()
        .all()
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(found.len(), 3);
    // The oldest is closed and the middle one dismissed; the newest stays open.
    assert!(
        rig.suggest
            .settle_line(&found[0], State::Closed)
            .contains("dismissed")
    );
    assert!(
        rig.suggest
            .settle_line(&found[1], State::Dismissed)
            .contains("dismissed")
    );
    let all: Value = serde_json::from_str(&rig.suggest.all_line()).unwrap();
    let listed: Vec<(&str, &str)> = all["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["what"].as_str().unwrap(), s["state"].as_str().unwrap()))
        .collect();
    assert_eq!(listed, [("Third ask", "open")]);
}

#[tokio::test]
async fn a_stored_turn_reaches_the_suggester_through_the_observer_and_the_combined_one() {
    let rig = Rig::new();
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = seen.clone();
    let both = follow::combine(vec![
        rig.suggest.observer(),
        Arc::new(move |_: &Turn| {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    ])
    .unwrap();
    both(&turn("claude-code", "s1", 2, ASK));
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    assert_eq!(rig.suggest.pass().await.added, 1);
    assert!(follow::combine(Vec::new()).is_none());
}

#[tokio::test]
async fn run_fires_a_pass_on_its_pause() {
    let mut rig = Rig::new();
    rig.suggest = Suggester::new(
        Suggestions::open(&rig.root.join("data")),
        rig.settings.clone(),
        rig.fake.clone(),
        Config {
            every: std::time::Duration::from_millis(20),
        },
    );
    rig.suggest.set_clock(clock());
    name_the_person(&rig.suggest);
    rig.suggest.offer(&turn("claude-code", "s1", 2, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    let task = tokio::spawn(rig.suggest.clone().run());
    for _ in 0..100 {
        if !rig.suggest.store().all().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    task.abort();
    assert_eq!(rig.suggest.store().all().len(), 1);
}

#[test]
fn the_commands_are_served_over_the_socket() {
    let rig = Rig::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rt.block_on(rig.suggest.pass());
    let path = rig.root.join("run").join("agent.sock");
    let server = Server::bind(&path)
        .unwrap()
        .with_suggest(rig.suggest.clone());
    std::thread::spawn(move || server.serve());
    let ask = |line: &str| -> Value {
        serde_json::from_str(
            &socket_request(&path, line, std::time::Duration::from_secs(5)).unwrap(),
        )
        .unwrap()
    };
    let listed = ask("suggestions-list");
    let id = listed["suggestions"][0]["id"].as_str().unwrap().to_owned();
    // The list takes no argument.
    assert!(ask("suggestions-list x")["error"].is_string());
    assert!(ask("suggestion-dismiss")["error"].is_string());
    let closed = ask(&format!("suggestion-close {id}"));
    assert_eq!(closed["suggestion"]["state"], "dismissed");
    assert!(
        ask("suggestions-list")["suggestions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // `suggestions-all` does not list it; it takes no argument either.
    let all = ask("suggestions-all");
    assert!(all["suggestions"].as_array().unwrap().is_empty());
    assert!(ask("suggestions-all x")["error"].is_string());
    // Dismissing what is settled fails.
    assert!(ask(&format!("suggestion-dismiss {id}"))["error"].is_string());
    assert_eq!(rig.suggest.store().all()[0].state, State::Irrelevant);
}

#[tokio::test]
async fn the_status_shows_what_each_pass_did_and_no_text_of_a_record() {
    let rig = Rig::new();
    let secret = "zebra-quartz-7731";
    let ask = format!("Anna: please send the numbers, {secret}");
    let status = || rig.suggest.status();

    // Before any pass: nothing is said to have run.
    assert!(status()["last"].is_null());

    // A pass with nothing queued still shows that it ran and asked about nothing.
    rig.suggest.pass().await;
    assert_eq!(status()["last"]["asked"], 0);
    assert!(status()["last"]["at"].as_str().unwrap().contains('T'));

    // One suggestion found.
    rig.suggest.offer(&turn("claude-code", "s1", 8, &ask));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rig.suggest.pass().await;
    let last = status()["last"].clone();
    assert_eq!(
        (
            last["asked"].clone(),
            last["new"].clone(),
            last["known"].clone()
        ),
        (json!(1), json!(1), json!(0))
    );

    // The same one again: a known one.
    rig.suggest.offer(&turn("claude-code", "s1", 7, &ask));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rig.suggest.pass().await;
    let last = status()["last"].clone();
    assert_eq!(
        (last["new"].clone(), last["known"].clone()),
        (json!(0), json!(1))
    );

    // An unreadable answer.
    rig.suggest.offer(&turn("claude-code", "s1", 6, &ask));
    rig.fake
        .says_answer(Answer::Text(format!("Sorry. {secret}")));
    rig.suggest.pass().await;
    let last = status()["last"].clone();
    assert_eq!(
        (
            last["asked"].clone(),
            last["unreadable"].clone(),
            last["missing"].clone()
        ),
        (json!(1), json!(1), json!(0))
    );

    // No answer at all.
    rig.suggest.offer(&turn("claude-code", "s1", 5, &ask));
    rig.fake.says_answer(Answer::Unavailable);
    rig.suggest.pass().await;
    let last = status()["last"].clone();
    assert_eq!(
        (last["unreadable"].clone(), last["missing"].clone()),
        (json!(0), json!(1))
    );

    let shown = status();
    assert_eq!(shown["recent"].as_array().unwrap().len(), 5);
    assert_eq!(shown["recent"][0], shown["last"]);
    assert_eq!(
        shown["totals"],
        json!({ "passes": 5, "asked": 4, "new": 1, "known": 1, "closed": 0,
                "unreadable": 1, "missing": 1, "dropped": 0 })
    );
    let text = shown.to_string();
    assert!(!text.contains(secret) && !text.contains("numbers") && !text.contains("Anna"));
}

#[tokio::test]
async fn only_the_last_passes_are_remembered() {
    let rig = Rig::new();
    for _ in 0..15 {
        rig.suggest.pass().await;
    }
    let shown = rig.suggest.status();
    assert_eq!(shown["recent"].as_array().unwrap().len(), 10);
    assert_eq!(shown["totals"]["passes"], 15);
}

#[test]
fn the_status_of_the_agent_carries_the_suggestions_part() {
    let rig = Rig::new();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rt.block_on(rig.suggest.pass());
    let path = rig.root.join("run").join("agent.sock");
    let server = Server::bind(&path)
        .unwrap()
        .with_suggest(rig.suggest.clone());
    std::thread::spawn(move || server.serve());
    let status: Value = serde_json::from_str(
        &socket_request(&path, "status", std::time::Duration::from_secs(5)).unwrap(),
    )
    .unwrap();
    assert_eq!(status["suggestions"]["last"]["new"], 1);
    assert_eq!(status["suggestions"]["totals"]["passes"], 1);
}

fn window(application: &str, title: &str, minutes_ago: i64, text: &str) -> ScreenText {
    ScreenText {
        time: ago(minutes_ago),
        application: application.into(),
        title: title.into(),
        address: Some("https://tracker.example/issue/ATL-7".into()),
        private: false,
        text: text.into(),
    }
}

/// The records of a call: what comes after the line `Records:`.
fn records_of(asked: &str) -> &str {
    asked.split_once("\nRecords:\n").unwrap().1
}

/// A page of `lines` lines, each of about 50 bytes and with its number in it.
fn page(lines: usize) -> String {
    let mut page = String::new();
    for n in 0..lines {
        let _ = writeln!(page, "line {n:06} of a long page that is read to the end");
    }
    page
}

#[tokio::test]
async fn a_window_text_reaches_the_answerer_whole_and_gives_a_suggestion_with_its_window() {
    let rig = Rig::new();
    rig.windows_on();
    // A page far longer than the cut of a turn used to be, with the request below its start.
    let text = format!(
        "{}Anna Petrova commented: can you send me the Q3 numbers by Friday?\n{}",
        "Menu Boards Reports Agile\n".repeat(200),
        "Footer link\n".repeat(20)
    );
    assert!(text.find("Anna Petrova").unwrap() > 5_000);
    rig.suggest
        .offer_window(&window("Google Chrome", "ATL-7 Q3 numbers", 1, &text));
    rig.fake.says(&json!({ "suggestions": [request(
        0, "Anna Petrova", "Send the Q3 numbers by Friday", "send me the Q3 numbers by Friday"
    )] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.added), (1, 1));
    // One call, with the whole text, and the window it was read from in the header.
    assert_eq!(rig.fake.calls(), 1);
    let asked = rig.fake.asked.lock().unwrap()[0].clone();
    let records = records_of(&asked);
    assert!(records.ends_with(&format!("{text}\n")), "the text is whole");
    assert!(records.contains(
        "window text, Google Chrome, \"ATL-7 Q3 numbers\" <https://tracker.example/issue/ATL-7>:"
    ));
    let s = &rig.suggest.store().open_ones()[0];
    assert_eq!((s.kind, s.from.as_str()), (Kind::Request, "Anna Petrova"));
    assert_eq!(s.source, SCREEN_TEXT);
    assert_eq!(
        s.session,
        "Google Chrome, \"ATL-7 Q3 numbers\" <https://tracker.example/issue/ATL-7>"
    );
    assert_eq!(s.quote, "send me the Q3 numbers by Friday");
}

#[tokio::test]
async fn a_long_message_of_a_chat_is_not_cut_and_a_request_at_its_end_is_seen() {
    let rig = Rig::new();
    let text = format!(
        "{}Anna asks: can you send me the Q3 numbers by Friday?",
        "Forwarded: the notes of last week's meeting.\n".repeat(300)
    );
    assert!(text.len() > 10_000);
    rig.suggest.offer(&turn("claude-code", "s1", 2, &text));
    rig.suggest.pass().await;
    let asked = rig.fake.asked.lock().unwrap()[0].clone();
    assert!(records_of(&asked).contains("send me the Q3 numbers by Friday?"));
    assert!(records_of(&asked).contains(&text));
}

#[tokio::test]
async fn a_text_longer_than_a_call_goes_in_parts_over_several_calls_and_none_of_it_is_left_out() {
    let rig = Rig::new();
    rig.windows_on();
    let text = page(5_000);
    assert!(text.len() > 2 * CALL_BYTES);
    rig.suggest
        .offer_window(&window("Safari", "A long page", 1, &text));
    let outcome = rig.suggest.pass().await;
    let asked = rig.fake.asked.lock().unwrap().clone();
    // At least three parts, one call for each, and none is bigger than a call.
    assert!(outcome.asked >= 3, "{outcome:?}");
    assert_eq!(asked.len(), outcome.asked);
    assert!(
        asked.iter().all(|a| records_of(a).len() <= CALL_BYTES),
        "a call is at most CALL_BYTES of records"
    );
    for (n, call) in asked.iter().enumerate() {
        assert!(
            records_of(call).contains(&format!("(part {} of {}):", n + 1, asked.len())),
            "{call:.300}"
        );
    }
    // Every line is in exactly one call, whole.
    let lines: Vec<&str> = text.lines().collect();
    let sent: Vec<&str> = asked
        .iter()
        .flat_map(|call| records_of(call).lines())
        .filter(|line| line.starts_with("line "))
        .collect();
    assert_eq!(sent, lines);
}

#[tokio::test]
async fn the_records_of_one_pass_go_in_as_many_calls_as_their_size_needs_and_each_keeps_its_own_numbers()
 {
    let rig = Rig::new();
    // Each is 40,000 bytes: two fit a call, three do not.
    for n in 0..5 {
        let text = format!("Request {n} from Anna.\n{}", "x".repeat(40_000));
        rig.suggest
            .offer(&turn("claude-code", &format!("s{n}"), 2, &text));
    }
    rig.fake.says(&json!({}));
    // The second call names its second record: the fourth turn, not the second.
    rig.fake
        .says(&json!({ "suggestions": [request(1, "Anna", "Do the fourth thing", "Request 3")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.added), (5, 1));
    assert_eq!(rig.fake.calls(), 3);
    assert_eq!(rig.suggest.store().open_ones()[0].session, "s3");
    // Nothing is left for the next pass.
    assert_eq!(rig.suggest.pass().await, Outcome::default());
}

#[tokio::test]
async fn an_answerer_that_is_gone_in_the_middle_of_a_pass_keeps_the_records_it_did_not_get() {
    let rig = Rig::new();
    for n in 0..3 {
        let text = format!("Request {n} from Anna.\n{}", "x".repeat(60_000));
        rig.suggest
            .offer(&turn("claude-code", &format!("s{n}"), 2, &text));
    }
    rig.fake.says(&json!({}));
    rig.fake.says_answer(Answer::Unavailable);
    let first = rig.suggest.pass().await;
    assert!(first.unavailable);
    assert_eq!(rig.fake.calls(), 2);
    // The next pass gets the second and the third, in their order.
    rig.fake.says(&json!({}));
    rig.fake.says(&json!({}));
    let second = rig.suggest.pass().await;
    assert_eq!((second.asked, second.unavailable), (2, false));
    let asked = rig.fake.asked.lock().unwrap().clone();
    assert!(records_of(&asked[2]).contains("Request 1 from Anna."));
    assert!(records_of(&asked[3]).contains("Request 2 from Anna."));
}

#[tokio::test]
async fn the_same_request_read_in_two_windows_is_one_suggestion_seen_in_both() {
    let rig = Rig::new();
    rig.windows_on();
    let item = request(
        0,
        "Anna",
        "Send the Q3 numbers by Friday",
        "send me the Q3 numbers",
    );
    rig.suggest
        .offer_window(&window("Google Chrome", "ATL-7", 3, ASK));
    rig.fake.says(&json!({ "suggestions": [item.clone()] }));
    assert_eq!(rig.suggest.pass().await.added, 1);
    rig.suggest.offer_window(&window("Slack", "Anna", 1, ASK));
    rig.fake.says(&json!({ "suggestions": [item] }));
    let second = rig.suggest.pass().await;
    assert_eq!((second.added, second.known), (0, 1));
    let list = rig.suggest.store().open_ones();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].also.len(), 1);
    assert!(list[0].also[0].session.starts_with("Slack"));
}

#[tokio::test]
async fn the_windows_of_the_app_itself_and_a_source_that_is_off_are_not_offered() {
    let rig = Rig::new();
    rig.suggest
        .offer_window(&window("Construct Browser", "Suggestions", 1, ASK));
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    rig.windows_on();
    rig.suggest
        .offer_window(&window("Google Chrome", "ATL-7", 1, ASK));
    rig.settings
        .apply(Update::parse(r#"{"collection":{"screen":false}}"#).unwrap())
        .unwrap();
    assert_eq!(rig.suggest.pass().await, Outcome::default());
    assert_eq!(rig.fake.calls(), 0);
}

#[tokio::test]
async fn a_text_kept_by_the_store_reaches_the_suggester_and_a_blank_one_does_not() {
    let rig = Rig::new();
    rig.windows_on();
    let store = ScreenTexts::new(&rig.root.join("data"));
    store.set_observer(rig.suggest.screen_text_observer());
    store.keep(window("TextEdit", "Note", 1, "   \n")).unwrap();
    store.keep(window("TextEdit", "Note", 1, ASK)).unwrap();
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the Q3 numbers", "Q3 numbers")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.added), (1, 1));
    assert_eq!(rig.suggest.store().open_ones()[0].source, SCREEN_TEXT);
}

/// A turn said `hours` before the person's now, which is 23:00 of 6 December.
fn turn_at(time: &str, text: &str) -> Turn {
    let mut t = turn("claude-code", "s1", 0, text);
    t.time = time.into();
    t
}

#[tokio::test]
async fn a_message_dated_before_today_gives_none_and_one_of_today_or_with_no_date_gives_one() {
    let rig = Rig::new();
    rig.windows_on();
    rig.suggest.offer_window(&window("Slack", "Anna", 1, ASK));
    let mut old = request(0, "Anna", "Send the Q3 numbers", "Q3");
    old["date"] = json!("2026-12-04");
    rig.fake.says(&json!({ "suggestions": [old] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.added), (1, 0));
    assert!(rig.suggest.store().all().is_empty());

    // The same message dated today, and one that shows no date.
    for (date, what) in [
        (Some("2026-12-06"), "Send the Q3 numbers"),
        (None, "Book the room"),
    ] {
        rig.suggest.offer_window(&window("Slack", "Anna", 1, ASK));
        let mut item = request(0, "Anna", what, "Q3");
        if let Some(date) = date {
            item["date"] = json!(date);
        }
        rig.fake.says(&json!({ "suggestions": [item] }));
        assert_eq!(rig.suggest.pass().await.added, 1);
    }
    assert_eq!(rig.suggest.store().open_ones().len(), 2);
}

#[tokio::test]
async fn the_answerer_is_told_the_persons_date_time_and_zone() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    rig.suggest.pass().await;
    let asked = rig.fake.asked.lock().unwrap().last().cloned().unwrap();
    assert!(
        asked.contains("2026-12-06 23:00 (Sunday, UTC+02:00)"),
        "{asked}"
    );
}

#[tokio::test]
async fn a_chat_turn_of_before_the_persons_day_starts_nothing_and_the_zone_decides_the_day() {
    let rig = Rig::new();
    // Last evening, and 00:30 of today in UTC+2 (22:30 of yesterday in UTC).
    rig.suggest.offer(&turn_at(
        "2026-12-05T20:00:00+02:00",
        "Let's do the export tomorrow",
    ));
    rig.suggest.offer(&turn_at(
        "2026-12-05T23:59:59+02:00",
        "Let's do the report tomorrow",
    ));
    assert_eq!(rig.suggest.pass().await.asked, 0);
    rig.suggest.offer(&turn_at(
        "2026-12-05T22:30:00Z",
        "Let's do the invoices tomorrow",
    ));
    rig.suggest.offer(&turn_at(
        "2026-12-06T00:00:00+02:00",
        "Let's do the page tomorrow",
    ));
    assert_eq!(rig.suggest.pass().await.asked, 2);
}

#[tokio::test]
async fn a_suggestion_open_since_yesterday_stays_open_after_a_pass_with_nothing_about_it() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the Q3 numbers", "Q3")] }));
    rig.suggest.pass().await;
    // Move it to yesterday in the file, then a pass of an unrelated record.
    let path = rig.file();
    let text = std::fs::read_to_string(&path).unwrap();
    let before = ago(5);
    assert!(text.contains(&before));
    std::fs::write(&path, text.replace(&before, "2026-12-05T20:00:00+02:00")).unwrap();
    let suggest = Rig::suggester(&rig.root, &rig.settings, &rig.fake);
    assert_eq!(suggest.store().open_ones().len(), 1);
    suggest.offer(&turn("claude-code", "s2", 2, "Rename the build script"));
    rig.fake.says(&json!({}));
    suggest.pass().await;
    assert_eq!(suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn the_answerer_is_told_the_names_of_the_person() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    rig.suggest.pass().await;
    let asked = rig.fake.asked.lock().unwrap()[0].clone();
    let who = asked.split_once("\nProfile:\n").unwrap().0;
    assert!(who.contains(&format!("- name: {NAME}")), "{who}");
}

#[tokio::test]
async fn a_request_to_someone_else_or_to_no_one_gives_none() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    let to = |what: &str, to: Option<&str>| {
        let mut item = request(0, "Anna", what, "Q3");
        match to {
            Some(to) => item["to"] = json!(to),
            None => {
                item.as_object_mut().unwrap().remove("to");
            }
        }
        item
    };
    rig.fake.says(&json!({ "suggestions": [
        to("Bob, send Anna the Q3 numbers", Some("Bob")),
        to("We need to send the Q3 numbers", None),
        to("The team should send the Q3 numbers", Some("")),
        to("Someone send the Q3 numbers", Some("the team")),
        to("Yehor Petrov, send the Q3 numbers", Some("Yehor Petrov")),
        to("You send the Q3 numbers", Some("you")),
    ] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.added), (1, 0));
    assert!(rig.suggest.store().all().is_empty());
}

#[tokio::test]
async fn a_request_to_the_person_by_name_gives_one_that_says_who_asks() {
    let rig = Rig::new();
    rig.suggest.offer(&turn(
        "claude-code",
        "s1",
        5,
        "Anna: Yehor, can you send me the Q3 numbers by Friday?",
    ));
    let mut item = request(
        0,
        "Anna",
        "Anna asks you to send the Q3 numbers by Friday",
        "Q3",
    );
    // The first name, as the message says it, is the person.
    item["to"] = json!("Yehor");
    rig.fake.says(&json!({ "suggestions": [item] }));
    assert_eq!(rig.suggest.pass().await.added, 1);
    let list = rig.suggest.store().open_ones();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].from, "Anna");
    assert_eq!(
        list[0].what,
        "Anna asks you to send the Q3 numbers by Friday"
    );
}

#[tokio::test]
async fn a_mention_of_the_person_is_the_person() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    let mut item = request(0, "Anna", "Send the Q3 numbers", "Q3");
    item["to"] = json!("@yehor");
    rig.fake.says(&json!({ "suggestions": [item] }));
    assert_eq!(rig.suggest.pass().await.added, 1);
}

#[tokio::test]
async fn an_idea_is_kept_only_when_it_is_the_persons_own() {
    let rig = Rig::new();
    rig.suggest.offer(&turn(
        "claude-code",
        "s1",
        5,
        "Anna: let's do the export tomorrow",
    ));
    let by = |what: &str, from: &str| idea(0, what, &json!({ "from": from }));
    rig.fake.says(&json!({ "suggestions": [
        by("Do the export", "Anna"),
        by("Do the report", "you"),
        by("Do the invoice", NAME),
    ] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.added, 2);
    let whats: Vec<String> = rig
        .suggest
        .store()
        .open_ones()
        .into_iter()
        .map(|s| s.what)
        .collect();
    assert!(!whats.contains(&"Do the export".to_owned()), "{whats:?}");
}

#[tokio::test]
async fn what_is_dropped_does_not_count_against_the_most_an_answer_may_add() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    let mut items: Vec<Value> = (0..12)
        .map(|n| {
            let mut item = request(0, "Anna", &format!("Send number {n}"), "Q3");
            item["to"] = json!("Bob");
            item
        })
        .collect();
    items.push(request(0, "Anna", "Send the Q3 numbers", "Q3"));
    rig.fake.says(&json!({ "suggestions": items }));
    assert_eq!(rig.suggest.pass().await.added, 1);
}
