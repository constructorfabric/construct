//! The recommendations the Time tracker shows: at most three cards, each with a category, a title,
//! the saving in minutes a week and a "Why?" text.
//!
//! The work and the numbers come from [`crate::recommendations`]: what recurs and the saving
//! range, counted from the tracked time with the fixed assumptions of each category. The person's
//! model only writes the words (the title and the reason). It is given the numbers and must
//! give them back unchanged; an answer for a candidate whose category or range differs, or whose
//! text names a number the candidate does not have, is dropped, and the card is written by the
//! agent instead. So the numbers of a card are always the tracked ones, and the model being off
//! or wrong costs the wording only. The "Why?" text always ends with the assumptions of the
//! candidate, as the agent wrote them. The words are kept for the work they are for, and every
//! answer recounts the numbers from the time tracked now, so the model is asked again only when
//! the work changes, not with each minute tracked. The projects the page hides are left out, as
//! the page leaves them out.
//!
//! The agent writes a card itself for the work the model gave nothing usable for, and these plain
//! cards are what the page gets at once, while the model is asked. When the model could not be
//! asked at all (none, refused, too late, or a thread that failed), the plain cards are kept for
//! [`RETRY`] only, so the model is asked again then and not with every look of the page.
//!
//! The model's text is not trusted: it is read as JSON, cut to a length, flattened to one line and
//! refused when it holds markup or a link. The model is given activity names of the common list,
//! counts and minutes, never the text of a record, and nothing but counts goes to the log.
//!
//! [`Recommender::answer`] serves the `recommendations` command: `{"days": [...]}` as in
//! `dashboard-numbers`, the last 30 days of the person. It answers at once: `working` with the plain
//! cards while the model is asked, and `done` with the cards once they are known. No recurring
//! work gives an empty list and no question to the model. The model is asked on the first look
//! after the agent starts and again only when the work changes, or [`RETRY`] after a failed ask:
//! never with each look of the page or each minute tracked.

use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::activity::label::{Answer, Ask};
use crate::activity::rules::{Day, SessionMinutes, check_days};
use crate::dashboard_numbers::{Numbers, RawDay, TrackerInput, read_days};
use crate::recommendations::{
    Candidate, Category, MAX_RECOMMENDATIONS, candidates, candidates_for,
};
use crate::sync::lock;
use crate::vault::checkpoint::Slot;

const MAX_TITLE: usize = 60;
const MAX_REASON: usize = 300;
/// The answers kept, by the work they are for.
const KEEP: usize = 4;
/// How long cards the model did not word are kept: a model that is down is not asked at each look.
pub const RETRY: Duration = Duration::from_mins(5);

/// One recommendation, as a card shows it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Card {
    pub category: Category,
    /// The activity of the common list the recommendation is for.
    pub activity: String,
    pub title: String,
    /// The saving in whole minutes a week, low and high: the candidate's own.
    pub low: u32,
    pub high: u32,
    /// The reason, and how the saving was estimated.
    pub why: String,
    /// The reason the model wrote, which `why` starts with; empty when the agent wrote the card.
    pub reason: String,
}

impl Card {
    /// This card with the numbers of `candidate`, which are the same work as of now: the words
    /// stay, the saving and its assumptions are the tracked ones.
    #[must_use]
    fn counted(&self, candidate: &Candidate) -> Self {
        Self {
            low: candidate.low,
            high: candidate.high,
            why: why_of(&self.reason, &candidate.assumption),
            ..self.clone()
        }
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "category": self.category.name(),
            "activity": self.activity,
            "title": self.title,
            "minutes_per_week": { "low": self.low, "high": self.high },
            "why": self.why,
        })
    }
}

/// The "Why?" of a card: the reason the model wrote, as a sentence, then the assumptions.
fn why_of(reason: &str, assumption: &str) -> String {
    let reason = reason.trim();
    if reason.is_empty() {
        return assumption.to_owned();
    }
    let stop = if reason.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{reason}{stop} {assumption}")
}

/// The candidates that become cards: the three with the largest saving, and when none of them is
/// to automate, the largest saving to automate in place of the third. A recommendation to build a
/// skill or an agent is wanted whenever recurring work could use one.
#[must_use]
pub fn pick(found: &[Candidate]) -> Vec<Candidate> {
    let mut picked: Vec<Candidate> = found.iter().take(MAX_RECOMMENDATIONS).cloned().collect();
    if !picked.iter().any(|c| c.category == Category::Automate)
        && let Some(automate) = found.iter().find(|c| c.category == Category::Automate)
        && let Some(last) = picked.last_mut()
    {
        *last = automate.clone();
    }
    picked
}

const SYSTEM: &str = "You write the cards of a work tracker's recommendations to save time. \
Each candidate is work the person does again and again, with the minutes a week it would save, \
counted from their tracked time. Write for each candidate, and only for those:\n\
- `title`: at most 8 words, what to do. For the category Automate it is to build a skill or an \
agent for that recurring work.\n\
- `reason`: one or two sentences, why this work is a fit.\n\
Rules: copy `activity`, `category`, `low` and `high` of the candidate unchanged into your answer. \
Never write a number in the title or the reason. Plain text only: no markup, no links. \
Answer with one JSON object and nothing else: \
{\"recommendations\": [{\"activity\": \"...\", \"category\": \"...\", \"low\": 0, \"high\": 0, \
\"title\": \"...\", \"reason\": \"...\"}]}";

fn user_text(found: &[Candidate]) -> String {
    let list: Vec<Value> = found
        .iter()
        .map(|c| {
            json!({
                "activity": c.activity,
                "category": c.category.name(),
                "days_with_the_work": c.occurrences,
                "low": c.low,
                "high": c.high,
            })
        })
        .collect();
    json!({ "candidates": list }).to_string()
}

#[derive(Deserialize)]
struct Written {
    recommendations: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    activity: String,
    category: String,
    low: u32,
    high: u32,
    title: String,
    reason: String,
}

fn flat(text: &str, max: usize) -> String {
    let one: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    one.join(" ").chars().take(max).collect()
}

/// The text of the model when it is fit to show: no markup, no link, no number.
fn plain(text: &str, max: usize) -> Option<String> {
    let text = flat(text, max);
    let bad = text.is_empty()
        || text.contains(['<', '>', '`', '[', ']', '{', '}'])
        || text.contains("://")
        || text.contains("www.")
        || text.chars().any(|c| c.is_ascii_digit());
    (!bad).then_some(text)
}

/// The JSON object in the model's answer, which may come in a code fence or after a word.
fn object_in(text: &str) -> Option<&str> {
    let (from, to) = (text.find('{')?, text.rfind('}')?);
    text.get(from..=to)
}

/// The words of the card of `candidate` that the model wrote, when it wrote them right: for this
/// candidate, with its category and range unchanged and text that is fit to show.
fn words(candidate: &Candidate, items: &[Item]) -> Option<(String, String)> {
    let item = items.iter().find(|i| i.activity == candidate.activity)?;
    if item.category != candidate.category.name()
        || item.low != candidate.low
        || item.high != candidate.high
    {
        return None;
    }
    Some((
        plain(&item.title, MAX_TITLE)?,
        plain(&item.reason, MAX_REASON)?,
    ))
}

/// The card the agent writes itself, for a candidate the model gave nothing usable for.
fn plain_card(candidate: &Candidate) -> Card {
    let activity = candidate.activity.to_lowercase();
    let title = match candidate.category {
        Category::Automate => format!("Build a skill or an agent for {activity}"),
        Category::Consolidate => format!("Fewer, longer slots for {activity}"),
        Category::Focus => format!("A fixed slot for {activity}"),
    };
    Card {
        category: candidate.category,
        activity: candidate.activity.clone(),
        title,
        low: candidate.low,
        high: candidate.high,
        why: candidate.assumption.clone(),
        reason: String::new(),
    }
}

/// The cards the agent writes itself for `found`, with no model: what the page gets at once.
#[must_use]
pub fn plain_cards(found: &[Candidate]) -> Vec<Card> {
    found.iter().map(plain_card).collect()
}

/// The cards for `found`, the words written by the model where it wrote them right, and how many
/// cards the model worded. A candidate is never left out for the model's fault.
async fn word(ask: &dyn Ask, found: &[Candidate]) -> (Vec<Card>, usize) {
    if found.is_empty() {
        return (Vec::new(), 0);
    }
    let written = match ask.ask(SYSTEM, &user_text(found)).await {
        Answer::Text(text) => object_in(&text)
            .and_then(|object| serde_json::from_str::<Written>(object).ok())
            .map(|written| written.recommendations),
        Answer::Refused | Answer::Unavailable => None,
    };
    let items = written.unwrap_or_default();
    let mut right = 0;
    let out = found
        .iter()
        .map(|candidate| match words(candidate, &items) {
            Some((title, reason)) => {
                right += 1;
                Card {
                    title,
                    why: why_of(&reason, &candidate.assumption),
                    reason,
                    ..plain_card(candidate)
                }
            }
            None => plain_card(candidate),
        })
        .collect();
    // Counts only: the answer is the person's data.
    crate::diagnostics::Event::Recommendations {
        right,
        total: found.len(),
    }
    .emit();
    (out, right)
}

/// The cards for `found`, the words written by the model where it wrote them right. A candidate
/// is never left out for the model's fault.
pub async fn cards(ask: &dyn Ask, found: &[Candidate]) -> Vec<Card> {
    word(ask, found).await.0
}

/// The cards for the sessions and days given, through `ask`: the whole of the command but the
/// reading of the store.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub async fn recommend(
    ask: &dyn Ask,
    sessions: &[SessionMinutes],
    days: &[Day],
) -> Result<Vec<Card>, crate::activity::rules::DaysError> {
    let found = pick(&candidates(sessions, days)?);
    Ok(cards(ask, &found).await)
}

/// The cards kept for one work.
#[derive(Clone, Deserialize, Serialize)]
struct Kept {
    key: u64,
    cards: Vec<Card>,
    /// When the cards stop standing for the answer; none for cards the model worded.
    until: Option<SystemTime>,
}

#[derive(Default)]
struct State {
    /// The cards by the key of the work they are for, the oldest first.
    answers: VecDeque<Kept>,
    /// The key being asked for, when the model is asked.
    running: Option<u64>,
    erasures: u64,
}

impl State {
    fn open(slot: Slot) -> Arc<Mutex<Self>> {
        let state = Arc::new(Mutex::new(Self {
            answers: slot.take().unwrap_or_default(),
            ..Self::default()
        }));
        let erased = state.clone();
        slot.on_erase(move || {
            let mut state = lock(&erased);
            state.erasures += 1;
            state.running = None;
            state.answers.clear();
        });
        // Only completed calls survive a lock. Keep the original retry deadline.
        let saved = state.clone();
        slot.on_lock(move || {
            let state = lock(&saved);
            (!state.answers.is_empty()).then(|| state.answers.clone())
        });
        state
    }

    fn cached(&mut self, key: u64, found: &[Candidate], now: SystemTime) -> Option<Vec<Card>> {
        self.answers
            .retain(|kept| kept.until.is_none_or(|until| until > now));
        self.answers
            .iter()
            .find(|kept| kept.key == key)
            .and_then(|kept| counted(&kept.cards, found))
    }
}

/// Reads what the recommendations are counted from, or says in a plain reason why it cannot (for
/// instance, that the activity time is still being built).
pub type ReadSessions = Arc<dyn Fn() -> Result<TrackerInput, &'static str> + Send + Sync>;

struct Inner {
    ask: Arc<dyn Ask>,
    read: ReadSessions,
    runtime: tokio::runtime::Handle,
    retry: Duration,
    state: Arc<Mutex<State>>,
}

/// Answers `recommendations`. Cheap to clone.
#[derive(Clone)]
pub struct Recommender {
    inner: Arc<Inner>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    days: Vec<RawDay>,
}

/// What the words of the cards are for: the work and what is done about it, not the minutes. The
/// minutes change with every minute tracked, and a question to the model for each would keep the
/// page waiting for as long as the person works.
fn key_of(found: &[Candidate]) -> u64 {
    let mut work: Vec<(&str, &str)> = found
        .iter()
        .map(|c| (c.category.name(), c.activity.as_str()))
        .collect();
    work.sort_unstable();
    let mut hasher = DefaultHasher::new();
    work.hash(&mut hasher);
    hasher.finish()
}

/// The words kept for the work of `found`, with the numbers of now, in the order of `found`.
fn counted(kept: &[Card], found: &[Candidate]) -> Option<Vec<Card>> {
    found
        .iter()
        .map(|candidate| {
            kept.iter()
                .find(|card| {
                    card.activity == candidate.activity && card.category == candidate.category
                })
                .map(|card| card.counted(candidate))
        })
        .collect()
}

fn reply(state: &str, cards: &[Card]) -> String {
    json!({
        "ok": true,
        "state": state,
        "recommendations": cards.iter().map(Card::to_json).collect::<Vec<_>>(),
    })
    .to_string()
}

/// What the thread that asks the model leaves when it ends, in whatever way: the cards it made,
/// kept; or, when it ended without them (it panicked), the plain cards for [`RETRY`]. Either way
/// the question is no longer running, so the page is never left waiting for a thread that is gone.
struct Finish {
    recommender: Recommender,
    key: u64,
    erasures: u64,
    found: Vec<Candidate>,
    /// The cards and how many of them the model worded.
    made: Option<(Vec<Card>, usize)>,
}

impl Drop for Finish {
    fn drop(&mut self) {
        let (cards, until) = match self.made.take() {
            // A model that worded none of them was not there, or not understood: ask again later.
            Some((cards, worded)) if worded > 0 => (cards, None),
            Some((cards, _)) => (
                cards,
                Some(SystemTime::now() + self.recommender.inner.retry),
            ),
            None => (
                plain_cards(&self.found),
                Some(SystemTime::now() + self.recommender.inner.retry),
            ),
        };
        let mut state = self.recommender.state();
        if self.erasures != state.erasures {
            return;
        }
        state.running = None;
        state.answers.retain(|kept| kept.key != self.key);
        state.answers.push_back(Kept {
            key: self.key,
            cards,
            until,
        });
        while state.answers.len() > KEEP {
            state.answers.pop_front();
        }
    }
}

impl Recommender {
    /// A recommender that counts the person's own sessions as the Time tracker does, without the
    /// projects the page hides.
    #[must_use]
    pub fn new(ask: Arc<dyn Ask>, numbers: Numbers, runtime: tokio::runtime::Handle) -> Self {
        Self::with_reader(ask, Arc::new(move || numbers.tracker_input()), runtime)
    }

    /// A recommender that counts what `read` gives.
    #[must_use]
    pub fn with_reader(
        ask: Arc<dyn Ask>,
        read: ReadSessions,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                ask,
                read,
                runtime,
                retry: RETRY,
                state: State::open(Slot::for_model("recommendations")),
            }),
        }
    }

    /// The same, keeping the cards the model did not word for `retry` instead of [`RETRY`]. Only
    /// before the recommender is cloned.
    #[must_use]
    pub fn with_retry(mut self, retry: Duration) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.retry = retry;
        }
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.inner.state)
    }

    fn days_of(argument: &str) -> Result<Vec<Day>, String> {
        let request: Request = serde_json::from_str(argument)
            .map_err(|_| "the request is a JSON object with `days` and nothing else".to_owned())?;
        let days = read_days(request.days)?;
        check_days(&days).map_err(|e| e.to_string())?;
        Ok(days)
    }

    /// The JSON line for `recommendations`: `{"ok": true, "state": "done" | "working",
    /// "recommendations": [{"category", "activity", "title", "minutes_per_week": {"low", "high"},
    /// "why"}]}` (at most three, an empty list when too little recurs), or an error. While the
    /// model is asked (`working`) the cards are the plain ones, which the model's words replace
    /// when they are known.
    #[must_use]
    pub fn answer(&self, argument: &str) -> String {
        let days = match Self::days_of(argument) {
            Ok(days) => days,
            Err(reason) => return crate::ipc::error_response(&reason),
        };
        let erasures = self.state().erasures;
        let tracked = match (self.inner.read)() {
            Ok(tracked) => tracked,
            Err(reason) => return crate::ipc::error_response(reason),
        };
        let found = match candidates_for(
            &tracked.sessions,
            &days,
            &tracked.hidden_projects,
            &tracked.project_names,
        ) {
            Ok(found) => pick(&found),
            Err(e) => return crate::ipc::error_response(&e.to_string()),
        };
        if found.is_empty() {
            return reply("done", &[]);
        }
        let key = key_of(&found);
        let mut state = self.state();
        if state.erasures != erasures {
            return reply("done", &[]);
        }
        if let Some(cards) = state.cached(key, &found, SystemTime::now()) {
            return reply("done", &cards);
        }
        let plain = plain_cards(&found);
        if state.running.is_some() {
            return reply("working", &plain);
        }
        state.running = Some(key);
        drop(state);
        let this = self.clone();
        std::thread::spawn(move || {
            let mut finish = Finish {
                recommender: this.clone(),
                key,
                erasures,
                found,
                made: None,
            };
            finish.made = Some(
                this.inner
                    .runtime
                    .block_on(word(this.inner.ask.as_ref(), &finish.found)),
            );
        });
        reply("working", &plain)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::vault::checkpoint::{erase_for_test, flush_for_test};

    struct NoCalls;

    #[async_trait::async_trait]
    impl Ask for NoCalls {
        async fn ask(&self, _: &str, _: &str) -> Answer {
            panic!("the cache should need no model call")
        }
    }

    #[tokio::test]
    async fn resumed_cards_use_current_counts_and_original_retry_deadlines() {
        let root = std::env::temp_dir().join(format!("cards-lock-{}", uuid::Uuid::new_v4()));
        let open = || State::open(Slot::test(&root, "recommendations"));
        let initial = open();
        let mut found = vec![Candidate {
            category: Category::Consolidate,
            activity: "Meetings".to_owned(),
            occurrences: 5,
            session_days: 5,
            total_minutes: 120.0,
            minutes_per_occurrence: 24.0,
            occurrences_per_week: 5.0,
            low: 18,
            high: 36,
            assumption: "Original estimate".to_owned(),
        }];
        let key = key_of(&found);
        let until = SystemTime::now() + Duration::from_secs(20);
        {
            let mut state = lock(&initial);
            state.running = Some(5);
            let mut cards = plain_cards(&found);
            state.answers.push_back(Kept {
                key: 7,
                cards: cards.clone(),
                until: Some(until),
            });
            cards[0].title = "Group the meetings".to_owned();
            state.answers.push_back(Kept {
                key,
                cards,
                until: None,
            });
        }
        flush_for_test(&root);
        let mut resumed = Recommender::with_reader(
            Arc::new(NoCalls),
            Arc::new(|| Err("no sessions")),
            tokio::runtime::Handle::current(),
        );
        Arc::get_mut(&mut resumed.inner).unwrap().state = open();
        found[0].low = 23;
        found[0].assumption = "Updated estimate".to_owned();
        {
            let mut state = resumed.state();
            assert!(state.running.is_none());
            assert!(
                state
                    .cached(7, &found, until - Duration::from_secs(1))
                    .is_some()
            );
            assert!(state.cached(7, &found, until).is_none());
            let cards = state.cached(key_of(&found), &found, until).unwrap();
            assert_eq!(cards[0].title, "Group the meetings");
            assert_eq!(cards[0].low, 23);
            assert_eq!(cards[0].why, "Updated estimate");
        }
        let pending = Finish {
            recommender: resumed.clone(),
            key,
            found,
            erasures: 0,
            made: None,
        };
        erase_for_test(&root);
        drop(pending);
        assert!(resumed.state().answers.is_empty());
        flush_for_test(&root);
        let _ = std::fs::remove_dir_all(root);
    }
}
