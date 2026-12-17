//! Reads the text of the window in front and keeps it in the record store as the source
//! `screen-text` (see [`crate::screen_text`]): while the person has switched `collection.screen`
//! on and is at the computer, a window that has come to the front and stays there for the hold
//! (5 seconds) is read, and a window that stays is read again at random moments, about every
//! 30 seconds on average. Both times are in the settings file (`screen_text` in the config, see
//! [`Settings::screen_text_hold`] and [`Settings::screen_text_mean`]).
//!
//! The text goes from the reader into the store and nowhere else. No code here logs it, puts it
//! in an error, or sends it over the socket: the status row has fixed texts and a time only.

use std::collections::VecDeque;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use connectors::ScreenText;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::allowed::{Reads as _, without_titles};
use crate::follow::rfc3339;
use crate::looks::{self, TEXT_REASONS, WindowText};
use crate::screen::{
    self, App, Clock, Failure, Reading, SIGNALS_REASONS, Signals, SystemClock, Tab, at_computer,
    bounded_call,
};
use crate::screen_text::ScreenTexts;
use crate::screenshots::{MAX_STUCK, Random, Schedule, SystemRandom};
use crate::settings::Settings;
use crate::sync::lock;

/// How often the window in front is looked at, to see a switch.
pub const POLL: Duration = Duration::from_secs(1);
/// The longest a call to the signals may take.
pub const SIGNALS_LIMIT: Duration = screen::CALL_LIMIT;
/// The longest the reading of a window may take: the Time tracker's.
pub const READ_LIMIT: Duration = looks::READ_LIMIT;
/// How long a read of a window serves another reader of the same window ([`SharedText`]).
///
/// No longer than the shortest hold (1 s): a read is stamped with the moment it began, so a window
/// whose read is due (a hold after it came to the front) never gets a text that began before it
/// was in front.
pub const SHARE_FOR: Duration = Duration::from_secs(1);
/// How many windows' last texts are remembered, to leave out a read that shows the same.
const REMEMBERED: usize = 8;

/// A reader of the window that lets the others use its last answer for [`SharedText::ttl`]: it
/// reads one window at a time, and a read that is asked for while another is on its way waits for
/// that one and uses its answer.
pub struct SharedText {
    inner: Arc<dyn WindowText>,
    ttl: Duration,
    last: Mutex<Option<(Instant, Result<String, Failure>)>>,
}

impl SharedText {
    #[must_use]
    pub fn new(inner: Arc<dyn WindowText>) -> Self {
        Self::with_ttl(inner, SHARE_FOR)
    }

    /// Like [`SharedText::new`], with the time an answer serves given.
    #[must_use]
    pub fn with_ttl(inner: Arc<dyn WindowText>, ttl: Duration) -> Self {
        Self {
            inner,
            ttl,
            last: Mutex::new(None),
        }
    }
}

impl WindowText for SharedText {
    fn supported(&self) -> bool {
        self.inner.supported()
    }

    fn read(&self) -> Result<String, Failure> {
        // Held through the read: a second asker waits here and then finds the answer.
        let mut last = lock(&self.last);
        if let Some((at, answer)) = last.as_ref()
            && at.elapsed() < self.ttl
        {
            return answer.clone();
        }
        // Stamped with the moment the read began: the text is of the window in front then, and a
        // slow read must not look fresher than it is to a window that came after.
        let began = Instant::now();
        let answer = self.inner.read();
        *last = Some((began, answer.clone()));
        answer
    }
}

/// What one step came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A text was read and stored.
    Stored,
    /// A text was read and is the same as the last read of the window: nothing is stored.
    Same,
    /// The window shows no text: nothing is stored.
    Empty,
    /// Nothing to read yet: no window, or one that has not stayed for the hold or is not due.
    Waiting,
    /// The window changed while it was being read: the text is let go.
    Changed,
    /// The person switched this window off, or it has no tab address: only its application is told.
    NotAllowed,
    /// The screen is locked or the person is away.
    Absent,
    /// Nothing is read: the switch is off, or this computer cannot.
    Off,
    /// The permission to read the window is missing.
    NeedsPermission,
    /// Any other reason, as a fixed text.
    Failed(&'static str),
}

/// The times a reader works by (the hold and the mean come from the settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// How often a switch is looked for.
    pub poll: Duration,
    /// The longest a call to the signals may take.
    pub signals_limit: Duration,
    /// The longest the reading of a window may take.
    pub read_limit: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: POLL,
            signals_limit: SIGNALS_LIMIT,
            read_limit: READ_LIMIT,
        }
    }
}

/// What tells one window from another: never printed.
#[derive(Clone, PartialEq, Eq)]
struct Identity {
    app: Option<App>,
    window_title: Option<String>,
    tab: Option<Tab>,
}

impl Identity {
    fn of(reading: &Reading) -> Self {
        Self {
            app: reading.app.clone(),
            window_title: reading.window_title.clone(),
            tab: reading.tab.clone(),
        }
    }
}

/// The window in front and when its next read is due.
struct Watch {
    window: Option<Identity>,
    since: Instant,
    /// The next read; none until the window has stayed for the hold.
    next: Option<Instant>,
    schedule: Option<Schedule>,
    /// The last text read of each of the last windows.
    last: VecDeque<(Identity, String)>,
    /// The erasures of the store when `last` was made: after another, `last` is let go.
    erasures: u64,
}

/// How the last read went, as the status shows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Pending,
    Reading,
    NeedsPermission,
    Failed(&'static str),
}

struct Status {
    shown: Shown,
    last_read: Option<String>,
    /// The last failure that was told on stderr, so that one that stays is told once.
    told: Option<Shown>,
}

struct Inner {
    settings: Settings,
    signals: Arc<dyn Signals>,
    text: Arc<dyn WindowText>,
    store: ScreenTexts,
    clock: Arc<dyn Clock>,
    random: Arc<dyn Random>,
    timing: Timing,
    /// A permit for each call that may be out: it is given back when the call ends, also by a
    /// panic.
    signals_out: Arc<Semaphore>,
    reads_out: Arc<Semaphore>,
    watch: Mutex<Watch>,
    status: Mutex<Status>,
}

/// The reader of the windows. Clones are the same reader.
#[derive(Clone)]
pub struct ScreenReads(Arc<Inner>);

impl ScreenReads {
    /// A reader on the system clock and the system's random numbers.
    #[must_use]
    pub fn new(
        settings: Settings,
        signals: Arc<dyn Signals>,
        text: Arc<dyn WindowText>,
        store: ScreenTexts,
    ) -> Self {
        Self::with_parts(
            settings,
            signals,
            text,
            store,
            Arc::new(SystemClock),
            Arc::new(SystemRandom),
            Timing::default(),
        )
    }

    /// Like [`ScreenReads::new`], with the clock, the random numbers and the times given.
    #[must_use]
    pub fn with_parts(
        settings: Settings,
        signals: Arc<dyn Signals>,
        text: Arc<dyn WindowText>,
        store: ScreenTexts,
        clock: Arc<dyn Clock>,
        random: Arc<dyn Random>,
        timing: Timing,
    ) -> Self {
        Self(Arc::new(Inner {
            settings,
            signals,
            text,
            store,
            clock,
            random,
            timing,
            signals_out: Arc::new(Semaphore::new(MAX_STUCK)),
            reads_out: Arc::new(Semaphore::new(MAX_STUCK)),
            watch: Mutex::new(Watch {
                window: None,
                since: Instant::now(),
                next: None,
                schedule: None,
                last: VecDeque::new(),
                erasures: 0,
            }),
            status: Mutex::new(Status {
                shown: Shown::Pending,
                last_read: None,
                told: None,
            }),
        }))
    }

    fn collecting(&self) -> bool {
        let inner = &self.0;
        inner.signals.supported()
            && inner.text.supported()
            && inner.settings.collects(connectors::SCREEN_TEXT)
    }

    /// Why nothing is read as far as the switches go; none while it is.
    fn off_reason(&self) -> Option<&'static str> {
        let inner = &self.0;
        screen::off_reason(
            inner.signals.supported() && inner.text.supported(),
            &inner.settings,
            connectors::SCREEN_TEXT,
        )
    }

    /// One step, at `now`: looks at the window in front and reads it when it is due. Meant for one
    /// thread at a time (the loop of [`ScreenReads::spawn`]); the tests give their own `now`.
    #[must_use]
    pub fn step(&self, now: Instant) -> Outcome {
        let outcome = self.advance(now);
        self.show(outcome);
        outcome
    }

    fn signals(&self) -> Result<Reading, Outcome> {
        let inner = &self.0;
        match bounded_call(
            &inner.signals,
            &inner.signals_out,
            inner.timing.signals_limit,
            &SIGNALS_REASONS,
            Signals::read,
        ) {
            Err(reason) | Ok(Err(Failure::Failed(reason))) => Err(Outcome::Failed(reason)),
            Ok(Err(Failure::NeedsPermission)) => Err(Outcome::NeedsPermission),
            Ok(Ok(reading)) => Ok(reading),
        }
    }

    /// Forgets the window in front: it is a new one when it is seen again.
    fn forget(&self) {
        let mut watch = lock(&self.0.watch);
        watch.window = None;
        watch.next = None;
        watch.schedule = None;
    }

    fn advance(&self, now: Instant) -> Outcome {
        let inner = &self.0;
        if !self.collecting() {
            self.forget();
            // The switch is off (as `memory-erase` makes it before it erases): the texts that were
            // remembered to leave out a repeat go too.
            lock(&inner.watch).last.clear();
            return Outcome::Off;
        }
        let reading = match self.signals() {
            Ok(reading) => reading,
            Err(outcome) => {
                self.forget();
                return outcome;
            }
        };
        if !at_computer(reading.locked, reading.idle_seconds) {
            self.forget();
            return Outcome::Absent;
        }
        let identity = Identity::of(&reading);
        if identity.app.is_none() {
            self.forget();
            return Outcome::Waiting;
        }
        {
            let mut watch = lock(&inner.watch);
            if watch.window.as_ref() != Some(&identity) {
                // A switch: the window is read once it has stayed for the hold.
                watch.window = Some(identity.clone());
                watch.since = now;
                watch.next = None;
                watch.schedule = None;
                return Outcome::Waiting;
            }
            let due = match watch.next {
                None => {
                    now.saturating_duration_since(watch.since) >= inner.settings.screen_text_hold()
                }
                Some(next) => now >= next,
            };
            if !due {
                return Outcome::Waiting;
            }
            // The next moment is drawn before the read, so a read that fails or hangs is not tried
            // again at once.
            let mean = inner.settings.screen_text_mean();
            let random = Arc::clone(&inner.random);
            let schedule = watch
                .schedule
                .get_or_insert_with(|| Schedule::new(mean, random, now));
            watch.next = Some(schedule.next(now).unwrap_or(now + mean));
        }
        self.read(&identity, &reading)
    }

    /// Reads the window and keeps the text; `reading` is what the signals said of it.
    fn read(&self, identity: &Identity, reading: &Reading) -> Outcome {
        let inner = &self.0;
        // A window that is switched off is not read at all, but the person is in it: the
        // application is told, with no title, address or text, or held requests are never released.
        if !inner.settings.permits(reading) {
            return self.not_allowed(reading);
        }
        let text = match bounded_call(
            &inner.text,
            &inner.reads_out,
            inner.timing.read_limit,
            &TEXT_REASONS,
            WindowText::read,
        ) {
            Err(reason) | Ok(Err(Failure::Failed(reason))) => return Outcome::Failed(reason),
            Ok(Err(Failure::NeedsPermission)) => return Outcome::NeedsPermission,
            Ok(Ok(text)) => text,
        };
        // The text belongs to the window that is in front now: when another came to the front
        // during the read, the text is let go.
        // The tabs behind the open one are not part of the identity, but a tab that turned into a
        // switched-off site during the read has its title in the text: its title is cut too.
        let mut hidden = inner.settings.hidden_titles(reading);
        match self.signals() {
            Ok(after) if Identity::of(&after) == *identity => {
                for title in inner.settings.hidden_titles(&after) {
                    if !hidden.contains(&title) {
                        hidden.push(title);
                    }
                }
            }
            Ok(_) => return Outcome::Changed,
            Err(outcome) => return outcome,
        }
        if !self.collecting() {
            return Outcome::Off;
        }
        // The switches may have changed during the read.
        if !inner.settings.permits(reading) {
            return self.not_allowed(reading);
        }
        // The titles of the tabs that may not be read are on the tab bar of the window.
        let hidden = {
            let mut hidden = hidden;
            for title in inner.settings.hidden_titles(reading) {
                if !hidden.contains(&title) {
                    hidden.push(title);
                }
            }
            hidden
        };
        let text = without_titles(&text, &hidden);
        let Some(time) = rfc3339(inner.clock.now()) else {
            return Outcome::Failed("the time of the read");
        };
        let mut stored = ScreenText {
            time: time.clone(),
            application: reading
                .app
                .as_ref()
                .map(|app| app.name.clone())
                .unwrap_or_default(),
            bundle_id: reading
                .app
                .as_ref()
                .map(|app| app.bundle_id.clone())
                .unwrap_or_default(),
            title: reading
                .window_title
                .clone()
                .or_else(|| reading.tab.as_ref().map(|tab| tab.title.clone()))
                .unwrap_or_default(),
            address: reading.tab.as_ref().map(|tab| tab.url.clone()),
            private: reading.tab.as_ref().is_some_and(|tab| tab.private),
            text: String::new(),
        };
        // A window with no text, or the text already kept, is no new record, but the person is
        // in it: its place and the time are told, with no text.
        if text.trim().is_empty() {
            inner.store.present(stored);
            return Outcome::Empty;
        }
        {
            let mut watch = lock(&inner.watch);
            // What was erased is forgotten with it: the same text is stored again after.
            let erasures = inner.store.erasures();
            if watch.erasures != erasures {
                watch.erasures = erasures;
                watch.last.clear();
            }
            if watch
                .last
                .iter()
                .any(|(window, last)| window == identity && *last == text)
            {
                drop(watch);
                inner.store.present(stored);
                return Outcome::Same;
            }
        }
        stored.text.clone_from(&text);
        if let Err(e) = inner.store.keep(stored) {
            eprintln!("screen text: not kept: {}", e.kind());
            return Outcome::Failed("the read could not be written");
        }
        remember(&mut lock(&inner.watch).last, identity.clone(), text);
        lock(&inner.status).last_read = Some(time);
        Outcome::Stored
    }

    /// Tells that the person is in a window that is not allowed: the application only.
    fn not_allowed(&self, reading: &Reading) -> Outcome {
        let inner = &self.0;
        let Some(time) = rfc3339(inner.clock.now()) else {
            return Outcome::Failed("the time of the read");
        };
        let (application, bundle_id) = reading
            .app
            .as_ref()
            .map(|app| (app.name.clone(), app.bundle_id.clone()))
            .unwrap_or_default();
        inner.store.present(ScreenText {
            time,
            application,
            bundle_id,
            title: String::new(),
            address: None,
            private: false,
            text: String::new(),
        });
        Outcome::NotAllowed
    }

    /// Notes how the step went, for the status row, and says on stderr once why nothing is read.
    fn show(&self, outcome: Outcome) {
        let mut status = lock(&self.0.status);
        match outcome {
            Outcome::Stored | Outcome::Same | Outcome::Empty => {
                status.shown = Shown::Reading;
                status.told = None;
            }
            Outcome::NeedsPermission => {
                status.shown = Shown::NeedsPermission;
                if status.told != Some(Shown::NeedsPermission) {
                    eprintln!("screen text: not read: a permission is missing");
                    status.told = Some(Shown::NeedsPermission);
                }
            }
            Outcome::Failed(reason) => {
                status.shown = Shown::Failed(reason);
                if status.told != Some(Shown::Failed(reason)) {
                    eprintln!("screen text: not read: {reason}");
                    status.told = Some(Shown::Failed(reason));
                }
            }
            Outcome::Waiting
            | Outcome::Changed
            | Outcome::NotAllowed
            | Outcome::Absent
            | Outcome::Off => {}
        }
    }

    /// The `screen_text` row of the `status` answer: a state, the reason when it is not
    /// collecting, and the time of the last read. Never a title, an address or a text.
    #[must_use]
    pub fn status(&self) -> Value {
        let status = lock(&self.0.status);
        let (state, reason) = match (self.off_reason(), status.shown) {
            (Some(reason), _) => ("off", Some(reason)),
            (None, Shown::NeedsPermission) => ("needs_permission", Some("a permission is missing")),
            (None, Shown::Failed(code)) => ("failed", Some(code)),
            (None, _) => ("collecting", None),
        };
        let mut row = json!({ "state": state });
        if let Some(reason) = reason {
            row["reason"] = reason.into();
        }
        if let Some(last) = &status.last_read {
            row["last_read"] = last.clone().into();
        }
        row
    }

    /// Takes a step every [`Timing::poll`], on a thread of its own, until the returned sender is
    /// dropped. A computer that cannot read starts no thread.
    #[must_use]
    pub fn spawn(&self) -> Sender<()> {
        let (alive, stop) = mpsc::channel::<()>();
        if !(self.0.signals.supported() && self.0.text.supported()) {
            return alive;
        }
        let reads = self.clone();
        thread::spawn(move || {
            loop {
                let _outcome = reads.step(Instant::now());
                match stop.recv_timeout(reads.0.timing.poll) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
            }
        });
        alive
    }
}

/// Remembers `text` as the last read of `window`, and lets the oldest go beyond [`REMEMBERED`].
fn remember(last: &mut VecDeque<(Identity, String)>, window: Identity, text: String) {
    last.retain(|(known, _)| *known != window);
    last.push_back((window, text));
    while last.len() > REMEMBERED {
        last.pop_front();
    }
}
