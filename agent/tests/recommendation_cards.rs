//! The recommendation cards, with a stubbed answerer in place of the model: no database.

#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};

use common::sessions::{at, run, session};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::activity::rules::{Day, SessionMinutes};
use construct_agent::activity::tasks::Task;
use construct_agent::recommendation_cards::{Card, recommend};
use construct_agent::recommendations::{Category, candidates};
use serde_json::{Value, json};

/// 28 UTC days from 2026-11-01 (four whole weeks).
fn days() -> Vec<Day> {
    (1..=28)
        .map(|d| {
            let start = at(&format!("2026-11-{d:02}T00:00"));
            Day {
                label: format!("2026-11-{d:02}"),
                start,
                end: start + 24 * 60,
            }
        })
        .collect()
}

fn on(activity: &str, day: u32, minutes: i64) -> SessionMinutes {
    let name = format!("{activity}-{day}");
    let mut s = session(
        "claude",
        &name,
        "/w/shop",
        "",
        &run(at(&format!("2026-11-{day:02}T09:00")), minutes),
    );
    s.tasks = vec![Task {
        name,
        activity: activity.to_owned(),
        ..Task::default()
    }];
    s
}

/// Three activities to consolidate or focus on, each with a larger saving than the one to
/// automate, which comes fourth by the saving.
fn busy() -> Vec<SessionMinutes> {
    let mut all = Vec::new();
    for day in [3, 4, 10, 11, 17, 18, 24, 25] {
        all.push(on("Meetings", day, 30));
    }
    for day in [3, 4, 10, 11, 17, 18, 24, 25] {
        all.push(on("Requirements writing", day, 60));
    }
    for day in [5, 6, 12, 13, 19, 20, 26, 27] {
        all.push(on("PM review", day, 60));
    }
    for day in [2, 9, 16, 23] {
        all.push(on("Status reporting", day, 15));
    }
    all
}

/// Answers as the model should: the candidates' own numbers and words with no number in them.
struct Good(AtomicUsize);

#[async_trait::async_trait]
impl Ask for Good {
    async fn ask(&self, _: &str, user: &str) -> Answer {
        self.0.fetch_add(1, Ordering::SeqCst);
        let asked: Value = serde_json::from_str(user).unwrap();
        let items: Vec<Value> = asked["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                json!({
                    "activity": c["activity"], "category": c["category"],
                    "low": c["low"], "high": c["high"],
                    "title": format!("Title for {}", c["activity"].as_str().unwrap()),
                    "caption": "A short caption",
                    "reason": "It comes back again and again",
                })
            })
            .collect();
        Answer::Text(format!(
            "```json\n{}\n```",
            json!({ "recommendations": items })
        ))
    }
}

/// Answers with a changed range, a number in the text, a link, and one activity left out.
struct Wrong;

#[async_trait::async_trait]
impl Ask for Wrong {
    async fn ask(&self, _: &str, user: &str) -> Answer {
        let asked: Value = serde_json::from_str(user).unwrap();
        let list = asked["candidates"].as_array().unwrap();
        let mut items = Vec::new();
        for (i, c) in list.iter().enumerate() {
            let (mut low, mut title, mut caption) = (c["low"].clone(), "Fine", "Fine");
            match i {
                0 => low = json!(c["low"].as_u64().unwrap() + 1),
                1 => title = "Save 999 minutes",
                _ => caption = "See http://example.test/x",
            }
            items.push(json!({
                "activity": c["activity"], "category": c["category"],
                "low": low, "high": c["high"],
                "title": title, "caption": caption, "reason": "A reason",
            }));
        }
        Answer::Text(json!({ "recommendations": items }).to_string())
    }
}

struct Off;

#[async_trait::async_trait]
impl Ask for Off {
    async fn ask(&self, _: &str, _: &str) -> Answer {
        Answer::Unavailable
    }
}

struct Junk;

#[async_trait::async_trait]
impl Ask for Junk {
    async fn ask(&self, _: &str, _: &str) -> Answer {
        Answer::Text("I would rather not.".to_owned())
    }
}

/// The cards carry exactly the ranges of the candidates, and at most three, one to automate.
fn check_numbers(cards: &[Card]) {
    let found = candidates(&busy(), &days()).unwrap();
    assert!(cards.len() <= 3);
    assert!(cards.iter().any(|c| c.category == Category::Automate));
    for card in cards {
        let c = found.iter().find(|c| c.activity == card.activity).unwrap();
        assert_eq!(
            (card.category, card.low, card.high),
            (c.category, c.low, c.high)
        );
        assert!(card.why.ends_with(&c.assumption), "{}", card.why);
        assert!(!card.title.is_empty() && !card.caption.is_empty());
    }
}

#[tokio::test]
async fn a_model_that_words_the_cards_gives_three_with_one_to_automate() {
    let ask = Good(AtomicUsize::new(0));
    let cards = recommend(&ask, &busy(), &days()).await.unwrap();
    assert_eq!(cards.len(), 3);
    check_numbers(&cards);
    // The largest saving is not to automate, but one to automate is in.
    assert_eq!(cards[0].activity, "PM review");
    assert_eq!(cards[2].activity, "Status reporting");
    assert_eq!(cards[0].title, "Title for PM review");
    assert!(
        cards[0]
            .why
            .starts_with("It comes back again and again Tracked: ")
    );
    assert_eq!(ask.0.load(Ordering::SeqCst), 1);
    let json = cards[0].to_json();
    assert_eq!(json["category"], "Focus");
    assert_eq!(json["minutes_per_week"]["low"], cards[0].low);
}

#[tokio::test]
async fn an_answer_that_differs_is_dropped_and_the_card_keeps_the_tracked_numbers() {
    let cards = recommend(&Wrong, &busy(), &days()).await.unwrap();
    assert_eq!(cards.len(), 3);
    check_numbers(&cards);
    for card in &cards {
        assert_ne!(card.title, "Fine");
        assert!(!card.title.contains("999"));
        assert!(!card.caption.contains("http"));
        assert!(!card.why.starts_with("A reason"));
    }
}

#[tokio::test]
async fn no_model_or_an_unreadable_answer_still_gives_the_cards() {
    for ask in [&Off as &dyn Ask, &Junk] {
        let cards = recommend(ask, &busy(), &days()).await.unwrap();
        assert_eq!(cards.len(), 3);
        check_numbers(&cards);
    }
    let automate = recommend(&Off, &busy(), &days())
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.category == Category::Automate)
        .unwrap();
    assert!(automate.title.starts_with("Build a skill or an agent"));
}

#[tokio::test]
async fn no_activity_gives_an_empty_list_and_no_question() {
    let ask = Good(AtomicUsize::new(0));
    assert!(recommend(&ask, &[], &days()).await.unwrap().is_empty());
    // Too little to recur: twice only.
    let few = vec![on("Meetings", 3, 30), on("Meetings", 4, 30)];
    assert!(recommend(&ask, &few, &days()).await.unwrap().is_empty());
    assert_eq!(ask.0.load(Ordering::SeqCst), 0);
}
