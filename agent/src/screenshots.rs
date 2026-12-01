//! Screenshots at random moments: while the person has switched `collection.screen` on and is at
//! the computer, the agent takes a screenshot of the screen at moments that come at random, and
//! hands it to a [`Reader`].
//!
//! * The moments are those of a Poisson process: the time from one to the next is drawn from an
//!   exponential distribution with the mean the config gives (`screenshots.mean_seconds` in the
//!   settings file, see [`Settings::screenshot_mean`]). Nothing the person does can line up with
//!   moments like that, and the screenshots of any stretch of time, counted and multiplied by the
//!   mean, are an unbiased measure of how long the stretch was. The next moment is counted from the
//!   last moment, not from the end of the work it started, so the work does not stretch the mean
//!   ([`Schedule`]).
//! * A moment takes a screenshot only when the switch is on and the person is present: the screen
//!   is on and not locked, and the last input is not older than the idle limit the screen samples
//!   use (see [`Signals::present`]). The idle rule alone decides: a person in a call, with no input
//!   for longer than the limit, is away here, though the time on screen counts a call as present.
//!   At any other moment nothing is taken: the moment passes, it is not moved to a later time, so
//!   that the rate per second of the person's presence stays one over the mean.
//! * The screenshot comes from a [`Camera`]: the program of each platform gives one, and the tests
//!   give a fake. A call to it is bounded in time, the way the calls to the signals are (see
//!   [`crate::screen`]).
//! * The screenshot is only in memory: it goes to the [`Reader`], which looks at it and lets it
//!   go. No code here writes one anywhere. The reader of this version, [`ShotTimes`], keeps the
//!   time of the screenshot and nothing else, in `records/screenshots/<day>.jsonl` (the day is
//!   the local calendar day), user-only like the rest of the data directory. The readers of
//!   session logs skip this folder.
//!
//! What a screenshot shows is never logged, put in an error or sent over the socket: [`Screenshot`]
//! hides its pixels in `Debug`, and every reason given for a moment that took nothing is a fixed
//! text.

use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::erase::OwnStore;
use crate::follow::rfc3339;
use crate::records::{
    FileSink, SCREENSHOT_SOURCE, ends_cleanly, private_dirs, private_options, read_lines,
    sync_chain,
};
use crate::screen::{
    self, Clock, Failure, Reasons, SIGNALS_REASONS, Signals, SystemClock, bounded_call, local_day,
};
use crate::settings::Settings;
use crate::sync::lock;

/// The longest a call to the signals may take.
pub const SIGNALS_LIMIT: Duration = screen::CALL_LIMIT;
/// The longest a screenshot may take.
pub const CAPTURE_LIMIT: Duration = Duration::from_secs(5);
/// The shortest time between two moments: two screenshots within this time are one screenshot.
/// It moves the mean by under half a percent at the shortest mean the settings allow.
pub const MIN_GAP: Duration = Duration::from_secs(1);
/// Calls to the signals, and to the camera, that did not return yet, at most. While this many are
/// out, no new call of that kind is made.
pub const MAX_STUCK: usize = screen::MAX_STUCK;

/// The reasons of a call to the camera.
const CAMERA_REASONS: Reasons = Reasons {
    stuck: "the camera is still stuck",
    late: "the camera did not answer in time",
    stopped: "the camera stopped unexpectedly",
};

/// What the screen showed at one moment: pixels in memory.
///
/// A pixel is 4 bytes of 8 bits each, in the order the system gives (blue, green, red, alpha on a
/// Mac, which the camera does not check), `bytes_per_row` bytes to a row of the image, `height`
/// rows. The value is never written to a file by this crate; whoever holds it lets it go when
/// done.
pub struct Screenshot {
    pub width: usize,
    pub height: usize,
    pub bytes_per_row: usize,
    pub pixels: Vec<u8>,
}

// Never prints a pixel: only the size.
impl fmt::Debug for Screenshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Screenshot")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// What takes the screenshots.
pub trait Camera: Send + Sync {
    /// Whether this computer can take screenshots at all. It is asked without a time bound, from
    /// any thread: it must be a constant, cheap answer.
    fn supported(&self) -> bool;

    /// A screenshot of the screen now. It never raises the system's prompt for a permission. May
    /// block: the sampler bounds it.
    ///
    /// # Errors
    /// [`Failure::NeedsPermission`] when the person has not given the permission the screen
    /// needs, else [`Failure::Failed`] with a fixed code.
    fn capture(&self) -> Result<Screenshot, Failure>;
}

/// The camera of a computer that has none yet: unsupported, so no screenshot is ever taken.
pub struct NoCamera;

impl Camera for NoCamera {
    fn supported(&self) -> bool {
        false
    }

    fn capture(&self) -> Result<Screenshot, Failure> {
        Err(Failure::Failed("unsupported"))
    }
}

/// The camera of this computer: the Mac's on a Mac, else none.
#[must_use]
pub fn platform_camera() -> Arc<dyn Camera> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(crate::mac_screenshot::MacCamera)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Arc::new(NoCamera)
    }
}

/// What is done with a screenshot.
pub trait Reader: Send + Sync {
    /// Looks at the screenshot taken at `at`. It is the reader's to look at and let go: it is never
    /// written to disk, and a reader keeps only what it takes from it. The call is on the thread
    /// of the sampler and is not bounded in time: a reader that takes long hands the work to a
    /// thread of its own.
    ///
    /// # Errors
    /// Fails when what the reader keeps could not be written.
    fn read(&self, shot: Screenshot, at: SystemTime) -> io::Result<()>;
}

/// A source of random numbers, so that the tests can give their own.
pub trait Random: Send + Sync {
    /// A number in `(0, 1]`, uniform; `None` when none could be had.
    fn unit(&self) -> Option<f64>;
}

/// The system's random numbers.
pub struct SystemRandom;

impl Random for SystemRandom {
    #[allow(clippy::cast_precision_loss)] // 53 bits are what an f64 holds, so none are lost
    fn unit(&self) -> Option<f64> {
        let bits = getrandom::u64().ok()? >> 11;
        Some((bits + 1) as f64 / (1_u64 << 53) as f64)
    }
}

/// The time to the next moment: exponential with the given mean, from a uniform `unit` in
/// `(0, 1]`, and never shorter than [`MIN_GAP`] (or than the mean, when that is shorter).
#[must_use]
pub fn gap(mean: Duration, unit: f64) -> Duration {
    // `ln` of the inverse is not negative for a unit in `(0, 1]` and never `-0.0`; a number that is
    // no unit (zero, above one, not a number) gives an infinite, negative or non-number time,
    // which is not a time, so the mean stands.
    let seconds = mean.as_secs_f64() * unit.recip().ln();
    Duration::try_from_secs_f64(seconds)
        .unwrap_or(mean)
        .max(MIN_GAP.min(mean))
}

/// The moments, one after the other, each counted from the one before.
pub struct Schedule {
    mean: Duration,
    random: Arc<dyn Random>,
    last: Instant,
}

impl Schedule {
    /// A schedule whose first moment comes one gap after `start`.
    #[must_use]
    pub fn new(mean: Duration, random: Arc<dyn Random>, start: Instant) -> Self {
        Self {
            mean,
            random,
            last: start,
        }
    }

    /// The next moment, one gap after the last. When that is already past at `now` (the computer
    /// slept, or the work took longer than the gap) it is not made up for: the gap is counted
    /// from `now` instead, which a process without memory allows. `None` when no random number
    /// came: no moment is made then, and the caller asks again after one mean, not at a fixed
    /// rhythm that something else could line up with.
    pub fn next(&mut self, now: Instant) -> Option<Instant> {
        let gap = gap(self.mean, self.random.unit()?);
        let due = self.last + gap;
        self.last = if due > now { due } else { now + gap };
        Some(self.last)
    }
}

/// What one moment came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// A screenshot was taken and given to the reader.
    Taken,
    /// Nothing is taken: the switch is off, or this computer cannot.
    Off,
    /// The screen is locked or dark, or the person is away.
    Absent,
    /// The permission to see the screen is missing.
    NeedsPermission,
    /// Any other reason, as a fixed text.
    Failed(&'static str),
}

struct Inner {
    settings: Settings,
    signals: Arc<dyn Signals>,
    camera: Arc<dyn Camera>,
    reader: Arc<dyn Reader>,
    clock: Arc<dyn Clock>,
    random: Arc<dyn Random>,
    timing: Timing,
    /// A permit for each call that may be out: it is given back when the call ends, also by a
    /// panic.
    signals_out: Arc<Semaphore>,
    captures_out: Arc<Semaphore>,
    /// The last failure that was told, so that a permission that stays missing is told once.
    told: Mutex<Option<Moment>>,
}

/// The sampler of the screenshots. Clones are the same sampler.
#[derive(Clone)]
pub struct Screenshots(Arc<Inner>);

/// The times a sampler works by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// The mean time between two moments.
    pub mean: Duration,
    /// The longest a call to the signals may take.
    pub signals_limit: Duration,
    /// The longest a screenshot may take.
    pub capture_limit: Duration,
}

impl Timing {
    /// The limits of the program, with the given mean.
    #[must_use]
    pub fn with_mean(mean: Duration) -> Self {
        Self {
            mean,
            signals_limit: SIGNALS_LIMIT,
            capture_limit: CAPTURE_LIMIT,
        }
    }
}

impl Screenshots {
    /// A sampler on the system clock and the system's random numbers, with the mean time between
    /// the moments from the settings, read now.
    #[must_use]
    pub fn new(
        settings: Settings,
        signals: Arc<dyn Signals>,
        camera: Arc<dyn Camera>,
        reader: Arc<dyn Reader>,
    ) -> Self {
        let timing = Timing::with_mean(settings.screenshot_mean());
        Self::with_parts(
            settings,
            signals,
            camera,
            reader,
            Arc::new(SystemClock),
            Arc::new(SystemRandom),
            timing,
        )
    }

    /// Like [`Screenshots::new`], with the clock, the random numbers and the times given.
    #[must_use]
    pub fn with_parts(
        settings: Settings,
        signals: Arc<dyn Signals>,
        camera: Arc<dyn Camera>,
        reader: Arc<dyn Reader>,
        clock: Arc<dyn Clock>,
        random: Arc<dyn Random>,
        timing: Timing,
    ) -> Self {
        Self(Arc::new(Inner {
            settings,
            signals,
            camera,
            reader,
            clock,
            random,
            timing,
            signals_out: Arc::new(Semaphore::new(MAX_STUCK)),
            captures_out: Arc::new(Semaphore::new(MAX_STUCK)),
            told: Mutex::new(None),
        }))
    }

    /// Whether a screenshot may be taken now as far as the switches go.
    fn collecting(&self) -> bool {
        let inner = &self.0;
        inner.signals.supported()
            && inner.camera.supported()
            && inner.settings.collects(screen::SOURCE)
    }

    /// One moment: a screenshot is taken when the switch is on and the person is present, and
    /// handed to the reader. Meant for one thread at a time (the loop of [`Screenshots::spawn`]).
    #[must_use]
    pub fn moment(&self) -> Moment {
        let moment = self.take();
        self.tell(moment);
        moment
    }

    fn take(&self) -> Moment {
        let inner = &self.0;
        if !self.collecting() {
            return Moment::Off;
        }
        match bounded_call(
            &inner.signals,
            &inner.signals_out,
            inner.timing.signals_limit,
            &SIGNALS_REASONS,
            Signals::present,
        ) {
            Err(reason) | Ok(Err(Failure::Failed(reason))) => return Moment::Failed(reason),
            Ok(Err(Failure::NeedsPermission)) => return Moment::NeedsPermission,
            Ok(Ok(false)) => return Moment::Absent,
            Ok(Ok(true)) => {}
        }
        let shot = match bounded_call(
            &inner.camera,
            &inner.captures_out,
            inner.timing.capture_limit,
            &CAMERA_REASONS,
            Camera::capture,
        ) {
            Err(reason) | Ok(Err(Failure::Failed(reason))) => return Moment::Failed(reason),
            Ok(Err(Failure::NeedsPermission)) => return Moment::NeedsPermission,
            Ok(Ok(shot)) => shot,
        };
        // Collection may have gone off while the call ran: the screenshot is let go unread.
        if !self.collecting() {
            return Moment::Off;
        }
        match inner.reader.read(shot, inner.clock.now()) {
            Ok(()) => Moment::Taken,
            Err(e) => {
                eprintln!("screenshots: not kept: {}", e.kind());
                Moment::Failed("the time of the screenshot could not be written")
            }
        }
    }

    /// Says on stderr, once, why screenshots are not being taken, until one is taken again.
    fn tell(&self, moment: Moment) {
        let mut told = lock(&self.0.told);
        match moment {
            Moment::Taken => *told = None,
            Moment::Off | Moment::Absent => {}
            Moment::NeedsPermission | Moment::Failed(_) if *told == Some(moment) => {}
            Moment::NeedsPermission => {
                eprintln!("screenshots: not taken: a permission is missing");
                *told = Some(moment);
            }
            Moment::Failed(reason) => {
                eprintln!("screenshots: not taken: {reason}");
                *told = Some(moment);
            }
        }
    }

    /// Takes a screenshot at each moment, on a thread of its own, until the returned sender is
    /// dropped.
    #[must_use]
    pub fn spawn(&self) -> Sender<()> {
        let (alive, stop) = mpsc::channel::<()>();
        // Both answers are constant: on a computer that cannot, no thread is started.
        if !(self.0.signals.supported() && self.0.camera.supported()) {
            return alive;
        }
        let shots = self.clone();
        thread::spawn(move || {
            let mut schedule = Schedule::new(
                shots.0.timing.mean,
                Arc::clone(&shots.0.random),
                Instant::now(),
            );
            loop {
                let now = Instant::now();
                let Some(due) = schedule.next(now) else {
                    match stop.recv_timeout(shots.0.timing.mean) {
                        Err(RecvTimeoutError::Timeout) => continue,
                        _ => break,
                    }
                };
                match stop.recv_timeout(due.saturating_duration_since(now)) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
                let _moment = shots.moment();
            }
        });
        alive
    }
}

/// One line of a day's file: the time of a screenshot, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shot {
    pub time: String,
}

/// The lines of a day's file, in order; a torn line is skipped and a missing file has none.
///
/// # Errors
/// Fails when the file cannot be read.
pub fn read_file(path: &Path) -> io::Result<Vec<Shot>> {
    read_lines::<Shot>(path)
}

struct Times {
    data_dir: PathBuf,
    dir: PathBuf,
    /// Held while a line is written or the files are removed.
    writing: Mutex<()>,
}

/// The reader that keeps the time of each screenshot and lets the image go: one line a screenshot
/// in the file of its day. Clones are the same store.
#[derive(Clone)]
pub struct ShotTimes(Arc<Times>);

impl ShotTimes {
    /// A store that keeps its files under `data_dir`. Nothing is created until the first time.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self(Arc::new(Times {
            data_dir: data_dir.to_owned(),
            dir: data_dir.join("records").join(SCREENSHOT_SOURCE),
            writing: Mutex::new(()),
        }))
    }

    /// The file of `day` (`YYYY-MM-DD`).
    #[must_use]
    pub fn day_path(&self, day: &str) -> PathBuf {
        self.0.dir.join(format!("{day}.jsonl"))
    }

    fn write(&self, at: SystemTime) -> io::Result<()> {
        let time = rfc3339(at).ok_or_else(|| io::Error::other("time"))?;
        let mut bytes = serde_json::to_vec(&Shot { time }).map_err(io::Error::other)?;
        bytes.push(b'\n');
        let path = self.day_path(&local_day(at));
        let _writing = lock(&self.0.writing);
        let new_dir = !self.0.dir.exists();
        private_dirs(&self.0.data_dir, &self.0.dir)?;
        let mut file = private_options()
            .read(true)
            .append(true)
            .create(true)
            .open(&path)?;
        let created = file.metadata()?.len() == 0;
        // A torn last line (a crash in the middle of a write) is left as it is: it is skipped by
        // the readers, and this line starts on a line of its own.
        if !ends_cleanly(&mut file)? {
            bytes.insert(0, b'\n');
        }
        file.write_all(&bytes)?;
        file.sync_data()?;
        // A first write made the folders: their entries are made durable, the data directory last.
        if new_dir || created {
            sync_chain(&path, &self.0.data_dir)?;
        }
        Ok(())
    }
}

impl Reader for ShotTimes {
    fn read(&self, shot: Screenshot, at: SystemTime) -> io::Result<()> {
        // The image is not looked at and not kept: it goes here, with nothing taken from it.
        drop(shot);
        self.write(at)
    }
}

impl OwnStore for ShotTimes {
    fn name(&self) -> &'static str {
        "the times of the screenshots"
    }

    fn erase(&self) -> Result<(), String> {
        let _writing = lock(&self.0.writing);
        FileSink::new(&self.0.data_dir)
            .delete_source(SCREENSHOT_SOURCE)
            .map_err(|_| "the screenshot time files could not be removed".to_owned())
    }
}
