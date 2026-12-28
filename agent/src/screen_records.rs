//! Sends what the windows show to the Construct gear as screen text records: of each window, the
//! lines the person has not seen there before, gathered while they stay in it and sent as one
//! record when they leave it or after five minutes. A text is never logged, and a private tab is
//! never gathered.
//!
//! A window is its application, title and address: a window whose title changes is another window,
//! and its first read sends every line again.
//!
//! The store of the window texts tells [`ScreenRecords::observer`] of every read; it only queues
//! the read. A thread of its own gathers, checks the switches and sends.
//!
//! Each record sent is noted in the ledger first ([`SentRecords`]). When the person switches a
//! window off, the host is told to forget the records of the windows the allowed reads no longer
//! cover, and again [`FORGET_AGAIN_AFTER`] later, for a record that was still waiting there.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime};

use connectors::{SCREEN_TEXT, ScreenText};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use toolkit_security::constants::DEFAULT_SUBJECT_ID;
use url::Url;

use crate::chat::Link;
use crate::follow::rfc3339;
use crate::host::{Connection, loopback_agent, no_connection};
use crate::screen::{Clock, SystemClock};
use crate::screen_text::{Observer, ScreenTexts};
use crate::sent_records::{Forgetting, LineKey, SentRecord, SentRecords};
use crate::settings::Settings;
use crate::spend::Spend;
use crate::suggest::OWN_APPLICATION;
use crate::sync::lock;
use crate::vault::checkpoint::Slot;

mod checkpoint;

/// How often the batches are looked at, to send the ones that are due.
pub const CHECK_EVERY: Duration = Duration::from_secs(20);
/// How long a window's lines wait for the person to leave it before they are sent.
pub const WAIT: Duration = Duration::from_mins(5);
/// How long the host may take to answer a record.
const SEND_TIMEOUT: Duration = Duration::from_secs(15);
/// How many windows' last texts are remembered, to find what is new in a read.
const REMEMBERED: usize = 8;
/// How many times a batch is sent when the host answers that it cannot take it yet.
pub const MAX_TRIES: u32 = 5;
/// How long a batch waits for a host that does not listen before it is let go.
pub const GIVE_UP_AFTER: Duration = Duration::from_hours(1);
/// The most bytes of text in one record, so that a busy window or a long page cannot grow one
/// record beyond what a call to the planner takes. A longer line is cut.
pub const MAX_BATCH_BYTES: usize = 60_000;
/// How long after the host forgot a record it is told once more, for a record that was still
/// waiting there to be processed and can store its facts afterwards.
pub const FORGET_AGAIN_AFTER: Duration = Duration::from_mins(10);
/// The most records one call to the host forgets.
pub const MAX_FORGOTTEN: usize = 100;
/// The longest reason code of the gear that is written to the log.
const MAX_REASON: usize = 40;
/// The GTS type of a screen text record.
const RECORD_TYPE: &str = "gts.cf.connectors.core.record.v1~cf.construct.screen.text.v1~";

/// What the host answered to a record.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Status {
        code: u16,
        body: String,
    },
    /// Nothing listens on the host's port.
    NoConnection,
    /// The call failed after it may have reached the host: it is not known what the host did.
    Lost,
}

/// Where the records go. The real one posts to the host's intake; the tests give their own.
pub trait Intake: Send + Sync {
    /// Sends a record.
    fn post(&self, connection: &Connection, body: &str) -> Answer;

    /// Asks the host to forget records sent before.
    fn forget(&self, connection: &Connection, body: &str) -> Answer;
}

/// The host's intake and forget routes, called as the window-reader connector.
pub struct HostIntake;

impl HostIntake {
    fn call(url: &str, connection: &Connection, body: &str) -> Answer {
        let sent = loopback_agent(SEND_TIMEOUT)
            .post(url)
            .header(
                "Authorization",
                format!("Bearer {}", connection.connector_token),
            )
            .header("Content-Type", "application/json")
            .send(body);
        match sent {
            Ok(mut response) => Answer::Status {
                code: response.status().as_u16(),
                body: response.body_mut().read_to_string().unwrap_or_default(),
            },
            Err(e) if no_connection(&e) => Answer::NoConnection,
            Err(_) => Answer::Lost,
        }
    }
}

impl Intake for HostIntake {
    fn post(&self, connection: &Connection, body: &str) -> Answer {
        Self::call(&connection.records_url(), connection, body)
    }

    fn forget(&self, connection: &Connection, body: &str) -> Answer {
        Self::call(&connection.forget_url(), connection, body)
    }
}

/// What came of sending one batch.
enum Sent {
    Done,
    /// The host did not take it; the same record is sent again.
    Later,
    /// No host listens yet; the same record is sent again, and this is not a try.
    NoHost,
    /// It is not sent again, for this reason (no content).
    Refused(String),
}

fn sorted(answer: &Answer) -> Sent {
    match answer {
        Answer::NoConnection => Sent::NoHost,
        Answer::Status {
            code: 200 | 202, ..
        } => Sent::Done,
        Answer::Status { code, body }
            if (400..500).contains(code) && !matches!(code, 408 | 429) =>
        {
            Sent::Refused(refusal(*code, body))
        }
        // Intake keeps a record's identity only once it took the record, so the same record sent
        // again is either taken once or answered as a repeat, whatever happened to the first call.
        Answer::Lost | Answer::Status { .. } => Sent::Later,
    }
}

/// `line`, cut to at most [`MAX_BATCH_BYTES`] bytes on a character boundary.
fn clipped(mut line: String) -> String {
    if line.len() > MAX_BATCH_BYTES {
        let mut end = MAX_BATCH_BYTES;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
    }
    line
}

/// The status of a refusal with the gear's reason code, when the body has one.
fn refusal(code: u16, body: &str) -> String {
    match reason_of(body) {
        Some(reason) => format!("{code} {reason}"),
        None => code.to_string(),
    }
}

/// The gear's reason code of a refusal, when the body has one.
fn reason_of(body: &str) -> Option<String> {
    let body: Value = serde_json::from_str(body).ok()?;
    let reason = body["context"]["field_violations"][0]["reason"].as_str()?;
    (reason.len() <= MAX_REASON && reason.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
        .then(|| reason.to_owned())
}

/// The trimmed, non-empty lines of `text`.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
}

/// The lines of `text` that the previous read of the same window, if any, did not have, in order.
#[must_use]
pub fn new_lines(previous: Option<&str>, text: &str) -> Vec<String> {
    let known: HashSet<&str> = previous.into_iter().flat_map(lines).collect();
    lines(text)
        .filter(|line| !known.contains(line))
        .map(str::to_owned)
        .collect()
}

/// The part of a record's provenance that names the window: the digest of its application, title
/// and address, so that none of them leaves the agent.
fn window_part(read: &ScreenText) -> String {
    let key = format!(
        "{}\0{}\0{}",
        read.bundle_id,
        read.title,
        read.address.as_deref().unwrap_or_default()
    );
    hex::encode(Sha256::digest(key.as_bytes()))
}

/// The address as the gear takes it: http or https, with no credentials, query or fragment.
fn clean_address(address: &str) -> Option<String> {
    let mut url = Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    Some(url.to_string())
}

/// The last text of a window, kept to find what is new in the next read.
#[derive(Serialize, Deserialize)]
struct Remembered {
    window: String,
    place: ScreenText,
    text: String,
}

/// The new lines of a window, waiting to be sent as one record.
#[derive(Serialize, Deserialize)]
struct Batch {
    window: String,
    /// The window's application, title and address, with no text.
    place: ScreenText,
    lines: Vec<String>,
    #[serde(skip)]
    have: HashSet<String>,
    bytes: usize,
    first: SystemTime,
    /// The time of the last read that added a line.
    observed_at: String,
    /// No line joins it any more: it was full, or it was taken to be sent.
    sealed: bool,
    tries: u32,
    not_before: Option<SystemTime>,
    /// How long it waited because the spend was at the cap: that time is no try and does not age
    /// the batch towards [`GIVE_UP_AFTER`].
    held_up: Duration,
    /// The batch's line in the ledger, once it is noted there.
    noted: Option<SentRecord>,
}

impl Batch {
    fn new(window: String, place: ScreenText, first: SystemTime) -> Self {
        Self {
            window,
            place,
            lines: Vec::new(),
            have: HashSet::new(),
            bytes: 0,
            first,
            observed_at: String::new(),
            sealed: false,
            tries: 0,
            not_before: None,
            held_up: Duration::ZERO,
            noted: None,
        }
    }

    /// Whether `line` keeps the text within [`MAX_BATCH_BYTES`].
    fn fits(&self, line: &str) -> bool {
        self.lines.is_empty() || self.bytes + line.len() <= MAX_BATCH_BYTES
    }

    fn add(&mut self, line: String) {
        if self.have.insert(line.clone()) {
            self.bytes += line.len() + 1;
            self.lines.push(line);
        }
    }

    /// Whether the batch is to be sent now: the person is in another window, the wait is over, or
    /// it is sealed, and the pause after an earlier try is over.
    fn due(&self, now: SystemTime, current: Option<&str>) -> bool {
        if self.not_before.is_some_and(|at| now < at) {
            return false;
        }
        self.sealed
            || current != Some(self.window.as_str())
            || now.duration_since(self.first).unwrap_or_default() >= WAIT
    }

    /// The provenance and the version of the batch's record.
    fn identity(&self, text: &str) -> (String, String) {
        let version = format!("sha256:{}", hex::encode(Sha256::digest(text.as_bytes())));
        let provenance = format!("{DEFAULT_SUBJECT_ID}/{}/{version}", self.window);
        (provenance, version)
    }

    /// The ledger line of the batch's record, sent at `sent_at`.
    fn line(&self, sent_at: String) -> SentRecord {
        let (provenance, version) = self.identity(&self.lines.join("\n"));
        SentRecord::new(provenance, version, sent_at, &self.place)
    }

    /// The record of the batch.
    fn record(&self) -> Value {
        let text = self.lines.join("\n");
        let (provenance, version) = self.identity(&text);
        let subject = DEFAULT_SUBJECT_ID.to_string();
        let mut payload = json!({
            "application": self.place.application,
            "title": self.place.title,
            "text": text,
        });
        if let Some(address) = self.place.address.as_deref().and_then(clean_address) {
            payload["address"] = address.into();
        }
        json!({
            "type": RECORD_TYPE,
            "provenance": provenance,
            "version": version,
            "observed_at": self.observed_at,
            "subject_id": subject,
            "payload": payload,
        })
    }
}

#[derive(Default)]
struct State {
    remembered: VecDeque<Remembered>,
    batches: Vec<Batch>,
    // A checkpoint must see all three while a call is outside the mutex.
    due: VecDeque<Batch>,
    posting: Option<Batch>,
    retries: Vec<Batch>,
    stopped: bool,
    /// The window the person is in, by [`window_part`].
    current: Option<String>,
    /// The wipes of the store when this state was made: after another, it is let go.
    wipes: u64,
    /// The ledger lines of the records the host is to forget, as marked in the ledger.
    forgetting: Vec<SentRecord>,
    /// No call to forget goes before this time: the host did not take the last one.
    forget_not_before: Option<SystemTime>,
    /// The host has not taken a call to forget since this was set, and the log said so.
    forget_failing: bool,
    /// The time of the last check that found the spend at the cap, while it stays there.
    capped_at: Option<SystemTime>,
}

impl State {
    fn select_due(&mut self, now: SystemTime, over_cap: bool) {
        let checked_before = if over_cap {
            self.capped_at.replace(now)
        } else {
            self.capped_at.take()
        };
        if over_cap {
            // The time since the last check is no try and does not age a batch.
            let held = checked_before.map_or(Duration::ZERO, |at| {
                now.duration_since(at).unwrap_or_default()
            });
            for batch in &mut self.batches {
                batch.held_up += held;
            }
            return;
        }
        let current = self.current.clone();
        let mut retrying = HashSet::new();
        let mut waiting = Vec::new();
        for mut batch in std::mem::take(&mut self.batches) {
            if !retrying.contains(&batch.window) && batch.due(now, current.as_deref()) {
                batch.sealed = true;
                self.due.push_back(batch);
            } else {
                if batch.sealed {
                    retrying.insert(batch.window.clone());
                }
                waiting.push(batch);
            }
        }
        self.batches = waiting;
    }

    fn clear(&mut self) {
        self.remembered.clear();
        self.batches.clear();
        self.due.clear();
        self.posting = None;
        self.retries.clear();
        self.current = None;
        self.capped_at = None;
    }
}

struct Inner {
    settings: Settings,
    texts: ScreenTexts,
    sent: SentRecords,
    link: Link,
    intake: Arc<dyn Intake>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    // Only one sender may claim a response, even when erasure has already
    // cleared the batch it was sending. Checkpoints never take this lock.
    delivering: Mutex<()>,
    // Keep reads reachable even when the sender is busy. The observer takes
    // only this short queue lock, never the ledger or sender lock.
    reads: Mutex<VecDeque<(u64, ScreenText)>>,
    /// What the calls on Claude Code cost, when the host keeps the record: over the cap on it, no
    /// record is sent.
    spend: OnceLock<Spend>,
}

/// What the host answered to a call to forget records.
#[derive(Deserialize)]
struct Forgotten {
    removed: usize,
    kept: usize,
    under_review: usize,
}

/// What the host made of a call to forget records.
enum Told {
    Done,
    /// The call itself is wrong, and the same call would be refused again.
    Refused(String),
    /// The host did not take it, or the call may not have reached it; the same call is made again.
    /// A 403 is one too: the connector may be let in later.
    Later(String),
}

fn told(answer: &Answer) -> Told {
    match answer {
        Answer::Status { code: 200, .. } => Told::Done,
        Answer::Status {
            code: code @ (400 | 422),
            body,
        } => Told::Refused(refusal(*code, body)),
        Answer::Status { code, body } => Told::Later(refusal(*code, body)),
        Answer::NoConnection => Told::Later("no connection".to_owned()),
        Answer::Lost => Told::Later("outcome unknown".to_owned()),
    }
}

/// Which call to forget a record is.
#[derive(Clone, Copy)]
enum Call {
    /// The first: the lines go on to wait for the second.
    First,
    /// The second: the lines go.
    Again,
}

/// What a pass of forgetting did to the ledger lines.
struct Pass {
    /// When the pass ran (RFC 3339, UTC).
    at: String,
    /// The lines whose first call the host took.
    forgotten: HashSet<LineKey>,
    /// The lines that are done with.
    finished: HashSet<LineKey>,
}

/// A record the host is to forget, with the ledger lines that name it: lines of a record sent
/// twice are one record.
struct Group {
    record: SentRecord,
    keys: Vec<LineKey>,
}

fn grouped(lines: Vec<SentRecord>) -> Vec<Group> {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    for line in lines {
        let key = line.key();
        if let Some(&found) = at.get(&line.provenance) {
            groups[found].keys.push(key);
            continue;
        }
        at.insert(line.provenance.clone(), groups.len());
        groups.push(Group {
            record: line,
            keys: vec![key],
        });
    }
    groups
}

/// Writes to the log that `records` were forgotten, with the counts the host answered.
fn report_forgotten(answer: &Answer, records: usize) {
    let counts = match answer {
        Answer::Status { body, .. } => serde_json::from_str::<Forgotten>(body).ok(),
        Answer::NoConnection | Answer::Lost => None,
    };
    match counts {
        Some(Forgotten {
            removed,
            kept,
            under_review,
        }) => eprintln!(
            "screen records: forgot {records}: removed {removed}, kept {kept}, under review {under_review}"
        ),
        None => eprintln!("screen records: forgot {records}"),
    }
}

/// Whether the host forgot the record at `at` (RFC 3339) long enough before `now` to be told again.
fn due_again(at: &str, now: SystemTime) -> bool {
    OffsetDateTime::parse(at, &Rfc3339)
        .ok()
        .is_none_or(|at| SystemTime::from(at) + FORGET_AGAIN_AFTER <= now)
}

/// The body of a call to forget `groups`.
fn forget_body(groups: &[Group]) -> String {
    let subject = DEFAULT_SUBJECT_ID.to_string();
    let named: Vec<Value> = groups
        .iter()
        .map(|group| {
            json!({
                "subject_id": subject,
                "provenance": group.record.provenance,
                "version": group.record.version,
            })
        })
        .collect();
    json!({ "records": named }).to_string()
}

impl Inner {
    fn collecting(&self) -> bool {
        self.settings.collection_on() && self.settings.collects(SCREEN_TEXT)
    }

    /// Lets go of everything gathered when the switch is off or the texts were erased; whether
    /// anything may be gathered. A forget of some windows is not an erasure: it reaches the
    /// gatherer through [`ScreenRecords::forget_unallowed_places`].
    fn sync(&self, state: &mut State) -> bool {
        if state.stopped {
            return false;
        }
        let wipes = self.texts.wipes();
        if state.wipes != wipes {
            state.wipes = wipes;
            state.clear();
            state.forgetting.clear();
        }
        if !self.collecting() {
            state.clear();
            return false;
        }
        true
    }

    /// Whether the calls on Claude Code of the last hour cost the cap the person set, or more.
    fn over_cap(&self) -> bool {
        self.spend
            .get()
            .is_some_and(|spend| spend.check(self.settings.spend_cap()).reached())
    }

    /// Whether `batch` may still be sent: collection is on, the texts were not erased since
    /// `wipes`, and the person still allows its window to be read.
    fn may_send(&self, batch: &Batch, wipes: u64) -> bool {
        self.collecting() && self.texts.wipes() == wipes && self.settings.permits_text(&batch.place)
    }

    /// Note a record before exposing it as in flight. A window switched off
    /// after the last permission check finds the record in the ledger.
    fn prepare(&self, batch: &mut Batch, now: SystemTime) -> Result<Connection, Sent> {
        let connection = self.link.get().ok_or(Sent::NoHost)?;
        if batch.noted.is_none() {
            let Some(sent_at) = rfc3339(now) else {
                eprintln!("screen records: could not time the record for the ledger");
                return Err(Sent::Later);
            };
            let line = batch.line(sent_at);
            if self.sent.note(&line).is_err() {
                eprintln!("screen records: could not note the record in the ledger");
                return Err(Sent::Later);
            }
            batch.noted = Some(line);
        }
        self.link.writing();
        Ok(connection)
    }

    /// Calls the host to forget `groups`, `MAX_FORGOTTEN` at a time, and notes in `pass` and in
    /// memory what came of each call. `false` once the host did not take a call: the rest waits
    /// for a later check. The ledger is written by [`Inner::write_pass`].
    fn forget_in_batches(
        &self,
        connection: &Connection,
        groups: &[Group],
        call: Call,
        wipes: u64,
        now: SystemTime,
        pass: &mut Pass,
    ) -> bool {
        for batch in groups.chunks(MAX_FORGOTTEN) {
            if self.texts.wipes() != wipes {
                return false;
            }
            let answer = self.intake.forget(connection, &forget_body(batch));
            let keys: HashSet<LineKey> = batch
                .iter()
                .flat_map(|group| group.keys.iter().cloned())
                .collect();
            match told(&answer) {
                Told::Done => {
                    lock(&self.state).forget_failing = false;
                    report_forgotten(&answer, batch.len());
                    self.advance(pass, call, keys);
                }
                Told::Refused(why) => {
                    lock(&self.state).forget_failing = false;
                    eprintln!("screen records: not forgotten: {why}");
                    self.advance(pass, Call::Again, keys);
                }
                Told::Later(why) => {
                    let mut state = lock(&self.state);
                    state.forget_not_before = Some(now + CHECK_EVERY);
                    if !state.forget_failing {
                        state.forget_failing = true;
                        eprintln!(
                            "screen records: a forget was not taken ({why}); it is made again at every check"
                        );
                    }
                    return false;
                }
            }
        }
        true
    }

    /// Notes in `pass` and in memory that `call` was made for the lines `keys`: after the first
    /// they wait to be forgotten again, after the second they go.
    fn advance(&self, pass: &mut Pass, call: Call, keys: HashSet<LineKey>) {
        let mut state = lock(&self.state);
        match call {
            Call::First => {
                for line in &mut state.forgetting {
                    if line.forgetting == Forgetting::Due && keys.contains(&line.key()) {
                        line.forgetting = Forgetting::Once {
                            at: pass.at.clone(),
                        };
                    }
                }
                pass.forgotten.extend(keys);
            }
            Call::Again => {
                state.forgetting.retain(|line| !keys.contains(&line.key()));
                pass.finished.extend(keys);
            }
        }
    }

    /// The second calls of a pass, for the records `again` names. A record the ledger holds a line
    /// of that is not being forgotten was sent again after its window was allowed again: its
    /// lines are done with, and the host is not told to forget it.
    fn forget_again(
        &self,
        connection: &Connection,
        again: Vec<Group>,
        wipes: u64,
        now: SystemTime,
        pass: &mut Pass,
    ) {
        if again.is_empty() {
            return;
        }
        let Ok(live) = self.sent.live() else {
            lock(&self.state).forget_not_before = Some(now + CHECK_EVERY);
            eprintln!("screen records: could not read the ledger");
            return;
        };
        let (sent_again, calls): (Vec<Group>, Vec<Group>) = again
            .into_iter()
            .partition(|group| live.contains(&group.record.provenance));
        for group in sent_again {
            self.advance(pass, Call::Again, group.keys.into_iter().collect());
        }
        self.forget_in_batches(connection, &calls, Call::Again, wipes, now, pass);
    }

    /// Writes what `pass` did to the ledger, in one go.
    fn write_pass(&self, pass: &Pass) {
        if pass.forgotten.is_empty() && pass.finished.is_empty() {
            return;
        }
        if self
            .sent
            .settle(&pass.forgotten, &pass.finished, &pass.at)
            .is_err()
        {
            eprintln!("screen records: could not update the ledger");
        }
    }

    /// Takes the line of `batch` out of the ledger.
    fn unnote(&self, batch: &Batch) {
        if let Some(line) = &batch.noted
            && self.sent.remove(line).is_err()
        {
            eprintln!("screen records: could not take a record out of the ledger");
        }
    }

    /// Takes the line of `batch` out of the ledger when no try of it may have reached the host.
    fn let_go(&self, batch: &Batch) {
        if batch.tries == 0 {
            self.unnote(batch);
        }
    }
}

/// What the observer hands to the thread.
enum Event {
    Read,
    Stop,
}

/// Stops the thread of [`ScreenRecords::spawn`] when it is dropped.
pub struct Stopper(Sender<Event>);

impl Drop for Stopper {
    fn drop(&mut self) {
        let _ = self.0.send(Event::Stop);
    }
}

/// The gatherer of the window texts. Clones are the same gatherer.
#[derive(Clone)]
pub struct ScreenRecords(Arc<Inner>);

impl ScreenRecords {
    /// A gatherer on the system clock that sends to the host `link` names. `texts` is the store
    /// whose reads it is told of: an erasure of it makes the gatherer let go of what it holds.
    /// `sent` is the ledger of what it sent; the records it holds marked there are forgotten.
    #[must_use]
    pub fn new(settings: Settings, texts: ScreenTexts, sent: SentRecords, link: Link) -> Self {
        Self::with_parts(
            settings,
            texts,
            sent,
            link,
            Arc::new(HostIntake),
            Arc::new(SystemClock),
        )
    }

    /// Like [`ScreenRecords::new`], with the intake and the clock given.
    #[must_use]
    pub fn with_parts(
        settings: Settings,
        texts: ScreenTexts,
        sent: SentRecords,
        link: Link,
        intake: Arc<dyn Intake>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let forgetting = sent.forgetting().unwrap_or_else(|_| {
            eprintln!("screen records: could not read the ledger");
            Vec::new()
        });
        let state = State {
            wipes: texts.wipes(),
            forgetting,
            ..State::default()
        };
        let records = Self(Arc::new(Inner {
            settings,
            texts,
            sent,
            link,
            intake,
            clock,
            state: Mutex::new(state),
            delivering: Mutex::default(),
            reads: Mutex::default(),
            spend: OnceLock::new(),
        }));
        records.checkpoint(Slot::new("screen-records"));
        records
    }

    /// Holds the records back while the calls on Claude Code cost the cap the person set on them
    /// (the gear's planner reads each record with the model). A batch that waits for the cap is no
    /// try and does not age towards giving up, and it goes on by itself once the spend is under
    /// the cap; a call to forget records is never held. Set once; a second call does nothing.
    pub fn set_spend(&self, spend: Spend) {
        let _ = self.0.spend.set(spend);
    }

    /// Takes one read of a window: a kept text with its whole text, or a mark with none (the person
    /// is in the window and it shows nothing new). The new lines of a kept text join the window's
    /// batch; a read of another window than the last one makes that one's batch due.
    pub fn accept(&self, read: &ScreenText) {
        let inner = &self.0;
        let mut state = lock(&inner.state);
        self.gather(&mut state, read);
    }

    fn gather(&self, state: &mut State, read: &ScreenText) {
        let inner = &self.0;
        if !inner.sync(state) {
            return;
        }
        let window = window_part(read);
        state.current = Some(window.clone());
        // A private tab is never gathered, and this app's own windows show only its own output. A
        // read queued before the person switched its window off is not gathered either.
        if read.private
            || read.application.is_empty()
            || read.application == OWN_APPLICATION
            || read.text.trim().is_empty()
            || !inner.settings.permits_text(read)
        {
            return;
        }
        let previous = state
            .remembered
            .iter()
            .position(|known| known.window == window)
            .and_then(|at| state.remembered.remove(at));
        let fresh = new_lines(
            previous.as_ref().map(|known| known.text.as_str()),
            &read.text,
        );
        let place = ScreenText {
            time: String::new(),
            text: String::new(),
            ..read.clone()
        };
        state.remembered.push_back(Remembered {
            window: window.clone(),
            place: place.clone(),
            text: read.text.clone(),
        });
        while state.remembered.len() > REMEMBERED {
            state.remembered.pop_front();
        }
        for line in fresh.into_iter().map(clipped) {
            let open = state
                .batches
                .iter()
                .position(|batch| batch.window == window && !batch.sealed);
            let at = match open {
                Some(at) if state.batches[at].fits(&line) => at,
                full => {
                    if let Some(at) = full {
                        state.batches[at].sealed = true;
                    }
                    let batch = Batch::new(window.clone(), place.clone(), inner.clock.now());
                    state.batches.push(batch);
                    state.batches.len() - 1
                }
            };
            let batch = &mut state.batches[at];
            batch.add(line);
            batch.observed_at.clone_from(&read.time);
        }
    }

    /// Sends the batches that are due, oldest first. A batch the host does not take is tried again
    /// at a later call: [`MAX_TRIES`] times in all, or for [`GIVE_UP_AFTER`] while no host listens.
    /// A window's records go in the order they were gathered: none goes while an older one of the
    /// same window waits to be tried again. While the spend is at the cap (see
    /// [`ScreenRecords::set_spend`]) none is sent, tried or aged.
    ///
    /// Then tells the host to forget the records marked in the ledger, see
    /// [`ScreenRecords::forget_unallowed_places`].
    pub fn deliver(&self) {
        let Ok(_sender) = self.0.delivering.try_lock() else {
            return;
        };
        self.deliver_records();
        self.deliver_forgets();
    }

    fn deliver_records(&self) {
        let inner = &self.0;
        let over_cap = inner.over_cap();
        let now = inner.clock.now();
        let mut state = lock(&inner.state);
        if !inner.sync(&mut state) {
            return;
        }
        state.select_due(now, over_cap);
        let wipes = state.wipes;
        let mut retrying = HashSet::new();
        while let Some(mut batch) = state.due.pop_front() {
            if retrying.contains(&batch.window) {
                state.retries.push(batch);
                continue;
            }
            // The switches or the allowed windows may have changed, or the texts been erased,
            // since the batch was taken.
            if !inner.may_send(&batch, wipes) {
                inner.let_go(&batch);
                continue;
            }
            let sent = match inner.prepare(&mut batch, now) {
                Err(outcome) => outcome,
                Ok(connection) => {
                    if !inner.may_send(&batch, wipes) {
                        inner.let_go(&batch);
                        continue;
                    }
                    let body = batch.record().to_string();
                    state.posting = Some(batch);
                    drop(state);
                    let outcome = sorted(&inner.intake.post(&connection, &body));
                    state = lock(&inner.state);
                    // Lock, erasure or a permission change can take this
                    // batch while the host is busy. Never put it back.
                    let Some(posted) = state.posting.take() else {
                        continue;
                    };
                    batch = posted;
                    outcome
                }
            };
            if matches!(sent, Sent::Later | Sent::NoHost) {
                retrying.insert(batch.window.clone());
            }
            match sent {
                Sent::Done => eprintln!("screen records: sent"),
                Sent::Refused(why) => {
                    inner.let_go(&batch);
                    eprintln!("screen records: not sent: {why}");
                }
                Sent::Later => {
                    batch.tries += 1;
                    if batch.tries >= MAX_TRIES {
                        eprintln!("screen records: not sent: the host did not take it");
                        continue;
                    }
                    batch.not_before = Some(now + CHECK_EVERY);
                    state.retries.push(batch);
                }
                Sent::NoHost => {
                    let waited = now.duration_since(batch.first).unwrap_or_default();
                    if waited.saturating_sub(batch.held_up) >= GIVE_UP_AFTER {
                        inner.let_go(&batch);
                        eprintln!("screen records: not sent: no host");
                        continue;
                    }
                    batch.not_before = Some(now + CHECK_EVERY);
                    state.retries.push(batch);
                }
            }
        }
        let retries = std::mem::take(&mut state.retries);
        state.batches.splice(0..0, retries);
    }

    /// Tells the host to forget the records of the windows the person no longer allows to be read:
    /// the lines of the ledger whose window the allowed reads refuse are marked, and
    /// [`ScreenRecords::deliver`] sends them. The texts and batches of those windows that are not
    /// sent yet are dropped.
    pub fn forget_unallowed_places(&self) {
        let inner = &self.0;
        let settings = &inner.settings;
        let marked = inner
            .sent
            .mark_forgetting(|place| settings.permits_text(place));
        let mut state = lock(&inner.state);
        state.retain_allowed(settings);
        lock(&inner.reads).retain(|(_, read)| settings.permits_text(read));
        match marked {
            Ok(marked) => state.forgetting.extend(marked),
            Err(_) => eprintln!("screen records: could not mark the sent records to forget"),
        }
    }

    /// Calls the host to forget the marked records in batches of at most [`MAX_FORGOTTEN`], and
    /// again [`FORGET_AGAIN_AFTER`] after it took them, then lets their lines go. A host that does
    /// not take a call gets it again at a later check, and so does one it answers with something
    /// else than done or a refusal of the call itself (400, 422), which is let go.
    ///
    /// Each line is told once more on its own time. The second call skips a record sent again
    /// after its window was allowed again; the first call does not, so a record sent again while
    /// the host was away is forgotten all the same: the host may lose a record the person allowed
    /// again, and never keeps one they took back.
    fn deliver_forgets(&self) {
        let inner = &self.0;
        let (first, again, wipes, now) = {
            let state = lock(&inner.state);
            let now = inner.clock.now();
            if state.stopped || state.forget_not_before.is_some_and(|at| now < at) {
                return;
            }
            let first: Vec<SentRecord> = state
                .forgetting
                .iter()
                .filter(|line| line.forgetting == Forgetting::Due)
                .cloned()
                .collect();
            let again: Vec<SentRecord> = state
                .forgetting
                .iter()
                .filter(|line| matches!(&line.forgetting, Forgetting::Once { at } if due_again(at, now)))
                .cloned()
                .collect();
            (grouped(first), grouped(again), state.wipes, now)
        };
        if first.is_empty() && again.is_empty() {
            return;
        }
        let Some(at) = rfc3339(now) else {
            lock(&inner.state).forget_not_before = Some(now + CHECK_EVERY);
            eprintln!("screen records: could not time the forget for the ledger");
            return;
        };
        let Some(connection) = inner.link.get() else {
            lock(&inner.state).forget_not_before = Some(now + CHECK_EVERY);
            return;
        };
        let mut pass = Pass {
            at,
            forgotten: HashSet::new(),
            finished: HashSet::new(),
        };
        if inner.forget_in_batches(&connection, &first, Call::First, wipes, now, &mut pass) {
            inner.forget_again(&connection, again, wipes, now, &mut pass);
        }
        inner.write_pass(&pass);
    }

    /// Starts the thread that gathers and sends, and gives the observer to set on the store of the
    /// window texts. The thread stops when the [`Stopper`] is dropped.
    #[must_use]
    pub fn spawn(&self) -> (Observer, Stopper) {
        let (events, queue) = mpsc::channel::<Event>();
        let records = self.clone();
        thread::spawn(move || {
            loop {
                match queue.recv_timeout(CHECK_EVERY) {
                    Ok(Event::Read) => {
                        let mut state = lock(&records.0.state);
                        let next = lock(&records.0.reads).pop_front();
                        if let Some((wipes, read)) = next
                            && wipes == records.0.texts.wipes()
                        {
                            records.gather(&mut state, &read);
                        }
                    }
                    Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                records.deliver();
            }
        });
        let reads = events.clone();
        let inner = Arc::downgrade(&self.0);
        let observer: Observer = Arc::new(move |read: &ScreenText| {
            if let Some(inner) = inner.upgrade() {
                let entry = (inner.texts.wipes(), read.clone());
                lock(&inner.reads).push_back(entry);
                let _ = reads.send(Event::Read);
            }
        });
        (observer, Stopper(events))
    }
}

#[cfg(test)]
mod tests;
