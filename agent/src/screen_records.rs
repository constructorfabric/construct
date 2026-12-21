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

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use connectors::{SCREEN_TEXT, ScreenText};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use toolkit_security::constants::DEFAULT_SUBJECT_ID;
use url::Url;

use crate::chat::Link;
use crate::host::{Connection, loopback_agent, no_connection};
use crate::screen::{Clock, SystemClock};
use crate::screen_text::{Observer, ScreenTexts};
use crate::settings::Settings;
use crate::suggest::OWN_APPLICATION;
use crate::sync::lock;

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
    fn post(&self, connection: &Connection, body: &str) -> Answer;
}

/// The host's intake route, called as the window-reader connector.
pub struct HostIntake;

impl Intake for HostIntake {
    fn post(&self, connection: &Connection, body: &str) -> Answer {
        let sent = loopback_agent(SEND_TIMEOUT)
            .post(&connection.records_url())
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
            match reason_of(body) {
                Some(reason) => Sent::Refused(format!("{code} {reason}")),
                None => Sent::Refused(code.to_string()),
            }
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
struct Remembered {
    window: String,
    place: ScreenText,
    text: String,
}

/// The new lines of a window, waiting to be sent as one record.
struct Batch {
    window: String,
    /// The window's application, title and address, with no text.
    place: ScreenText,
    lines: Vec<String>,
    have: HashSet<String>,
    bytes: usize,
    first: SystemTime,
    /// The time of the last read that added a line.
    observed_at: String,
    /// No line joins it any more: it was full, or it was taken to be sent.
    sealed: bool,
    tries: u32,
    not_before: Option<SystemTime>,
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

    /// The record of the batch.
    fn record(&self) -> Value {
        let text = self.lines.join("\n");
        let version = format!("sha256:{}", hex::encode(Sha256::digest(text.as_bytes())));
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
            "provenance": format!("{subject}/{}/{version}", self.window),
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
    /// The window the person is in, by [`window_part`].
    current: Option<String>,
    /// The wipes of the store when this state was made: after another, it is let go.
    wipes: u64,
}

impl State {
    fn clear(&mut self) {
        self.remembered.clear();
        self.batches.clear();
        self.current = None;
    }
}

struct Inner {
    settings: Settings,
    texts: ScreenTexts,
    link: Link,
    intake: Arc<dyn Intake>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

impl Inner {
    fn collecting(&self) -> bool {
        self.settings.collection_on() && self.settings.collects(SCREEN_TEXT)
    }

    /// Lets go of everything gathered when the switch is off or the texts were erased; whether
    /// anything may be gathered. A forget of some windows is not an erasure: it reaches the
    /// gatherer through [`ScreenRecords::forget_unallowed_places`].
    fn sync(&self, state: &mut State) -> bool {
        let wipes = self.texts.wipes();
        if state.wipes != wipes {
            state.wipes = wipes;
            state.clear();
        }
        if !self.collecting() {
            state.clear();
            return false;
        }
        true
    }

    /// Whether `batch` may still be sent: collection is on, the texts were not erased since
    /// `wipes`, and the person still allows its window to be read.
    fn may_send(&self, batch: &Batch, wipes: u64) -> bool {
        self.collecting() && self.texts.wipes() == wipes && self.settings.permits_text(&batch.place)
    }

    fn send(&self, batch: &Batch) -> Sent {
        let Some(connection) = self.link.get() else {
            return Sent::NoHost;
        };
        sorted(&self.intake.post(&connection, &batch.record().to_string()))
    }
}

/// What the observer hands to the thread.
enum Event {
    Read(Box<ScreenText>),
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
    #[must_use]
    pub fn new(settings: Settings, texts: ScreenTexts, link: Link) -> Self {
        Self::with_parts(
            settings,
            texts,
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
        link: Link,
        intake: Arc<dyn Intake>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self(Arc::new(Inner {
            settings,
            texts,
            link,
            intake,
            clock,
            state: Mutex::new(State::default()),
        }))
    }

    /// Takes one read of a window: a kept text with its whole text, or a mark with none (the person
    /// is in the window and it shows nothing new). The new lines of a kept text join the window's
    /// batch; a read of another window than the last one makes that one's batch due.
    pub fn accept(&self, read: &ScreenText) {
        let inner = &self.0;
        let mut state = lock(&inner.state);
        if !inner.sync(&mut state) {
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
    /// same window waits to be tried again.
    pub fn deliver(&self) {
        let inner = &self.0;
        let (due, wipes, now) = {
            let mut state = lock(&inner.state);
            if !inner.sync(&mut state) {
                return;
            }
            let now = inner.clock.now();
            let current = state.current.clone();
            let mut retrying = HashSet::new();
            let mut due = Vec::new();
            let mut waiting = Vec::new();
            for batch in std::mem::take(&mut state.batches) {
                if !retrying.contains(&batch.window) && batch.due(now, current.as_deref()) {
                    due.push(batch);
                } else {
                    if batch.sealed {
                        retrying.insert(batch.window.clone());
                    }
                    waiting.push(batch);
                }
            }
            state.batches = waiting;
            (due, state.wipes, now)
        };
        let mut kept = Vec::new();
        let mut retrying = HashSet::new();
        for mut batch in due {
            batch.sealed = true;
            if retrying.contains(&batch.window) {
                kept.push(batch);
                continue;
            }
            // The switches or the allowed windows may have changed, or the texts been erased,
            // since the batch was taken.
            if !inner.may_send(&batch, wipes) {
                continue;
            }
            let sent = inner.send(&batch);
            if matches!(sent, Sent::Later | Sent::NoHost) {
                retrying.insert(batch.window.clone());
            }
            match sent {
                Sent::Done => eprintln!("screen records: sent"),
                Sent::Refused(why) => eprintln!("screen records: not sent: {why}"),
                Sent::Later => {
                    batch.tries += 1;
                    if batch.tries >= MAX_TRIES {
                        eprintln!("screen records: not sent: the host did not take it");
                        continue;
                    }
                    batch.not_before = Some(now + CHECK_EVERY);
                    kept.push(batch);
                }
                Sent::NoHost => {
                    if now.duration_since(batch.first).unwrap_or_default() >= GIVE_UP_AFTER {
                        eprintln!("screen records: not sent: no host");
                        continue;
                    }
                    batch.not_before = Some(now + CHECK_EVERY);
                    kept.push(batch);
                }
            }
        }
        if !kept.is_empty() {
            lock(&inner.state).batches.splice(0..0, kept);
        }
    }

    /// Forgets the texts and batches of the windows the person no longer allows to be read.
    pub fn forget_unallowed_places(&self) {
        let settings = &self.0.settings;
        let mut state = lock(&self.0.state);
        state
            .batches
            .retain(|batch| settings.permits_text(&batch.place));
        state
            .remembered
            .retain(|known| settings.permits_text(&known.place));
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
                    Ok(Event::Read(read)) => records.accept(&read),
                    Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                records.deliver();
            }
        });
        let reads = events.clone();
        let observer: Observer = Arc::new(move |read: &ScreenText| {
            let _ = reads.send(Event::Read(Box::new(read.clone())));
        });
        (observer, Stopper(events))
    }
}
