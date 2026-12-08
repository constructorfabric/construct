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
            let (mut low, mut title, mut reason) = (c["low"].clone(), "Fine", "A reason");
            match i {
                0 => low = json!(c["low"].as_u64().unwrap() + 1),
                1 => title = "Save 999 minutes",
                _ => reason = "See http://example.test/x",
            }
            items.push(json!({
                "activity": c["activity"], "category": c["category"],
                "low": low, "high": c["high"],
                "title": title, "reason": reason,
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
        assert!(!card.title.is_empty());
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
            .starts_with("It comes back again and again. Tracked: ")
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
        assert!(!card.why.contains("http"));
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

/// The same work worded with a reason that ends in a full stop: the "Why?" must not double it.
struct Stops;

#[async_trait::async_trait]
impl Ask for Stops {
    async fn ask(&self, system: &str, user: &str) -> Answer {
        match Good(AtomicUsize::new(0)).ask(system, user).await {
            Answer::Text(text) => Answer::Text(text.replace(
                "It comes back again and again",
                "It comes back again and again.",
            )),
            other => other,
        }
    }
}

#[tokio::test]
async fn a_reason_is_joined_to_the_assumptions_as_a_sentence() {
    let good = recommend(&Good(AtomicUsize::new(0)), &busy(), &days())
        .await
        .unwrap();
    assert!(
        good[0]
            .why
            .starts_with("It comes back again and again. Tracked: ")
    );
    let stops = recommend(&Stops, &busy(), &days()).await.unwrap();
    assert!(
        stops[0]
            .why
            .starts_with("It comes back again and again. Tracked: "),
        "{}",
        stops[0].why
    );
    // The agent's own cards have the assumptions alone.
    let plain = recommend(&Off, &busy(), &days()).await.unwrap();
    assert!(plain[0].why.starts_with("Tracked: "), "{}", plain[0].why);
}

/// The command on a real socket, as the app's window asks it: the agent that answers
/// `recommendations` at all, and the reply the app reads (`app/unit/recommendations-contract.test.ts`
/// reads the same file).
mod on_the_socket {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use construct_agent::activity::label::{Answer, Ask};
    use construct_agent::activity::rules::SessionMinutes;
    use construct_agent::dashboard_numbers::TrackerInput;
    use construct_agent::ipc::{Server, request};
    use construct_agent::recommendation_cards::Recommender;
    use serde_json::{Value, json};

    use super::{AtomicUsize, Good, Ordering, busy, candidates, days, on};

    /// What the page counts, with no project hidden.
    fn tracked(sessions: Vec<SessionMinutes>) -> TrackerInput {
        TrackerInput {
            sessions,
            hidden_projects: Vec::new(),
            project_names: BTreeMap::new(),
        }
    }

    /// The days as the window sends them: the label, and the start and the end in UTC.
    fn days_argument() -> Value {
        let list: Vec<Value> = (1..=28)
            .map(|d| {
                json!({
                    "label": format!("2026-11-{d:02}"),
                    "start": format!("2026-11-{d:02}T00:00:00Z"),
                    "end": if d == 28 {
                        "2026-11-29T00:00:00Z".to_owned()
                    } else {
                        format!("2026-11-{:02}T00:00:00Z", d + 1)
                    },
                })
            })
            .collect();
        json!({ "days": list })
    }

    fn serve(server: Server) -> std::path::PathBuf {
        let socket = server.path().to_path_buf();
        std::thread::spawn(move || {
            let _ = server.serve();
        });
        socket
    }

    fn bind(name: &str) -> (Server, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("cb-recs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let server = Server::bind(&root.join("agent.sock")).unwrap();
        (server, root)
    }

    fn ask(socket: &Path, argument: &Value) -> Value {
        let line = format!("recommendations {argument}");
        let reply = request(socket, &line, Duration::from_secs(10)).unwrap();
        serde_json::from_str(&reply).unwrap()
    }

    /// The titles of a reply, in order.
    fn titles(reply: &Value) -> Vec<String> {
        reply["recommendations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["title"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Whether the cards of a reply are the ones the agent writes itself.
    fn plain(reply: &Value) -> bool {
        titles(reply).iter().all(|t| !t.starts_with("Title for "))
    }

    /// The reply of the command once it is `done`. While the model is asked the page gets the
    /// agent's own cards, three of them, at once.
    fn done(socket: &Path) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let reply = ask(socket, &days_argument());
            if reply["state"] == "done" {
                return reply;
            }
            assert_eq!(reply["state"], "working", "{reply}");
            assert_eq!(reply["recommendations"].as_array().unwrap().len(), 3);
            assert!(plain(&reply), "{reply}");
            assert!(Instant::now() < until, "still not done: {reply}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Asks the command until a reply is `done` with cards the model worded or did not.
    fn done_with(socket: &Path, worded: bool) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let reply = ask(socket, &days_argument());
            if reply["state"] == "done" && plain(&reply) != worded {
                return reply;
            }
            assert!(Instant::now() < until, "not as wanted: {reply}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits for the model to be asked, until `open` is set; then words as `Good` does.
    struct Gated {
        open: Arc<AtomicBool>,
        good: Arc<Good>,
    }

    #[async_trait::async_trait]
    impl Ask for Gated {
        async fn ask(&self, system: &str, user: &str) -> Answer {
            while !self.open.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            self.good.ask(system, user).await
        }
    }

    /// A model that is down until `up` is set; every try is counted.
    struct Flaky {
        up: Arc<AtomicBool>,
        tries: Arc<AtomicUsize>,
        good: Good,
    }

    #[async_trait::async_trait]
    impl Ask for Flaky {
        async fn ask(&self, system: &str, user: &str) -> Answer {
            self.tries.fetch_add(1, Ordering::SeqCst);
            if self.up.load(Ordering::SeqCst) {
                self.good.ask(system, user).await
            } else {
                Answer::Unavailable
            }
        }
    }

    struct Panics(Arc<AtomicUsize>);

    #[async_trait::async_trait]
    impl Ask for Panics {
        async fn ask(&self, _: &str, _: &str) -> Answer {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("the model's answer could not be read");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_command_answers_cards_in_the_form_the_app_reads() {
        let (server, root) = bind("cards");
        let asked = Arc::new(Good(AtomicUsize::new(0)));
        let recommender = Recommender::with_reader(
            asked.clone(),
            Arc::new(|| Ok(tracked(busy()))),
            tokio::runtime::Handle::current(),
        );
        let socket = serve(server.with_recommender(recommender));
        let reply = tokio::task::spawn_blocking(move || {
            let first = done(&socket);
            // Asked again, the page gets the same cards and the model is not asked again.
            assert_eq!(done(&socket), first);
            first
        })
        .await
        .unwrap();
        assert_eq!(asked.0.load(Ordering::SeqCst), 1);
        let fixture = include_str!("fixtures/recommendations-reply.json");
        assert_eq!(reply, serde_json::from_str::<Value>(fixture).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_page_gets_the_plain_cards_at_once_and_the_models_words_when_they_are_known() {
        let (server, root) = bind("plain");
        let open = Arc::new(AtomicBool::new(false));
        let good = Arc::new(Good(AtomicUsize::new(0)));
        let recommender = Recommender::with_reader(
            Arc::new(Gated {
                open: open.clone(),
                good: good.clone(),
            }),
            Arc::new(|| Ok(tracked(busy()))),
            tokio::runtime::Handle::current(),
        );
        let socket = serve(server.with_recommender(recommender));
        tokio::task::spawn_blocking(move || {
            // The model has not answered: the page has the three cards, with the tracked numbers.
            for _ in 0..3 {
                let reply = ask(&socket, &days_argument());
                assert_eq!(reply["state"], "working");
                assert_eq!(reply["recommendations"].as_array().unwrap().len(), 3);
                assert!(plain(&reply), "{reply}");
                let found = candidates(&busy(), &days()).unwrap();
                let first = &reply["recommendations"][0];
                let card = found
                    .iter()
                    .find(|c| first["activity"] == c.activity)
                    .unwrap();
                assert_eq!(
                    first["minutes_per_week"],
                    json!({ "low": card.low, "high": card.high })
                );
                assert_eq!(first["why"], card.assumption.as_str());
            }
            open.store(true, Ordering::SeqCst);
            let worded = done_with(&socket, true);
            assert_eq!(titles(&worded)[0], "Title for PM review");
        })
        .await
        .unwrap();
        // Looking again and again asked the model once.
        assert_eq!(good.0.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_model_that_was_down_is_asked_again_later_and_not_at_every_look() {
        let (server, root) = bind("down");
        let up = Arc::new(AtomicBool::new(false));
        let tries = Arc::new(AtomicUsize::new(0));
        let recommender = Recommender::with_reader(
            Arc::new(Flaky {
                up: up.clone(),
                tries: tries.clone(),
                good: Good(AtomicUsize::new(0)),
            }),
            Arc::new(|| Ok(tracked(busy()))),
            tokio::runtime::Handle::current(),
        )
        .with_retry(Duration::from_millis(1000));
        let socket = serve(server.with_recommender(recommender));
        let counted = tries.clone();
        tokio::task::spawn_blocking(move || {
            // The model is down: the cards are the agent's own, as an answer that is done.
            let first = done_with(&socket, false);
            assert_eq!(first["recommendations"].as_array().unwrap().len(), 3);
            // Looking again at once does not ask the model again.
            for _ in 0..5 {
                assert_eq!(ask(&socket, &days_argument()), first);
            }
            assert_eq!(counted.load(Ordering::SeqCst), 1);
            // The model is back; after the wait the next looks have its words.
            up.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1100));
            let worded = done_with(&socket, true);
            assert_eq!(titles(&worded)[0], "Title for PM review");
        })
        .await
        .unwrap();
        assert_eq!(tries.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_that_panics_does_not_leave_the_page_waiting() {
        let (server, root) = bind("panic");
        let tries = Arc::new(AtomicUsize::new(0));
        let recommender = Recommender::with_reader(
            Arc::new(Panics(tries.clone())),
            Arc::new(|| Ok(tracked(busy()))),
            tokio::runtime::Handle::current(),
        );
        let socket = serve(server.with_recommender(recommender));
        let reply = tokio::task::spawn_blocking(move || {
            let reply = done_with(&socket, false);
            // Not asked again at every look.
            assert_eq!(ask(&socket, &days_argument()), reply);
            reply
        })
        .await
        .unwrap();
        assert_eq!(reply["recommendations"].as_array().unwrap().len(), 3);
        assert_eq!(tries.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_hidden_project_gives_no_recommendation() {
        let (server, root) = bind("hidden");
        let asked = Arc::new(Good(AtomicUsize::new(0)));
        let hidden = Arc::new(Mutex::new(vec!["/w/shop".to_owned()]));
        let list = hidden.clone();
        let recommender = Recommender::with_reader(
            asked.clone(),
            Arc::new(move || {
                Ok(TrackerInput {
                    hidden_projects: list.lock().unwrap().clone(),
                    ..tracked(busy())
                })
            }),
            tokio::runtime::Handle::current(),
        );
        let socket = serve(server.with_recommender(recommender));
        tokio::task::spawn_blocking(move || {
            // All the work is in the project the page hides: nothing recurs, nothing is asked.
            assert_eq!(
                ask(&socket, &days_argument()),
                json!({ "ok": true, "state": "done", "recommendations": [] })
            );
            hidden.lock().unwrap().clear();
            assert_eq!(
                done(&socket)["recommendations"].as_array().unwrap().len(),
                3
            );
        })
        .await
        .unwrap();
        assert_eq!(asked.0.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_minute_tracked_changes_the_numbers_of_the_cards_and_not_the_question_to_the_model() {
        let (server, root) = bind("minutes");
        let asked = Arc::new(Good(AtomicUsize::new(0)));
        let kept = Arc::new(Mutex::new(busy()));
        let source = kept.clone();
        let recommender = Recommender::with_reader(
            asked.clone(),
            Arc::new(move || Ok(tracked(source.lock().unwrap().clone()))),
            tokio::runtime::Handle::current(),
        );
        let socket = serve(server.with_recommender(recommender));
        let after = tokio::task::spawn_blocking(move || {
            let before = done(&socket);
            // The person goes on working: one more day of the work of the first card.
            kept.lock().unwrap().push(on("PM review", 7, 60));
            let now = kept.lock().unwrap().clone();
            let found = candidates(&now, &days()).unwrap();
            let after = ask(&socket, &days_argument());
            (before, after, found)
        })
        .await
        .unwrap();
        let (before, after, found) = after;
        // The page gets the cards at once, with the numbers of now and the words as they were.
        assert_eq!(after["state"], "done");
        let (old, new) = (&before["recommendations"][0], &after["recommendations"][0]);
        assert_eq!(new["title"], old["title"]);
        let card = found.iter().find(|c| c.activity == "PM review").unwrap();
        assert_ne!(new["minutes_per_week"], old["minutes_per_week"]);
        assert_eq!(
            new["minutes_per_week"],
            json!({ "low": card.low, "high": card.high })
        );
        let why = new["why"].as_str().unwrap();
        assert!(
            why.starts_with("It comes back again and again. Tracked: "),
            "{why}"
        );
        assert!(why.ends_with(&card.assumption), "{why}");
        assert_eq!(asked.0.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_command_passes_the_reason_the_time_is_not_counted_and_refuses_a_bad_request() {
        let (server, root) = bind("errors");
        let recommender = Recommender::with_reader(
            Arc::new(Good(AtomicUsize::new(0))),
            Arc::new(|| Err("the activity time is being built")),
            tokio::runtime::Handle::current(),
        );
        let socket = serve(server.with_recommender(recommender));
        tokio::task::spawn_blocking(move || {
            // The page waits and asks again on this sentence, and on no other.
            assert_eq!(
                ask(&socket, &days_argument()),
                json!({ "error": "the activity time is being built" })
            );
            assert!(ask(&socket, &json!({ "days": [] }))["error"].is_string());
            assert!(ask(&socket, &json!({ "days": [], "more": 1 }))["error"].is_string());
        })
        .await
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_agent_without_a_model_says_recommendations_are_not_available() {
        let (server, root) = bind("none");
        let socket = serve(server);
        // Not "unknown command", which is what an agent that never had the command says.
        assert_eq!(
            ask(&socket, &days_argument()),
            json!({ "error": "recommendations are not available" })
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
