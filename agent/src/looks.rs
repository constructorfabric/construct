//! Looks at the front window at random moments: while the person has switched `collection.screen`
//! on, the agent looks, at moments that come at random, at what is in front of the person, and
//! keeps the time of the look and the chat it shows, if it shows one. The Time tracker counts the
//! time of the AI chats with them (see [`crate::activity::rules::with_looks`]).
//!
//! * The moments are those of a Poisson process with a mean of [`MEAN`], drawn the way the
//!   screenshots draw theirs ([`Schedule`]): nothing the person does can line up with them, and the
//!   looks of any stretch of time, counted and multiplied by the mean, measure it.
//! * A moment looks only when the switch is on. The person is present when the screen is on and not
//!   locked and the last input is not older than the idle limit of the screen samples (see
//!   [`Signals::present`]). A person who is away looks at no chat: that is a look with no chat, and
//!   a chat that works while the person is away gets no time from it. That look is kept only while
//!   the last read of a window worked: a permission that is missing or a read that fails must not
//!   take the minutes of the logs away on the strength of looks that never could have named a
//!   chat. When the switch is off, or a permission is missing, or a read fails, no look is kept at
//!   all, and the time of that stretch is what the logs give.
//! * A present person has the text of the front window read ([`WindowText`], through Accessibility
//!   on a Mac), and the chat stored on this computer that the text shows is named
//!   ([`ChatIndex::name`]). The text is only in memory: it is matched and let go. No code here
//!   writes it, logs it, or puts it in an error; the kept line holds the time and the name of the
//!   chat (its tool and session) and nothing else.
//! * The kept lines are in `records/looks/<day>.jsonl` (the day is the local calendar day),
//!   user-only like the rest of the data directory. The readers of session logs skip this folder,
//!   and erasing the data removes it, with the folder of the times of the screenshots of an
//!   earlier version.
//!
//! No screenshot is taken and nothing is sent anywhere: the look is made on this computer.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::activity::rules::Look;
use crate::chat_match::{ChatIndex, second_of};
use crate::erase::OwnStore;
use crate::follow::rfc3339;
use crate::records::{FileSink, LOOK_SOURCE, SCREENSHOT_SOURCE, append_line, read_lines};
use crate::screen::{
    self, Clock, Failure, Reasons, SIGNALS_REASONS, Signals, SystemClock, bounded_call, local_day,
};
use crate::screenshots::{MAX_STUCK, Random, Schedule, SystemRandom};
use crate::settings::Settings;
use crate::sync::lock;

/// The mean time between two looks.
pub const MEAN: Duration = Duration::from_secs(40);
/// The longest a call to the signals may take.
pub const SIGNALS_LIMIT: Duration = screen::CALL_LIMIT;
/// The longest the reading of a window may take.
pub const READ_LIMIT: Duration = Duration::from_secs(3);

/// The reasons of a call to the reader of the text of a window.
pub(crate) const TEXT_REASONS: Reasons = Reasons {
    stuck: "the reader of the window is still stuck",
    late: "the reader of the window did not answer in time",
    stopped: "the reader of the window stopped unexpectedly",
};

/// What reads the text of the front window.
pub trait WindowText: Send + Sync {
    /// Whether this computer can read the text of a window at all. It is asked without a time
    /// bound, from any thread: it must be a constant, cheap answer.
    fn supported(&self) -> bool;

    /// The text the front window shows now, or an empty text when it shows none. It never raises
    /// the system's prompt for a permission. May block: the sampler bounds it.
    ///
    /// # Errors
    /// [`Failure::NeedsPermission`] when the person has not given the permission the text needs,
    /// else [`Failure::Failed`] with a fixed code. Neither holds any of the text.
    fn read(&self) -> Result<String, Failure>;
}

/// The reader of a computer that has none yet: unsupported, so no look is ever made.
pub struct NoWindowText;

impl WindowText for NoWindowText {
    fn supported(&self) -> bool {
        false
    }

    fn read(&self) -> Result<String, Failure> {
        Err(Failure::Failed("unsupported"))
    }
}

/// The reader of this computer: the Mac's on a Mac, else none.
#[must_use]
pub fn platform_window_text() -> Arc<dyn WindowText> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(crate::mac_window_text::MacWindowText::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Arc::new(NoWindowText)
    }
}

/// What hears of a look when it is kept. It must not block.
pub type Observer = Arc<dyn Fn(&Look) + Send + Sync>;

/// One line of a day's file: the time of a look and the chat it showed, none when it showed none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookLine {
    pub time: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tool: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
}

impl LookLine {
    /// The look the line says; `None` when its time is not a time.
    #[must_use]
    pub fn look(&self) -> Option<Look> {
        Some(Look {
            second: second_of(&self.time)?,
            chat: (!self.tool.is_empty()).then(|| (self.tool.clone(), self.session.clone())),
        })
    }
}

/// The looks of a day's file, in order; a torn line and a line with no usable time are skipped,
/// and a missing file has none.
///
/// # Errors
/// Fails when the file cannot be read.
pub fn read_file(path: &Path) -> io::Result<Vec<Look>> {
    Ok(read_lines::<LookLine>(path)?
        .iter()
        .filter_map(LookLine::look)
        .collect())
}

struct Times {
    data_dir: PathBuf,
    dir: PathBuf,
    /// Held while a line is written or the files are removed.
    writing: Mutex<()>,
    observer: Mutex<Option<Observer>>,
}

/// The store that keeps each look as one line in the file of its day. Clones are the same store.
#[derive(Clone)]
pub struct LookTimes(Arc<Times>);

impl LookTimes {
    /// A store that keeps its files under `data_dir`. Nothing is created until the first look.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self(Arc::new(Times {
            data_dir: data_dir.to_owned(),
            dir: data_dir.join("records").join(LOOK_SOURCE),
            writing: Mutex::new(()),
            observer: Mutex::new(None),
        }))
    }

    /// The file of `day` (`YYYY-MM-DD`).
    #[must_use]
    pub fn day_path(&self, day: &str) -> PathBuf {
        self.0.dir.join(format!("{day}.jsonl"))
    }

    /// Sets what hears of each look kept from now on.
    pub fn set_observer(&self, observer: Observer) {
        *lock(&self.0.observer) = Some(observer);
    }

    /// Keeps a look at `at` that showed `chat` (`(tool, session)`), or no chat, and tells the
    /// observer.
    ///
    /// # Errors
    /// Fails when the line could not be written.
    pub fn record(&self, at: SystemTime, chat: Option<&(String, String)>) -> io::Result<()> {
        let time = rfc3339(at).ok_or_else(|| io::Error::other("time"))?;
        let line = LookLine {
            time,
            tool: chat.map(|(tool, _)| tool.clone()).unwrap_or_default(),
            session: chat.map(|(_, session)| session.clone()).unwrap_or_default(),
        };
        let look = line
            .look()
            .ok_or_else(|| io::Error::other("time of a look"))?;
        let mut bytes = serde_json::to_vec(&line).map_err(io::Error::other)?;
        bytes.push(b'\n');
        let path = self.day_path(&local_day(at));
        {
            let _writing = lock(&self.0.writing);
            append_line(&self.0.data_dir, &self.0.dir, &path, &bytes)?;
        }
        let observer = lock(&self.0.observer).clone();
        if let Some(observer) = observer {
            observer(&look);
        }
        Ok(())
    }
}

impl OwnStore for LookTimes {
    fn name(&self) -> &'static str {
        "the looks at the screen"
    }

    fn erase(&self) -> Result<(), String> {
        let _writing = lock(&self.0.writing);
        let mut sink = FileSink::new(&self.0.data_dir);
        // The folder of the times of the screenshots of an earlier version goes with it.
        for source in [LOOK_SOURCE, SCREENSHOT_SOURCE] {
            sink.delete_source(source)
                .map_err(|_| "the look files could not be removed".to_owned())?;
        }
        Ok(())
    }
}

/// What one moment came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// A look was kept, and the person was present and the window showed a chat.
    Named,
    /// A look was kept, and the person was present and the window showed no chat.
    Unnamed,
    /// A look was kept: the person is away.
    Away,
    /// The person is away and the last read of a window did not work (or none was made yet), so
    /// nothing is kept: the logs decide that stretch.
    Waiting,
    /// Nothing is kept: the switch is off, or this computer cannot.
    Off,
    /// The permission to read the window is missing.
    NeedsPermission,
    /// Any other reason, as a fixed text.
    Failed(&'static str),
}

/// The times a sampler works by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// The mean time between two moments.
    pub mean: Duration,
    /// The longest a call to the signals may take.
    pub signals_limit: Duration,
    /// The longest the reading of a window may take.
    pub read_limit: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            mean: MEAN,
            signals_limit: SIGNALS_LIMIT,
            read_limit: READ_LIMIT,
        }
    }
}

struct Inner {
    settings: Settings,
    signals: Arc<dyn Signals>,
    text: Arc<dyn WindowText>,
    chats: Arc<ChatIndex>,
    times: LookTimes,
    clock: Arc<dyn Clock>,
    random: Arc<dyn Random>,
    timing: Timing,
    /// A permit for each call that may be out: it is given back when the call ends, also by a
    /// panic.
    signals_out: Arc<Semaphore>,
    reads_out: Arc<Semaphore>,
    /// The last failure that was told, so that a permission that stays missing is told once.
    told: Mutex<Option<Moment>>,
    /// Whether the last read of a window worked: only then does the absence of the person say
    /// that no chat was in front of them.
    reading: AtomicBool,
}

/// The sampler of the looks. Clones are the same sampler.
#[derive(Clone)]
pub struct Looks(Arc<Inner>);

impl Looks {
    /// A sampler on the system clock and the system's random numbers.
    #[must_use]
    pub fn new(
        settings: Settings,
        signals: Arc<dyn Signals>,
        text: Arc<dyn WindowText>,
        chats: Arc<ChatIndex>,
        times: LookTimes,
    ) -> Self {
        Self::with_parts(
            settings,
            signals,
            text,
            chats,
            times,
            Arc::new(SystemClock),
            Arc::new(SystemRandom),
            Timing::default(),
        )
    }

    /// Like [`Looks::new`], with the clock, the random numbers and the times given.
    #[must_use]
    #[allow(clippy::too_many_arguments)] // each is a part the tests replace
    pub fn with_parts(
        settings: Settings,
        signals: Arc<dyn Signals>,
        text: Arc<dyn WindowText>,
        chats: Arc<ChatIndex>,
        times: LookTimes,
        clock: Arc<dyn Clock>,
        random: Arc<dyn Random>,
        timing: Timing,
    ) -> Self {
        Self(Arc::new(Inner {
            settings,
            signals,
            text,
            chats,
            times,
            clock,
            random,
            timing,
            signals_out: Arc::new(Semaphore::new(MAX_STUCK)),
            reads_out: Arc::new(Semaphore::new(MAX_STUCK)),
            told: Mutex::new(None),
            reading: AtomicBool::new(false),
        }))
    }

    /// Whether a look may be made now as far as the switches go.
    fn collecting(&self) -> bool {
        let inner = &self.0;
        inner.signals.supported()
            && inner.text.supported()
            && inner.settings.collects(screen::SOURCE)
    }

    /// One moment: a look is kept when the switch is on and the text of the window could be read
    /// (or the person is away). Meant for one thread at a time (the loop of [`Looks::spawn`]).
    #[must_use]
    pub fn moment(&self) -> Moment {
        let moment = self.look();
        self.tell(moment);
        moment
    }

    fn look(&self) -> Moment {
        let inner = &self.0;
        if !self.collecting() {
            // A switch that was off has to see a read work again before an absence counts.
            inner.reading.store(false, Ordering::Relaxed);
            return Moment::Off;
        }
        let present = match bounded_call(
            &inner.signals,
            &inner.signals_out,
            inner.timing.signals_limit,
            &SIGNALS_REASONS,
            Signals::present,
        ) {
            Err(reason) | Ok(Err(Failure::Failed(reason))) => return Moment::Failed(reason),
            Ok(Err(Failure::NeedsPermission)) => return Moment::NeedsPermission,
            Ok(Ok(present)) => present,
        };
        let at = inner.clock.now();
        let named = if present {
            let text = match bounded_call(
                &inner.text,
                &inner.reads_out,
                inner.timing.read_limit,
                &TEXT_REASONS,
                WindowText::read,
            ) {
                Err(reason) | Ok(Err(Failure::Failed(reason))) => {
                    inner.reading.store(false, Ordering::Relaxed);
                    return Moment::Failed(reason);
                }
                Ok(Err(Failure::NeedsPermission)) => {
                    inner.reading.store(false, Ordering::Relaxed);
                    return Moment::NeedsPermission;
                }
                Ok(Ok(text)) => text,
            };
            inner.reading.store(true, Ordering::Relaxed);
            let second = at
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0));
            // The text is matched here and let go: it goes no further than this.
            Some(inner.chats.name(&text, second))
        } else if inner.reading.load(Ordering::Relaxed) {
            None
        } else {
            return Moment::Waiting;
        };
        // Collection may have gone off while the calls ran: nothing is kept then.
        if !self.collecting() {
            return Moment::Off;
        }
        let chat = named.clone().flatten();
        if let Err(e) = inner.times.record(at, chat.as_ref()) {
            eprintln!("looks: not kept: {}", e.kind());
            return Moment::Failed("the look could not be written");
        }
        match named {
            None => Moment::Away,
            Some(Some(_)) => Moment::Named,
            Some(None) => Moment::Unnamed,
        }
    }

    /// Says on stderr, once, why looks are not being made, until one is made again.
    fn tell(&self, moment: Moment) {
        let mut told = lock(&self.0.told);
        match moment {
            Moment::Named | Moment::Unnamed | Moment::Away => *told = None,
            Moment::Off | Moment::Waiting => {}
            Moment::NeedsPermission | Moment::Failed(_) if *told == Some(moment) => {}
            Moment::NeedsPermission => {
                eprintln!("looks: not made: a permission is missing");
                *told = Some(moment);
            }
            Moment::Failed(reason) => {
                eprintln!("looks: not made: {reason}");
                *told = Some(moment);
            }
        }
    }

    /// Makes a look at each moment, on a thread of its own, until the returned sender is dropped.
    #[must_use]
    pub fn spawn(&self) -> Sender<()> {
        let (alive, stop) = mpsc::channel::<()>();
        // Both answers are constant: on a computer that cannot, no thread is started.
        if !(self.0.signals.supported() && self.0.text.supported()) {
            return alive;
        }
        let looks = self.clone();
        thread::spawn(move || {
            let mut schedule = Schedule::new(
                looks.0.timing.mean,
                Arc::clone(&looks.0.random),
                Instant::now(),
            );
            loop {
                let now = Instant::now();
                let Some(due) = schedule.next(now) else {
                    match stop.recv_timeout(looks.0.timing.mean) {
                        Err(RecvTimeoutError::Timeout) => continue,
                        _ => break,
                    }
                };
                match stop.recv_timeout(due.saturating_duration_since(now)) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
                let _moment = looks.moment();
            }
        });
        alive
    }
}
