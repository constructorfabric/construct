//! The options of a suggestion: the finder names them, and the host keeps the known ones, once
//! each, with Do it first and Dismiss last, and never leaves the person with Dismiss alone. The
//! answerer is a fake that says what the test scripts.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::store::{Suggestion, Suggestions};
use construct_agent::suggest::{Config, Suggester};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

mod suggest_support;
use suggest_support::name_the_person;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// An answerer that gives the scripted text.
#[derive(Default)]
struct Fake {
    says: Mutex<Vec<Answer>>,
}

#[async_trait]
impl Ask for Fake {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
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
    fake: Arc<Fake>,
    suggest: Suggester,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The person's "now": late in a day, so that the minutes the tests go back stay on that day.
const NOW: &str = "2026-12-06T23:00:00+02:00";

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cb-suggest-options-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let fake = Arc::new(Fake::default());
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings,
            fake.clone(),
            Config::default(),
        );
        suggest.set_clock(Arc::new(|| {
            chrono::DateTime::parse_from_rfc3339(NOW).unwrap()
        }));
        name_the_person(&suggest);
        Self {
            root,
            fake,
            suggest,
        }
    }

    /// The suggestion the finder makes of an idea of the person, with the options and the extra
    /// fields it names.
    async fn finds(&self, options: &Value, extra: &Value) -> Suggestion {
        let said = "I will finish the slides tomorrow.";
        let time = (OffsetDateTime::parse(NOW, &Rfc3339).unwrap() - time::Duration::minutes(5))
            .format(&Rfc3339)
            .unwrap();
        self.suggest.offer(&Turn {
            tool: "claude-code".into(),
            session: "s1".into(),
            time,
            folder: "/w/atlas".into(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: said.into(),
            tools: Vec::new(),
        });
        let mut item = json!({
            "record": 0, "kind": "idea", "from": "you", "what": "Finish the slides tomorrow",
            "quote": said, "line": "I would finish the slides.", "options": options,
        });
        for (key, value) in extra.as_object().unwrap() {
            item[key] = value.clone();
        }
        self.fake
            .says
            .lock()
            .unwrap()
            .push(Answer::Text(json!({ "suggestions": [item] }).to_string()));
        self.suggest.pass().await;
        let mut open = self.suggest.store().open_ones();
        assert_eq!(open.len(), 1);
        open.remove(0)
    }
}

fn ids(s: &Suggestion) -> Vec<&str> {
    s.choices.iter().map(|c| c.id.as_str()).collect()
}

#[tokio::test]
async fn do_it_comes_first_wherever_the_answerer_puts_it() {
    let rig = Rig::new();
    let s = rig
        .finds(
            &json!([
                { "id": "add_item", "does": "Adds it to your list." },
                { "id": "create_task", "does": "Creates a task in your tracker." },
                { "id": "do_it", "does": "Finishes the slides." },
            ]),
            &json!({}),
        )
        .await;
    // The rest keep the answerer's order; Dismiss is last.
    assert_eq!(ids(&s), ["do_it", "add_item", "create_task", "dismiss"]);
    assert_eq!(s.choices[0].label, "Do it");
    assert_eq!(s.choices[0].does, "Finishes the slides.");
    // It is the same on the disk.
    let again = Suggestions::open(&rig.root.join("data")).open_ones();
    assert_eq!(
        ids(&again[0]),
        ["do_it", "add_item", "create_task", "dismiss"]
    );
}

#[tokio::test]
async fn do_it_first_stays_first_when_the_suggestion_has_a_task() {
    let rig = Rig::new();
    let s = rig
        .finds(
            &json!([
                { "id": "create_task", "does": "Creates a task in your tracker." },
                { "id": "do_it", "does": "Finishes the slides." },
            ]),
            &json!({ "task": { "id": "ATL-7", "link": "https://tracker.example/issue/ATL-7" } }),
        )
        .await;
    // Create a task is gone with the task and Implement it takes its place, after Do it.
    assert_eq!(ids(&s), ["do_it", "implement", "dismiss"]);
}

#[tokio::test]
async fn an_option_named_twice_or_not_known_is_dropped_and_the_order_of_the_rest_is_kept() {
    let rig = Rig::new();
    let s = rig
        .finds(
            &json!([
                { "id": "create_task", "does": "Creates a task in your tracker." },
                { "id": "invented", "does": "Not an option." },
                { "id": "create_task", "does": "Again." },
                { "id": "add_item", "does": "Adds it to your list." },
            ]),
            &json!({}),
        )
        .await;
    assert_eq!(ids(&s), ["create_task", "add_item", "dismiss"]);
    assert_eq!(s.choices[0].does, "Creates a task in your tracker.");
}

#[tokio::test]
async fn an_answer_with_no_known_option_leaves_add_as_my_item_and_not_dismiss_alone() {
    for options in [
        json!([]),
        json!([{ "id": "invented", "does": "Not an option." }]),
        // Implement it and Dismiss are the host's, never the answerer's.
        json!([{ "id": "implement", "does": "Goes on." }, { "id": "dismiss", "does": "" }]),
    ] {
        let rig = Rig::new();
        let s = rig.finds(&options, &json!({})).await;
        assert_eq!(ids(&s), ["add_item", "dismiss"], "options {options}");
        assert_eq!(s.choices[0].label, "Add as my item");
        assert!(!s.choices[0].does.is_empty());
    }
}
