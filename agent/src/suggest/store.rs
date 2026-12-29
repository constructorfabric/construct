//! The suggestions of the agent, kept in `suggestions.json` of its data directory.
//!
//! A suggestion holds a quote of what the person's records said, so the file stays on this
//! computer and `memory-erase` removes it (see the impl of [`OwnStore`] on [`Suggester`]).
//! Dismissed and closed suggestions stay in the file, so the same request seen again does not
//! come back. A request the finder reads is kept [held](State::Held), in no list and no count,
//! until the records that follow show the person has moved on; a restart keeps it as it was.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use connectors::SCREEN_TEXT;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::sync::lock;

const FILE: &str = "suggestions.json";
/// The extension a file that does not parse is renamed to.
const BROKEN: &str = "broken";
/// The most suggestions kept, whatever their state.
pub const MAX_SUGGESTIONS: usize = 500;
/// The most other places one suggestion remembers it was seen in.
pub const MAX_ALSO: usize = 5;
/// The most earlier runs one suggestion remembers, so their sessions stay the agent's own.
pub const MAX_EARLIER: usize = 10;
/// The most presses of a phone kept with a suggestion; the oldest go first.
pub const MAX_PRESSES: usize = 16;

/// What a suggestion is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Someone asked the person for something.
    Request,
    /// The person said they would do it, and no later session did.
    Idea,
}

/// Where a suggestion stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// A request the finder read, kept back: it is in no list and no count. The records that
    /// follow settle it: the person answers or does it (it is closed and never shown), or goes on
    /// to other work (it is released, and is open from then on). There is no waiting time: with
    /// nothing else read it stays held. A suggestion the person asked for themselves is never held.
    Held,
    #[default]
    Open,
    /// The person said no. It does not come back.
    Dismissed,
    /// Construct did it with an option (a finished run): it stays listed as done, with the final
    /// message and the skills of its run.
    Closed,
    /// It is not relevant any more: replaced, refused, withdrawn, or done by the person without
    /// Construct. It is in no list, and stays in the file so the same request does not come back.
    Irrelevant,
}

/// The glyphs a title shows while something goes on (a spinner, a dot that says it is working):
/// they change with every look and say nothing of where the person is.
const SPINNERS: &str = "\u{2733}\u{2736}\u{273B}\u{273D}\u{2722}\u{273A}\u{2739}\u{2737}\u{2738}\
    \u{00B7}\u{2022}\u{25CF}\u{25CB}\u{25D0}\u{25D1}\u{25D2}\u{25D3}\u{23FA}";

/// An unread counter in a title: `(3)`, `[12]`, `(99+)`, `(1,234)`, `(2 new)`, and `3 unread`.
static COUNTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[(\[]\s*\d[\d.,]*\s*\+?\s*(?:new|unread|messages?|notifications?)?\s*[)\]]|\b\d[\d.,]*\+?\s+(?:new|unread|messages?|notifications?)\b",
    )
    .unwrap_or_else(|_| unreachable!("the pattern is a constant"))
});

/// `text` as a place: the counters and the spinners a title shows are taken out and the white
/// space is one space, so that the same window with another unread count is the same place.
#[must_use]
pub fn plain_place(text: &str) -> String {
    let counted = COUNTER.replace_all(text, " ");
    counted
        .chars()
        .map(|c| {
            if SPINNERS.contains(c) || ('\u{2800}'..='\u{28FF}').contains(&c) {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// What tells a place: the source and, for the text of a window, its place with no counter or
/// spinner in it. Two places with the same key are the same place.
#[must_use]
pub fn place_key(source: &str, session: &str) -> (String, String) {
    let session = if source == SCREEN_TEXT {
        plain_place(session)
    } else {
        session.to_owned()
    };
    (source.to_owned(), session)
}

/// What can be done about a suggestion.
pub const DO_IT: &str = "do_it";
pub const CREATE_TASK: &str = "create_task";
pub const ADD_ITEM: &str = "add_item";
pub const DISMISS: &str = "dismiss";
/// Goes on with the task a suggestion has: only a suggestion that has a task offers it.
pub const IMPLEMENT: &str = "implement";
/// The run of what the person typed for a suggestion that offers nothing to run. It is no option of
/// any suggestion and has no label: the answerer cannot name it, and the run records it.
pub const INSTRUCT: &str = "instruct";
/// The option of a Log my time suggestion: put the time the Time tracker holds in the person's own
/// tracker. The host makes the suggestion, so it is not among the names the finder may give
/// ([`label_of`] does not know it).
pub const LOG_TIME: &str = "log_time";
/// The other option of a Log my time suggestion, offered only when an earlier run for its period
/// may have added time that no report says: the person has looked in the tracker, and the run
/// goes on from what the runs reported, as it would if none of them had been unclear.
pub const LOG_CHECKED: &str = "log_checked";
/// What the `source` of a Log my time suggestion is: it is made from the Time tracker's numbers,
/// not found in a record, so it has no session and no quote.
pub const TIME_TRACKER: &str = "time-tracker";

/// The label the person sees for an option, or `None` for a name that is no option.
#[must_use]
pub fn label_of(id: &str) -> Option<&'static str> {
    Some(match id {
        DO_IT => "Do it",
        CREATE_TASK => "Create a task in the tracker",
        ADD_ITEM => "Add as my item",
        IMPLEMENT => "Implement it",
        DISMISS => "Dismiss",
        _ => return None,
    })
}

/// One option of a suggestion, with one line of what it does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub does: String,
}

/// The task of a tracker that a suggestion is about: one a run made, or one seen in the tracker's
/// page or a window. Its id is what makes two sightings one thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// The id as the tracker names it (`PRJ-1`, `#12`).
    pub id: String,
    /// The task's page, an `http(s)` link; empty when it is not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
}

impl Task {
    /// Whether `other` is the same task: the same id (case aside), and no other page. Two pages
    /// are the same when only their query and fragment differ; a bare number (`#12`) is the same
    /// only on the same page, since every repository has one.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        if !self.id.eq_ignore_ascii_case(&other.id) {
            return false;
        }
        if self.link.is_empty() || other.link.is_empty() {
            return true;
        }
        let (mine, theirs) = (page_of(&self.link), page_of(&other.link));
        mine == theirs || (!self.id.starts_with('#') && host_of(&mine) == host_of(&theirs))
    }
}

/// The link in lower case without its scheme, query, fragment and trailing slash.
fn page_of(link: &str) -> String {
    let link = link.trim();
    let rest = link.split_once("://").map_or(link, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    rest.trim_end_matches('/').to_lowercase()
}

fn host_of(page: &str) -> &str {
    page.split('/').next().unwrap_or(page)
}

/// One thing Construct knows about the work of a suggestion. The kinds are not a fixed set:
/// `project`, `person`, `repository`, `activity`, whatever the record or the profile shows. A
/// suggestion has only the facts that are known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub kind: String,
    pub name: String,
    /// Where the thing is, an `http(s)` link; empty when it is not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
}

/// Another place the same request was seen in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub source: String,
    pub session: String,
    pub time: String,
}

/// The time of one ticket on one day that a run reported as added in the person's tracker: only
/// what the tracker's own tool said it added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Logged {
    pub ticket: String,
    /// The day, `2026-12-08`.
    pub day: String,
    pub minutes: u32,
}

/// What a Log my time suggestion is about: the moment its period starts, where the next one
/// starts, and what its runs reported as logged. The time itself is not kept here: a run counts it
/// from the Time tracker when it starts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeLog {
    /// Where the period starts (RFC 3339, in the person's zone), frozen when the suggestion is made.
    pub since: String,
    /// The moment the last run counted the time up to; empty until a run starts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub until: String,
    /// Where the next suggestion starts, once this one is settled: the moment a run counted up to
    /// when it put everything in the tracker, or the moment the person dismissed it. Empty until
    /// then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub next: String,
    /// What the last report said of the work: `all`, `partly`, `nothing`, or `unknown` when what
    /// the run did is not known: a tool was called and the report did not say how it went, or
    /// the run was cut off after one. `unknown` stays until a report says `all`. Empty until a
    /// run reports.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outcome: String,
    /// What the runs and replies on this suggestion added in the tracker, by ticket and day. The
    /// next suggestion for the same period does not log it again, whatever the tracker offers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logged: Vec<Logged>,
    /// What the last run was given to log and has not reported as added yet, by ticket and day:
    /// the most the run and its replies may add. A report is kept only as far as this goes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<Logged>,
    /// What a run started now would be asked to add, by ticket and day: the time of the period
    /// less what its reports listed, as of the last look. The card shows it, so that the person
    /// sees what a press adds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Logged>,
    /// Whether what the runs of the period added is not known (see the outcome `unknown`): the
    /// card then says that some of it may be in the tracker, and offers the second option.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
}

/// What a run or a reply of Log my time came back with, for [`Suggestions::time_reported`].
#[derive(Clone, Copy, Debug)]
pub struct TimeReport<'a> {
    /// The word of the closing line: `all`, `partly`, `nothing` or `unknown`; `None` when the
    /// report has no readable closing line.
    pub says: Option<&'a str>,
    /// The `Logged item:` lines of the closing block.
    pub items: &'a [Logged],
    /// Whether the agent called a tool in this run or reply (the search for tools does not
    /// count): without one, nothing can have been added.
    pub called: bool,
    /// Whether the run or the reply failed or was cut off.
    pub cut: bool,
    /// Whether it is a reply to a finished run.
    pub reply: bool,
}

/// A ticket as it is compared: without the punctuation around it, in capitals.
fn same_ticket(a: &str, b: &str) -> bool {
    let norm = |t: &str| {
        t.trim_matches(|c: char| !c.is_alphanumeric())
            .to_uppercase()
    };
    norm(a) == norm(b)
}

/// Adds `minutes` to what `ledger` holds of a ticket and day.
fn put_logged(ledger: &mut Vec<Logged>, ticket: &str, day: &str, minutes: u32) {
    match ledger
        .iter_mut()
        .find(|l| l.ticket == ticket && l.day == day)
    {
        Some(have) => have.minutes = have.minutes.saturating_add(minutes),
        None => ledger.push(Logged {
            ticket: ticket.to_owned(),
            day: day.to_owned(),
            minutes,
        }),
    }
}

/// Keeps the items of a report that the plan allows: those for a planned ticket and day, added up
/// as far as the minutes planned for it go, so two lines of 20 minutes for 40 planned are 40. A
/// line that says what another did again is not told from a second work item, so it counts as
/// one: past the plan it is more than was asked. Returns whether anything else was in the
/// report (an item that was not planned, or more than was planned): the run did something that
/// it was not told to, and what it did is not known.
fn keep_planned(log: &mut TimeLog, items: &[Logged]) -> bool {
    let mut odd = false;
    for item in items {
        let Some(at) = log
            .plan
            .iter()
            .position(|p| p.day == item.day && same_ticket(&p.ticket, &item.ticket))
        else {
            odd = true;
            continue;
        };
        let (ticket, left) = (log.plan[at].ticket.clone(), log.plan[at].minutes);
        let give = item.minutes.min(left);
        odd |= give < item.minutes;
        log.plan[at].minutes -= give;
        if give > 0 {
            put_logged(&mut log.logged, &ticket, &item.day, give);
        }
    }
    odd
}

/// A thing of the person's profile a suggestion is about, by its id there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The node's id in the profile (its fact id).
    pub id: String,
    /// The node's kind: `person`, `project`, `product`, `ticket` or `commitment`.
    pub kind: String,
    /// The node's name when it was linked.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub kind: Kind,
    /// Who asked; "you" for an idea.
    pub from: String,
    pub what: String,
    /// One line of what Construct would do.
    pub line: String,
    /// Where it was first seen: the source, the session and when, with a quote.
    pub source: String,
    pub session: String,
    pub time: String,
    pub quote: String,
    #[serde(default)]
    pub also: Vec<Seen>,
    pub choices: Vec<Choice>,
    /// The things of the profile it is about; each is a node that was in the profile when the
    /// suggestion was found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// What else Construct knows about the work: an open set, empty when it knows nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Fact>,
    /// The task of the tracker this is about, once there is one: a run made it, or it was seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    /// The time a Log my time suggestion logs: set by the host only, never found in the records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_log: Option<TimeLog>,
    #[serde(default)]
    pub state: State,
    /// The last run of an option on this suggestion, if one was started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
    /// The runs before the last one, oldest first. Their sessions are the agent's own too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<Run>,
    /// The ids of the last presses of a phone that started or went on with a run here, or added
    /// it as the person's item: a press that comes again, as its answer was lost, is not done again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presses: Vec<String>,
}

/// How a run of an option stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    Done,
    /// It failed or was stopped; `message` says which, in one line. The option can be chosen again.
    Failed,
}

/// A run of the person's coding agent for one option of a suggestion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The option that was chosen.
    pub option: String,
    /// The agent's source name, as the record store knows its sessions.
    pub tool: String,
    /// The agent's session; a reply resumes it.
    pub session: String,
    /// The folder the agent works in; a reply resumes the session there.
    pub folder: String,
    pub status: RunStatus,
    /// The agent's final message while `Done` (a reply replaces it); one line of why while `Failed`.
    pub message: String,
    /// The skills the run used, by name; empty when it used none. A reply adds its own.
    #[serde(default)]
    pub skills: Vec<String>,
    /// Whether the agent started and its session exists: a finished run did, a failed one may not
    /// have (Claude Code was not there, the folder was gone). Only a session that began can be
    /// replied to or continued after a failure.
    #[serde(default)]
    pub began: bool,
    /// Why the last reply to a finished run failed, in one line: the run is `Done` with its
    /// earlier message, so nothing else says it. Empty when the last reply did not fail.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply_failed: String,
}

impl Run {
    /// Whether a reply can go to this run: it is finished, or it failed after its session began.
    #[must_use]
    pub fn takes_reply(&self) -> bool {
        self.status == RunStatus::Done || (self.status == RunStatus::Failed && self.began)
    }
}

impl Suggestion {
    /// Whether a phone's press with this id was done on it.
    #[must_use]
    pub fn took(&self, press: &str) -> bool {
        self.presses.iter().any(|p| p == press)
    }

    /// Keeps the id of a phone's press that is being done.
    fn take_press(&mut self, press: Option<&str>) {
        let Some(press) = press else { return };
        self.presses.push(press.to_owned());
        let extra = self.presses.len().saturating_sub(MAX_PRESSES);
        self.presses.drain(..extra);
    }

    /// Whether an option of Construct did the work: its last run is finished.
    fn done_by_run(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|r| r.status == RunStatus::Done)
    }

    /// Whether a run of an option is going on it now.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|r| r.status == RunStatus::Running)
    }

    /// The state that closing this suggestion leaves it in: done when a run finished, else out of
    /// sight.
    fn closed_state(&self) -> State {
        if self.done_by_run() {
            State::Closed
        } else {
            State::Irrelevant
        }
    }

    /// Whether a list of the page shows it: an open suggestion, or one Construct did.
    #[must_use]
    pub fn is_listed(&self) -> bool {
        matches!(self.state, State::Open | State::Closed)
    }
}

/// What [`Suggestions::begin_run`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Begin {
    Started,
    /// A run is going on this suggestion.
    Busy,
    /// The last run of this suggestion is finished: it is replied to, not started again.
    Finished,
    /// No open suggestion has this id.
    Missing,
}

/// What [`Suggestions::put`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Put {
    Added,
    /// The suggestion was known already (in any state).
    Known,
    /// The person's data was erased since the pass began: nothing is kept.
    Erased,
    /// The file is full.
    Full,
}

#[derive(Default)]
struct Inner {
    list: Vec<Suggestion>,
    /// Counts the erasures, so a pass that began before one keeps nothing.
    epoch: u64,
}

/// The suggestions of this computer, kept in a file.
#[derive(Clone, Default)]
pub struct Suggestions {
    path: Option<PathBuf>,
    inner: Arc<Mutex<Inner>>,
}

impl Suggestions {
    /// The suggestions kept under `data_dir`; none when the file is not there or unreadable.
    #[must_use]
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE);
        let list = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // A file that does not parse is kept aside, not overwritten by the next write: it
                // holds the ids of the dismissed suggestions. `erase` removes it too.
                let _ = fs::rename(&path, path.with_extension(BROKEN));
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        // A run cannot outlive the process that went with it.
        let mut list: Vec<Suggestion> = list;
        for s in &mut list {
            let closed = s.state == State::Closed;
            // A run of Log my time that went with the process may have added time in the tracker
            // before it did: what it did is not known.
            if let Some(log) = s.time_log.as_mut()
                && s.run
                    .as_ref()
                    .is_some_and(|r| r.status == RunStatus::Running)
            {
                "unknown".clone_into(&mut log.outcome);
            }
            for run in s.run.iter_mut().filter(|r| r.status == RunStatus::Running) {
                if closed {
                    // Only a reply runs on a closed suggestion, and it keeps the earlier message
                    // until the new one comes: the card is as it was, done.
                    run.status = RunStatus::Done;
                } else {
                    run.status = RunStatus::Failed;
                    "Interrupted".clone_into(&mut run.message);
                    // It was started by the process that is gone: its session is there to go on with.
                    run.began = true;
                }
            }
        }
        // A file from before the state existed: closed meant done by anyone. Only one with a
        // finished run, or one kept in Memory as a commitment, was done by Construct; the others
        // are out of sight.
        for s in list.iter_mut().filter(|s| s.state == State::Closed) {
            if !s.links.iter().any(|l| l.kind == "commitment") {
                s.state = s.closed_state();
            }
        }
        // A suggestion closed while its run was going (a verdict of the finder did it, before
        // such a verdict left a running suggestion alone) was left out of sight, though the run
        // went on and finished: the run did the work, so it is listed as done. This is after a run
        // left going is failed, so a run that was cut short does not bring one back, and only
        // `Irrelevant` is touched: a dismissed suggestion stays dismissed, and one that never
        // had a finished run stays out of sight.
        for s in list
            .iter_mut()
            .filter(|s| s.state == State::Irrelevant && s.done_by_run())
        {
            s.state = State::Closed;
        }
        Self {
            path: Some(path),
            inner: Arc::new(Mutex::new(Inner { list, epoch: 0 })),
        }
    }

    /// The suggestion `id`, in any state.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Suggestion> {
        lock(&self.inner).list.iter().find(|s| s.id == id).cloned()
    }

    /// Whether the press of a phone with this id was done on the suggestion `id`.
    #[must_use]
    pub fn took_press(&self, id: &str, press: &str) -> bool {
        lock(&self.inner)
            .list
            .iter()
            .any(|s| s.id == id && s.took(press))
    }

    /// All suggestions, any state, oldest first.
    #[must_use]
    pub fn all(&self) -> Vec<Suggestion> {
        lock(&self.inner).list.clone()
    }

    /// The open suggestions, newest first.
    #[must_use]
    pub fn open_ones(&self) -> Vec<Suggestion> {
        let mut open: Vec<Suggestion> = lock(&self.inner)
            .list
            .iter()
            .filter(|s| s.state == State::Open)
            .cloned()
            .collect();
        open.reverse();
        open
    }

    /// The requests held back, oldest first. They are in no list the person sees.
    #[must_use]
    pub fn held_ones(&self) -> Vec<Suggestion> {
        lock(&self.inner)
            .list
            .iter()
            .filter(|s| s.state == State::Held)
            .cloned()
            .collect()
    }

    /// The suggestions the page lists, newest first: the open ones and the ones Construct did.
    #[must_use]
    pub fn listed(&self) -> Vec<Suggestion> {
        let mut listed: Vec<Suggestion> = lock(&self.inner)
            .list
            .iter()
            .filter(|s| s.is_listed())
            .cloned()
            .collect();
        listed.reverse();
        listed
    }

    /// The number of erasures so far; a pass notes it before it asks.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        lock(&self.inner).epoch
    }

    /// Adds `suggestion` when none with its id is kept, in the state it has: the finder gives a
    /// request [`State::Held`]; one the person asked for themselves is given [`State::Open`] and is
    /// a suggestion at once. `epoch` is what [`Self::epoch`] said when the pass began.
    ///
    /// # Errors
    /// When the file cannot be written; nothing is then changed.
    pub fn put(&self, epoch: u64, suggestion: Suggestion) -> io::Result<Put> {
        let mut inner = lock(&self.inner);
        if inner.epoch != epoch {
            return Ok(Put::Erased);
        }
        if inner.list.iter().any(|s| s.id == suggestion.id) {
            return Ok(Put::Known);
        }
        if inner.list.len() >= MAX_SUGGESTIONS {
            return Ok(Put::Full);
        }
        let mut next = inner.list.clone();
        next.push(suggestion);
        self.write(&next)?;
        inner.list = next;
        Ok(Put::Added)
    }

    /// Notes that the open or held suggestion `id` was seen again in another place.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn seen_again(&self, epoch: u64, id: &str, seen: Seen) -> io::Result<()> {
        self.change(epoch, id, |s| {
            let key = place_key(&seen.source, &seen.session);
            let here = place_key(&s.source, &s.session) == key;
            let known = s
                .also
                .iter()
                .any(|a| place_key(&a.source, &a.session) == key);
            if matches!(s.state, State::Open | State::Held)
                && !here
                && !known
                && s.also.len() < MAX_ALSO
            {
                s.also.push(seen);
                true
            } else {
                false
            }
        })
        .map(|_| ())
    }

    /// Overwrites the open or held suggestion `id` in place with what a later record says it asks
    /// now: its text, the line of what would be done, the quote and the record it came from. Its
    /// options, links and run stay. Returns whether anything changed.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn rewrite(&self, epoch: u64, id: &str, with: Suggestion) -> io::Result<bool> {
        self.change(epoch, id, |s| {
            if !matches!(s.state, State::Open | State::Held) || s.run.is_some() {
                return false;
            }
            let same = s.what == with.what && s.line == with.line;
            if same {
                return false;
            }
            // The place it was first seen in stays among the places it was seen in: a record from
            // there is still no sign that the person left.
            let old = Seen {
                source: std::mem::take(&mut s.source),
                session: std::mem::take(&mut s.session),
                time: std::mem::take(&mut s.time),
            };
            let key = place_key(&with.source, &with.session);
            if place_key(&old.source, &old.session) != key
                && !s.also.iter().any(|a| {
                    place_key(&a.source, &a.session) == place_key(&old.source, &old.session)
                })
            {
                if s.also.len() >= MAX_ALSO {
                    s.also.remove(0);
                }
                s.also.push(old);
            }
            s.also.retain(|a| place_key(&a.source, &a.session) != key);
            s.what = with.what;
            s.line = with.line;
            s.quote = with.quote;
            s.source = with.source;
            s.session = with.session;
            s.time = with.time;
            if s.kind == Kind::Request && !with.from.is_empty() && with.from != "someone" {
                s.from = with.from;
            }
            true
        })
    }

    /// Moves an open suggestion to `state`, as the person's own Close or Dismiss does, run or no
    /// run: the caller stops the run that is going. A dismissed or closed one stays as it is.
    ///
    /// Returns the suggestion after the change, `None` when no open one has this id.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn settle(&self, id: &str, state: State) -> io::Result<Option<Suggestion>> {
        self.settle_when(id, state, |_| true)
    }

    /// Like [`Self::settle`], for what is not the person's own doing (a verdict of the finder): an
    /// open suggestion with a run going on it is left as it is, open and in progress. When the run
    /// ends it is listed as done (or open again, when the run failed), and a later verdict closes
    /// it as the run left it.
    ///
    /// Returns the suggestion after the change, `None` when no open one without a run going has
    /// this id.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn settle_idle(&self, id: &str, state: State) -> io::Result<Option<Suggestion>> {
        self.settle_when(id, state, |s| !s.is_running())
    }

    fn settle_when(
        &self,
        id: &str,
        state: State,
        allowed: impl FnOnce(&Suggestion) -> bool,
    ) -> io::Result<Option<Suggestion>> {
        let epoch = self.epoch();
        let mut done = None;
        let changed = self.change(epoch, id, |s| {
            if s.state != State::Open || !allowed(s) {
                return false;
            }
            s.state = if state == State::Closed {
                s.closed_state()
            } else {
                state
            };
            done = Some(s.clone());
            true
        })?;
        Ok(if changed { done } else { None })
    }

    /// Releases the held request `id`: it is open from then on, and in the lists. Returns whether
    /// one was held.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn release(&self, epoch: u64, id: &str) -> io::Result<bool> {
        self.change(epoch, id, |s| {
            if s.state != State::Held {
                return false;
            }
            s.state = State::Open;
            true
        })
    }

    /// Dismisses the held request `id`, which was never shown: it stays in the file, so the same
    /// request does not come back. Returns whether one was held.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn dismiss_held(&self, epoch: u64, id: &str) -> io::Result<bool> {
        self.change(epoch, id, |s| {
            if s.state != State::Held {
                return false;
            }
            s.state = State::Dismissed;
            true
        })
    }

    /// Closes the held request `id` before it was ever shown: the person answered or did it, or it
    /// is not relevant any more. It is in no list, and stays in the file so the same request does
    /// not come back. Returns whether one was held.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn close_held(&self, epoch: u64, id: &str) -> io::Result<bool> {
        self.change(epoch, id, |s| {
            if s.state != State::Held {
                return false;
            }
            s.state = State::Irrelevant;
            true
        })
    }

    /// Closes the open suggestion `id` as kept in the profile, with `links` (the things as the
    /// profile has them, and the commitment) as its links. `presses` are the phones' presses that
    /// asked for it. Returns the suggestion after the change, `None` when no open one has this id.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn keep_item(
        &self,
        epoch: u64,
        id: &str,
        links: &[Link],
        presses: &[String],
    ) -> io::Result<Option<Suggestion>> {
        self.change(epoch, id, |s| {
            if s.state != State::Open {
                return false;
            }
            for press in presses {
                s.take_press(Some(press));
            }
            // Kept in Memory by Construct: it stays listed as done, with its commitment.
            s.state = State::Closed;
            s.links = links.to_vec();
            true
        })?;
        Ok(lock(&self.inner)
            .list
            .iter()
            .find(|s| s.id == id && s.state == State::Closed)
            .cloned())
    }

    /// Notes that a run of `option` begins on the open suggestion `id`. A suggestion with no run, or
    /// with a failed one, can start one; a running or finished one cannot (a finished one is
    /// replied to, see [`Self::resume_run`]), except that Implement it follows a finished run of
    /// another option once the suggestion has a task. The run it replaces is kept among the
    /// earlier ones. `press` is the id of the phone's press that asked for it, kept in the same
    /// write: either both are kept or none.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn begin_run(&self, id: &str, run: Run, press: Option<&str>) -> io::Result<Begin> {
        let epoch = self.epoch();
        let mut refused = None;
        let changed = self.change(epoch, id, |s| {
            if s.state != State::Open {
                return false;
            }
            if let Some(last) = &s.run {
                let goes_on = run.option == IMPLEMENT
                    && last.option != IMPLEMENT
                    && last.status == RunStatus::Done
                    && s.task.is_some();
                if last.status != RunStatus::Failed && !goes_on {
                    refused = Some(last.status);
                    return false;
                }
            }
            if let Some(last) = s.run.take() {
                s.earlier.push(last);
                let extra = s.earlier.len().saturating_sub(MAX_EARLIER);
                s.earlier.drain(..extra);
            }
            s.run = Some(run);
            s.take_press(press);
            true
        })?;
        Ok(if changed {
            Begin::Started
        } else {
            match refused {
                Some(RunStatus::Done) => Begin::Finished,
                Some(_) => Begin::Busy,
                None => Begin::Missing,
            }
        })
    }

    /// Notes that a reply goes to the last run of the suggestion `id`: it is running again. A
    /// finished run takes a reply, and so does a failed one whose session began (it was stopped
    /// or interrupted, and goes on where it was). The suggestion is open, or closed with a
    /// finished run (it stays closed while the reply runs, and after it). Returns that run as it
    /// was before, so the caller knows what to restore when the reply fails; `None` when the
    /// suggestion has no run to reply to. `press` is kept as [`Self::begin_run`] keeps it.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn resume_run(
        &self,
        id: &str,
        press: Option<&str>,
        allowed: impl Fn(&Run) -> bool,
    ) -> io::Result<Option<Run>> {
        let epoch = self.epoch();
        let mut found = None;
        self.change(epoch, id, |s| {
            if !matches!(s.state, State::Open | State::Closed) {
                return false;
            }
            let closed = s.state == State::Closed;
            match s.run.as_mut() {
                Some(r)
                    if r.takes_reply()
                        && (!closed || r.status == RunStatus::Done)
                        && allowed(r) =>
                {
                    found = Some(r.clone());
                    r.status = RunStatus::Running;
                    r.reply_failed.clear();
                }
                _ => return false,
            }
            s.take_press(press);
            true
        })?;
        Ok(found)
    }

    /// Notes why the reply to the finished run of `id` failed. The next reply clears it.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn reply_failed(&self, id: &str, reason: &str) -> io::Result<()> {
        let epoch = self.epoch();
        self.change(epoch, id, |s| {
            let Some(r) = s.run.as_mut().filter(|r| r.status == RunStatus::Done) else {
                return false;
            };
            reason.clone_into(&mut r.reply_failed);
            true
        })
        .map(|_| ())
    }

    /// Ends the running run of `id` with `status`, `message` and the `skills` it used; `began` is
    /// whether the agent started. A `task` the run named is kept on the suggestion when it has none. The run ends in memory even when the file cannot be
    /// written, so the suggestion is never left `Running` for good; the write error is returned.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn end_run(
        &self,
        id: &str,
        status: RunStatus,
        message: &str,
        skills: &[String],
        task: Option<&Task>,
        began: bool,
    ) -> io::Result<()> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| {
            let Some(r) = s.run.as_mut().filter(|r| r.status == RunStatus::Running) else {
                return false;
            };
            r.status = status;
            r.began |= began || status == RunStatus::Done;
            message.clone_into(&mut r.message);
            for skill in skills {
                if !r.skills.contains(skill) {
                    r.skills.push(skill.clone());
                }
            }
            if let Some(task) = task {
                take_task(s, task);
            }
            true
        })
        .map(|_| ())
    }

    /// Notes the moment a run of the Log my time suggestion `id` counted the time up to, and what
    /// it was given to log. What an earlier run of it reported is not what this one will:
    /// `unknown` stays, as nothing this run says can make it known, and the rest is empty until
    /// the run reports. Returns whether it is one.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn time_counted(&self, id: &str, until: &str, plan: &[Logged]) -> io::Result<bool> {
        let epoch = self.epoch();
        self.change(epoch, id, |s| {
            // A run before this one that began and has no outcome (the agent went down before it
            // was kept) may have added time: that stays, like any other doubt.
            let unreported = s.earlier.last().is_some_and(|r| r.began);
            match s.time_log.as_mut() {
                Some(log) => {
                    until.clone_into(&mut log.until);
                    log.plan = plan.to_vec();
                    if log.outcome.is_empty() && unreported {
                        "unknown".clone_into(&mut log.outcome);
                    }
                    if log.outcome != "unknown" {
                        log.outcome.clear();
                    }
                    true
                }
                None => false,
            }
        })
    }

    /// Notes that the person looked in the tracker: every Log my time suggestion of the period
    /// that starts at `since` whose run may have added time that no report says is `checked`
    /// now, so that the next runs add the time that the reports did not. Time that is in the
    /// tracker already and in no report is added again: the person said they looked.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn time_checked(&self, since: chrono::DateTime<chrono::FixedOffset>) -> io::Result<()> {
        let epoch = self.epoch();
        for card in self.time_chain(since) {
            self.change_with(epoch, &card.id, true, |s| {
                let ran = s.run.as_ref().is_some_and(|r| match r.status {
                    RunStatus::Done => true,
                    RunStatus::Failed => r.began,
                    RunStatus::Running => false,
                });
                let Some(log) = s.time_log.as_mut() else {
                    return false;
                };
                let was = std::mem::take(&mut log.unsure);
                if log.outcome == "unknown" || (log.outcome.is_empty() && ran) {
                    "checked".clone_into(&mut log.outcome);
                    true
                } else {
                    was
                }
            })?;
        }
        Ok(())
    }

    /// Adds `choice` to the options of the suggestion `id`, before Dismiss, when it has none of
    /// that name, and `note` to its line. Returns whether it was added.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn offer(&self, id: &str, choice: &Choice, note: &str) -> io::Result<bool> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| {
            if s.choices.iter().any(|c| c.id == choice.id) {
                return false;
            }
            if !s.line.contains(note) {
                s.line.push_str(note);
            }
            let at = s
                .choices
                .iter()
                .position(|c| c.id == DISMISS)
                .unwrap_or(s.choices.len());
            s.choices.insert(at, choice.clone());
            true
        })
    }

    /// Puts the `new` words in place of the `old` ones (each pair is `(old, new)`) in the open Log
    /// my time suggestion `id`: in its name, its line, and the labels and words of its options. A
    /// suggestion that is done or dismissed keeps the words it was kept with, and so does every
    /// other field of an open one: its date, its plan and the data of its runs. Returns whether
    /// anything changed, so that a second call with the same pairs changes nothing.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn time_reworded(&self, id: &str, words: &[(&str, &str)]) -> io::Result<bool> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| {
            if s.state != State::Open || s.time_log.is_none() {
                return false;
            }
            let mut changed = false;
            let mut reword = |text: &mut String| {
                for &(old, new) in words {
                    if text.contains(old) {
                        *text = text.replace(old, new);
                        changed = true;
                    }
                }
            };
            reword(&mut s.what);
            reword(&mut s.line);
            for choice in &mut s.choices {
                reword(&mut choice.label);
                reword(&mut choice.does);
            }
            changed
        })
    }

    /// Notes that the next Log my time suggestion starts at `at` (RFC 3339), because the person
    /// dismissed this one. A suggestion that says where the next starts already (its run put
    /// everything in the tracker) keeps that: the time after it is not skipped. Returns whether
    /// anything changed.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn time_settled(&self, id: &str, at: &str) -> io::Result<bool> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| {
            let Some(log) = s.time_log.as_mut() else {
                return false;
            };
            if at.is_empty() || !log.next.is_empty() {
                return false;
            }
            at.clone_into(&mut log.next);
            true
        })
    }

    /// Keeps what a run or a reply of the Log my time suggestion `id` came back with: how it
    /// ended, and what it added in the tracker, as far as its plan allows (added to what the
    /// earlier ones added). Returns whether it is one.
    ///
    /// * A run that called no tool added nothing, whatever it says, and its items are dropped:
    ///   the outcome is `nothing` (a reply of this kind leaves the outcome as it was).
    /// * A run that called a tool and was cut off may have added something: `unknown`.
    /// * Otherwise the closing line gives the outcome, but `unknown` when there is none, or the
    ///   block was not as asked, or an item was not planned or was more than planned.
    /// * `unknown` stays through `nothing` and `partly`; only `all` ends it. With `all`, the next
    ///   suggestion starts where the run counted up to.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn time_reported(&self, id: &str, report: &TimeReport<'_>) -> io::Result<bool> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| {
            let Some(log) = s.time_log.as_mut() else {
                return false;
            };
            let word: Option<String> = if !report.called {
                (!report.reply).then(|| "nothing".to_owned())
            } else if report.cut {
                Some("unknown".to_owned())
            } else {
                let odd = keep_planned(log, report.items);
                Some(match report.says {
                    Some(word) if !odd => word.to_owned(),
                    _ => "unknown".to_owned(),
                })
            };
            let Some(word) = word else {
                return false;
            };
            // `all` is believed only when what the run listed covers the whole plan: a line of
            // the list that is in no report is not in the tracker as far as is known.
            let word = if word == "all" && log.plan.iter().any(|p| p.minutes > 0) {
                "partly".to_owned()
            } else {
                word
            };
            if log.outcome != "unknown" || word == "all" {
                word.clone_into(&mut log.outcome);
            }
            if word == "all" && !log.until.is_empty() {
                log.next.clone_from(&log.until);
            }
            log.pending = log.plan.iter().filter(|p| p.minutes > 0).cloned().collect();
            true
        })
    }

    /// Keeps what a run started now would be asked to add, as of the last look at the Time
    /// tracker, on the suggestion `id`, when no run is going on it. Returns whether anything
    /// changed.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn time_pending(&self, id: &str, pending: &[Logged]) -> io::Result<bool> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| {
            if s.is_running() {
                return false;
            }
            let Some(log) = s.time_log.as_mut() else {
                return false;
            };
            if log.pending == pending {
                return false;
            }
            log.pending = pending.to_vec();
            true
        })
    }

    /// Keeps whether what the runs of the period of the suggestion `id` added is not known.
    /// Returns whether anything changed.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn time_unsure(&self, id: &str, unsure: bool) -> io::Result<bool> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| {
            let Some(log) = s.time_log.as_mut() else {
                return false;
            };
            if log.unsure == unsure {
                return false;
            }
            log.unsure = unsure;
            true
        })
    }

    /// The newest Log my time suggestion: the one that says where the next starts. `None` when
    /// none was made.
    #[must_use]
    pub fn time_newest(&self) -> Option<Suggestion> {
        lock(&self.inner)
            .list
            .iter()
            .rev()
            .find(|s| s.time_log.is_some())
            .cloned()
    }

    /// The Log my time suggestions made for the period that starts at `since`: the ones whose
    /// runs may have logged some of it.
    #[must_use]
    pub fn time_chain(&self, since: chrono::DateTime<chrono::FixedOffset>) -> Vec<Suggestion> {
        lock(&self.inner)
            .list
            .iter()
            .filter(|s| Self::time_since_of(s) == Some(since))
            .cloned()
            .collect()
    }

    fn time_since_of(s: &Suggestion) -> Option<chrono::DateTime<chrono::FixedOffset>> {
        let log = s.time_log.as_ref()?;
        chrono::DateTime::parse_from_rfc3339(&log.since).ok()
    }

    /// Forgets the Log my time suggestions that are out of sight or done, but the `keep` newest
    /// of them: one is made for each time the person logs, and the file holds a few hundred. The
    /// newest one, which says where the next starts, and the ones made for its period, which say
    /// what is logged of it, are never forgotten.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn forget_old_time_logs(&self, keep: usize) -> io::Result<()> {
        let mut inner = lock(&self.inner);
        let newest = inner.list.iter().rposition(|s| s.time_log.is_some());
        let period = newest.and_then(|n| Self::time_since_of(&inner.list[n]));
        let settled = |n: usize, s: &Suggestion| {
            s.time_log.is_some()
                && s.state != State::Open
                && Some(n) != newest
                && (period.is_none() || Self::time_since_of(s) != period)
        };
        let surplus = inner
            .list
            .iter()
            .enumerate()
            .filter(|(n, s)| settled(*n, s))
            .count()
            .saturating_sub(keep);
        if surplus == 0 {
            return Ok(());
        }
        let mut gone = surplus;
        let next: Vec<Suggestion> = inner
            .list
            .iter()
            .enumerate()
            .filter(|(n, s)| {
                if gone > 0 && settled(*n, s) {
                    gone -= 1;
                    false
                } else {
                    true
                }
            })
            .map(|(_, s)| s.clone())
            .collect();
        self.write(&next)?;
        inner.list = next;
        Ok(())
    }

    /// Notes that the open or held suggestion `id` is about `task`, when it has none yet: its options then
    /// offer Implement it and not Create a task. Returns whether it was changed.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn set_task(&self, epoch: u64, id: &str, task: &Task) -> io::Result<bool> {
        self.change(epoch, id, |s| {
            matches!(s.state, State::Open | State::Held) && take_task(s, task)
        })
    }

    /// The id of the suggestion, in any state, that is about `task`: the same task is the same
    /// thread.
    #[must_use]
    pub fn by_task(&self, task: &Task) -> Option<String> {
        lock(&self.inner)
            .list
            .iter()
            .find(|s| s.task.as_ref().is_some_and(|t| t.is_same(task)))
            .map(|s| s.id.clone())
    }

    fn change(
        &self,
        epoch: u64,
        id: &str,
        edit: impl FnOnce(&mut Suggestion) -> bool,
    ) -> io::Result<bool> {
        self.change_with(epoch, id, false, edit)
    }

    /// `keep` keeps the change in memory when the file cannot be written.
    fn change_with(
        &self,
        epoch: u64,
        id: &str,
        keep: bool,
        edit: impl FnOnce(&mut Suggestion) -> bool,
    ) -> io::Result<bool> {
        let mut inner = lock(&self.inner);
        if inner.epoch != epoch {
            return Ok(false);
        }
        let mut next = inner.list.clone();
        let Some(found) = next.iter_mut().find(|s| s.id == id) else {
            return Ok(false);
        };
        if !edit(found) {
            return Ok(false);
        }
        let written = self.write(&next);
        if written.is_ok() || keep {
            inner.list = next;
        }
        written.map(|()| true)
    }

    /// Removes the files and forgets every suggestion.
    ///
    /// # Errors
    /// When a file cannot be removed.
    pub fn erase(&self) -> io::Result<()> {
        let mut inner = lock(&self.inner);
        inner.epoch += 1;
        inner.list.clear();
        let Some(path) = &self.path else {
            return Ok(());
        };
        // The file, what a failed write left, and what an unreadable file was moved to.
        let mut failed = None;
        for file in [
            path.clone(),
            path.with_extension("tmp"),
            path.with_extension(BROKEN),
        ] {
            match fs::remove_file(&file) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => failed = Some(e),
            }
        }
        failed.map_or(Ok(()), Err)
    }

    fn write(&self, list: &[Suggestion]) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            crate::ipc::create_private_dir(dir)?;
        }
        crate::host::write_private(path, &serde_json::to_vec(list).map_err(io::Error::other)?)
    }
}

/// Gives `s` the `task` it has none of yet, and the options that go with one.
fn take_task(s: &mut Suggestion, task: &Task) -> bool {
    if s.task.is_some() {
        return false;
    }
    s.task = Some(task.clone());
    s.choices = with_task(std::mem::take(&mut s.choices), task);
    true
}

/// The options of a suggestion that has `task`: Create a task is gone, Implement it is there
/// (where Create a task was, else before the last options).
#[must_use]
pub fn with_task(choices: Vec<Choice>, task: &Task) -> Vec<Choice> {
    let mut out = choices;
    let at = out.iter().position(|c| c.id == CREATE_TASK);
    out.retain(|c| c.id != CREATE_TASK);
    if !out.iter().any(|c| c.id == IMPLEMENT) {
        let at = at
            .or_else(|| out.iter().position(|c| c.id == ADD_ITEM || c.id == DISMISS))
            .unwrap_or(out.len());
        out.insert(
            at,
            Choice {
                id: IMPLEMENT.to_owned(),
                label: "Implement it".to_owned(),
                does: format!(
                    "Does the work of the task {}, and for code opens a pull request.",
                    task.id
                ),
            },
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, link: &str) -> Task {
        Task {
            id: id.into(),
            link: link.into(),
        }
    }

    fn suggestion(id: &str, state: State, run: Option<RunStatus>) -> Suggestion {
        Suggestion {
            id: id.into(),
            kind: Kind::Request,
            from: "Anna".into(),
            what: "Fix the export".into(),
            line: "I would fix the export.".into(),
            source: "claude-code".into(),
            session: "s1".into(),
            time: "2026-12-05T09:00:00Z".into(),
            quote: "please fix the export".into(),
            also: Vec::new(),
            choices: Vec::new(),
            links: Vec::new(),
            facts: Vec::new(),
            task: None,
            time_log: None,
            state,
            run: run.map(|status| Run {
                option: DO_IT.into(),
                tool: "claude-code".into(),
                session: "r1".into(),
                folder: "/w".into(),
                status,
                message: String::new(),
                skills: Vec::new(),
                began: false,
                reply_failed: String::new(),
            }),
            earlier: Vec::new(),
            presses: Vec::new(),
        }
    }

    /// A store with the suggestions `list`, in memory.
    fn kept(list: Vec<Suggestion>) -> Suggestions {
        let store = Suggestions::default();
        for s in list {
            assert_eq!(store.put(store.epoch(), s).unwrap(), Put::Added);
        }
        store
    }

    fn state_of(store: &Suggestions, id: &str) -> State {
        store.all().iter().find(|s| s.id == id).unwrap().state
    }

    #[test]
    fn a_verdict_leaves_a_suggestion_with_a_run_going_open() {
        let store = kept(vec![suggestion("a", State::Open, Some(RunStatus::Running))]);
        assert_eq!(store.settle_idle("a", State::Closed).unwrap(), None);
        assert_eq!(state_of(&store, "a"), State::Open);
        assert_eq!(store.open_ones().len(), 1);
        assert!(store.listed()[0].is_running());
    }

    #[test]
    fn once_the_run_has_ended_a_verdict_closes_the_suggestion_as_the_run_left_it() {
        let store = kept(vec![
            suggestion("done", State::Open, Some(RunStatus::Running)),
            suggestion("failed", State::Open, Some(RunStatus::Running)),
        ]);
        for (id, status) in [("done", RunStatus::Done), ("failed", RunStatus::Failed)] {
            store.end_run(id, status, "m", &[], None, false).unwrap();
            // The run ending is no verdict: it is open, with its run finished.
            assert_eq!(state_of(&store, id), State::Open);
        }
        assert!(store.settle_idle("done", State::Closed).unwrap().is_some());
        assert!(
            store
                .settle_idle("failed", State::Closed)
                .unwrap()
                .is_some()
        );
        // The run did the work in one, and nothing in the other.
        assert_eq!(state_of(&store, "done"), State::Closed);
        assert_eq!(state_of(&store, "failed"), State::Irrelevant);
    }

    #[test]
    fn a_verdict_closes_a_suggestion_with_no_run_or_a_failed_one_as_before() {
        let store = kept(vec![
            suggestion("none", State::Open, None),
            suggestion("failed", State::Open, Some(RunStatus::Failed)),
            suggestion("done", State::Open, Some(RunStatus::Done)),
        ]);
        for id in ["none", "failed", "done"] {
            assert!(store.settle_idle(id, State::Closed).unwrap().is_some());
        }
        assert_eq!(state_of(&store, "none"), State::Irrelevant);
        assert_eq!(state_of(&store, "failed"), State::Irrelevant);
        assert_eq!(state_of(&store, "done"), State::Closed);
    }

    #[test]
    fn the_persons_own_close_or_dismiss_settles_a_suggestion_with_a_run_going() {
        let store = kept(vec![
            suggestion("close", State::Open, Some(RunStatus::Running)),
            suggestion("dismiss", State::Open, Some(RunStatus::Running)),
        ]);
        assert!(store.settle("close", State::Closed).unwrap().is_some());
        assert!(store.settle("dismiss", State::Dismissed).unwrap().is_some());
        assert_eq!(state_of(&store, "close"), State::Irrelevant);
        assert_eq!(state_of(&store, "dismiss"), State::Dismissed);
    }

    #[test]
    fn a_suggestion_closed_while_its_run_went_is_listed_as_done_when_the_file_is_read() {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("cb-store-repair-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let list = vec![
            // Closed by a verdict while its run went; the run then finished.
            suggestion("worked", State::Irrelevant, Some(RunStatus::Done)),
            // Dismissed by the person, with a finished run: it stays dismissed.
            suggestion("dismissed", State::Dismissed, Some(RunStatus::Done)),
            // Its run was cut short, or failed, or there was none: nothing was done.
            suggestion("interrupted", State::Irrelevant, Some(RunStatus::Running)),
            suggestion("failed", State::Irrelevant, Some(RunStatus::Failed)),
            suggestion("bare", State::Irrelevant, None),
            // Open and closed ones are as they were.
            suggestion("open", State::Open, Some(RunStatus::Done)),
            suggestion("closed", State::Closed, Some(RunStatus::Done)),
        ];
        fs::write(dir.join(FILE), serde_json::to_vec(&list).unwrap()).unwrap();
        let store = Suggestions::open(&dir);
        let states: Vec<_> = store.all().iter().map(|s| s.state).collect();
        assert_eq!(
            states,
            [
                State::Closed,
                State::Dismissed,
                State::Irrelevant,
                State::Irrelevant,
                State::Irrelevant,
                State::Open,
                State::Closed,
            ]
        );
        // The run left going is failed first, and a failed one never comes back.
        let run = store.all()[2].run.clone().unwrap();
        assert_eq!(run.status, RunStatus::Failed);
        let listed: Vec<_> = store.listed().iter().map(|s| s.id.clone()).collect();
        assert_eq!(listed, ["closed", "open", "worked"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reply_goes_to_a_finished_run_or_a_failed_one_whose_session_began() {
        let store = kept(vec![
            suggestion("done", State::Open, Some(RunStatus::Done)),
            suggestion("began", State::Open, Some(RunStatus::Failed)),
            suggestion("never", State::Open, Some(RunStatus::Failed)),
            suggestion("going", State::Open, Some(RunStatus::Running)),
            suggestion("none", State::Open, None),
            suggestion("gone", State::Dismissed, Some(RunStatus::Done)),
            suggestion("closed", State::Closed, Some(RunStatus::Done)),
            suggestion("closed-failed", State::Closed, Some(RunStatus::Failed)),
            suggestion("closed-none", State::Closed, None),
            suggestion("hidden", State::Irrelevant, Some(RunStatus::Done)),
            suggestion("held", State::Held, Some(RunStatus::Done)),
        ]);
        // A failed run that began is the one a stop or a restart left.
        for id in ["began", "closed-failed"] {
            store
                .change(store.epoch(), id, |s| {
                    s.run.as_mut().unwrap().began = true;
                    true
                })
                .unwrap();
        }
        let status_of = |id: &str| store.get(id).unwrap().run.map(|r| r.status);
        for (id, taken) in [
            ("done", true),
            ("began", true),
            ("never", false),
            ("going", false),
            ("none", false),
            ("gone", false),
            // A closed suggestion takes a reply when its run is done, and stays closed.
            ("closed", true),
            ("closed-failed", false),
            ("closed-none", false),
            ("hidden", false),
            ("held", false),
        ] {
            let before = store.get(id).unwrap().run.map(|r| r.status);
            let found = store.resume_run(id, None, |_| true).unwrap();
            assert_eq!(found.is_some(), taken, "{id}");
            // The run comes back as it was, and is running now.
            assert_eq!(found.map(|r| r.status), before.filter(|_| taken), "{id}");
            if taken {
                assert_eq!(status_of(id), Some(RunStatus::Running), "{id}");
            }
        }
        assert_eq!(state_of(&store, "closed"), State::Closed);
        assert!(store.listed().iter().any(|s| s.id == "closed"));
        // The caller may refuse a run (another agent's).
        let refusing = kept(vec![suggestion("done", State::Open, Some(RunStatus::Done))]);
        assert!(
            refusing
                .resume_run("done", None, |_| false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_run_that_ends_remembers_that_its_session_began() {
        let store = kept(vec![
            suggestion("done", State::Open, Some(RunStatus::Running)),
            suggestion("stopped", State::Open, Some(RunStatus::Running)),
            suggestion("never", State::Open, Some(RunStatus::Running)),
        ]);
        store
            .end_run("done", RunStatus::Done, "m", &[], None, false)
            .unwrap();
        store
            .end_run("stopped", RunStatus::Failed, "Stopped", &[], None, true)
            .unwrap();
        store
            .end_run(
                "never",
                RunStatus::Failed,
                "Claude Code is not installed",
                &[],
                None,
                false,
            )
            .unwrap();
        let began = |id: &str| store.get(id).unwrap().run.unwrap().began;
        assert_eq!(
            (began("done"), began("stopped"), began("never")),
            (true, true, false)
        );
    }

    #[test]
    fn a_run_left_going_by_a_restart_can_be_continued() {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("cb-store-interrupted-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let list = vec![suggestion("going", State::Open, Some(RunStatus::Running))];
        fs::write(dir.join(FILE), serde_json::to_vec(&list).unwrap()).unwrap();
        let store = Suggestions::open(&dir);
        let run = store.get("going").unwrap().run.unwrap();
        assert_eq!(
            (
                run.status,
                run.message.as_str(),
                run.began,
                run.takes_reply()
            ),
            (RunStatus::Failed, "Interrupted", true, true)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reply_left_going_by_a_restart_leaves_a_closed_suggestion_done_with_its_message() {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("cb-store-closed-reply-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut closed = suggestion("closed", State::Closed, Some(RunStatus::Running));
        "The old final message.".clone_into(&mut closed.run.as_mut().unwrap().message);
        let open = suggestion("open", State::Open, Some(RunStatus::Running));
        fs::write(
            dir.join(FILE),
            serde_json::to_vec(&vec![closed, open]).unwrap(),
        )
        .unwrap();
        let store = Suggestions::open(&dir);
        // Only a reply runs on a closed suggestion: it is done, as it was, and still listed.
        let run = store.get("closed").unwrap().run.unwrap();
        assert_eq!(
            (run.status, run.message.as_str()),
            (RunStatus::Done, "The old final message.")
        );
        assert_eq!(state_of(&store, "closed"), State::Closed);
        assert!(store.listed().iter().any(|s| s.id == "closed"));
        // An open suggestion's run is failed, to be continued, as before.
        let run = store.get("open").unwrap().run.unwrap();
        assert_eq!(
            (run.status, run.message.as_str()),
            (RunStatus::Failed, "Interrupted")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_same_id_on_the_same_site_is_the_same_task() {
        let a = task("PRJ-9", "https://tracker.example/issue/PRJ-9");
        // The case of the id, the query, the fragment, the scheme and a slash do not matter.
        assert!(a.is_same(&task(
            "prj-9",
            "http://Tracker.example/issue/PRJ-9/?tab=1#c2"
        )));
        // Another page of the same tracker is the same task: it has the same id.
        assert!(a.is_same(&task("PRJ-9", "https://tracker.example/browse/PRJ-9")));
        // A link not known yet does not make it another.
        assert!(a.is_same(&task("PRJ-9", "")));
        assert!(task("PRJ-9", "").is_same(&a));
        assert!(task("PRJ-9", "").is_same(&task("PRJ-9", "")));
    }

    #[test]
    fn another_id_or_another_site_is_another_task() {
        let a = task("PRJ-9", "https://tracker.example/issue/PRJ-9");
        assert!(!a.is_same(&task("PRJ-10", "https://tracker.example/issue/PRJ-10")));
        assert!(!a.is_same(&task("PRJ-9", "https://other.example/issue/PRJ-9")));
        // A bare number is the same only on the same page: every repository has a #9.
        let issue = task("#9", "https://github.com/acme/atlas/issues/9");
        assert!(issue.is_same(&task("#9", "https://github.com/acme/atlas/issues/9?x=1")));
        assert!(!issue.is_same(&task("#9", "https://github.com/acme/other/issues/9")));
    }

    /// A Log my time suggestion of the period that starts at `since`, with a run that has ended and
    /// a plan of what it may add.
    fn time_card(id: &str, since: &str, plan: &[(&str, &str, u32)]) -> Suggestion {
        let mut card = suggestion(id, State::Open, Some(RunStatus::Done));
        card.source = TIME_TRACKER.into();
        card.time_log = Some(TimeLog {
            since: since.into(),
            until: "2026-12-08T10:00:00+01:00".into(),
            plan: plan
                .iter()
                .map(|(ticket, day, minutes)| Logged {
                    ticket: (*ticket).into(),
                    day: (*day).into(),
                    minutes: *minutes,
                })
                .collect(),
            ..TimeLog::default()
        });
        card
    }

    fn item(ticket: &str, day: &str, minutes: u32) -> Logged {
        Logged {
            ticket: ticket.into(),
            day: day.into(),
            minutes,
        }
    }

    fn report<'a>(says: Option<&'a str>, items: &'a [Logged], called: bool) -> TimeReport<'a> {
        TimeReport {
            says,
            items,
            called,
            cut: false,
            reply: false,
        }
    }

    fn log_of(store: &Suggestions, id: &str) -> TimeLog {
        store.get(id).unwrap().time_log.unwrap()
    }

    const DAY: &str = "2026-12-08";
    const SINCE: &str = "2026-12-08T00:00:00+01:00";

    #[test]
    fn a_run_that_called_no_tool_added_nothing_whatever_it_says() {
        let store = kept(vec![time_card("a", SINCE, &[("PRJ-1", DAY, 40)])]);
        let items = [item("PRJ-1", DAY, 40)];
        store
            .time_reported("a", &report(Some("all"), &items, false))
            .unwrap();
        let log = log_of(&store, "a");
        assert_eq!(log.outcome, "nothing");
        assert!(log.logged.is_empty() && log.next.is_empty());
        // A reply that called none leaves what the run said as it was.
        let mut quiet = report(None, &[], false);
        quiet.reply = true;
        assert!(!store.time_reported("a", &quiet).unwrap());
        assert_eq!(log_of(&store, "a").outcome, "nothing");
    }

    #[test]
    fn only_what_was_planned_is_kept_and_what_was_not_makes_the_report_unknown() {
        let store = kept(vec![time_card(
            "a",
            SINCE,
            &[("PRJ-1", DAY, 40), ("PRJ-2", DAY, 20)],
        )]);
        // More than planned, an unplanned ticket and a planned ticket on another day.
        let items = [
            item("PRJ-1", DAY, 1000),
            item("PRJ-9", DAY, 5),
            item("PRJ-2", "2026-12-07", 20),
        ];
        store
            .time_reported("a", &report(Some("all"), &items, true))
            .unwrap();
        let log = log_of(&store, "a");
        // `all` is not believed; the planned 40 minutes are kept; the date stays.
        assert_eq!(log.outcome, "unknown");
        assert_eq!(log.logged, [item("PRJ-1", DAY, 40)]);
        assert_eq!(log.next, "");
        assert_eq!(
            log.plan,
            [item("PRJ-1", DAY, 0), item("PRJ-2", DAY, 20)],
            "what is added is no longer allowed again"
        );
    }

    #[test]
    fn a_ticket_is_matched_without_punctuation_or_case() {
        let store = kept(vec![time_card("a", SINCE, &[("PRJ-1", DAY, 40)])]);
        let items = [item("`prj-1`,", DAY, 40)];
        store
            .time_reported("a", &report(Some("all"), &items, true))
            .unwrap();
        let log = log_of(&store, "a");
        assert_eq!(log.outcome, "all");
        // It is kept under the ticket as the run was given it.
        assert_eq!(log.logged, [item("PRJ-1", DAY, 40)]);
        assert_eq!(log.next, "2026-12-08T10:00:00+01:00");
    }

    #[test]
    fn two_equal_lines_of_a_ticket_and_day_are_two_work_items_added_up() {
        let store = kept(vec![time_card("a", SINCE, &[("PRJ-1", DAY, 40)])]);
        let items = [item("PRJ-1", DAY, 20), item("PRJ-1", DAY, 20)];
        store
            .time_reported("a", &report(Some("all"), &items, true))
            .unwrap();
        let log = log_of(&store, "a");
        assert_eq!(
            (log.outcome.as_str(), log.next.as_str()),
            ("all", "2026-12-08T10:00:00+01:00")
        );
        assert_eq!(log.logged, [item("PRJ-1", DAY, 40)]);
        // The same line again past the plan is more than was asked: it is not kept, and the
        // report is not believed.
        let store = kept(vec![time_card("b", SINCE, &[("PRJ-1", DAY, 40)])]);
        let items = [item("PRJ-1", DAY, 40), item("PRJ-1", DAY, 40)];
        store
            .time_reported("b", &report(Some("all"), &items, true))
            .unwrap();
        let log = log_of(&store, "b");
        assert_eq!((log.outcome.as_str(), log.next.as_str()), ("unknown", ""));
        assert_eq!(log.logged, [item("PRJ-1", DAY, 40)]);
    }

    #[test]
    fn a_reply_that_lists_the_block_again_is_more_than_was_planned() {
        let store = kept(vec![time_card("a", SINCE, &[("PRJ-1", DAY, 40)])]);
        let items = [item("PRJ-1", DAY, 40)];
        store
            .time_reported("a", &report(Some("partly"), &items, true))
            .unwrap();
        let mut again = report(Some("partly"), &items, true);
        again.reply = true;
        store.time_reported("a", &again).unwrap();
        let log = log_of(&store, "a");
        // What was kept stays as it was; a reply that adds the same again is not believed.
        assert_eq!(log.logged, [item("PRJ-1", DAY, 40)]);
        assert_eq!(log.outcome, "unknown");
    }

    #[test]
    fn all_is_believed_only_when_every_planned_minute_is_listed() {
        let plan = [("PRJ-1", DAY, 40), ("PRJ-2", DAY, 20)];
        let store = kept(vec![time_card("a", SINCE, &plan)]);
        let items = [item("PRJ-1", DAY, 30)];
        store
            .time_reported("a", &report(Some("all"), &items, true))
            .unwrap();
        let log = log_of(&store, "a");
        // The 10 minutes of PRJ-1 and the 20 of PRJ-2 are in no list: `partly`, and the date
        // stays, so that they are offered again.
        assert_eq!((log.outcome.as_str(), log.next.as_str()), ("partly", ""));
        assert_eq!(log.logged, [item("PRJ-1", DAY, 30)]);
        assert_eq!(
            log.pending,
            [item("PRJ-1", DAY, 10), item("PRJ-2", DAY, 20)]
        );
        // A run that lists what it found as well as what it added covers the plan.
        let store = kept(vec![time_card("b", SINCE, &plan)]);
        let found = [item("PRJ-1", DAY, 40), item("PRJ-2", DAY, 20)];
        store
            .time_reported("b", &report(Some("all"), &found, true))
            .unwrap();
        let log = log_of(&store, "b");
        assert_eq!(
            (log.outcome.as_str(), log.next.as_str()),
            ("all", "2026-12-08T10:00:00+01:00")
        );
        assert!(log.pending.is_empty());
        // `all` with no line at all covers nothing.
        let store = kept(vec![time_card("c", SINCE, &plan)]);
        store
            .time_reported("c", &report(Some("all"), &[], true))
            .unwrap();
        assert_eq!(log_of(&store, "c").outcome, "partly");
    }

    #[test]
    fn a_dismissal_does_not_move_the_date_a_run_set() {
        let mut card = time_card("a", SINCE, &[]);
        "2026-12-08T10:00:00+01:00".clone_into(&mut card.time_log.as_mut().unwrap().next);
        let store = kept(vec![card]);
        assert!(
            !store
                .time_settled("a", "2026-12-08T12:30:00+01:00")
                .unwrap()
        );
        assert_eq!(log_of(&store, "a").next, "2026-12-08T10:00:00+01:00");
        // One that has none yet gets it from the dismissal.
        let store = kept(vec![time_card("b", SINCE, &[])]);
        assert!(
            store
                .time_settled("b", "2026-12-08T12:30:00+01:00")
                .unwrap()
        );
        assert_eq!(log_of(&store, "b").next, "2026-12-08T12:30:00+01:00");
    }

    #[test]
    fn a_run_cut_off_after_a_tool_call_is_unknown_and_only_all_ends_it() {
        let store = kept(vec![time_card("a", SINCE, &[("PRJ-1", DAY, 40)])]);
        let cut = TimeReport {
            says: None,
            items: &[],
            called: true,
            cut: true,
            reply: false,
        };
        store.time_reported("a", &cut).unwrap();
        assert_eq!(log_of(&store, "a").outcome, "unknown");
        // A later run starts: what it will say cannot make the earlier one known.
        store
            .time_counted("a", "2026-12-08T11:00:00+01:00", &[item("PRJ-1", DAY, 40)])
            .unwrap();
        assert_eq!(log_of(&store, "a").outcome, "unknown");
        let nothing = [];
        store
            .time_reported("a", &report(Some("nothing"), &nothing, true))
            .unwrap();
        assert_eq!(log_of(&store, "a").outcome, "unknown");
        store
            .time_reported("a", &report(Some("nothing"), &nothing, false))
            .unwrap();
        assert_eq!(log_of(&store, "a").outcome, "unknown");
        let some = [item("PRJ-1", DAY, 40)];
        store
            .time_reported("a", &report(Some("partly"), &some, true))
            .unwrap();
        assert_eq!(log_of(&store, "a").outcome, "unknown");
        // `all` is the run that saw the tracker: the period is known again and the date moves on.
        store
            .time_counted("a", "2026-12-08T12:00:00+01:00", &[item("PRJ-1", DAY, 40)])
            .unwrap();
        let log = log_of(&store, "a");
        assert_eq!(log.outcome, "unknown");
        store
            .time_reported("a", &report(Some("all"), &some, true))
            .unwrap();
        let log = log_of(&store, "a");
        assert_eq!(
            (log.outcome.as_str(), log.next.as_str()),
            ("all", "2026-12-08T12:00:00+01:00")
        );
    }

    #[test]
    fn a_run_before_this_one_that_began_with_no_outcome_is_unknown_when_the_next_starts() {
        let mut card = time_card("a", SINCE, &[]);
        card.run = None;
        card.earlier = vec![Run {
            option: LOG_TIME.into(),
            tool: "claude-code".into(),
            session: "r0".into(),
            folder: "/w".into(),
            status: RunStatus::Failed,
            message: "Stopped".into(),
            skills: Vec::new(),
            began: true,
            reply_failed: String::new(),
        }];
        let store = kept(vec![card]);
        store
            .time_counted("a", "2026-12-08T11:00:00+01:00", &[])
            .unwrap();
        assert_eq!(log_of(&store, "a").outcome, "unknown");
    }

    #[test]
    fn a_log_run_left_going_by_a_restart_is_not_known_to_have_logged_nothing() {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("cb-store-log-restart-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut open = time_card("open", SINCE, &[]);
        open.run.as_mut().unwrap().status = RunStatus::Running;
        "partly".clone_into(&mut open.time_log.as_mut().unwrap().outcome);
        let mut closed = time_card("closed", SINCE, &[]);
        closed.state = State::Closed;
        closed.run.as_mut().unwrap().status = RunStatus::Running;
        "all".clone_into(&mut closed.time_log.as_mut().unwrap().outcome);
        let done = time_card("done", SINCE, &[]);
        fs::write(
            dir.join(FILE),
            serde_json::to_vec(&vec![open, closed, done]).unwrap(),
        )
        .unwrap();
        let store = Suggestions::open(&dir);
        assert_eq!(log_of(&store, "open").outcome, "unknown");
        assert_eq!(log_of(&store, "closed").outcome, "unknown");
        assert_eq!(log_of(&store, "done").outcome, "");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_person_who_checked_clears_the_doubt_of_the_period_and_of_no_other() {
        let mut other = time_card("other", "2026-12-01T00:00:00+01:00", &[]);
        "unknown".clone_into(&mut other.time_log.as_mut().unwrap().outcome);
        other.time_log.as_mut().unwrap().unsure = true;
        let mut cut = time_card("cut", SINCE, &[]);
        "unknown".clone_into(&mut cut.time_log.as_mut().unwrap().outcome);
        cut.time_log.as_mut().unwrap().unsure = true;
        let mut unreported = time_card("unreported", SINCE, &[]);
        unreported.run.as_mut().unwrap().began = true;
        let mut clear = time_card("clear", SINCE, &[]);
        "nothing".clone_into(&mut clear.time_log.as_mut().unwrap().outcome);
        let store = kept(vec![other, cut, unreported, clear]);
        store
            .time_checked(chrono::DateTime::parse_from_rfc3339(SINCE).unwrap())
            .unwrap();
        assert_eq!(log_of(&store, "cut").outcome, "checked");
        assert_eq!(log_of(&store, "unreported").outcome, "checked");
        assert_eq!(log_of(&store, "clear").outcome, "nothing");
        assert_eq!(log_of(&store, "other").outcome, "unknown");
        // The cards of the period are no longer unsure; the card of another period is as it was.
        assert!(!log_of(&store, "cut").unsure);
        assert!(log_of(&store, "other").unsure);
    }

    #[test]
    fn an_option_is_offered_once_before_dismiss() {
        let mut card = time_card("a", SINCE, &[]);
        card.choices = vec![
            Choice {
                id: LOG_TIME.into(),
                label: "Submit it".into(),
                does: "x".into(),
            },
            Choice {
                id: DISMISS.into(),
                label: "Dismiss".into(),
                does: "y".into(),
            },
        ];
        let store = kept(vec![card]);
        let more = Choice {
            id: LOG_CHECKED.into(),
            label: "Checked".into(),
            does: "z".into(),
        };
        assert!(store.offer("a", &more, " Look.").unwrap());
        assert!(!store.offer("a", &more, " Look.").unwrap());
        assert_eq!(store.get("a").unwrap().line.matches("Look.").count(), 1);
        let ids: Vec<String> = store
            .get("a")
            .unwrap()
            .choices
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, [LOG_TIME, LOG_CHECKED, DISMISS]);
    }

    #[test]
    fn an_open_time_card_gets_the_new_words_and_nothing_else_changes() {
        let words = [("Log it", "Submit it"), ("unlogged", "unsubmitted")];
        let old = |id: &str, state: State| {
            let mut card = time_card(id, SINCE, &[("PRJ-1", DAY, 40)]);
            card.state = state;
            card.what = "Log it since 8 Dec".into();
            card.line = "Log it adds the line. The rest stays unlogged.".into();
            card.choices = vec![Choice {
                id: LOG_TIME.into(),
                label: "Log it".into(),
                does: "Skips it: unlogged.".into(),
            }];
            card
        };
        let mut plain = suggestion("plain", State::Open, None);
        "Log it adds the line.".clone_into(&mut plain.line);
        let store = kept(vec![
            old("open", State::Open),
            old("closed", State::Closed),
            old("dismissed", State::Dismissed),
            plain.clone(),
        ]);
        let before = store.get("open").unwrap();
        assert!(store.time_reworded("open", &words).unwrap());
        let after = store.get("open").unwrap();
        assert_eq!(after.what, "Submit it since 8 Dec");
        assert_eq!(
            after.line,
            "Submit it adds the line. The rest stays unsubmitted."
        );
        assert_eq!(after.choices[0].label, "Submit it");
        assert_eq!(after.choices[0].does, "Skips it: unsubmitted.");
        // Only words change: the id of the option, the date, the plan and the run are as they were.
        let words_back = Suggestion {
            what: before.what.clone(),
            line: before.line.clone(),
            choices: before.choices.clone(),
            ..after.clone()
        };
        assert_eq!(words_back, before);
        // A second pass finds nothing to change.
        assert!(!store.time_reworded("open", &words).unwrap());
        assert_eq!(store.get("open").unwrap(), after);
        // A card that is done or dismissed, and one that is no time card, keep their words.
        for id in ["closed", "dismissed", "plain"] {
            let was = store.get(id).unwrap();
            assert!(!store.time_reworded(id, &words).unwrap());
            assert_eq!(store.get(id).unwrap(), was);
        }
    }
}
