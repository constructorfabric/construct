//! The suggestions: the records that come in go to one call on the person's answerer, and what it
//! finds (a request to the person, an idea nobody did) is kept with its options. The answerer is
//! a fake that says what the test scripts.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::erase::{OwnStore, OwnStores};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::store::{Kind, State, Suggestions};
use construct_agent::suggest::{Config, Outcome, Suggester};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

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

fn ago(minutes: i64) -> String {
    (OffsetDateTime::now_utc() - time::Duration::minutes(minutes))
        .replace_nanosecond(0)
        .unwrap()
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
        Suggester::new(
            Suggestions::open(&root.join("data")),
            settings.clone(),
            fake.clone(),
            Config::default(),
        )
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
        "record": record, "kind": "request", "from": from, "what": what, "quote": quote,
        "line": "I would draft the reply and send the numbers.",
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
        "record": record, "kind": "idea", "from": "someone else", "what": what,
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
    assert_eq!(rig.suggest.store().all()[0].state, State::Closed);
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
            { "record": 7, "kind": "request", "what": "out of range" },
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
    assert_eq!(closed["suggestion"]["state"], "closed");
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert!(listed["suggestions"].as_array().unwrap().is_empty());
}
