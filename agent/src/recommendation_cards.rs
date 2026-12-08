//! The recommendations the Time tracker shows: at most three cards, each with a category, a title,
//! a caption, the saving in minutes a week and a "Why?" text.
//!
//! The work and the numbers come from [`crate::recommendations`]: what recurs and the saving
//! range, counted from the tracked time with the fixed assumptions of each category. The person's
//! model only writes the words (title, caption and the reason). It is given the numbers and must
//! give them back unchanged; an answer for a candidate whose category or range differs, or whose
//! text names a number the candidate does not have, is dropped, and the card is written by the
//! agent instead. So the numbers of a card are always the tracked ones, and the model being off
//! or wrong costs the wording only. The "Why?" text always ends with the assumptions of the
//! candidate, as the agent wrote them. The words are kept for the work they are for, and every
//! answer recounts the numbers from the time tracked now, so the model is asked again only when
//! the work changes, not with each minute tracked.
//!
//! The model's text is not trusted: it is read as JSON, cut to a length, flattened to one line and
//! refused when it holds markup or a link. The model is given activity names of the common list,
//! counts and minutes, never the text of a record, and nothing but counts goes to the log.
//!
//! [`Recommender::answer`] serves the `recommendations` command: `{"days": [...]}` as in
//! `dashboard-numbers`, the last 30 days of the person. It answers at once, with `working` while
//! the model is asked, and with the cards once they are known. No recurring work gives an empty
//! list and no question to the model.

use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::activity::label::{Answer, Ask};
use crate::activity::rules::{Day, SessionMinutes, check_days};
use crate::dashboard::Source;
use crate::dashboard_numbers::{Numbers, RawDay, read_days};
use crate::recommendations::{Candidate, Category, MAX_RECOMMENDATIONS, candidates};

const MAX_TITLE: usize = 60;
const MAX_CAPTION: usize = 120;
const MAX_REASON: usize = 300;
/// The answers kept, by the candidates they are for.
const KEEP: usize = 4;

/// One recommendation, as a card shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub category: Category,
    /// The activity of the common list the recommendation is for.
    pub activity: String,
    pub title: String,
    pub caption: String,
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
        let why = if self.reason.is_empty() {
            candidate.assumption.clone()
        } else {
            format!("{} {}", self.reason, candidate.assumption)
        };
        Self {
            low: candidate.low,
            high: candidate.high,
            why,
            ..self.clone()
        }
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "category": self.category.name(),
            "activity": self.activity,
            "title": self.title,
            "caption": self.caption,
            "minutes_per_week": { "low": self.low, "high": self.high },
            "why": self.why,
        })
    }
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
- `caption`: one short sentence, what it is about.\n\
- `reason`: one or two sentences, why this work is a fit.\n\
Rules: copy `activity`, `category`, `low` and `high` of the candidate unchanged into your answer. \
Never write a number in the title, caption or reason. Plain text only: no markup, no links. \
Answer with one JSON object and nothing else: \
{\"recommendations\": [{\"activity\": \"...\", \"category\": \"...\", \"low\": 0, \"high\": 0, \
\"title\": \"...\", \"caption\": \"...\", \"reason\": \"...\"}]}";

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
    caption: String,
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
fn words(candidate: &Candidate, items: &[Item]) -> Option<(String, String, String)> {
    let item = items.iter().find(|i| i.activity == candidate.activity)?;
    if item.category != candidate.category.name()
        || item.low != candidate.low
        || item.high != candidate.high
    {
        return None;
    }
    Some((
        plain(&item.title, MAX_TITLE)?,
        plain(&item.caption, MAX_CAPTION)?,
        plain(&item.reason, MAX_REASON)?,
    ))
}

/// The card the agent writes itself, for a candidate the model gave nothing usable for.
fn plain_card(candidate: &Candidate) -> Card {
    let activity = candidate.activity.to_lowercase();
    let (title, caption) = match candidate.category {
        Category::Automate => (
            format!("Build a skill or an agent for {activity}"),
            format!("{activity} comes back often; a draft made for you leaves the review"),
        ),
        Category::Consolidate => (
            format!("Fewer, longer slots for {activity}"),
            format!("{activity} is spread over many short occurrences"),
        ),
        Category::Focus => (
            format!("A fixed slot for {activity}"),
            format!("{activity} takes uninterrupted time"),
        ),
    };
    Card {
        category: candidate.category,
        activity: candidate.activity.clone(),
        title,
        caption,
        low: candidate.low,
        high: candidate.high,
        why: candidate.assumption.clone(),
        reason: String::new(),
    }
}

/// The cards for `found`, the words written by the model where it wrote them right. A candidate
/// is never left out for the model's fault.
pub async fn cards(ask: &dyn Ask, found: &[Candidate]) -> Vec<Card> {
    if found.is_empty() {
        return Vec::new();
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
            Some((title, caption, reason)) => {
                right += 1;
                Card {
                    title,
                    caption,
                    why: format!("{reason} {}", candidate.assumption),
                    reason,
                    ..plain_card(candidate)
                }
            }
            None => plain_card(candidate),
        })
        .collect();
    // Counts only: the answer is the person's data.
    eprintln!(
        "recommendations: {right} of {} cards worded by the model",
        found.len()
    );
    out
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

#[derive(Default)]
struct State {
    /// The cards by the key of the work they are for, the oldest first.
    answers: VecDeque<(u64, Vec<Card>)>,
    /// The key being asked for, when the model is asked.
    running: Option<u64>,
}

/// Reads the sessions the recommendations are counted from, or says in a plain reason why it
/// cannot (for instance, that the activity time is still being built).
pub type ReadSessions = Arc<dyn Fn() -> Result<Vec<SessionMinutes>, &'static str> + Send + Sync>;

struct Inner {
    ask: Arc<dyn Ask>,
    read: ReadSessions,
    runtime: tokio::runtime::Handle,
    state: Mutex<State>,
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
                .find(|card| card.activity == candidate.activity)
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

impl Recommender {
    /// A recommender that counts the sessions of the person's own AI tools, as the Time tracker
    /// does.
    #[must_use]
    pub fn new(ask: Arc<dyn Ask>, numbers: Numbers, runtime: tokio::runtime::Handle) -> Self {
        Self::with_reader(
            ask,
            Arc::new(move || {
                numbers
                    .read_data(Source::AiSessions)
                    .map(|data| data.sessions)
            }),
            runtime,
        )
    }

    /// A recommender that counts the sessions `read` gives.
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
                state: Mutex::new(State::default()),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn days_of(argument: &str) -> Result<Vec<Day>, String> {
        let request: Request = serde_json::from_str(argument)
            .map_err(|_| "the request is a JSON object with `days` and nothing else".to_owned())?;
        let days = read_days(request.days)?;
        check_days(&days).map_err(|e| e.to_string())?;
        Ok(days)
    }

    /// The JSON line for `recommendations`: `{"ok": true, "state": "done" | "working",
    /// "recommendations": [{"category", "activity", "title", "caption", "minutes_per_week":
    /// {"low", "high"}, "why"}]}` (at most three, an empty list when too little recurs), or an
    /// error.
    #[must_use]
    pub fn answer(&self, argument: &str) -> String {
        let days = match Self::days_of(argument) {
            Ok(days) => days,
            Err(reason) => return crate::ipc::error_response(&reason),
        };
        let sessions = match (self.inner.read)() {
            Ok(sessions) => sessions,
            Err(reason) => return crate::ipc::error_response(reason),
        };
        let found = match candidates(&sessions, &days) {
            Ok(found) => pick(&found),
            Err(e) => return crate::ipc::error_response(&e.to_string()),
        };
        if found.is_empty() {
            return reply("done", &[]);
        }
        let key = key_of(&found);
        let mut state = self.state();
        if let Some(cards) = state
            .answers
            .iter()
            .find(|(one, _)| *one == key)
            .and_then(|(_, kept)| counted(kept, &found))
        {
            return reply("done", &cards);
        }
        if state.running.is_some() {
            return reply("working", &[]);
        }
        state.running = Some(key);
        drop(state);
        let this = self.clone();
        std::thread::spawn(move || {
            let cards = this
                .inner
                .runtime
                .block_on(cards(this.inner.ask.as_ref(), &found));
            let mut state = this.state();
            state.running = None;
            state.answers.push_back((key, cards));
            while state.answers.len() > KEEP {
                state.answers.pop_front();
            }
        });
        reply("working", &[])
    }
}
