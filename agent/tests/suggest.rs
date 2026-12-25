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
use construct_agent::forget::keep_forgetting;
use construct_agent::ipc::{Server, request as socket_request};
use construct_agent::screen_text::ScreenTexts;
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::store::{Kind, State, Suggestions};
use construct_agent::suggest::{CALL_BYTES, Config, Outcome, PER_PASS, Suggester};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

mod suggest_support;
use suggest_support::{NAME, name_the_person, show_held};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// An answerer that gives the scripted text, and keeps what it was asked.
#[derive(Default)]
struct Fake {
    says: Mutex<Vec<Answer>>,
    asked: Mutex<Vec<String>>,
    /// The instructions of each call, in order.
    systems: Mutex<Vec<String>>,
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
    async fn ask(&self, system: &str, user: &str) -> Answer {
        self.systems.lock().unwrap().push(system.to_owned());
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
            held: 1,
            ..Outcome::default()
        }
    );
    // A request is held when it is read: it is in no list.
    assert!(rig.suggest.store().open_ones().is_empty());
    assert!(rig.suggest.store().listed().is_empty());
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    show_held(&rig.suggest);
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
    assert_eq!(rig.suggest.store().held_ones()[0].quote, ASK);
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
    show_held(&rig.suggest);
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
    rig.fake.says_answer(Answer::Refused);
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.unreadable, outcome.put_back), (2, 1));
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
async fn an_unreadable_answer_is_asked_again_and_the_second_answer_gives_the_card() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 3, ASK));
    rig.fake.says_answer(Answer::Refused);
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        (outcome.unreadable, outcome.added, outcome.put_back),
        (1, 1, 0)
    );
    let asked = rig.fake.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0], asked[1]);
}

#[tokio::test]
async fn records_two_answers_could_not_read_wait_at_the_front_and_the_pass_stops() {
    let rig = Rig::new();
    for n in 0..=PER_PASS {
        rig.suggest.offer(&turn(
            "claude-code",
            &format!("s{n}"),
            3,
            &format!("note {n}"),
        ));
    }
    rig.fake.says_answer(Answer::Text("Sorry.".into()));
    rig.fake.says_answer(Answer::Refused);
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        (outcome.unreadable, outcome.put_back, outcome.given_up),
        (2, PER_PASS, 0)
    );
    assert_eq!(rig.fake.calls(), 2);
    // The next pass asks about them first, and the answer gives the card.
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "note 0")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.added), (PER_PASS + 1, 1));
    assert!(rig.fake.asked.lock().unwrap()[2].contains("note 0"));
}

#[tokio::test]
async fn a_record_no_answer_could_read_in_two_passes_is_left_out_and_the_others_go_on() {
    let rig = Rig::new();
    rig.suggest
        .offer(&turn("claude-code", "s1", 3, "first note"));
    for _ in 0..2 {
        rig.fake.says_answer(Answer::Text("Sorry.".into()));
    }
    assert_eq!(rig.suggest.pass().await.put_back, 1);
    // The second pass asks about it with a new record; neither answer can be read.
    rig.suggest.offer(&turn("claude-code", "s2", 2, ASK));
    for _ in 0..2 {
        rig.fake.says_answer(Answer::Refused);
    }
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        (outcome.asked, outcome.given_up, outcome.put_back),
        (2, 1, 1)
    );
    // Only the new record is asked about again, and it gives its card.
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.added), (1, 1));
    assert!(!rig.fake.asked.lock().unwrap()[4].contains("first note"));
}

#[tokio::test]
async fn the_commands_list_the_open_suggestions() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
    rig.fake
        .says(&json!({ "suggestions": [request(0, "Anna", "Send the numbers", "Q3")] }));
    rig.suggest.pass().await;
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert!(listed["suggestions"].as_array().unwrap().is_empty());
    show_held(&rig.suggest);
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
    // The request is held: a verdict judges it as it judges an open one.
    assert_eq!(states(&rig), [State::Open, State::Held, State::Dismissed]);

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
    // Still held: a record that changes the request does not show it.
    assert_eq!(now.state, State::Held);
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
        .says(&json!({ "done": [{ "id": request_id, "by": 0, "verdict": "done" }] }));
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
    // A held request is not shown, so the person cannot settle it.
    assert!(
        rig.suggest
            .settle_line(&id, State::Dismissed)
            .contains("no open suggestion")
    );
    assert_eq!(rig.suggest.store().all()[0].state, State::Held);
    show_held(&rig.suggest);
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
async fn the_answerer_is_shown_every_held_suggestion_and_the_newest_settled_ones() {
    let rig = Rig::new();
    // 70 held requests, one pass each would be slow: one answer gives ten at most, so go in steps.
    for round in 0..7 {
        rig.suggest.offer(&turn("claude-code", "s1", 8, ASK));
        let items: Vec<Value> = (0..10)
            .map(|n| request(0, "Anna", &format!("Ask number {round} {n}"), "Q3"))
            .collect();
        rig.fake.says(&json!({ "suggestions": items }));
        rig.suggest.pass().await;
    }
    assert_eq!(rig.suggest.store().held_ones().len(), 70);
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
    // A held request is in no list.
    let all: Value = serde_json::from_str(&rig.suggest.all_line()).unwrap();
    assert!(all["suggestions"].as_array().unwrap().is_empty());
    show_held(&rig.suggest);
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
    show_held(&rig.suggest);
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
    // A request is held back: one held, none shown, none released.
    assert_eq!(
        (
            last["held"].clone(),
            last["released"].clone(),
            last["held_now"].clone(),
            status()["held_now"].clone()
        ),
        (json!(1), json!(0), json!(1), json!(1))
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

    // Two unreadable answers: the record waits for the next pass.
    rig.suggest.offer(&turn("claude-code", "s1", 6, &ask));
    for _ in 0..2 {
        rig.fake
            .says_answer(Answer::Text(format!("Sorry. {secret}")));
    }
    rig.suggest.pass().await;
    let last = status()["last"].clone();
    assert_eq!(
        (
            last["asked"].clone(),
            last["unreadable"].clone(),
            last["put_back"].clone(),
            last["given_up"].clone(),
            last["missing"].clone()
        ),
        (json!(1), json!(2), json!(1), json!(0), json!(0))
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
        json!({ "passes": 5, "asked": 5, "new": 1, "known": 1, "closed": 0,
                "held": 1, "released": 0, "closed_held": 0,
                "unreadable": 2, "put_back": 1, "given_up": 0, "missing": 1, "dropped": 0,
                "too_old": 0, "not_theirs": 0, "superseded": 0, "bad_fields": 0 })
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
    // The status says how many are held, as numbers.
    assert_eq!(status["suggestions"]["last"]["held"], 1);
    assert_eq!(status["suggestions"]["held_now"], 1);
    assert_eq!(status["suggestions"]["totals"]["passes"], 1);
}

fn window(application: &str, title: &str, minutes_ago: i64, text: &str) -> ScreenText {
    ScreenText {
        bundle_id: String::new(),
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
    let s = &rig.suggest.store().held_ones()[0];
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
    assert_eq!(rig.suggest.store().held_ones()[0].session, "s3");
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
    // The next passes get the second and the third, in their order, a call each.
    rig.fake.says(&json!({}));
    rig.fake.says(&json!({}));
    let second = rig.suggest.pass().await;
    assert_eq!((second.asked, second.unavailable), (1, false));
    let third = rig.suggest.pass().await;
    assert_eq!((third.asked, third.unavailable), (1, false));
    let asked = rig.fake.asked.lock().unwrap().clone();
    assert!(records_of(&asked[2]).contains("Request 1 from Anna."));
    assert!(records_of(&asked[3]).contains("Request 2 from Anna."));
}

#[tokio::test]
async fn a_read_that_comes_while_a_call_is_unavailable_is_not_queued_behind_the_older_one() {
    let rig = Rig::new();
    rig.windows_on();
    rig.suggest
        .offer_window(&window("Google Chrome", "A page", 2, "Old read"));
    rig.suggest
        .offer(&turn("claude-code", "s1", 2, "A prompt for Anna"));
    rig.fake.says_answer(Answer::Unavailable);
    let reading = rig.suggest.clone();
    *rig.fake.during.lock().unwrap() = Some(Box::new(move || {
        reading.offer_window(&window("Google Chrome", "A page", 1, "New read"));
    }));
    let first = rig.suggest.pass().await;
    assert!(first.unavailable);
    assert_eq!(first.superseded, 1);
    *rig.fake.during.lock().unwrap() = None;
    rig.fake.says(&json!({}));
    rig.suggest.pass().await;
    let asked = rig.fake.asked.lock().unwrap().last().unwrap().clone();
    assert!(asked.contains("New read") && asked.contains("A prompt for Anna"));
    assert!(!asked.contains("Old read"));
}

#[tokio::test]
async fn the_parts_of_an_unanswered_long_read_all_go_back_to_the_queue() {
    let rig = Rig::new();
    rig.windows_on();
    let long = page(3_000);
    rig.suggest
        .offer_window(&window("Google Chrome", "A long page", 1, &long));
    rig.fake.says_answer(Answer::Unavailable);
    let first = rig.suggest.pass().await;
    assert!(first.unavailable);
    assert_eq!((first.asked, first.superseded), (1, 0));
    // Both parts are still queued, though the first call took only one of them.
    rig.fake.says(&json!({}));
    rig.fake.says(&json!({}));
    let mut asked = 0;
    for _ in 0..2 {
        asked += rig.suggest.pass().await.asked;
    }
    assert_eq!(asked, 2);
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
    // Seen in both places and still held: it is the same request, and the person still has it.
    assert!(rig.suggest.store().open_ones().is_empty());
    let list = rig.suggest.store().held_ones();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].also.len(), 1);
    assert!(list[0].also[0].session.starts_with("Slack"));
}

#[tokio::test]
async fn the_windows_of_the_app_itself_and_a_source_that_is_off_are_not_offered() {
    let rig = Rig::new();
    rig.suggest
        .offer_window(&window("Construct", "Suggestions", 1, ASK));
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
    assert_eq!(rig.suggest.store().held_ones()[0].source, SCREEN_TEXT);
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
    assert_eq!(rig.suggest.store().held_ones().len(), 2);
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
    show_held(&rig.suggest);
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
    let list = rig.suggest.store().held_ones();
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
async fn a_pass_counts_why_it_kept_nothing_of_what_was_found() {
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    let mut to_bob = request(0, "Anna", "Bob sends the Q3 numbers", "Q3");
    to_bob["to"] = json!("Bob");
    let mut to_no_one = request(0, "Anna", "We send the Q3 numbers", "Q3");
    to_no_one.as_object_mut().unwrap().remove("to");
    let of_anna = idea(0, "Do the export", &json!({ "from": "Anna" }));
    let mut of_yesterday = request(0, "Anna", "Send the Q2 numbers", "Q2");
    of_yesterday["date"] = json!("2026-12-05");
    rig.fake
        .says(&json!({ "suggestions": [to_bob, to_no_one, of_anna, of_yesterday] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        (outcome.added, outcome.too_old, outcome.not_theirs),
        (0, 1, 3)
    );
    let shown = rig.suggest.status();
    for part in ["last", "totals"] {
        assert_eq!(shown[part]["too_old"], 1, "{part}");
        assert_eq!(shown[part]["not_theirs"], 3, "{part}");
    }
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

// What is held, and what the next records do to it.

/// A request read from a window of `place` (an application and a title), `minutes_ago`, found by
/// the finder and so held. Returns its id.
async fn hold_from_window(rig: &Rig, application: &str, title: &str, minutes_ago: i64) -> String {
    hold_quoted(
        rig,
        application,
        title,
        minutes_ago,
        "send me the Q3 numbers",
    )
    .await
}

/// The same, with the quote the finder gives: the words from the screen, or not.
async fn hold_quoted(
    rig: &Rig,
    application: &str,
    title: &str,
    minutes_ago: i64,
    quote: &str,
) -> String {
    rig.windows_on();
    rig.suggest
        .offer_window(&window(application, title, minutes_ago, ASK));
    rig.fake.says(&json!({ "suggestions": [request(
        0, "Anna", "Send the Q3 numbers by Friday", quote
    )] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.held, outcome.released), (1, 1, 0));
    let held = rig.suggest.store().held_ones();
    assert_eq!(held.len(), 1);
    held[0].id.clone()
}

#[tokio::test]
async fn a_request_that_is_found_is_held_in_no_list_and_a_restart_keeps_it_held() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    assert!(rig.suggest.store().open_ones().is_empty());
    assert!(rig.suggest.store().listed().is_empty());
    for line in [rig.suggest.list_line(), rig.suggest.all_line()] {
        let listed: Value = serde_json::from_str(&line).unwrap();
        assert!(
            listed["suggestions"].as_array().unwrap().is_empty(),
            "{line}"
        );
    }
    // The page cannot act on what it does not show.
    assert!(
        rig.suggest
            .settle_line(&id, State::Dismissed)
            .contains("error")
    );
    assert!(rig.suggest.add_item(&id).is_err());
    assert_eq!(rig.suggest.status()["held_now"], 1);
    // A restart neither releases nor loses it; and a pass with nothing read changes nothing.
    let again = rig.reopened();
    assert_eq!(again.store().held_ones().len(), 1);
    assert!(again.store().open_ones().is_empty());
    assert_eq!(again.pass().await, Outcome::default());
    assert_eq!(again.store().held_ones()[0].id, id);
    assert_eq!(again.status()["held_now"], 1);
}

#[tokio::test]
async fn a_held_request_stays_held_while_nothing_else_is_read_however_long_it_is() {
    let rig = Rig::new();
    hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    // The same window read again, and again: he still looks at it. No waiting time releases it.
    for minutes_ago in [4, 3, 2] {
        rig.suggest
            .offer_window(&window("Zulip", "Presentation", minutes_ago, ASK));
        rig.fake.says(&json!({}));
        let outcome = rig.suggest.pass().await;
        assert_eq!((outcome.released, outcome.closed), (0, 0));
    }
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    assert!(rig.suggest.store().open_ones().is_empty());
    // A pass long after, by the clock, with nothing read, does not release it either.
    let later = Rig::suggester(&rig.root, &rig.settings, &rig.fake);
    later.set_clock(Arc::new(|| {
        chrono::DateTime::parse_from_rfc3339("2026-12-06T23:59:00+02:00").unwrap()
    }));
    assert_eq!(later.pass().await, Outcome::default());
    assert_eq!(later.store().held_ones().len(), 1);
}

#[tokio::test]
async fn a_record_of_another_place_about_other_work_releases_the_request_at_once() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    let held = rig.suggest.store().held_ones()[0].clone();
    // The terminal is worked in.
    rig.suggest.offer_window(&window(
        "Terminal",
        "claude — api",
        1,
        "Claude Code: refactoring the parser",
    ));
    rig.fake
        .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": "moved_on" }] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.released, outcome.closed, outcome.held), (1, 0, 0));
    assert!(rig.suggest.store().held_ones().is_empty());
    // It is shown now, with where it was seen and the words of the request.
    let open = rig.suggest.store().open_ones();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, id);
    assert_eq!(open[0].source, SCREEN_TEXT);
    assert_eq!(open[0].session, held.session);
    assert!(open[0].session.starts_with("Zulip"));
    assert_eq!(open[0].quote, "send me the Q3 numbers");
    assert_eq!(open[0].choices, held.choices);
    let status = rig.suggest.status();
    assert_eq!(status["last"]["released"], 1);
    assert_eq!(status["last"]["held_now"], 0);
    assert_eq!(status["totals"]["held"], 1);
    assert_eq!(status["totals"]["released"], 1);
    // It is open on the disk too.
    assert_eq!(rig.reopened().store().open_ones().len(), 1);
    // A released request is judged as an open one: a later answer closes it.
    rig.suggest
        .offer(&turn("claude-code", "s5", 0, "I sent Anna the Q3 numbers"));
    rig.fake
        .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": "done" }] }));
    assert_eq!(rig.suggest.pass().await.closed, 1);
    assert!(rig.suggest.store().open_ones().is_empty());
}

#[tokio::test]
async fn a_held_request_answered_later_in_the_same_call_is_closed_whatever_the_order_of_the_verdicts()
 {
    for moved_first in [true, false] {
        let rig = Rig::new();
        let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
        rig.suggest.offer_window(&window(
            "Finder",
            "Documents",
            2,
            "Documents\nRecents\nDownloads",
        ));
        rig.suggest.offer_window(&window(
            "TextEdit",
            "reply to Anna.txt",
            1,
            "Anna, here are the Q3 numbers you asked for.",
        ));
        let moved = json!({ "id": id, "by": 0, "verdict": "moved_on" });
        let done = json!({ "id": id, "by": 1, "verdict": "done" });
        let verdicts = if moved_first {
            json!([moved, done])
        } else {
            json!([done, moved])
        };
        rig.fake.says(&json!({ "done": verdicts }));
        let outcome = rig.suggest.pass().await;
        assert_eq!(
            (outcome.closed, outcome.released),
            (1, 0),
            "moved_on first: {moved_first}"
        );
        assert!(rig.suggest.store().open_ones().is_empty(), "{moved_first}");
        assert!(rig.suggest.store().held_ones().is_empty(), "{moved_first}");
    }
}

#[tokio::test]
async fn a_record_of_the_same_place_or_an_earlier_one_or_a_different_word_releases_nothing() {
    let rig = Rig::new();
    // The finder's quote is not the words from the screen (a sentence of its own), so a text
    // without it says nothing of the request.
    let id = hold_quoted(&rig, "Zulip", "Presentation", 5, "the figures for Q3").await;
    let moved = |by: usize| json!({ "done": [{ "id": id, "by": by, "verdict": "moved_on" }] });

    // The window it was seen in, read again later: the same place.
    rig.suggest
        .offer_window(&window("Zulip", "Presentation", 2, "Another message there"));
    rig.fake.says(&moved(0));
    assert_eq!(rig.suggest.pass().await.released, 0);

    // Another place, but read before the request: the time of the record is its own, so what was
    // queued late (a computer that slept) does not release it.
    rig.suggest
        .offer(&turn("claude-code", "s5", 30, "Refactor the parser"));
    rig.fake.says(&moved(0));
    assert_eq!(rig.suggest.pass().await.released, 0);

    // A record that is not in the batch, an unknown id and another word.
    rig.suggest
        .offer(&turn("claude-code", "s5", 1, "Refactor the parser"));
    rig.fake.says(&json!({ "done": [
        { "id": id, "by": 9, "verdict": "moved_on" },
        { "id": "no-such-id", "by": 0, "verdict": "moved_on" },
        { "id": id, "by": 0, "verdict": "later" },
    ] }));
    assert_eq!(rig.suggest.pass().await.released, 0);
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    assert!(rig.suggest.store().open_ones().is_empty());

    // A place the request was seen in too (the same request, read in another window) shows the
    // request again.
    rig.suggest.offer_window(&window("Slack", "Anna", 3, ASK));
    let mut again = request(0, "Anna", "Send the Q3 numbers by Friday", "Q3 numbers");
    again["same_as"] = json!(id);
    rig.fake.says(&json!({ "suggestions": [again] }));
    assert_eq!(rig.suggest.pass().await.known, 1);
    rig.suggest.offer_window(&window(
        "Slack",
        "Anna",
        0,
        &format!("{ASK}\nMore of that chat"),
    ));
    rig.fake.says(&moved(0));
    assert_eq!(rig.suggest.pass().await.released, 0);

    // The verdict is for a held request: an open one is left as it is.
    let release = rig.suggest.store();
    assert!(release.release(release.epoch(), &id).unwrap());
    rig.suggest
        .offer(&turn("claude-code", "s6", 0, "Refactor the parser more"));
    rig.fake.says(&moved(0));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.released, outcome.closed), (0, 0));
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn an_answer_in_the_same_chat_closes_the_held_request_and_it_is_never_shown() {
    let rig = Rig::new();
    // Claude puts a question to the person in the terminal; it is read from the window.
    rig.windows_on();
    rig.suggest.offer_window(&window(
        "Terminal",
        "claude — api",
        2,
        "Claude Code: which database do you want, Postgres or SQLite?",
    ));
    let mut ask = request(
        0,
        "Claude",
        "Choose the database",
        "which database do you want",
    );
    ask["to"] = json!(NAME);
    rig.fake.says(&json!({ "suggestions": [ask] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.held, outcome.released), (1, 0));
    let id = rig.suggest.store().held_ones()[0].id.clone();
    // The answer comes in the same chat, in seconds.
    rig.suggest
        .offer(&turn("claude-code", "s5", 1, "Postgres, please"));
    rig.fake
        .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": "done" }] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        (outcome.closed, outcome.closed_held, outcome.released),
        (1, 1, 0)
    );
    assert!(rig.suggest.store().held_ones().is_empty());
    assert!(rig.suggest.store().open_ones().is_empty());
    assert!(rig.suggest.store().listed().is_empty());
    assert_eq!(rig.suggest.store().all()[0].state, State::Irrelevant);
    // Never shown, and it does not come back when the same question is read again.
    rig.suggest.offer_window(&window(
        "Terminal",
        "claude — api",
        0,
        "Claude Code: which database do you want, Postgres or SQLite?",
    ));
    let mut again = request(
        0,
        "Claude",
        "Choose the database",
        "which database do you want",
    );
    again["to"] = json!(NAME);
    rig.fake.says(&json!({ "suggestions": [again] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.known), (0, 1));
    assert!(rig.suggest.store().open_ones().is_empty());
    let status = rig.suggest.status();
    assert_eq!(status["totals"]["held"], 1);
    assert_eq!(status["totals"]["closed_held"], 1);
    assert_eq!(status["held_now"], 0);
}

#[tokio::test]
async fn a_question_and_its_answer_in_one_call_give_no_suggestion_at_all() {
    let rig = Rig::new();
    rig.windows_on();
    rig.suggest.offer_window(&window(
        "Terminal",
        "claude — api",
        2,
        "Claude Code: which database do you want, Postgres or SQLite?",
    ));
    rig.suggest
        .offer(&turn("claude-code", "s5", 1, "Postgres, please"));
    let mut ask = request(
        0,
        "Claude",
        "Choose the database",
        "which database do you want",
    );
    ask["to"] = json!(NAME);
    ask["done_by"] = json!(1);
    // Marked as moved on too: answering wins.
    ask["moved_on_by"] = json!(1);
    rig.fake.says(&json!({ "suggestions": [ask] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.held, outcome.released), (0, 0, 0));
    assert!(rig.suggest.store().all().is_empty());
}

#[tokio::test]
async fn a_request_found_with_a_later_record_of_another_place_in_the_same_call_is_shown_at_once() {
    let rig = Rig::new();
    rig.windows_on();
    rig.suggest
        .offer_window(&window("Zulip", "Presentation", 3, ASK));
    rig.suggest
        .offer(&turn("claude-code", "s5", 1, "Refactor the parser"));
    let mut item = request(
        0,
        "Anna",
        "Send the Q3 numbers by Friday",
        "send me the Q3 numbers",
    );
    item["moved_on_by"] = json!(1);
    rig.fake.says(&json!({ "suggestions": [item.clone()] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.held, outcome.released), (1, 1, 1));
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
    assert!(rig.suggest.store().held_ones().is_empty());

    // A record that is not later, or is of the same place, holds it.
    let other = Rig::new();
    other.windows_on();
    other
        .suggest
        .offer_window(&window("Zulip", "Presentation", 3, ASK));
    other
        .suggest
        .offer_window(&window("Zulip", "Presentation", 5, "Earlier"));
    other.suggest.offer_window(&window(
        "Zulip",
        "Presentation",
        1,
        "Later, the same window",
    ));
    let mut item = request(
        0,
        "Anna",
        "Send the Q3 numbers by Friday",
        "send me the Q3 numbers",
    );
    item["moved_on_by"] = json!(1);
    other.fake.says(&json!({ "suggestions": [item.clone()] }));
    assert_eq!(other.suggest.pass().await.released, 0);
    assert_eq!(other.suggest.store().held_ones().len(), 1);
    item["same_as"] = json!(other.suggest.store().held_ones()[0].id);
    item["moved_on_by"] = json!(2);
    other
        .suggest
        .offer_window(&window("Zulip", "Presentation", 0, ASK));
    other.fake.says(&json!({ "suggestions": [item] }));
    assert_eq!(other.suggest.pass().await.released, 0);
    assert_eq!(other.suggest.store().open_ones().len(), 0);
}

#[tokio::test]
async fn with_no_answerer_the_held_stay_held_and_the_records_wait() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    rig.suggest
        .offer(&turn("claude-code", "s5", 1, "Refactor the parser"));
    rig.fake.says_answer(Answer::Unavailable);
    let outcome = rig.suggest.pass().await;
    assert!(outcome.unavailable);
    assert_eq!((outcome.released, outcome.closed), (0, 0));
    assert!(rig.suggest.store().open_ones().is_empty());
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    assert_eq!(rig.suggest.status()["last"]["held_now"], 1);
    // An answer that cannot be read is no verdict either.
    rig.fake.says_answer(Answer::Text("Sorry.".into()));
    rig.fake.says_answer(Answer::Text("Sorry.".into()));
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.put_back, 1);
    assert!(rig.suggest.store().open_ones().is_empty());
    // The record waited: the next answer judges it, and the request is shown then.
    rig.suggest
        .offer(&turn("claude-code", "s5", 0, "Refactor the parser more"));
    rig.fake
        .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": "moved_on" }] }));
    assert_eq!(rig.suggest.pass().await.released, 1);
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn the_answerer_is_told_of_the_held_requests_and_where_each_was_seen() {
    let rig = Rig::new();
    hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    rig.suggest
        .offer(&turn("claude-code", "s5", 1, "Refactor the parser"));
    rig.suggest.pass().await;
    let asked = rig.fake.asked.lock().unwrap().last().cloned().unwrap();
    let known = asked
        .split_once("Known suggestions:\n")
        .unwrap()
        .1
        .split_once("\nRecords:")
        .unwrap()
        .0;
    assert!(known.contains("request, held"), "{known}");
    assert!(
        known.contains("[seen in window Zulip, \"Presentation\""),
        "{known}"
    );
    let system = rig.fake.systems.lock().unwrap().last().cloned().unwrap();
    assert!(system.contains("moved_on"), "{system}");
    assert!(system.contains("moved_on_by"), "{system}");
    assert!(system.contains("never the menus"), "{system}");
}

#[tokio::test]
async fn an_idea_and_a_suggestion_the_person_asked_for_are_open_at_once() {
    let rig = Rig::new();
    rig.suggest.offer(&turn(
        "claude-code",
        "s1",
        30,
        "Let's do the invoice export tomorrow",
    ));
    rig.fake
        .says(&json!({ "suggestions": [idea(0, "Do the invoice export", &json!({}))] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.held), (1, 0));
    assert_eq!(rig.suggest.store().open_ones().len(), 1);

    // A suggestion the person asked for themselves is put open: it is not the finder's.
    let mut asked = rig.suggest.store().open_ones()[0].clone();
    asked.id = "asked".into();
    asked.kind = Kind::Request;
    asked.what = "Let's go with the recommendation".into();
    let store = rig.suggest.store();
    assert_eq!(
        store.put(store.epoch(), asked).unwrap(),
        construct_agent::suggest::store::Put::Added
    );
    assert_eq!(store.open_ones().len(), 2);
    assert!(store.held_ones().is_empty());
}

#[tokio::test]
async fn the_quote_is_the_words_of_the_request_and_never_the_menus_of_the_page() {
    let rig = Rig::new();
    rig.windows_on();
    let page = format!(
        "Sidebar Hide sidebar Back Forward Mode\n{}Anna: can you send me\nthe Q3 numbers by Friday?\n",
        "Menu Boards Reports\n".repeat(20)
    );
    rig.suggest
        .offer_window(&window("Google Chrome", "ATL-7", 3, &page));
    // The answerer joined the two lines of the message with a space and changed the case.
    let item = request(
        0,
        "Anna",
        "Send the Q3 numbers by Friday",
        "Can you send me the Q3 numbers by Friday?",
    );
    rig.fake.says(&json!({ "suggestions": [item] }));
    rig.suggest.pass().await;
    let held = rig.suggest.store().held_ones();
    assert_eq!(held[0].quote, "Can you send me the Q3 numbers by Friday?");

    // A quote that is not in the page at all: the request in one sentence, not the page start.
    rig.suggest
        .offer_window(&window("Google Chrome", "ATL-8", 2, &page));
    let item = request(0, "Boris", "Review the Q3 deck", "words the model made up");
    rig.fake.says(&json!({ "suggestions": [item] }));
    rig.suggest.pass().await;
    let quote = &rig.suggest.store().held_ones()[1].quote;
    assert_eq!(quote, "Review the Q3 deck");
    assert!(!quote.contains("Sidebar"));
}

#[tokio::test]
async fn nothing_of_a_record_goes_to_the_status_when_requests_are_held_and_released() {
    let rig = Rig::new();
    let secret = "zebra-quartz-7731";
    rig.windows_on();
    rig.suggest.offer_window(&window(
        "Zulip",
        "Presentation",
        3,
        &format!("Anna: please send the numbers, {secret}"),
    ));
    let mut item = request(0, "Anna", "Send the numbers", "please send the numbers");
    item["moved_on_by"] = json!(1);
    rig.suggest
        .offer(&turn("claude-code", "s5", 1, "Refactor the parser"));
    rig.fake.says(&json!({ "suggestions": [item] }));
    rig.suggest.pass().await;
    let text = rig.suggest.status().to_string();
    assert!(!text.contains(secret) && !text.contains("numbers") && !text.contains("Anna"));
    assert!(
        !text.contains("Zulip") && !text.contains("parser"),
        "{text}"
    );
}

// What the person's next place shows, with no new text, a verdict that is not one, a field of
// the wrong type, and the places a request was seen in.

/// A read of a window whose text has not changed since the last one: its place and the time,
/// no text.
fn presence(application: &str, title: &str, minutes_ago: i64) -> ScreenText {
    window(application, title, minutes_ago, "")
}

/// A record of a terminal, later than the request.
fn later_work(rig: &Rig, minutes_ago: i64) {
    rig.suggest.offer_window(&window(
        "Terminal",
        "claude — api",
        minutes_ago,
        "Claude Code: refactoring the parser",
    ));
}

#[tokio::test]
async fn a_window_read_with_no_new_text_releases_a_held_request_with_no_call() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    let calls = rig.fake.calls();
    // An idle terminal whose text is the one already kept: its place and time come, no text.
    rig.suggest
        .offer_window(&presence("Terminal", "claude — api", 1));
    assert!(rig.suggest.store().held_ones().is_empty());
    let open = rig.suggest.store().open_ones();
    assert_eq!((open.len(), open[0].id.as_str()), (1, id.as_str()));
    assert!(open[0].session.starts_with("Zulip"));
    // Nothing is asked, and the next pass counts what was shown.
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.released, outcome.asked), (1, 0));
    assert_eq!(rig.fake.calls(), calls);
    assert_eq!(rig.suggest.status()["last"]["released"], 1);
    assert_eq!(rig.suggest.status()["totals"]["released"], 1);
    // It is on the disk, and the pass after counts nothing more.
    assert_eq!(rig.reopened().store().open_ones().len(), 1);
    assert_eq!(rig.suggest.pass().await.released, 0);
}

#[tokio::test]
async fn a_window_read_with_no_new_text_before_the_request_was_found_releases_it_when_found() {
    let rig = Rig::new();
    rig.windows_on();
    rig.suggest
        .offer_window(&window("Zulip", "Presentation", 5, ASK));
    // The person goes on while the finder has not looked yet.
    rig.suggest
        .offer_window(&presence("Terminal", "claude — api", 1));
    rig.fake.says(&json!({ "suggestions": [request(
        0, "Anna", "Send the Q3 numbers by Friday", "send me the Q3 numbers"
    )] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.held, outcome.released), (1, 1, 1));
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
    assert!(rig.suggest.store().held_ones().is_empty());
}

#[tokio::test]
async fn a_read_of_the_same_place_an_earlier_time_or_a_place_it_was_seen_in_releases_nothing() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    // The same window with an unread counter in its title.
    rig.suggest
        .offer_window(&presence("Zulip", "(3) Presentation", 2));
    // Another place, but a time before the request.
    rig.suggest
        .offer_window(&presence("Terminal", "claude — api", 30));
    assert_eq!(rig.suggest.store().held_ones().len(), 1);

    // The same request seen again in a second window: its place too.
    rig.suggest.offer_window(&window("Slack", "Anna", 3, ASK));
    let mut again = request(
        0,
        "Anna",
        "Send the Q3 numbers by Friday",
        "send me the Q3 numbers",
    );
    again["same_as"] = json!(id);
    rig.fake.says(&json!({ "suggestions": [again] }));
    assert_eq!(rig.suggest.pass().await.known, 1);
    rig.suggest.offer_window(&presence("Slack", "Anna", 0));
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    assert!(rig.suggest.store().open_ones().is_empty());

    // Another place and a later time releases it.
    rig.suggest
        .offer_window(&presence("Terminal", "claude — api", 0));
    assert!(rig.suggest.store().held_ones().is_empty());
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn a_window_read_with_no_text_asks_nothing_and_keeps_nothing_when_windows_are_off() {
    let rig = Rig::new();
    // The person did not switch the window texts on.
    rig.suggest
        .offer_window(&presence("Terminal", "claude — api", 1));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.released), (0, 0));
    assert_eq!(rig.fake.calls(), 0);
}

#[tokio::test]
async fn an_unread_counter_or_a_spinner_in_a_title_does_not_make_another_place() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "(3) Presentation", 5).await;
    let held = rig.suggest.store().held_ones()[0].clone();
    // The place keeps no counter.
    assert!(!held.session.contains("(3)"), "{}", held.session);
    let moved = || json!({ "done": [{ "id": id, "by": 0, "verdict": "moved_on" }] });
    // The same window with another count, and with its text changed: still the same place.
    for (n, title) in [
        "(4) Presentation",
        "(12) Presentation",
        "[2] Presentation",
        "Presentation",
    ]
    .into_iter()
    .enumerate()
    {
        let minutes = 4 - i64::try_from(n).unwrap();
        rig.suggest.offer_window(&window(
            "Zulip",
            title,
            minutes.max(1),
            &format!("{ASK}\nAnother message {n}"),
        ));
        rig.fake.says(&moved());
        assert_eq!(rig.suggest.pass().await.released, 0, "{title}");
        rig.suggest
            .offer_window(&presence("Zulip", title, minutes.max(1)));
    }
    assert_eq!(rig.suggest.store().held_ones().len(), 1);

    // A spinner glyph that turns, in a terminal title.
    let rig = Rig::new();
    let _ = hold_from_window(&rig, "Terminal", "✳ Claude Code", 5).await;
    for title in [
        "✶ Claude Code",
        "✻ Claude Code",
        "· Claude Code",
        "⠙ Claude Code",
    ] {
        rig.suggest.offer_window(&presence("Terminal", title, 1));
    }
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    // Another conversation of a chat whose title is its name is another title, so another place.
    rig.suggest
        .offer_window(&presence("Terminal", "Claude Code — other project", 0));
    assert!(rig.suggest.store().held_ones().is_empty());
}

#[tokio::test]
async fn in_an_application_with_one_title_a_conversation_that_shows_no_request_releases_it() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Slack", "Slack", 5).await;
    let moved = || json!({ "done": [{ "id": id, "by": 0, "verdict": "moved_on" }] });
    // The same window and the same title, and still the request on it: it stays held.
    rig.suggest.offer_window(&window(
        "Slack",
        "Slack",
        3,
        &format!("{ASK}\nBob: lunch at noon?"),
    ));
    rig.fake.says(&moved());
    assert_eq!(rig.suggest.pass().await.released, 0);
    // Another conversation in it, which shows the person on other work: shown.
    rig.suggest.offer_window(&window(
        "Slack",
        "Slack",
        1,
        "Bob: the deploy finished, the dashboards look fine",
    ));
    rig.fake.says(&moved());
    assert_eq!(rig.suggest.pass().await.released, 1);
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn a_held_request_is_closed_only_by_a_done_or_not_relevant_verdict() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    // No verdict, a null one, an empty one, an unknown word and a verdict of another type: the
    // request stays held, whatever the record is.
    let verdicts = [
        json!({ "id": id, "by": 0 }),
        json!({ "id": id, "by": 0, "verdict": null }),
        json!({ "id": id, "by": 0, "verdict": "" }),
        json!({ "id": id, "by": 0, "verdict": "later" }),
        json!({ "id": id, "by": 0, "verdict": 5 }),
        json!({ "id": id, "by": 0, "verdict": false }),
    ];
    for (n, verdict) in verdicts.into_iter().enumerate() {
        // The same place, so that nothing else releases it.
        rig.suggest.offer_window(&window(
            "Zulip",
            "Presentation",
            4,
            &format!("{ASK}\nMore {n}"),
        ));
        rig.fake.says(&json!({ "done": [verdict] }));
        let outcome = rig.suggest.pass().await;
        assert_eq!((outcome.closed, outcome.released), (0, 0), "{n}");
        assert_eq!(rig.suggest.store().held_ones().len(), 1, "{n}");
    }
    // A verdict of a wrong type is a field left off, and counted.
    assert_eq!(rig.suggest.status()["totals"]["bad_fields"], 2);
    // The words that close it close it, in any case.
    for word in ["Done", "NOT-RELEVANT"] {
        let rig = Rig::new();
        let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
        rig.suggest
            .offer(&turn("claude-code", "s5", 1, "I sent Anna the Q3 numbers"));
        rig.fake
            .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": word }] }));
        let outcome = rig.suggest.pass().await;
        assert_eq!((outcome.closed, outcome.closed_held), (1, 1), "{word}");
        assert!(rig.suggest.store().held_ones().is_empty());
        assert!(rig.suggest.store().open_ones().is_empty());
    }
}

#[tokio::test]
async fn moved_on_is_read_in_any_case_with_a_dash_or_a_space() {
    for word in ["moved_on", "Moved_on", "MOVED-ON", "moved-on", " Moved On "] {
        let rig = Rig::new();
        let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
        later_work(&rig, 1);
        rig.fake
            .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": word }] }));
        let outcome = rig.suggest.pass().await;
        assert_eq!((outcome.released, outcome.closed), (1, 0), "{word}");
        assert_eq!(rig.suggest.store().open_ones().len(), 1, "{word}");
    }
}

#[tokio::test]
async fn a_record_number_or_a_field_of_the_wrong_type_costs_the_field_not_the_suggestion() {
    let bad = [
        json!(-1),
        json!(false),
        json!(1.5),
        json!([1]),
        json!({ "n": 1 }),
    ];
    for field in ["done_by", "moved_on_by"] {
        for value in &bad {
            let rig = Rig::new();
            rig.windows_on();
            rig.suggest
                .offer_window(&window("Zulip", "Presentation", 5, ASK));
            later_work(&rig, 1);
            let mut item = request(
                0,
                "Anna",
                "Send the Q3 numbers by Friday",
                "send me the Q3 numbers",
            );
            item[field] = value.clone();
            rig.fake.says(&json!({ "suggestions": [item] }));
            let outcome = rig.suggest.pass().await;
            // The request is kept, held, with the field left off.
            assert_eq!(
                (
                    outcome.added,
                    outcome.held,
                    outcome.released,
                    outcome.bad_fields
                ),
                (1, 1, 0, 1),
                "{field} {value}"
            );
            assert_eq!(rig.suggest.store().held_ones().len(), 1);
            assert_eq!(rig.suggest.status()["totals"]["bad_fields"], 1);
        }
    }
    // The other fields of the item are read as before, and a number in a string is the number.
    let rig = Rig::new();
    rig.windows_on();
    rig.suggest
        .offer_window(&window("Zulip", "Presentation", 5, ASK));
    later_work(&rig, 1);
    let mut item = request(
        0,
        "Anna",
        "Send the Q3 numbers by Friday",
        "send me the Q3 numbers",
    );
    item["moved_on_by"] = json!("1");
    item["changed"] = json!("yes");
    rig.fake.says(&json!({ "suggestions": [item] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        (outcome.added, outcome.released, outcome.bad_fields),
        (1, 1, 1)
    );
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn a_verdict_by_the_same_request_seen_again_in_a_second_window_does_not_release_it() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    // The same request, in other words, in a second window; the answerer finds it again and also
    // says the person moved on by that very record.
    rig.suggest.offer_window(&window(
        "Slack",
        "Anna",
        2,
        "Anna: could you send the Q3 figures today",
    ));
    let mut again = request(
        0,
        "Anna",
        "Send the Q3 numbers by Friday",
        "send the Q3 figures today",
    );
    again["same_as"] = json!(id);
    rig.fake.says(&json!({
        "suggestions": [again],
        "done": [{ "id": id, "by": 0, "verdict": "moved_on" }],
    }));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.known, outcome.released), (1, 0));
    let held = rig.suggest.store().held_ones();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].also.len(), 1);
    assert!(held[0].also[0].session.starts_with("Slack"));
}

#[tokio::test]
async fn a_request_that_is_rewritten_keeps_the_place_it_was_first_seen_in() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    let first = rig.suggest.store().held_ones()[0].session.clone();
    rig.suggest
        .offer_window(&window("Slack", "Anna", 2, "Anna: make it the Q4 numbers"));
    let mut changed = request(
        0,
        "Anna",
        "Send the Q4 numbers by Friday",
        "make it the Q4 numbers",
    );
    changed["same_as"] = json!(id);
    changed["changed"] = json!(true);
    rig.fake.says(&json!({ "suggestions": [changed] }));
    rig.suggest.pass().await;
    let held = rig.suggest.store().held_ones();
    assert_eq!(held.len(), 1);
    assert!(held[0].what.contains("Q4"));
    assert!(held[0].session.starts_with("Slack"));
    assert!(
        held[0].also.iter().any(|a| a.session == first),
        "{:?}",
        held[0].also
    );
    // The first place is still a place it was seen in: the person there is not gone.
    rig.suggest
        .offer_window(&presence("Zulip", "(2) Presentation", 1));
    rig.suggest.offer_window(&presence("Slack", "Anna", 0));
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    rig.suggest
        .offer_window(&presence("Terminal", "claude — api", 0));
    assert!(rig.suggest.store().held_ones().is_empty());
}

#[test]
fn the_pass_runs_every_twenty_seconds_by_default() {
    assert_eq!(Config::default().every, std::time::Duration::from_secs(20));
}

#[test]
fn a_place_has_no_unread_counter_and_no_spinner() {
    use construct_agent::suggest::store::plain_place;
    for (title, plain) in [
        ("(3) Inbox - Gmail", "Inbox - Gmail"),
        ("Inbox (1,234) - Gmail", "Inbox - Gmail"),
        ("(99+) Zulip", "Zulip"),
        ("[2] Anna | Slack", "Anna | Slack"),
        ("Slack - 3 new messages", "Slack - messages"),
        ("✳ Claude Code", "Claude Code"),
        ("⠹ Claude Code", "Claude Code"),
        ("Plan (v2) review", "Plan (v2) review"),
        ("Quarter 3 numbers", "Quarter 3 numbers"),
    ] {
        assert_eq!(plain_place(title), plain, "{title}");
    }
}

#[tokio::test]
async fn a_request_typed_in_a_session_is_left_to_the_finder_by_a_mark() {
    let rig = Rig::new();
    rig.windows_on();
    // A paste into a coding session, on which Claude started: a mark of another place later
    // shows nothing of the work being handed over.
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    rig.fake.says(&json!({ "suggestions": [request(
        0, "Anna", "Send the Q3 numbers by Friday", "send me the Q3 numbers"
    )] }));
    // The mark comes before the request is found, and again after.
    rig.suggest
        .offer_window(&presence("Terminal", "claude - api", 2));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.added, outcome.held, outcome.released), (1, 1, 0));
    rig.suggest
        .offer_window(&presence("Terminal", "claude - api", 1));
    rig.suggest
        .offer_window(&presence("Construct", "Suggestions", 0));
    assert_eq!(rig.suggest.pass().await.released, 0);
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    assert!(rig.suggest.store().open_ones().is_empty());
    // The finder's own verdict on a record of another place releases it, as before.
    later_work(&rig, 0);
    let id = rig.suggest.store().held_ones()[0].id.clone();
    rig.fake
        .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": "moved_on" }] }));
    assert_eq!(rig.suggest.pass().await.released, 1);
}

#[tokio::test]
async fn from_the_place_of_a_request_moved_on_needs_its_words_from_the_screen_and_gone() {
    let moved = |id: &str| json!({ "done": [{ "id": id, "by": 0, "verdict": "moved_on" }] });
    // The words are on the screen and are gone from a later read of the same window (a chat
    // that shows another conversation): it is released.
    let rig = Rig::new();
    let id = hold_quoted(&rig, "Slack", "Slack", 5, "send me the Q3 numbers").await;
    rig.suggest
        .offer_window(&window("Slack", "Slack", 1, "Bob: lunch at noon?"));
    rig.fake.says(&moved(&id));
    assert_eq!(rig.suggest.pass().await.released, 1);
    // The quote is the finder's sentence and was never on the screen: a text without it says
    // nothing, so a scrolled chat and a sloppy verdict leave it held.
    let rig = Rig::new();
    let id = hold_quoted(&rig, "Slack", "Slack", 5, "the figures for Q3").await;
    rig.suggest
        .offer_window(&window("Slack", "Slack", 1, "Bob: lunch at noon?"));
    rig.fake.says(&moved(&id));
    assert_eq!(rig.suggest.pass().await.released, 0);
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    // The quote is too short to tell it is gone.
    let rig = Rig::new();
    let id = hold_quoted(&rig, "Slack", "Slack", 5, "Q3 numbers").await;
    rig.suggest
        .offer_window(&window("Slack", "Slack", 1, "Bob: lunch at noon?"));
    rig.fake.says(&moved(&id));
    assert_eq!(rig.suggest.pass().await.released, 0);
    // The words are still there.
    let rig = Rig::new();
    let id = hold_quoted(&rig, "Slack", "Slack", 5, "send me the Q3 numbers").await;
    rig.suggest.offer_window(&window(
        "Slack",
        "Slack",
        1,
        &format!("{ASK}\nAlex: typing a reply"),
    ));
    rig.fake.says(&moved(&id));
    assert_eq!(rig.suggest.pass().await.released, 0);
    // A request typed in a session is never released by a record of that session.
    let rig = Rig::new();
    rig.suggest.offer(&turn("claude-code", "s1", 5, ASK));
    rig.fake.says(&json!({ "suggestions": [request(
        0, "Anna", "Send the Q3 numbers by Friday", "send me the Q3 numbers"
    )] }));
    rig.suggest.pass().await;
    let id = rig.suggest.store().held_ones()[0].id.clone();
    rig.suggest
        .offer(&turn("claude-code", "s1", 1, "Rename the build script"));
    rig.fake.says(&moved(&id));
    assert_eq!(rig.suggest.pass().await.released, 0);
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
}

#[tokio::test]
async fn a_reply_waiting_in_the_queue_keeps_a_mark_from_showing_the_card_for_a_moment() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    // The person answers in the window and goes to the terminal; the reply waits to be asked.
    rig.suggest.offer_window(&window(
        "Zulip",
        "Presentation",
        2,
        &format!("{ASK}\nAlex: sending them now"),
    ));
    rig.suggest
        .offer_window(&presence("Terminal", "claude - api", 1));
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
    assert!(rig.suggest.store().open_ones().is_empty());
    // The pass reads the reply and closes the request: it is never shown.
    rig.fake
        .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": "done" }] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(
        (outcome.closed, outcome.closed_held, outcome.released),
        (1, 1, 0)
    );
    assert!(rig.suggest.store().open_ones().is_empty());
    assert!(rig.suggest.store().held_ones().is_empty());
}

#[tokio::test]
async fn a_mark_that_comes_while_the_pass_is_asking_waits_for_its_answer() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    rig.suggest.offer_window(&window(
        "Zulip",
        "Presentation",
        2,
        &format!("{ASK}\nAlex: sending them now"),
    ));
    // The reply is out of the queue, in the call, when the person goes to the terminal.
    let marking = rig.suggest.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let looked = seen.clone();
    *rig.fake.during.lock().unwrap() = Some(Box::new(move || {
        marking.offer_window(&presence("Terminal", "claude - api", 1));
        looked
            .lock()
            .unwrap()
            .push(marking.store().open_ones().len());
    }));
    rig.fake
        .says(&json!({ "done": [{ "id": id, "by": 0, "verdict": "done" }] }));
    let outcome = rig.suggest.pass().await;
    assert_eq!(*seen.lock().unwrap(), [0]);
    assert_eq!((outcome.closed_held, outcome.released), (1, 0));
    assert!(rig.suggest.store().open_ones().is_empty());
    // With no verdict on the reply it is shown at the end of the pass.
    let rig = Rig::new();
    let _ = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    rig.suggest.offer_window(&window(
        "Zulip",
        "Presentation",
        2,
        &format!("{ASK}\nAlex: typing"),
    ));
    let marking = rig.suggest.clone();
    *rig.fake.during.lock().unwrap() = Some(Box::new(move || {
        marking.offer_window(&presence("Terminal", "claude - api", 1));
    }));
    rig.fake.says(&json!({}));
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.released, 1);
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn a_window_of_the_app_itself_gives_a_mark_and_no_text() {
    let rig = Rig::new();
    let id = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    let calls = rig.fake.calls();
    // The Suggestions page is opened: its text is read by the screen reader but never taken.
    let secret = "the text of the page of this app";
    rig.suggest
        .offer_window(&window("Construct", "Suggestions", 1, secret));
    let open = rig.suggest.store().open_ones();
    assert_eq!((open.len(), open[0].id.as_str()), (1, id.as_str()));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.released), (0, 1));
    assert_eq!(rig.fake.calls(), calls);
    assert!(!rig.suggest.status().to_string().contains(secret));
    // Nothing of it is asked later either.
    rig.suggest
        .offer_window(&window("Construct", "Suggestions", 0, secret));
    rig.fake.says(&json!({}));
    rig.suggest.pass().await;
    assert_eq!(rig.fake.calls(), calls);
    // With the window texts off it is no mark.
    let rig = Rig::new();
    rig.suggest
        .offer_window(&window("Construct", "Suggestions", 0, secret));
    assert_eq!(rig.suggest.pass().await.released, 0);
}

#[tokio::test]
async fn erasing_the_memory_forgets_the_places_the_person_was_in() {
    let rig = Rig::new();
    let _ = hold_from_window(&rig, "Zulip", "Presentation", 5).await;
    rig.suggest
        .offer_window(&presence("Terminal", "claude - api", 1));
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
    // A release that was not counted yet, and the marks, are gone with the data.
    let stores = OwnStores::new(vec![Arc::new(rig.suggest.clone()) as Arc<dyn OwnStore>]);
    assert!(stores.erase().is_empty());
    assert_eq!(rig.suggest.pass().await.released, 0);
    // A request found now is not released by a place the person was in before the erasure.
    let _ = hold_from_window(&rig, "Zulip", "Presentation", 3).await;
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.released, 0);
    assert_eq!(rig.suggest.store().held_ones().len(), 1);
}

// What is no longer allowed to be read is forgotten.

const ZULIP_AND_SLACK: &str = r#"{"reads":{"apps":[
    {"bundle_id":"test.Zulip","name":"Zulip","on":true},
    {"bundle_id":"test.Slack","name":"Slack","on":true}]}}"#;
const ZULIP_OFF: &str = r#"{"reads":{"apps":[{"bundle_id":"test.Zulip","on":false}]}}"#;

#[tokio::test]
async fn a_queued_window_text_from_a_place_switched_off_is_dropped() {
    let rig = Rig::new();
    rig.windows_on();
    rig.settings
        .apply(Update::parse(ZULIP_AND_SLACK).unwrap())
        .unwrap();
    keep_forgetting(&rig.settings, None, Some(rig.suggest.clone()), None);
    rig.suggest
        .offer_window(&window("Zulip", "Presentation", 3, ASK));
    rig.suggest.offer_window(&window("Slack", "Anna", 2, ASK));
    rig.settings
        .apply(Update::parse(ZULIP_OFF).unwrap())
        .unwrap();
    rig.fake.says(&json!({}));
    rig.suggest.pass().await;
    assert_eq!(rig.fake.calls(), 1);
    let asked = rig.fake.asked.lock().unwrap()[0].clone();
    assert!(asked.contains("window text, Slack"), "{asked}");
    assert!(!asked.contains("Zulip"), "{asked}");
}

#[tokio::test]
async fn an_open_and_a_held_suggestion_seen_in_a_place_switched_off_are_dismissed() {
    let rig = Rig::new();
    rig.windows_on();
    rig.settings
        .apply(Update::parse(ZULIP_AND_SLACK).unwrap())
        .unwrap();
    let subjects = [
        "the Q3 numbers",
        "the hiring plan",
        "the audit notes",
        "the launch deck",
    ];
    let places = [
        ("Zulip", "Presentation"),
        ("Zulip", "Standup"),
        ("Slack", "Anna"),
        ("Slack", "Ben"),
    ];
    let mut items = Vec::new();
    for (n, (subject, (application, title))) in subjects.iter().zip(places).enumerate() {
        rig.suggest.offer_window(&window(
            application,
            title,
            4,
            &format!("Anna asks: can you send me {subject} by Friday?"),
        ));
        items.push(request(
            n,
            "Anna",
            &format!("Send {subject}"),
            &format!("send me {subject}"),
        ));
    }
    rig.fake.says(&json!({ "suggestions": items }));
    assert_eq!(rig.suggest.pass().await.held, 4);
    // The first place of each application is shown; the second is held.
    let store = rig.suggest.store();
    for held in store.held_ones() {
        if held.session.contains("Presentation") || held.session.contains("Anna") {
            assert!(store.release(store.epoch(), &held.id).unwrap());
        }
    }
    assert_eq!((store.open_ones().len(), store.held_ones().len()), (2, 2));

    keep_forgetting(&rig.settings, None, Some(rig.suggest.clone()), None);
    assert_eq!((store.open_ones().len(), store.held_ones().len()), (2, 2));
    rig.settings
        .apply(Update::parse(ZULIP_OFF).unwrap())
        .unwrap();

    let state_of = |place: &str| {
        store
            .all()
            .into_iter()
            .find(|s| s.session.contains(place))
            .unwrap()
            .state
    };
    assert_eq!(state_of("Presentation"), State::Dismissed);
    assert_eq!(state_of("Standup"), State::Dismissed);
    assert_eq!(state_of("Anna"), State::Open);
    assert_eq!(state_of("Ben"), State::Held);
    assert!(rig.suggest.list_line().contains("Anna"));
    assert!(!rig.suggest.list_line().contains("Presentation"));
}

/// How many window texts a call of the answerer carried.
fn window_records(asked: &str) -> usize {
    records_of(asked).matches("window text, ").count()
}

#[tokio::test]
async fn a_newer_read_of_a_window_replaces_the_older_ones_in_the_queue() {
    let rig = Rig::new();
    rig.windows_on();
    rig.fake.says_answer(Answer::Unavailable);
    rig.fake.says_answer(Answer::Unavailable);
    for (n, minutes) in [(1, 3), (2, 2)] {
        rig.suggest.offer_window(&window(
            "Google Chrome",
            "ATL-7 Q3 numbers",
            minutes,
            &format!("Version {n} of the page"),
        ));
        assert!(rig.suggest.pass().await.unavailable);
    }
    // Another window is its own place and stays.
    rig.suggest
        .offer_window(&window("Google Chrome", "Other page", 2, "Other page text"));
    rig.suggest.offer_window(&window(
        "Google Chrome",
        "ATL-7 Q3 numbers",
        1,
        "Version 3 of the page",
    ));
    rig.fake.says(&json!({}));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.superseded), (2, 1));
    let asked = rig.fake.asked.lock().unwrap().last().unwrap().clone();
    assert_eq!(window_records(&asked), 2);
    assert!(asked.contains("Version 3 of the page") && asked.contains("Other page text"));
    assert!(!asked.contains("Version 1") && !asked.contains("Version 2"));
}

#[tokio::test]
async fn the_parts_of_a_long_read_are_replaced_together() {
    let rig = Rig::new();
    rig.windows_on();
    let long = page(3_000);
    assert!(long.len() > CALL_BYTES);
    rig.suggest
        .offer_window(&window("Google Chrome", "A long page", 3, &long));
    // The newer read is long too: its parts take the place of the older parts, not join them.
    rig.suggest
        .offer_window(&window("Google Chrome", "A long page", 2, &long));
    rig.suggest
        .offer_window(&window("Google Chrome", "A long page", 1, "Short now"));
    rig.suggest
        .offer_window(&window("Google Chrome", "A long page", 0, &long));
    rig.fake.says(&json!({}));
    rig.fake.says(&json!({}));
    let outcome = rig.suggest.pass().await;
    // Only the last read is left: its two parts.
    assert_eq!((outcome.asked, outcome.superseded), (2, 5));
    let asked = rig.fake.asked.lock().unwrap().clone();
    assert!(asked.iter().all(|a| !a.contains("Short now")));
    assert_eq!(asked.iter().map(|a| window_records(a)).sum::<usize>(), 2);
}

#[tokio::test]
async fn two_turns_of_one_claude_code_session_both_stay_queued() {
    let rig = Rig::new();
    rig.suggest
        .offer(&turn("claude-code", "s1", 2, "First prompt for Anna"));
    rig.suggest
        .offer(&turn("claude-code", "s1", 1, "Second prompt for Anna"));
    rig.fake.says(&json!({}));
    let outcome = rig.suggest.pass().await;
    assert_eq!((outcome.asked, outcome.superseded), (2, 0));
    let asked = rig.fake.asked.lock().unwrap()[0].clone();
    assert!(asked.contains("First prompt") && asked.contains("Second prompt"));
}

#[tokio::test]
async fn after_an_outage_a_pass_makes_one_call_until_the_queue_is_empty() {
    let rig = Rig::new();
    // Each is 40,000 bytes: two fit a call, three do not.
    let offer_five = |rig: &Rig, tag: &str| {
        for n in 0..5 {
            let text = format!("Request {n} from Anna.\n{}", "x".repeat(40_000));
            rig.suggest
                .offer(&turn("claude-code", &format!("{tag}{n}"), 2, &text));
        }
    };
    offer_five(&rig, "a");
    rig.fake.says_answer(Answer::Unavailable);
    rig.fake.says_answer(Answer::Unavailable);
    assert!(rig.suggest.pass().await.unavailable);
    assert!(rig.suggest.pass().await.unavailable);
    assert_eq!(rig.fake.calls(), 2);
    // The answerer is back: five records need three calls, and the passes make one each.
    for (pass, asked) in [(1, 2), (2, 2), (3, 1)] {
        let outcome = rig.suggest.pass().await;
        assert_eq!(
            (outcome.asked, outcome.unavailable),
            (asked, false),
            "pass {pass}"
        );
        assert_eq!(rig.fake.calls(), 2 + pass);
    }
    // The queue is empty, and with it the outage is over: a pass makes all the calls it needs.
    offer_five(&rig, "b");
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.asked, 5);
    assert_eq!(rig.fake.calls(), 8);
}

#[tokio::test]
async fn the_status_counts_the_reads_that_a_newer_read_replaced() {
    let rig = Rig::new();
    rig.windows_on();
    for (minutes, text) in [(3, "First read"), (2, "Second read"), (1, "Third read")] {
        rig.suggest
            .offer_window(&window("Google Chrome", "A page", minutes, text));
    }
    rig.fake.says(&json!({}));
    assert_eq!(rig.suggest.pass().await.superseded, 2);
    let shown = rig.suggest.status();
    assert_eq!(shown["last"]["superseded"], json!(2));
    assert_eq!(shown["totals"]["superseded"], json!(2));
    assert_eq!(shown["totals"]["dropped"], json!(0));
}
