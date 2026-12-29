//! What a paired phone copies from the computer: the facts, the chats and the dashboard numbers,
//! and a cheap check whether any of them changed.
//!
//! **Format.** Every answer to a command that lists (every one but the check, the document, and the
//! commands that write) is `{"ok": true, "format": 8, "token": "...", "items": [...], "next": n}`.
//! Each item is an object with a `kind`. A reader keeps the kinds it knows and
//! skips any other kind, so a later version can add kinds without breaking an older phone.
//! `format` is the version of this format. It is not the protocol number of the channel, which
//! changes only for what an old phone cannot read. The kinds of format 1 are `fact`, `chat`,
//! `message`, `tool` and `numbers`; `tracker`, `thing`, `link` and `learned` are skipped by a
//! reader that does not know them (a phone of protocol 1). Format 2 adds the `origin` of a `chat`
//! item and the command `sync-push-chat`: a phone of format 1 ignores the one and never sends the
//! other, so the protocol stays as it is, and a phone that sees a `format` below 2 does not push.
//! Format 3 adds the deleted chat (`deleted` and `deleted_at` on a `chat` item) and the command
//! `sync-delete-chat`: a phone that sees a `format` below 3 does not send deletes, and reads a
//! deleted chat as an empty one.
//! Format 4 adds the commands `sync-suggestion-settle` and `sync-suggestion-run` (see [`act`]): a
//! phone that sees a `format` below 4 does not offer to close, dismiss or run a suggestion.
//! Format 5 adds the commands `sync-suggestion-instruct` and `sync-suggestion-reply` (see [`act`]):
//! a phone that sees a `format` below 5 does not offer the field or the reply.
//! Format 6 adds `press`, the id of a press, to what starts the agent (see [`act`]), and
//! `reply_failed` to the `run` of a `suggestion`: a phone that sees a `format` below 6 does not send
//! the one, for an older computer takes no key it does not know.
//! Format 7 adds the command `sync-suggestion-steps` (see [`steps`]): a phone that sees a `format`
//! below 7 shows no steps of a run.
//! Format 8 adds `types` to the check and the commands `sync-objects` and `sync-put`, for objects of
//! any type (see [`objects`](super::objects)): a phone that sees a `format` below 8 uses the commands
//! of each kind. The suggestions and the chats are types (see [`types`](super::types) and
//! [`chat_types`](super::chat_types)); a phone uses the commands of the chats too when the check has
//! no type of them. The older commands stay, and give the same.
//!
//! **Commands**, each one JSON line, after the phone's token (see the module above):
//!
//! * `sync-check` answers `{"ok": true, "format": 8, "tokens": {"facts", "chats", "dashboard",
//!   "suggestions"}, "reset": "..."}`. `reset` is added by the endpoint (see `paired`): it is the
//!   same text until everything about the person is erased on the computer, and then it is
//!   another. A phone that sees a `reset` other than the one it saw last empties itself and keeps
//!   the new one; a phone that has none yet keeps this one and empties nothing.
//!   A token is an opaque text that changes when its part changes; a part that cannot be read now
//!   has `null`. Nothing is copied by a check, and the numbers are not counted.
//! * `sync-facts`: the facts, as `fact` items with `id`, `entity_kind`, `property`, `value`,
//!   `time` and, when the gear gives one, `tool`. `value` is a string or an object, as the gear
//!   has it; a value that had to be cut is a string (its JSON text) and the item has `"cut": true`,
//!   so a reader takes either type.
//!   The same page then has the linked profile, after the `fact` items: a `thing` item for each
//!   node (`id`, `entity_kind`, `property`, `value` (the node's fields, cut like a fact's), `time`
//!   and, when the gear gives them, `space` (`work` or `personal`) and `owner` (the id of the node
//!   an entry belongs to)); a `link` item for each link (`from`, `link` (its kind), `to` and its
//!   `fields`), once, as the gear lists it from the node it starts at, and only when both ends are
//!   `thing` items on the page; and a `learned` item for each
//!   tool that taught the profile a node (`id` of the node, `tool`, `count`). A node that was
//!   forgotten on the computer, with what it owned and its links, is no longer on the page, and
//!   its change is a new `token`, so the phone copies the page again. The profile is part of the
//!   `facts` token.
//!   A profile of more than 1000 nodes is cut there. A profile that cannot be read in full now
//!   (an error, or too slow) fails the command, like the facts, and the phone asks again; a copy
//!   with a gap would keep it under the same token.
//!   The facts and the profile are read from the gear once for all the pages of a pass, and
//!   kept while the version of the profile stays the same, so that a big profile is not read
//!   again for each page within the time a phone waits for one.
//! * `sync-chats`: one `chat` item per chat, whoever started it (`id`, `title`, `started`, `origin`
//!   and `count` of its items). `origin` says where the chat was started: `computer`, `phone` (a
//!   phone pushed it first) or `continued` (the computer's chat, continued on the phone: see
//!   `sync-push-chat`). `sync-chat` with an `id` gives that chat's `message` items (`role`,
//!   `time`, `text`) and `tool` items (`time`, `line`). The hidden calls of the chat (`recall_facts`,
//!   the marker of a Claude Code session, the origin, the delete) are not in a chat.
//!   A chat that was deleted (see [`chat_core::handoff::DELETED`]) stays in the list with
//!   `"deleted": true` and `"deleted_at"` (the time of the delete), an empty `title` and a `count`
//!   of 0, and has no items: the phone drops it.
//! * `sync-suggestions`: one `suggestion` item per suggestion the computer's Suggestions page
//!   lists, newest first (see [`super::suggestions`] for the fields). It is read only: what a phone
//!   does with a suggestion is `sync-suggestion-settle` and `sync-suggestion-run`. A computer that
//!   has no suggestions to give
//!   (the suggester is off) has `null` for the `suggestions` token and fails the command, so a
//!   phone shows no list; a phone that does not know the command or the token ignores them.
//! * `sync-push-chat`, one of the commands that write: the phone sends the turns it wrote in a
//!   chat (see [`push`], and [`crate::chat::from_phone`] for what the agent stores). It does not
//!   answer a page.
//! * `sync-delete-chat`, another: the phone deleted a chat (see [`delete`]). It does not answer a
//!   page either.
//! * `sync-suggestion-settle` and `sync-suggestion-run`, the last two: the phone closed or
//!   dismissed a suggestion, or runs one of its options (see [`act`]). They answer the suggestion
//!   as it is now, not a page.
//! * `sync-document`: the dashboard `document` and the `zone` (the name of the computer's time
//!   zone), on one line of their own.
//! * `sync-dashboard`: each `numbers` item is the answer of `dashboard-numbers` to its `input` (a
//!   widget and days with a label and a start and an end in UTC), for one day or one week
//!   (Monday to Sunday) that has activity. The same page has the Time tracker's `tracker` items,
//!   one for each such day and week, for every phone: `period` (`day` or `week`), `start` (the
//!   date, in the computer's zone, of the day or of the week's Monday) and an `answer` with
//!   `total_minutes`, `session_count`, `days` (a label and the minutes of each day) and `tasks`,
//!   each with `name`, `product`, `activity`, `ticket`, `project`, `minutes` and `session_count`
//!   (and `ticket_url` when the ticket has a link),
//!   `activities` (the common list) and `by_activity` (each activity with time, its `minutes`,
//!   `session_count` and `task_count` over all the tasks). The tasks of a period add up to its total. A day or a week with no item was not counted: it
//!   had no activity. The tracker counts the person's own sessions with the hidden projects and
//!   names of the page, and no widget's filter. A `name` and a `product` are labels the setup
//!   session wrote; the agent strips the control characters and cuts them, and that they name the
//!   work and quote no message is what the setup instruction asks, not something the agent can
//!   check. An item over [`ITEM_MAX`] folds its last tasks into rows called [`OTHER_TASKS`], one for
//!   each project and ticket, and carries `"cut": true`; its tasks still add up, and
//!   `by_activity` stays whole. Each `tracker` item is followed by a `tracker-sessions` item of
//!   the same `period` and `start`: the `sessions` behind it (each `[tool, id, project, ticket]`,
//!   the id cut to 8 characters), and the `groups` by `project`, `activity`, `ticket` and `task`
//!   (a task named by its `name`, `product`, `activity`, `ticket` and `project` joined by
//!   `U+001F`), each `[name, spans]` with a span `[session, first, last, minutes]`: the first and
//!   last minute counted from `base`, the period's first minute, and the session's share of the
//!   group. One over [`ITEM_MAX`] leaves out the tasks with the least time first and carries
//!   `"cut": true`; one whose `sessions` alone are over [`ITEM_MAX`] has none, no `groups`, and
//!   `"cut": true`. A `tracker` item that folds tasks is also followed by `tracker-tasks` items of
//!   the same `period` and `start`, each with its `part` (from 0), the number of `parts` and a
//!   share of the whole `tasks`, in the same order and shape as the item's: together they are
//!   every task of the period, none folded. A period that needs more than [`TASK_PARTS`] of them
//!   gets none.
//!
//! Every command that lists takes `after`, the `next` of the page before,
//! and answers a page of about [`BUDGET`] bytes (and at least one item). `next` is a position in
//! a list that is built again on each call, so a phone sends the `token` of the first page with
//! every later request: when the part changed meanwhile the answer is `"changed": true` with no
//! items, and the phone starts that part again. One item is never split, and no item is over
//! [`ITEM_MAX`] bytes (and a `"cut": true`), so every line fits the channel's limit: a text longer than [`TEXT_LIMIT`]
//! characters (a fact's `value` too, as its JSON text) is cut further when its bytes are still
//! too many, and a cut item carries `"cut": true`.
//!
//! **Numbers.** A day, and a week, are counted once and the answer is kept until the activity
//! around it changes (the minutes of the sessions in it and just beside it, the names of the
//! projects, the document), so a check that finds nothing new counts nothing. A page counts for
//! at most [`PAGE_TIME`] and answers what it has counted; the phone asks again with `next`. The
//! newest days come first.
//!
//! While everything about the person is being erased on the computer, every command answers the
//! error `erasing`: a half-erased state is not given out as the truth, and a push is not stored,
//! nor a delete, nor an action on a suggestion.
//! The phone asks again later.
//!
//! No fact, text of a chat or number is in a log or in an error: failures are fixed words.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate, TimeZone};
use connectors::{Record, Role};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::chat_types::{CHAT_TYPE, Chats, Deletes, Lines, Turns};
use super::objects::{Collection, Types};
use super::steps::{self, Steps};
use super::types::{Actions, CARD_TYPE, Cards};
use super::{act, delete, push};
use crate::activity::rules::{REACH, SessionMinutes};
use crate::activity::screen_time;
use crate::chat::from_phone::{self, Push, Taken};
use crate::dashboard::Source;
use crate::dashboard_numbers::{self, Data as Activity};

/// The version of the format of the items.
pub const FORMAT: u64 = 8;
/// About how many bytes of items one answer holds.
pub const BUDGET: usize = 12 * 1024;
/// The most characters of one text of a message or of a fact's value kept whole.
pub const TEXT_LIMIT: usize = 4000;
/// How long one page counts numbers before it answers what it has.
pub const PAGE_TIME: Duration = Duration::from_secs(5);
/// The most answers kept; past it the oldest are dropped by clearing the cache.
const CACHE_LIMIT: usize = 50_000;

/// Why a part cannot be read now: a fixed text, never the data.
pub type Reason = &'static str;

/// The facts of the person as the gear gives them.
#[derive(Clone, Debug, Default)]
pub struct FactsRead {
    /// The version of the profile; the natural token. `None` for a person without a profile.
    pub version: Option<u64>,
    /// The facts, each as the gear lists it: `fact_id`, `entity_kind`, `property`, `value`,
    /// `stored_at` and, when it has one, `tool`.
    pub facts: Vec<Value>,
    /// The linked profile, when the gear has one; empty otherwise.
    pub profile: ProfileRead,
}

/// The linked profile as the gear gives it: its nodes, and for each one the read of the node.
#[derive(Clone, Debug, Default)]
pub struct ProfileRead {
    /// The nodes of every kind, each as the profile lists it: `fact_id`, `entity_kind`,
    /// `property`, `value`, `stored_at` and, for an entry, `owner`.
    pub nodes: Vec<Value>,
    /// The answer of the node route for each id: its neighbours by link kind and `learned_from`.
    pub details: BTreeMap<String, Value>,
}

/// One chat, already in the items of the format.
#[derive(Clone, Debug)]
pub struct ChatRead {
    pub id: String,
    pub title: String,
    pub started: String,
    /// Where it was started: `computer`, `phone` or `continued`.
    pub origin: &'static str,
    /// When it was deleted (UTC RFC 3339); then it has no title and no items.
    pub deleted: Option<String>,
    pub items: Vec<Value>,
}

/// Where the engine reads from. The agent's own is [`super::live::Live`]; the test program serves
/// a file.
pub trait Data: Send + Sync {
    /// The facts.
    ///
    /// # Errors
    /// With a fixed reason when they cannot be read now.
    fn facts(&self) -> Result<FactsRead, Reason>;

    /// Only the version of the profile; reads the facts when there is no cheaper way.
    ///
    /// # Errors
    /// With a fixed reason when it cannot be read now.
    fn facts_version(&self) -> Result<Option<u64>, Reason> {
        self.facts().map(|f| f.version)
    }

    /// Every chat, the newest first.
    ///
    /// # Errors
    /// With a fixed reason when they cannot be read now.
    fn chats(&self) -> Result<Vec<ChatRead>, Reason>;

    /// One chat; reads all of them when there is no cheaper way. `None` when there is no such chat.
    ///
    /// # Errors
    /// With a fixed reason when it cannot be read now.
    fn chat(&self, id: &str) -> Result<Option<ChatRead>, Reason> {
        Ok(self.chats()?.into_iter().find(|chat| chat.id == id))
    }

    /// Stores the turns a phone pushed into the chat records (see [`crate::chat::from_phone`] for
    /// how a push that meets turns of the computer is stored). `erased` is asked once the records
    /// are held, and nothing is written when it says yes (see `manage::Manager::erasures`).
    ///
    /// # Errors
    /// With a fixed reason when the push is not valid or cannot be stored now.
    fn take_chat(&self, _push: &Push, _erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        Err("chats unavailable")
    }

    /// Marks the chat `id` deleted at `time`, as the phone did (see [`delete`]): its text goes.
    /// `erased` is asked once the chat's records are held, as for [`Data::take_chat`], and nothing
    /// is written when it says yes (see `manage::Manager::erasures`).
    ///
    /// # Errors
    /// With a fixed reason when the id is none or the delete cannot be stored now.
    fn delete_chat(
        &self,
        _id: &str,
        _time: &str,
        _erased: &dyn Fn() -> bool,
    ) -> Result<(), Reason> {
        Err("chats unavailable")
    }

    /// The suggestions the computer lists, newest first, each as its `suggestion` item (see
    /// [`super::suggestions::item`]).
    ///
    /// # Errors
    /// With a fixed reason when there are none to give now: the suggester is off.
    fn suggestions(&self) -> Result<Vec<Value>, Reason> {
        Err("suggestions unavailable")
    }

    /// The steps of the run of a suggestion after the one numbered `after` (see [`steps`]).
    ///
    /// # Errors
    /// With a fixed reason when there are none to give: the suggester is off, or the suggestion is
    /// in no list.
    fn suggestion_steps(&self, _id: &str, _after: u64) -> Result<Steps, Reason> {
        Err("suggestions unavailable")
    }

    /// Does what a phone asked to a suggestion (see [`act`]): the suggestion as the
    /// computer keeps it now, as the `suggestion` item [`Data::suggestions`] gives, or `None` when
    /// it is in no list any more.
    ///
    /// # Errors
    /// With a fixed reason when nothing was done: the ones [`act`] lists.
    fn act_on_suggestion(&self, _asked: &act::Asked<'_>) -> Result<Option<Value>, Reason> {
        Err("suggestions unavailable")
    }

    /// The dashboard document; `None` when there is none.
    ///
    /// # Errors
    /// With a fixed reason when it cannot be read now.
    fn document(&self) -> Result<Option<Value>, Reason>;

    /// What the numbers of `source` count.
    ///
    /// # Errors
    /// With a fixed reason when the activity cannot be read now.
    fn activity(&self, source: Source) -> Result<Activity, Reason>;
}

/// The days of a time zone: which date a minute falls on and where a date starts.
pub trait Calendar: Send + Sync {
    /// The IANA name of the zone, such as `Europe/Berlin`.
    fn name(&self) -> String;
    /// The date of a minute (since the epoch, UTC) in the zone.
    fn date_of(&self, minute: i64) -> Option<NaiveDate>;
    /// The first minute (since the epoch, UTC) of a date in the zone. A date whose midnight does
    /// not exist (a clock change at midnight) starts at the first moment that does.
    fn start_of(&self, date: NaiveDate) -> Option<i64>;
    /// The offset from UTC that the zone has at a minute (since the epoch, UTC), when it knows it:
    /// the moment is then shown in the zone's own time, whatever the clocks did since.
    fn offset_at(&self, minute: i64) -> Option<chrono::FixedOffset> {
        let _ = minute;
        None
    }
}

/// A time zone of `chrono` with its name.
pub struct Zone<Tz>(pub Tz, pub String);

impl<Tz: TimeZone + Send + Sync> Calendar for Zone<Tz> {
    fn name(&self) -> String {
        self.1.clone()
    }

    fn date_of(&self, minute: i64) -> Option<NaiveDate> {
        let utc = chrono::Utc
            .timestamp_opt(minute.checked_mul(60)?, 0)
            .single()?;
        Some(utc.with_timezone(&self.0).date_naive())
    }

    fn offset_at(&self, minute: i64) -> Option<chrono::FixedOffset> {
        use chrono::Offset as _;
        let utc = chrono::Utc
            .timestamp_opt(minute.checked_mul(60)?, 0)
            .single()?;
        Some(self.0.offset_from_utc_datetime(&utc.naive_utc()).fix())
    }

    fn start_of(&self, date: NaiveDate) -> Option<i64> {
        (0..24 * 60).find_map(|m| {
            let naive = date.and_hms_opt(m / 60, m % 60, 0)?;
            let moment = self.0.from_local_datetime(&naive).earliest()?;
            Some(moment.timestamp().div_euclid(60))
        })
    }
}

/// The computer's own zone. Its name is read from `TZ` or from where `/etc/localtime` points; when
/// neither names one, it is `local`.
#[must_use]
pub fn local_calendar() -> Arc<dyn Calendar> {
    let name = std::env::var("TZ")
        .ok()
        .map(|tz| tz.trim_start_matches(':').to_owned())
        .filter(|tz| tz.contains('/'))
        .or_else(|| {
            let target = std::fs::read_link("/etc/localtime").ok()?;
            let target = target.to_str()?;
            Some(target.split_once("zoneinfo/")?.1.to_owned())
        })
        .unwrap_or_else(|| "local".to_owned());
    Arc::new(Zone(chrono::Local, name))
}

/// Whether `command` is one of the sync commands.
#[must_use]
pub fn handles(command: &str) -> bool {
    matches!(
        command,
        "sync-check"
            | "sync-facts"
            | "sync-chats"
            | "sync-chat"
            | "sync-suggestions"
            | "sync-push-chat"
            | "sync-delete-chat"
            | "sync-suggestion-settle"
            | "sync-suggestion-run"
            | "sync-suggestion-instruct"
            | "sync-suggestion-reply"
            | "sync-suggestion-steps"
            | "sync-document"
            | "sync-dashboard"
            | "sync-objects"
            | "sync-put"
    )
}

/// The items of a chat from its stored records: the turns and the tool lines. The hidden
/// `recall_facts` calls, and every result of a tool, are left out. `line` gives the text of a
/// tool call.
#[must_use]
pub fn chat_items(records: &[Record], line: &dyn Fn(&str, &str) -> String) -> Vec<Value> {
    records
        .iter()
        .filter_map(|record| match record {
            Record::Turn(t) => Some(json!({
                "kind": "message",
                "role": match t.role { Role::User => "user", Role::Assistant => "assistant" },
                "time": t.time,
                "text": t.text,
            })),
            Record::ToolCall(c) if !chat_core::handoff::hidden(&c.name) => Some(json!({
                "kind": "tool",
                "time": c.time,
                "line": line(&c.name, &c.arguments),
            })),
            _ => None,
        })
        .collect()
}

/// One stored chat in the items of the format; `None` for a chat with no record.
#[must_use]
pub fn chat_read(
    id: String,
    records: &[Record],
    line: &dyn Fn(&str, &str) -> String,
) -> Option<ChatRead> {
    let started = records.first()?.time().to_owned();
    // A deleted chat keeps no text, and nothing of what it keeps goes out.
    if let Some(deleted) = chat_core::handoff::deleted_at(records) {
        return Some(ChatRead {
            id,
            title: String::new(),
            started,
            origin: from_phone::origin_of(records),
            deleted: Some(deleted),
            items: Vec::new(),
        });
    }
    let title = records
        .iter()
        .find_map(|r| match r {
            Record::Turn(t) if t.role == Role::User => {
                Some(cut_chars(&t.text, chat_core::chat::TITLE_CHARS))
            }
            _ => None,
        })
        .unwrap_or_default();
    Some(ChatRead {
        id,
        title,
        started,
        origin: from_phone::origin_of(records),
        deleted: None,
        items: chat_items(records, line),
    })
}

/// The `chat` item of a chat.
pub(super) fn chat_item(chat: &ChatRead) -> Value {
    let mut item = json!({
        "kind": "chat",
        "id": chat.id,
        "title": chat.title,
        "started": chat.started,
        "origin": chat.origin,
        "count": chat.items.len(),
    });
    if let Some(deleted) = &chat.deleted {
        item["deleted"] = Value::Bool(true);
        item["deleted_at"] = json!(deleted);
    }
    item
}

/// What an old reader does with an item, as a reference for the phone's reader and the tests: its
/// kind when it is one a phone of protocol 1 knows, `None` otherwise.
#[must_use]
#[doc(hidden)]
pub fn known_kind(item: &Value) -> Option<&str> {
    item.get("kind")
        .and_then(Value::as_str)
        .filter(|k| matches!(*k, "fact" | "chat" | "message" | "tool" | "numbers"))
}

/// The SHA-256 of `parts`, each with its length in front, so that no two lists of parts make the
/// same text.
pub(crate) fn digest(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hex::encode(hash.finalize())
}

/// The widget kinds the phone's app draws. The Time tracker's blocks (`time_spent` and `task_list`)
/// are left out of the document it is given: it drops a kind it does not know, and the agent need
/// not count numbers for them. The phone has the Time tracker's tasks in items of their own.
const PHONE_KINDS: [&str; 4] = ["total", "bars_per_day", "table", "day_summary"];

fn for_the_phone(mut document: Value) -> Value {
    if let Some(widgets) = document
        .pointer_mut("/payload/widgets")
        .and_then(Value::as_array_mut)
    {
        widgets.retain(|w| {
            w.get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| PHONE_KINDS.contains(&kind))
        });
    }
    document
}

fn token(part: &str, basis: &str) -> String {
    digest(&[
        b"sync",
        &FORMAT.to_le_bytes(),
        part.as_bytes(),
        basis.as_bytes(),
    ])
}

/// The most bytes of one item, before the eleven of its `"cut": true`. A line is at most
/// `MAX_LINE` bytes and an answer adds about a hundred of its own, so an item of this size fits one.
pub const ITEM_MAX: usize = 14 * 1024;

/// The most `tracker-tasks` items of one period.
pub const TASK_PARTS: usize = 32;

/// The steps of an entry in the pages of `sync-dashboard`: its item, the sessions behind it, and
/// the parts of its whole tasks.
const ENTRY_STEPS: usize = 2 + TASK_PARTS;

/// The keys whose text may be cut. A fact's `value` is one of them: a value that is an object is
/// cut as its JSON text and then is a string.
const CUTTABLE: [&str; 5] = ["text", "line", "title", "value", "fields"];

fn cut_chars(text: &str, keep: usize) -> String {
    text.chars().take(keep).collect()
}

/// An item that fits one line. A long text is cut at [`TEXT_LIMIT`] characters, and what is still
/// over [`ITEM_MAX`] bytes (characters that serialise long, or a big answer of numbers) is cut
/// further. A cut item carries `"cut": true`. An item with nothing to cut that is still too big
/// is reduced to its kind and `"cut": true`.
pub(super) fn limited(mut item: Value) -> Value {
    let mut was_cut = false;
    let Some(object) = item.as_object_mut() else {
        return item;
    };
    for key in CUTTABLE {
        let text = match object.get(key) {
            Some(Value::String(text)) => text.clone(),
            Some(other) if key == "value" || key == "fields" => other.to_string(),
            _ => continue,
        };
        let is_text = matches!(object.get(key), Some(Value::String(_)));
        if text.chars().count() > TEXT_LIMIT || (!is_text && text.len() > ITEM_MAX) {
            object.insert(key.to_owned(), Value::String(cut_chars(&text, TEXT_LIMIT)));
            was_cut = true;
        }
    }
    loop {
        let length = Value::Object(object.clone()).to_string().len();
        if length <= ITEM_MAX {
            break;
        }
        was_cut = true;
        // The longest text halves; with none left, groups of numbers go; then the item is a stub.
        let longest = CUTTABLE
            .iter()
            .filter_map(|k| match object.get(*k) {
                Some(Value::String(t)) if t.len() > 16 => Some((t.len(), *k)),
                _ => None,
            })
            .max();
        if let Some((_, key)) = longest {
            if let Some(Value::String(text)) = object.get(key) {
                let half = cut_chars(text, text.chars().count() / 2);
                object.insert(key.to_owned(), Value::String(half));
            }
        } else if let Some(member) = ["groups", "tasks"].into_iter().find(|member| {
            object
                .get("answer")
                .and_then(|a| a.get(*member))
                .and_then(Value::as_array)
                .is_some_and(|list| list.len() > usize::from(*member == "tasks"))
        }) {
            if let Some(Value::Array(list)) =
                object.get_mut("answer").and_then(|a| a.get_mut(member))
            {
                if member == "tasks" {
                    fold_tasks_over(list, length - ITEM_MAX);
                } else {
                    drop_groups_over(list, length - ITEM_MAX);
                }
            }
        } else {
            let kind = object.get("kind").cloned().unwrap_or(Value::Null);
            object.clear();
            object.insert("kind".to_owned(), kind);
            break;
        }
    }
    if was_cut {
        object.insert("cut".to_owned(), Value::Bool(true));
    }
    item
}

/// Drops groups from the end of `list` until the item they are in is `over` bytes shorter, or
/// `list` is empty: what dropping them one at a time and measuring the item each time would leave,
/// without encoding the item again for each group. In compact JSON a group that is not the only
/// one takes its own text and one comma with it.
fn drop_groups_over(list: &mut Vec<Value>, mut over: usize) {
    while let Some(group) = list.pop() {
        let saved = group.to_string().len() + usize::from(!list.is_empty());
        if saved >= over {
            return;
        }
        over -= saved;
    }
}

/// Folds tasks into [`OTHER_TASKS`] rows until the item they are in is `over` bytes shorter, or
/// one row is left: what folding them one at a time and measuring the item each time would
/// leave, without encoding the item again for each fold.
fn fold_tasks_over(list: &mut Vec<Value>, over: usize) {
    let mut over = isize::try_from(over).unwrap_or(isize::MAX);
    while list.len() > 1 {
        over += fold_into_other(list);
        if over <= 0 {
            return;
        }
    }
}

/// How many bytes `list` takes in compact JSON beyond its elements: a comma between two.
fn commas(list: &[Value]) -> isize {
    isize::try_from(list.len().saturating_sub(1)).unwrap_or(isize::MAX)
}

/// How many bytes `value` takes in compact JSON.
fn encoded(value: &Value) -> isize {
    isize::try_from(value.to_string().len()).unwrap_or(isize::MAX)
}

/// What the tasks that did not fit an item are called together; their time stays in the item, so
/// its tasks still add up to its total.
pub const OTHER_TASKS: &str = "Other tasks";

/// Drops the last task of a list of tasks into the row [`OTHER_TASKS`] of its project and ticket
/// at the list's end, which it makes when there is none yet, so the time by project and by ticket
/// stays right. When every row is folded already, the last two become one of no project. Gives
/// how many bytes longer `list` is in compact JSON, less than 0 when shorter.
fn fold_into_other(list: &mut Vec<Value>) -> isize {
    let mut change = -commas(list);
    let share = |task: &Value| {
        (
            task["minutes"].as_f64().unwrap_or(0.0),
            task["session_count"].as_u64().unwrap_or(0),
        )
    };
    let is_other = |task: &Value| task["name"] == OTHER_TASKS;
    let group = |task: &Value| {
        (
            task["project"].as_str().unwrap_or("Other").to_owned(),
            task["ticket"].as_str().unwrap_or_default().to_owned(),
        )
    };
    let tail = if let Some(index) = list.iter().rposition(|task| !is_other(task)) {
        let tail = list.remove(index);
        change -= encoded(&tail);
        tail
    } else {
        let (Some(end), Some(before)) = (list.pop(), list.pop()) else {
            return 0;
        };
        change -= encoded(&end) + encoded(&before);
        let ((minutes, sessions), (more, count)) = (share(&end), share(&before));
        json!({ "project": "Other", "minutes": minutes + more, "session_count": sessions + count })
    };
    let (minutes, sessions) = share(&tail);
    let of = group(&tail);
    if let Some(row) = list
        .iter_mut()
        .find(|task| is_other(task) && group(task) == of)
    {
        let (had, count) = share(row);
        change -= encoded(row);
        row["minutes"] = json!(had + minutes);
        row["session_count"] = json!(count + sessions);
        change += encoded(row);
        return change + commas(list);
    }
    let (project, ticket) = of;
    let mut row = json!({
        "name": OTHER_TASKS,
        "product": "",
        "activity": "Other",
        "ticket": ticket,
        "project": project,
        "minutes": minutes,
        "session_count": sessions,
    });
    if let Some(link) = tail["ticket_url"].as_str() {
        row["ticket_url"] = json!(link);
    }
    change += encoded(&row);
    list.push(row);
    change + commas(list)
}

/// The parts of a node that make a `thing` item, or `None` for a node the gear gave without one.
fn thing_parts(raw: &Value) -> Option<(&str, &str, &str, &Value, &str)> {
    let text = |key: &str| raw.get(key).and_then(Value::as_str);
    Some((
        text("fact_id")?,
        text("entity_kind")?,
        text("property")?,
        raw.get("value")?,
        text("stored_at")?,
    ))
}

fn profile_items(profile: &ProfileRead) -> Vec<Value> {
    let ids: BTreeSet<&str> = profile
        .nodes
        .iter()
        .filter_map(|n| thing_parts(n).map(|(id, ..)| id))
        .collect();
    let mut things = Vec::new();
    let mut links = Vec::new();
    let mut learned = Vec::new();
    for raw in &profile.nodes {
        let text = |key: &str| raw.get(key).and_then(Value::as_str);
        let Some((id, kind, property, value, time)) = thing_parts(raw) else {
            continue;
        };
        let mut item = json!({
            "kind": "thing",
            "id": id,
            "entity_kind": kind,
            "property": property,
            "value": value,
            "time": time,
        });
        if let Some(space) = value.get("space").and_then(Value::as_str) {
            item["space"] = json!(space);
        }
        if let Some(owner) = text("owner") {
            item["owner"] = json!(owner);
        }
        things.push(item);
        let Some(detail) = profile.details.get(id) else {
            continue;
        };
        for group in detail["neighbours"].as_array().into_iter().flatten() {
            let Some(link) = group["link"].as_str() else {
                continue;
            };
            for neighbour in group["neighbours"].as_array().into_iter().flatten() {
                // A link to a node that is not on the page (forgotten, or cut off) is left out.
                let (Some("out"), Some(to)) = (
                    neighbour["direction"].as_str(),
                    neighbour["node"]["fact_id"]
                        .as_str()
                        .filter(|to| ids.contains(to)),
                ) else {
                    continue;
                };
                links.push(json!({
                    "kind": "link",
                    "from": id,
                    "link": link,
                    "to": to,
                    "fields": neighbour.get("fields").cloned().unwrap_or_else(|| json!({})),
                }));
            }
        }
        for source in detail["learned_from"].as_array().into_iter().flatten() {
            if let (Some(tool), Some(count)) = (source["tool"].as_str(), source["count"].as_u64()) {
                learned.push(json!({"kind": "learned", "id": id, "tool": tool, "count": count}));
            }
        }
    }
    things.extend(links);
    things.extend(learned);
    things
}

fn fact_item(raw: &Value) -> Option<Value> {
    let text = |key: &str| raw.get(key).and_then(Value::as_str);
    let mut item = json!({
        "kind": "fact",
        "id": text("fact_id")?,
        "entity_kind": text("entity_kind")?,
        "property": text("property")?,
        "value": raw.get("value")?,
        "time": text("stored_at")?,
    });
    if let Some(tool) = text("tool") {
        item["tool"] = json!(tool);
    }
    Some(item)
}

/// What a request asks, read: the command's `after`, and a chat's `id`.
struct Ask {
    after: usize,
    id: Option<String>,
    token: Option<String>,
}

fn read_ask(request: &Value) -> Option<Ask> {
    let object = request.as_object()?;
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "cmd" | "after" | "id" | "token"))
    {
        return None;
    }
    let after = match object.get("after") {
        None | Some(Value::Null) => 0,
        Some(v) => usize::try_from(v.as_u64()?).ok()?,
    };
    let id = match object.get("id") {
        None => None,
        Some(v) => Some(v.as_str()?.to_owned()),
    };
    let token = match object.get("token") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str()?.to_owned()),
    };
    Some(Ask { after, id, token })
}

/// The start of a command that writes, a push or a delete: refuses it with `erasing` when
/// everything is being erased, and else gives the question `Data` asks once it holds the records,
/// "did an erasure begin since?" (see `manage::Manager::erasures`, which says why the count is read
/// first). The one place that keeps these commands out of an erasure.
///
/// # Errors
/// `erasing`.
pub(super) fn begin_write<'a>(
    erasing: &'a dyn Fn() -> bool,
    erasures: &'a dyn Fn() -> u64,
) -> Result<impl Fn() -> bool + 'a, Reason> {
    // Read before `erasing` is asked, so that an erasure from here on is seen.
    let started = erasures();
    if erasing() {
        return Err("erasing");
    }
    Ok(move || erasures() != started)
}

pub(super) fn failure(text: &str) -> Value {
    json!({ "error": text })
}

fn page(token: &str, items: &[Value], after: usize) -> Value {
    page_with(token, items, after, limited)
}

/// A page of items that are cut already.
pub(super) fn page_of(token: &str, items: &[Value], after: usize) -> Value {
    page_with(token, items, after, |item| item)
}

fn page_with(token: &str, items: &[Value], after: usize, cut: fn(Value) -> Value) -> Value {
    let mut chosen = Vec::new();
    let mut size = 0;
    let mut at = after;
    while let Some(item) = items.get(at) {
        let item = cut(item.clone());
        let length = item.to_string().len();
        if !chosen.is_empty() && size + length > BUDGET {
            break;
        }
        size += length;
        chosen.push(item);
        at += 1;
    }
    let next = (at < items.len()).then_some(at);
    answer(token, &chosen, next)
}

fn answer(token: &str, items: &[Value], next: Option<usize>) -> Value {
    json!({
        "ok": true,
        "format": FORMAT,
        "token": token,
        "items": items,
        "next": next,
    })
}

/// What a page answers when the part changed since the page before: nothing of the new data, and
/// `"changed": true`, so the phone starts that part again from its first page.
fn changed(token: &str) -> Value {
    json!({"ok": true, "format": FORMAT, "changed": true, "token": token, "items": [], "next": null})
}

/// The page `reply`, or [`changed`] when the phone `asked` for the pages of another token.
fn held_to(asked: Option<&str>, reply: Value) -> Value {
    match (asked, reply.get("token").and_then(Value::as_str)) {
        (Some(asked), Some(now)) if asked != now && reply.get("items").is_some() => changed(now),
        _ => reply,
    }
}

/// One entry of the dashboard: a widget over a day or a week.
struct Entry {
    /// The id of the widget; empty for an entry of the Time tracker.
    widget: String,
    /// Whether the entry is the Time tracker's tasks over the days, and not a widget's numbers.
    tracker: bool,
    week: bool,
    start: NaiveDate,
    days: Vec<Value>,
    stamp: String,
}

struct Dash {
    document: Option<Value>,
    /// The projects the page hides and the names it shows, which the Time tracker counts with.
    hidden: Vec<String>,
    names: BTreeMap<String, String>,
    zone: String,
    entries: Vec<Entry>,
    data: Vec<(Source, Activity)>,
    token: String,
}

/// The days of one source that have activity, each with a stamp of what is in and beside it.
struct Buckets {
    stamps: BTreeMap<NaiveDate, String>,
    names: String,
}

fn session_meta(s: &SessionMinutes) -> [u8; 32] {
    let unattended = [u8::from(s.unattended)];
    // Every task of the session counts: a change of one changes the stamp.
    let unclear: Vec<[u8; 1]> = s.tasks.iter().map(|t| [u8::from(t.unclear)]).collect();
    let mut parts: Vec<&[u8]> = Vec::new();
    for (task, flag) in s.tasks.iter().zip(&unclear) {
        parts.extend([
            task.name.as_bytes(),
            task.product.as_bytes(),
            task.activity.as_bytes(),
            task.epic.as_bytes(),
            task.story.as_bytes(),
            flag.as_slice(),
        ]);
    }
    parts.extend([
        s.tool.as_bytes(),
        s.session.as_bytes(),
        s.project.as_bytes(),
        s.ticket.as_bytes(),
        s.area.as_bytes(),
        s.collection.as_bytes(),
        &unattended,
    ]);
    let hash = digest(&parts);
    let mut out = [0; 32];
    out.copy_from_slice(&hex::decode(hash).unwrap_or_default());
    out
}

struct Hashers {
    own: BTreeSet<NaiveDate>,
    by_date: HashMap<NaiveDate, (Sha256, Option<usize>)>,
    bounds: HashMap<NaiveDate, Option<(i64, i64)>>,
}

impl Hashers {
    fn bounds(&mut self, calendar: &dyn Calendar, date: NaiveDate) -> Option<(i64, i64)> {
        *self.bounds.entry(date).or_insert_with(|| {
            Some((
                calendar.start_of(date)?,
                calendar.start_of(date.succ_opt()?)?,
            ))
        })
    }

    fn feed(&mut self, date: NaiveDate, owner: usize, meta: &[u8], bytes: &[u8]) {
        let (hash, last) = self
            .by_date
            .entry(date)
            .or_insert_with(|| (Sha256::new(), None));
        if *last != Some(owner) {
            hash.update(meta);
            *last = Some(owner);
        }
        hash.update(bytes);
    }

    /// An event at `minute`: it belongs to its own date, and to a neighbour it is close to.
    fn event(
        &mut self,
        calendar: &dyn Calendar,
        minute: i64,
        owner: usize,
        meta: &[u8],
        bytes: &[u8],
    ) {
        let Some(date) = calendar.date_of(minute) else {
            return;
        };
        self.own.insert(date);
        self.feed(date, owner, meta, bytes);
        let Some((start, end)) = self.bounds(calendar, date) else {
            return;
        };
        if minute < start + REACH
            && let Some(before) = date.pred_opt()
        {
            self.feed(before, owner, meta, bytes);
        }
        if minute >= end - REACH
            && let Some(after) = date.succ_opt()
        {
            self.feed(after, owner, meta, bytes);
        }
    }
}

fn buckets(data: &Activity, source: Source, calendar: &dyn Calendar) -> Buckets {
    let mut hashers = Hashers {
        own: BTreeSet::new(),
        by_date: HashMap::new(),
        bounds: HashMap::new(),
    };
    // Projects are named over all the sessions, so the set of them is part of every day.
    let mut names = BTreeSet::new();
    for s in &data.sessions {
        names.insert((s.project.as_str(), s.area.as_str(), s.collection.as_str()));
    }
    let names = digest(
        &names
            .iter()
            .flat_map(|(a, b, c)| [a.as_bytes(), b.as_bytes(), c.as_bytes()])
            .collect::<Vec<_>>(),
    );
    match source {
        Source::AiSessions => {
            for (owner, s) in data.sessions.iter().enumerate() {
                let meta = session_meta(s);
                for minute in &s.minutes {
                    hashers.event(calendar, *minute, owner, &meta, &minute.to_le_bytes());
                }
            }
        }
        Source::OnScreen => {
            for (owner, block) in data.blocks.iter().enumerate() {
                let Some(start) = screen_time::epoch(&block.start) else {
                    continue;
                };
                let bytes = digest(&[
                    block.start.as_bytes(),
                    &block.seconds.to_le_bytes(),
                    block.app.as_bytes(),
                    block.site.as_bytes(),
                    block.project.as_bytes(),
                    block.ticket.as_bytes(),
                ]);
                let first = start.div_euclid(60);
                let seconds = i64::try_from(block.seconds).unwrap_or(0);
                let last = (start + seconds).div_euclid(60);
                hashers.event(calendar, first, owner, &[], bytes.as_bytes());
                if last != first {
                    hashers.event(calendar, last, owner, &[], bytes.as_bytes());
                }
            }
        }
    }
    let stamps = hashers
        .own
        .iter()
        .filter_map(|date| {
            let (hash, _) = hashers.by_date.remove(date)?;
            Some((*date, hex::encode(hash.finalize())))
        })
        .collect();
    Buckets { stamps, names }
}

fn utc_minute(minute: i64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(minute.checked_mul(60)?, 0)?;
    Some(at.format("%Y-%m-%dT%H:%M:00Z").to_string())
}

fn day_input(calendar: &dyn Calendar, date: NaiveDate) -> Option<Value> {
    let start = calendar.start_of(date)?;
    let end = calendar.start_of(date.succ_opt()?)?;
    Some(json!({
        "label": date.format("%Y-%m-%d").to_string(),
        "start": utc_minute(start)?,
        "end": utc_minute(end)?,
    }))
}

fn monday_of(date: NaiveDate) -> NaiveDate {
    date - chrono::Duration::days(i64::from(date.weekday().num_days_from_monday()))
}

/// The reader of the sync commands over one [`Data`].
pub struct Engine {
    data: Arc<dyn Data>,
    calendar: Arc<dyn Calendar>,
    cache: Mutex<HashMap<String, (String, Value)>>,
    /// Says whether an erasure of the person is running; while it does, a command is refused.
    erasing: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// How many erasures have begun (see `manage::Manager::erasures`).
    erasures: Option<Arc<dyn Fn() -> u64 + Send + Sync>>,
    counted: std::sync::atomic::AtomicUsize,
    page_time: Duration,
    /// The facts read last, kept while the profile stays at the version they were read at.
    facts_kept: Mutex<Option<KeptFacts>>,
    /// The types a phone reads and writes with `sync-objects` and `sync-put`.
    types: Types,
}

/// The facts of one read, with what they stand for: the version of the profile they were read
/// at and how many erasures had begun by then.
struct KeptFacts {
    version: u64,
    erasures: u64,
    read: Arc<FactsRead>,
}

impl Engine {
    #[must_use]
    pub fn new(data: Arc<dyn Data>, calendar: Arc<dyn Calendar>) -> Self {
        let mut types = Types::default();
        types.add(Arc::new(Cards(Arc::clone(&data))));
        types.add(Arc::new(Actions(Arc::clone(&data))));
        types.add(Arc::new(Chats(Arc::clone(&data))));
        types.add(Arc::new(Lines(Arc::clone(&data))));
        types.add(Arc::new(Turns(Arc::clone(&data))));
        types.add(Arc::new(Deletes(Arc::clone(&data))));
        Self {
            data,
            calendar,
            cache: Mutex::new(HashMap::new()),
            erasing: None,
            erasures: None,
            counted: std::sync::atomic::AtomicUsize::new(0),
            page_time: PAGE_TIME,
            facts_kept: Mutex::new(None),
            types,
        }
    }

    /// Adds a type to the sync: a phone that knows it reads its objects and sends its own.
    #[must_use]
    pub fn with_type(mut self, collection: Arc<dyn Collection>) -> Self {
        self.types.add(collection);
        self
    }

    /// Count for `time` in one page instead of [`PAGE_TIME`].
    #[doc(hidden)]
    #[must_use]
    pub fn with_page_time(mut self, time: Duration) -> Self {
        self.page_time = time;
        self
    }

    /// Refuse a command with the error `erasing` when `erasing` says, as the command starts, that
    /// an erasure is running. A command already reading when the erasure begins finishes: the
    /// marker has changed by then, so the phone empties itself and copies again at its next check.
    /// A push or a delete is also refused when `erasures` changed since the command started (see
    /// `manage::Manager::erasures`).
    #[must_use]
    pub fn with_erasing(
        mut self,
        erasing: Arc<dyn Fn() -> bool + Send + Sync>,
        erasures: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> Self {
        self.erasing = Some(erasing);
        self.erasures = Some(erasures);
        self
    }

    /// How many answers of the numbers were counted, not taken from what was kept.
    #[must_use]
    pub fn counted(&self) -> usize {
        self.counted.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The answer to a sync command. It may read and count for seconds: call it where blocking
    /// is fine.
    #[must_use]
    pub fn answer(&self, request: &Value) -> Value {
        let Some(command) = request.get("cmd").and_then(Value::as_str) else {
            return failure("unknown command");
        };
        if command == "sync-push-chat" {
            return push::answer(
                self.data.as_ref(),
                &|| self.is_erasing(),
                &|| self.erasure_count(),
                request,
            );
        }
        if command == "sync-delete-chat" {
            return delete::answer(
                self.data.as_ref(),
                &|| self.is_erasing(),
                &|| self.erasure_count(),
                request,
            );
        }
        if matches!(
            command,
            "sync-suggestion-settle"
                | "sync-suggestion-run"
                | "sync-suggestion-instruct"
                | "sync-suggestion-reply"
        ) {
            return act::answer(
                self.data.as_ref(),
                &|| self.is_erasing(),
                &|| self.erasure_count(),
                request,
            );
        }
        if command == "sync-suggestion-steps" {
            return steps::answer(self.data.as_ref(), self.is_erasing(), request);
        }
        if command == "sync-put" {
            return self
                .types
                .put(&|| self.is_erasing(), &|| self.erasure_count(), request);
        }
        if command == "sync-objects" {
            let reply = self.types.read(self.is_erasing(), request);
            return held_to(request.get("token").and_then(Value::as_str), reply);
        }
        let Some(ask) = read_ask(request) else {
            return failure("invalid sync request");
        };
        if self.is_erasing() {
            return failure("erasing");
        }
        let reply = match command {
            "sync-check" if ask.after == 0 && ask.id.is_none() && ask.token.is_none() => {
                self.check()
            }
            "sync-facts" if ask.id.is_none() => self.facts(&ask),
            "sync-chats" if ask.id.is_none() => self.chats(&ask),
            "sync-chat" if ask.id.is_some() => self.chat(&ask),
            "sync-suggestions" if ask.id.is_none() => self.suggestions(&ask),
            "sync-document" if ask.id.is_none() && ask.after == 0 => self.document(),
            "sync-dashboard" if ask.id.is_none() => self.dashboard(&ask),
            _ => failure("invalid sync request"),
        };
        held_to(ask.token.as_deref(), reply)
    }

    fn is_erasing(&self) -> bool {
        self.erasing.as_ref().is_some_and(|erasing| erasing())
    }

    fn erasure_count(&self) -> u64 {
        self.erasures.as_ref().map_or(0, |erasures| erasures())
    }

    fn check(&self) -> Value {
        let facts = self.facts_token().map_or(Value::Null, Value::String);
        let dashboard = self.plan().map_or(Value::Null, |d| Value::String(d.token));
        let types = self.types.tokens();
        json!({
            "ok": true,
            "format": FORMAT,
            "tokens": {
                "facts": facts,
                // The same tokens as the ones of the types, so each is read once for a check.
                "chats": types.get(CHAT_TYPE),
                "dashboard": dashboard,
                "suggestions": types.get(CARD_TYPE),
            },
            "types": types,
        })
    }

    fn facts_token(&self) -> Result<String, Reason> {
        // A profile with no version has no natural token: the facts themselves are the basis.
        if let Some(version) = self.data.facts_version()? {
            return Ok(token("facts", &format!("v{version}")));
        }
        let read = self.data.facts()?;
        Ok(token("facts", &Self::facts_basis(&read)))
    }

    fn facts_basis(read: &FactsRead) -> String {
        match read.version {
            Some(version) => format!("v{version}"),
            None => digest(
                &read
                    .facts
                    .iter()
                    .filter_map(fact_item)
                    .chain(profile_items(&read.profile))
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .iter()
                    .map(String::as_bytes)
                    .collect::<Vec<_>>(),
            ),
        }
    }

    /// The facts, read from the data once for every page of a pass.
    ///
    /// A pass over the facts is several requests, and each one needs the same read; a person with
    /// a big profile cannot be read again for each page within a phone's wait. The read is kept
    /// while the version of the profile (which is also what the token stands for) and the number
    /// of erasures are the ones it was read at, and a read that comes while another is going on
    /// waits for it. A profile with no version is read for each request, as there is nothing to
    /// tell that it did not change.
    fn facts_read(&self) -> Result<Arc<FactsRead>, Reason> {
        let mut kept = crate::sync::lock(&self.facts_kept);
        let now = self.data.facts_version()?;
        let erasures = self.erasure_count();
        if let (Some(version), Some(held)) = (now, kept.as_ref())
            && held.version == version
            && held.erasures == erasures
        {
            return Ok(Arc::clone(&held.read));
        }
        let read = Arc::new(self.data.facts()?);
        // Keyed by the version the read started at: when the facts moved on meanwhile, the next
        // request sees a newer version and reads again.
        *kept = read.version.map(|version| KeptFacts {
            version,
            erasures,
            read: Arc::clone(&read),
        });
        Ok(read)
    }

    fn facts(&self, ask: &Ask) -> Value {
        let Ok(read) = self.facts_read() else {
            return failure("facts unavailable");
        };
        let token = token("facts", &Self::facts_basis(&read));
        let items: Vec<Value> = read
            .facts
            .iter()
            .filter_map(fact_item)
            .chain(profile_items(&read.profile))
            .collect();
        page(&token, &items, ask.after)
    }

    pub(super) fn chats_token(chats: &[ChatRead]) -> String {
        let all: Vec<String> = chats
            .iter()
            .map(|c| json!([c.id, c.title, c.started, c.origin, c.deleted, c.items]).to_string())
            .collect();
        token(
            "chats",
            &digest(&all.iter().map(String::as_bytes).collect::<Vec<_>>()),
        )
    }

    fn chats(&self, ask: &Ask) -> Value {
        let Ok(chats) = self.data.chats() else {
            return failure("chats unavailable");
        };
        let items: Vec<Value> = chats.iter().map(chat_item).collect();
        page(&Self::chats_token(&chats), &items, ask.after)
    }

    pub(super) fn suggestions_token(items: &[Value]) -> String {
        let all: Vec<String> = items.iter().map(Value::to_string).collect();
        token(
            "suggestions",
            &digest(&all.iter().map(String::as_bytes).collect::<Vec<_>>()),
        )
    }

    fn suggestions(&self, ask: &Ask) -> Value {
        let Ok(items) = self.data.suggestions() else {
            return failure("suggestions unavailable");
        };
        page(&Self::suggestions_token(&items), &items, ask.after)
    }

    fn chat(&self, ask: &Ask) -> Value {
        let Ok(chats) = self.data.chats() else {
            return failure("chats unavailable");
        };
        let token = Self::chats_token(&chats);
        let Some(chat) = chats.into_iter().find(|c| Some(&c.id) == ask.id.as_ref()) else {
            return failure("no such chat");
        };
        page(&token, &chat.items, ask.after)
    }

    /// The entries of the dashboard, with the stamps of their activity and nothing counted.
    fn plan(&self) -> Result<Dash, Reason> {
        let calendar = self.calendar.as_ref();
        let zone = calendar.name();
        let document = self.data.document()?.map(for_the_phone);
        let payload = match &document {
            Some(document) => Some(
                dashboard_numbers::payload_of(Some(document))
                    .map_err(|_| "dashboard settings unreadable")?,
            ),
            None => None,
        };
        let (hidden, names) = payload.as_ref().map_or_else(Default::default, |p| {
            (p.hidden_projects.clone(), p.project_names.clone())
        });
        let salt = digest(&[
            document
                .as_ref()
                .map_or(String::new(), Value::to_string)
                .as_bytes(),
            zone.as_bytes(),
        ]);
        let widgets: Vec<(String, Source)> = payload.as_ref().map_or_else(Vec::new, |p| {
            p.widgets
                .iter()
                .map(|w| (w.id.clone(), dashboard_numbers::spec_of(w, p).source))
                .collect()
        });
        let mut data: Vec<(Source, Activity)> = Vec::new();
        let mut spread: Vec<(Source, Buckets)> = Vec::new();
        // The Time tracker counts the AI sessions, whatever the widgets count.
        for source in widgets
            .iter()
            .map(|(_, source)| *source)
            .chain([Source::AiSessions])
        {
            if data.iter().all(|(s, _)| *s != source) {
                let read = self.data.activity(source)?;
                spread.push((source, buckets(&read, source, calendar)));
                data.push((source, read));
            }
        }
        let mut entries = Vec::new();
        for (widget, source) in &widgets {
            if let Some((_, found)) = spread.iter().find(|(s, _)| s == source) {
                entries.extend(self.period_entries(widget, false, found, &salt));
            }
        }
        if let Some((_, found)) = spread.iter().find(|(s, _)| *s == Source::AiSessions) {
            let tracker_salt = digest(&[
                json!(hidden).to_string().as_bytes(),
                json!(names).to_string().as_bytes(),
                zone.as_bytes(),
                b"tracker",
            ]);
            entries.extend(self.period_entries("", true, found, &tracker_salt));
        }
        // The newest first; a week stands before its own first day.
        entries.sort_by(|a, b| (b.start, b.week, &a.widget).cmp(&(a.start, a.week, &b.widget)));
        let stamps: Vec<String> = entries
            .iter()
            .map(|e| format!("{}|{}|{}|{}", e.widget, e.tracker, e.week, e.stamp))
            .collect();
        let token = token(
            "dashboard",
            &digest(&stamps.iter().map(String::as_bytes).collect::<Vec<_>>()),
        );
        Ok(Dash {
            document,
            hidden,
            names,
            zone,
            entries,
            data,
            token,
        })
    }

    /// The entries of a widget, or of the Time tracker, for each day and week with activity.
    fn period_entries(
        &self,
        widget: &str,
        tracker: bool,
        found: &Buckets,
        salt: &str,
    ) -> Vec<Entry> {
        let calendar = self.calendar.as_ref();
        let mut entries = Vec::new();
        let mut mondays = BTreeSet::new();
        for (date, stamp) in &found.stamps {
            mondays.insert(monday_of(*date));
            let Some(input) = day_input(calendar, *date) else {
                continue;
            };
            entries.push(Entry {
                widget: widget.to_owned(),
                tracker,
                week: false,
                start: *date,
                days: vec![input],
                stamp: digest(&[
                    salt.as_bytes(),
                    widget.as_bytes(),
                    found.names.as_bytes(),
                    stamp.as_bytes(),
                ]),
            });
        }
        for monday in mondays {
            let dates: Vec<NaiveDate> =
                (0..7).map(|d| monday + chrono::Duration::days(d)).collect();
            let days: Option<Vec<Value>> = dates.iter().map(|d| day_input(calendar, *d)).collect();
            let Some(days) = days else { continue };
            let mut parts = vec![salt.as_bytes(), widget.as_bytes(), found.names.as_bytes()];
            for date in &dates {
                parts.push(found.stamps.get(date).map_or("", String::as_str).as_bytes());
            }
            entries.push(Entry {
                widget: widget.to_owned(),
                tracker,
                week: true,
                start: monday,
                days,
                stamp: digest(&parts),
            });
        }
        entries
    }

    fn tracker_answer(dash: &Dash, entry: &Entry) -> Value {
        let Some((_, data)) = dash.data.iter().find(|(s, _)| *s == Source::AiSessions) else {
            return failure("tracker unavailable");
        };
        let counted = dashboard_numbers::days_of(&Value::Array(entry.days.clone()))
            .ok()
            .and_then(|days| {
                dashboard_numbers::tracker(&data.sessions, &days, &dash.hidden, &dash.names).ok()
            });
        let Some((answer, lines)) = counted else {
            return failure("tracker unavailable");
        };
        // The time of each activity over all the tasks, so it stays whole when the item folds tasks.
        let mut by_activity: Vec<(&str, f64, usize, usize)> = Vec::new();
        for line in &lines {
            match by_activity
                .iter_mut()
                .find(|(name, ..)| *name == line.activity)
            {
                Some(entry) => {
                    entry.1 += line.minutes;
                    entry.2 += line.sessions;
                    entry.3 += 1;
                }
                None => by_activity.push((&line.activity, line.minutes, line.sessions, 1)),
            }
        }
        json!({
            "total_minutes": answer.total_minutes,
            "session_count": answer.sessions,
            "days": answer.days.iter().map(|(label, minutes)| json!({
                "label": label,
                "minutes": minutes,
            })).collect::<Vec<_>>(),
            "tasks": lines.iter().map(|line| {
                let mut task = json!({
                    "name": line.name,
                    "product": line.product,
                    "activity": line.activity,
                    "ticket": line.ticket,
                    "project": line.project,
                    "minutes": line.minutes,
                    "session_count": line.sessions,
                    "unclear": line.unclear,
                });
                // Only a ticket with a link carries it, to keep the item short.
                if !line.ticket_url.is_empty() {
                    task["ticket_url"] = json!(line.ticket_url);
                }
                task
            }).collect::<Vec<_>>(),
            // The common list, for the phone to group the tasks by activity as the computer's page does.
            "activities": crate::activity::common::to_json(),
            "by_activity": by_activity.iter().map(|(name, minutes, sessions, tasks)| json!({
                "activity": name,
                "minutes": minutes,
                "session_count": sessions,
                "task_count": tasks,
            })).collect::<Vec<_>>(),
        })
    }

    /// The sessions behind a period of the Time tracker, by project, activity, ticket and task, for
    /// the phone to list when a row is opened. The minutes are counted from `base`, the first
    /// minute of the period. An item over [`ITEM_MAX`] leaves out the tasks with the least time
    /// first, then the activities, and carries `"cut": true`; one whose sessions alone are over
    /// [`ITEM_MAX`] holds none of them.
    fn sessions_item(dash: &Dash, entry: &Entry) -> Value {
        let head = json!({
            "kind": "tracker-sessions",
            "period": if entry.week { "week" } else { "day" },
            "start": entry.start.format("%Y-%m-%d").to_string(),
        });
        let Some((_, data)) = dash.data.iter().find(|(s, _)| *s == Source::AiSessions) else {
            return head;
        };
        let Some(days) = dashboard_numbers::days_of(&Value::Array(entry.days.clone())).ok() else {
            return head;
        };
        let base = days.iter().map(|d| d.start).min().unwrap_or(0);
        let Ok((sessions, groups)) =
            dashboard_numbers::tracker_sessions(&data.sessions, &days, &dash.hidden, &dash.names)
        else {
            return head;
        };
        let mut groups: Vec<(&str, dashboard_numbers::TrackerGroups)> =
            groups.into_iter().collect();
        for (_, rows) in &mut groups {
            rows.sort_by_key(|(name, spans)| {
                (
                    std::cmp::Reverse(spans.iter().map(|s| s.3).sum::<u64>()),
                    name.clone(),
                )
            });
        }
        let build = |groups: &[(&str, dashboard_numbers::TrackerGroups)], cut: bool| {
            let mut item = head.clone();
            item["base"] = json!(base);
            item["sessions"] = json!(
                sessions
                    .iter()
                    .map(|s| json!([s.tool, s.id, s.project, s.ticket]))
                    .collect::<Vec<_>>()
            );
            item["groups"] = Value::Object(
                groups
                    .iter()
                    .map(|(kind, rows)| {
                        let rows: Vec<Value> = rows
                            .iter()
                            .map(|(name, spans)| {
                                let spans: Vec<Value> = spans
                                    .iter()
                                    .map(|(i, first, last, minutes)| {
                                        json!([i, first - base, last - base, minutes])
                                    })
                                    .collect();
                                json!([name, spans])
                            })
                            .collect();
                        ((*kind).to_owned(), Value::Array(rows))
                    })
                    .collect(),
            );
            if cut {
                item["cut"] = json!(true);
            }
            item
        };
        let without_groups: Vec<(&str, dashboard_numbers::TrackerGroups)> =
            groups.iter().map(|(kind, _)| (*kind, Vec::new())).collect();
        if build(&without_groups, true).to_string().len() > ITEM_MAX {
            // The sessions alone are more than a line, whatever groups are left out: the item keeps
            // its `base` and says it is cut, with no session and no group.
            let mut item = head.clone();
            item["base"] = json!(base);
            item["cut"] = json!(true);
            return item;
        }
        let mut item = build(&groups, false);
        // The rows go from the item itself, and its length goes down by what each took: the item
        // is not built and encoded again for each row.
        let mut length = item.to_string().len();
        for kind in ["task", "activity", "ticket", "project"] {
            while length > ITEM_MAX {
                let Some(rows) = item["groups"].get_mut(kind).and_then(Value::as_array_mut) else {
                    break;
                };
                let Some(row) = rows.pop() else {
                    break;
                };
                // In compact JSON a row that is not the only one takes one comma with it.
                length -= row.to_string().len() + usize::from(!rows.is_empty());
                if item.get("cut").is_none() {
                    item["cut"] = json!(true);
                    length = item.to_string().len();
                }
            }
        }
        item
    }

    /// The whole tasks of a period whose `tracker` item folds some of them, in `tracker-tasks`
    /// items that each fit a line, or none when the item holds them all or more than
    /// [`TASK_PARTS`] items would be needed.
    fn task_parts(&self, dash: &Dash, entry: &Entry) -> Vec<Value> {
        let answer = self.entry_answer(dash, entry);
        if Self::tracker_item(entry, &answer).to_string().len() <= ITEM_MAX {
            return Vec::new();
        }
        let Some(tasks) = answer["tasks"].as_array() else {
            return Vec::new();
        };
        let head = |part: usize, parts: usize, tasks: &[Value]| {
            json!({
                "kind": "tracker-tasks",
                "period": if entry.week { "week" } else { "day" },
                "start": entry.start.format("%Y-%m-%d").to_string(),
                "part": part,
                "parts": parts,
                "tasks": tasks,
            })
        };
        let base = head(TASK_PARTS, TASK_PARTS, &[]).to_string().len();
        let mut chunks: Vec<Vec<Value>> = vec![Vec::new()];
        let mut size = base;
        for task in tasks {
            let length = task.to_string().len() + 1;
            if size + length > ITEM_MAX && chunks.last().is_some_and(|c| !c.is_empty()) {
                chunks.push(Vec::new());
                size = base;
            }
            size += length;
            if let Some(chunk) = chunks.last_mut() {
                chunk.push(task.clone());
            }
        }
        if chunks.len() > TASK_PARTS {
            return Vec::new();
        }
        let parts = chunks.len();
        chunks
            .iter()
            .enumerate()
            .map(|(part, tasks)| head(part, parts, tasks))
            .collect()
    }

    fn tracker_item(entry: &Entry, answer: &Value) -> Value {
        json!({
            "kind": "tracker",
            "period": if entry.week { "week" } else { "day" },
            "start": entry.start.format("%Y-%m-%d").to_string(),
            "answer": answer,
        })
    }

    fn numbers_item(&self, dash: &Dash, entry: &Entry) -> Value {
        let answer = self.entry_answer(dash, entry);
        if entry.tracker {
            return Self::tracker_item(entry, &answer);
        }
        json!({
            "kind": "numbers",
            "period": if entry.week { "week" } else { "day" },
            "widget": entry.widget,
            "input": { "widget": entry.widget, "days": entry.days },
            "answer": answer,
        })
    }

    /// The answer of an entry, counted once and kept until the activity around it changes.
    fn entry_answer(&self, dash: &Dash, entry: &Entry) -> Value {
        let input = json!({ "widget": entry.widget, "days": entry.days });
        let key = format!(
            "{}{}|{}|{}",
            if entry.tracker { "tracker|" } else { "" },
            entry.widget,
            if entry.week { "week" } else { "day" },
            entry.start
        );
        let cached = {
            let cache = crate::sync::lock(&self.cache);
            cache
                .get(&key)
                .filter(|(stamp, _)| *stamp == entry.stamp)
                .map(|(_, answer)| answer.clone())
        };
        cached.unwrap_or_else(|| {
            self.counted
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if entry.tracker {
                let answer = Self::tracker_answer(dash, entry);
                self.keep(key, entry, &answer);
                return answer;
            }
            let line =
                dashboard_numbers::respond(&input.to_string(), dash.document.as_ref(), |source| {
                    dash.data
                        .iter()
                        .find(|(s, _)| *s == source)
                        .map(|(_, d)| d.clone())
                        .ok_or("the activity time could not be read")
                });
            let answer: Value =
                serde_json::from_str(&line).unwrap_or_else(|_| failure("numbers unavailable"));
            self.keep(key, entry, &answer);
            answer
        })
    }

    fn keep(&self, key: String, entry: &Entry, answer: &Value) {
        let mut cache = crate::sync::lock(&self.cache);
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, (entry.stamp.clone(), answer.clone()));
    }

    /// The dashboard document and the zone, on a page of their own: the document is not counted
    /// in the budget of a page of items.
    fn document(&self) -> Value {
        let Ok(dash) = self.plan() else {
            return failure("dashboard unavailable");
        };
        let document = dash.document.clone().unwrap_or(Value::Null);
        if document.to_string().len() > ITEM_MAX {
            return failure("dashboard document too large");
        }
        json!({
            "ok": true,
            "format": FORMAT,
            "token": dash.token,
            "document": document,
            "zone": dash.zone,
        })
    }

    fn dashboard(&self, ask: &Ask) -> Value {
        let Ok(dash) = self.plan() else {
            return failure("dashboard unavailable");
        };
        // Nothing is counted for a copy that is already out of date.
        if ask.token.as_deref().is_some_and(|t| t != dash.token) {
            return changed(&dash.token);
        }
        let began = Instant::now();
        let mut items = Vec::new();
        let mut size = 0;
        // Each entry is its item, then, for the Time tracker, the sessions behind it and the parts
        // of its whole tasks, one step each.
        let steps = dash.entries.len() * ENTRY_STEPS;
        let mut parts: Option<(usize, Vec<Value>)> = None;
        let mut step = |at: usize| -> Option<Value> {
            let (index, sub) = (at / ENTRY_STEPS, at % ENTRY_STEPS);
            let entry = &dash.entries[index];
            match sub {
                0 => Some(limited(self.numbers_item(&dash, entry))),
                _ if !entry.tracker => None,
                1 => Some(Self::sessions_item(&dash, entry)),
                _ => {
                    if parts.as_ref().is_none_or(|(i, _)| *i != index) {
                        parts = Some((index, self.task_parts(&dash, entry)));
                    }
                    parts.as_ref().and_then(|(_, p)| p.get(sub - 2).cloned())
                }
            }
        };
        let mut at = ask.after;
        let mut pending = None;
        while at < steps {
            let Some(item) = step(at) else {
                at += 1;
                continue;
            };
            if !items.is_empty()
                && (began.elapsed() >= self.page_time || size + item.to_string().len() > BUDGET)
            {
                pending = Some(at);
                break;
            }
            size += item.to_string().len();
            items.push(item);
            at += 1;
        }
        if pending.is_none() {
            while at < steps && step(at).is_none() {
                at += 1;
            }
        }
        let next = (at < steps).then_some(at);
        answer(&dash.token, &items, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Groups of every length, some whose text is escaped when encoded.
    fn groups() -> Vec<Value> {
        (0..40)
            .map(|i| json!([format!("/work/\"{}\"/ü{i}", "p".repeat(i * 7)), i, i * 3]))
            .collect()
    }

    /// Drops the last group and encodes the item again until it is short enough: what
    /// `drop_groups_over` must leave.
    fn one_at_a_time(item: &mut Value, max: usize) {
        while item.to_string().len() > max {
            let Some(list) = item["answer"]["groups"].as_array_mut() else {
                return;
            };
            if list.pop().is_none() {
                return;
            }
        }
    }

    /// Tasks of a few projects and tickets, one with a link, of every length.
    fn tasks() -> Vec<Value> {
        (0..30)
            .map(|i| {
                let mut task = json!({
                    "name": format!("Task \"{}\" ü{i}", "t".repeat(i * 5)),
                    "product": "",
                    "activity": "Coding",
                    "ticket": format!("T-{}", i % 3),
                    "project": format!("/work/p{}", i % 4),
                    "minutes": 1.5 * f64::from(u8::try_from(i).unwrap()),
                    "session_count": i,
                });
                if i % 5 == 0 {
                    task["ticket_url"] = json!(format!("https://t.example/{i}"));
                }
                task
            })
            .collect()
    }

    #[test]
    fn a_fold_tells_how_much_the_list_changed_until_one_row_is_left() {
        let mut list = tasks();
        while list.len() > 1 {
            let before = Value::Array(list.clone()).to_string().len();
            let change = fold_into_other(&mut list);
            let after = Value::Array(list.clone()).to_string().len();
            assert_eq!(
                isize::try_from(after).unwrap() - isize::try_from(before).unwrap(),
                change,
                "with {} rows left",
                list.len()
            );
        }
    }

    #[test]
    fn folding_tasks_by_their_length_leaves_what_folding_them_one_at_a_time_does() {
        let item = json!({"kind": "numbers", "answer": {"tasks": tasks(), "total": 1}});
        let full = item.to_string().len();
        for max in (0..=full + 1).step_by(41).chain([full - 1, full]) {
            let mut expected = item.clone();
            while expected.to_string().len() > max {
                let list = expected["answer"]["tasks"].as_array_mut().unwrap();
                if list.len() <= 1 {
                    break;
                }
                fold_into_other(list);
            }
            let mut got = item.clone();
            if full > max {
                fold_tasks_over(got["answer"]["tasks"].as_array_mut().unwrap(), full - max);
            }
            assert_eq!(got, expected, "for at most {max} bytes");
        }
    }

    #[test]
    fn dropping_groups_by_their_length_leaves_what_dropping_them_one_at_a_time_does() {
        let item = json!({"kind": "numbers", "answer": {"groups": groups(), "total": 1}});
        let full = item.to_string().len();
        for max in (0..=full + 1).step_by(37).chain([full - 1, full]) {
            let mut expected = item.clone();
            one_at_a_time(&mut expected, max);
            let mut got = item.clone();
            if full > max
                && let Some(list) = got["answer"]["groups"].as_array_mut()
            {
                drop_groups_over(list, full - max);
            }
            assert_eq!(got, expected, "for at most {max} bytes");
        }
    }
}
