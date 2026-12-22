//! The screenshots at random moments: the sampler on a fake clock, fake signals, a fake camera and
//! fake random numbers, the reader that keeps the times, and the erasure, with real settings on a
//! temporary directory. On a Mac with the Screen Recording grant, one test takes a real
//! screenshot (it is ignored by default, as a run cannot give the grant).
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use construct_agent::erase::{OwnStore, own_stores};
use construct_agent::records::FileSink;
use construct_agent::screen::{Clock, Failure, Grant, Reading, Signals};
use construct_agent::screenshots::{
    Camera, MIN_GAP, Moment, NoCamera, Random, Reader, Schedule, Screenshot, Screenshots, Shot,
    ShotTimes, SystemRandom, Timing, gap, read_file,
};
use construct_agent::settings::{Settings, Update};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A directory of its own, with the settings in `config` and the data in `data`.
struct Dirs {
    root: PathBuf,
}

impl Dirs {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "construct-screenshots-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    /// The settings of a person who has answered the first-start question.
    fn settings(&self) -> Settings {
        let settings = Settings::open(&self.root.join("config")).unwrap();
        set(&settings, r#"{"answered":true}"#);
        settings
    }

    fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    fn times_dir(&self) -> PathBuf {
        self.data().join("records").join("screenshots")
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn set(settings: &Settings, json: &str) {
    settings.apply(Update::parse(json).unwrap()).unwrap();
}

fn screen_on(settings: &Settings) {
    set(settings, r#"{"collection":{"screen":true}}"#);
}

/// Noon of a local day, so that a test of a few hours does not cross local midnight.
fn local_noon() -> SystemTime {
    use chrono::{Local, TimeZone};
    let around =
        chrono::DateTime::<Local>::from(SystemTime::UNIX_EPOCH + Duration::from_hours(500_004));
    let noon = around.date_naive().and_hms_opt(12, 0, 0).unwrap();
    SystemTime::from(Local.from_local_datetime(&noon).earliest().unwrap())
}

/// Waits, for at most a while, until `done` holds.
fn wait_for(done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        if Instant::now() > deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// A clock the test moves.
struct FakeClock(Mutex<SystemTime>);

impl FakeClock {
    fn at_noon() -> Arc<Self> {
        Arc::new(Self(Mutex::new(local_noon())))
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap()
    }
}

/// Signals the test drives: what the person does is set, and every read is counted.
struct FakeSignals {
    supported: bool,
    state: Mutex<Result<Reading, Failure>>,
    reads: AtomicUsize,
    /// While set, a read does not return.
    hung: AtomicBool,
}

impl FakeSignals {
    fn new(supported: bool) -> Arc<Self> {
        Arc::new(Self {
            supported,
            state: Mutex::new(Ok(Reading::default())),
            reads: AtomicUsize::new(0),
            hung: AtomicBool::new(false),
        })
    }

    /// The person: how long ago the last input was, and whether the screen is locked.
    fn person(&self, idle_seconds: u64, locked: bool) {
        *self.state.lock().unwrap() = Ok(Reading {
            idle_seconds,
            locked,
            ..Reading::default()
        });
    }

    fn fail(&self, failure: Failure) {
        *self.state.lock().unwrap() = Err(failure);
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl Signals for FakeSignals {
    fn supported(&self) -> bool {
        self.supported
    }

    fn grants(&self) -> Vec<Grant> {
        Vec::new()
    }

    fn read(&self) -> Result<Reading, Failure> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        while self.hung.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        self.state.lock().unwrap().clone()
    }
}

/// What the fake screen shows: a pattern that no file may ever hold.
const PIXELS: &[u8] = b"WHAT-THE-SCREEN-SHOWS:account-4417-balance-and-a-private-message";

fn picture() -> Screenshot {
    Screenshot {
        width: 4,
        height: 4,
        bytes_per_row: 16,
        pixels: PIXELS.to_vec(),
    }
}

/// A camera the test drives: it counts the screenshots, and can fail, or hang.
struct FakeCamera {
    supported: bool,
    captures: AtomicUsize,
    failure: Mutex<Option<Failure>>,
    /// While set, a capture does not return.
    hung: AtomicBool,
    /// Run in the middle of each capture, before it returns.
    during: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl FakeCamera {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            supported: true,
            captures: AtomicUsize::new(0),
            failure: Mutex::new(None),
            hung: AtomicBool::new(false),
            during: Mutex::new(None),
        })
    }

    fn captures(&self) -> usize {
        self.captures.load(Ordering::SeqCst)
    }

    fn fail_with(&self, failure: Option<Failure>) {
        *self.failure.lock().unwrap() = failure;
    }
}

impl Camera for FakeCamera {
    fn supported(&self) -> bool {
        self.supported
    }

    fn capture(&self) -> Result<Screenshot, Failure> {
        self.captures.fetch_add(1, Ordering::SeqCst);
        if let Some(during) = self.during.lock().unwrap().as_ref() {
            during();
        }
        while self.hung.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        if let Some(failure) = *self.failure.lock().unwrap() {
            return Err(failure);
        }
        Ok(picture())
    }
}

/// A reader that keeps nothing but how many times it was called, and at what time.
#[derive(Default)]
struct Spy {
    times: Mutex<Vec<SystemTime>>,
}

impl Spy {
    fn count(&self) -> usize {
        self.times.lock().unwrap().len()
    }
}

impl Reader for Spy {
    fn read(&self, _shot: Screenshot, at: SystemTime) -> io::Result<()> {
        self.times.lock().unwrap().push(at);
        Ok(())
    }
}

/// Random numbers the test gives, one after the other; none left reads as no number. The time
/// of each ask is kept, as the source itself saw it.
struct Units {
    queue: Mutex<VecDeque<f64>>,
    asked: Mutex<Vec<Instant>>,
}

impl Units {
    fn new(units: &[f64]) -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(units.iter().copied().collect()),
            asked: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// The time between each ask and the one before it.
    fn gaps(&self) -> Vec<Duration> {
        let asked = self.asked.lock().unwrap();
        asked.windows(2).map(|two| two[1] - two[0]).collect()
    }

    /// Adds a number for the calls to come.
    fn give(&self, unit: f64) {
        self.queue.lock().unwrap().push_back(unit);
    }
}

impl Random for Units {
    fn unit(&self) -> Option<f64> {
        self.asked.lock().unwrap().push(Instant::now());
        self.queue.lock().unwrap().pop_front()
    }
}

/// The system's numbers, counted: the source the loop is tested with.
#[derive(Default)]
struct Counting(AtomicUsize);

impl Random for Counting {
    fn unit(&self) -> Option<f64> {
        self.0.fetch_add(1, Ordering::SeqCst);
        SystemRandom.unit()
    }
}

const MEAN: Duration = Duration::from_secs(60);
const SECOND: Duration = Duration::from_secs(1);

fn timing(signals_limit: Duration, capture_limit: Duration) -> Timing {
    Timing {
        mean: MEAN,
        signals_limit,
        capture_limit,
    }
}

struct Rig {
    dirs: Dirs,
    settings: Settings,
    clock: Arc<FakeClock>,
    signals: Arc<FakeSignals>,
    camera: Arc<FakeCamera>,
    spy: Arc<Spy>,
    shots: Screenshots,
}

/// A sampler with the switch on and the person at the computer, which reads into a [`Spy`].
fn rig() -> Rig {
    rig_in(Dirs::new(), timing(SECOND, SECOND), false)
}

/// Like [`rig`], in the given directory; with `times` the reader is the one that keeps the times
/// under its data folder (the [`Spy`] then sees nothing).
fn rig_in(dirs: Dirs, timing: Timing, times: bool) -> Rig {
    let settings = dirs.settings();
    screen_on(&settings);
    let clock = FakeClock::at_noon();
    let signals = FakeSignals::new(true);
    let camera = FakeCamera::new();
    let spy = Arc::new(Spy::default());
    let reader: Arc<dyn Reader> = if times {
        Arc::new(ShotTimes::new(&dirs.data()))
    } else {
        spy.clone()
    };
    let shots = Screenshots::with_parts(
        settings.clone(),
        signals.clone(),
        camera.clone(),
        reader,
        clock.clone(),
        Arc::new(SystemRandom),
        timing,
    );
    Rig {
        dirs,
        settings,
        clock,
        signals,
        camera,
        spy,
        shots,
    }
}

// ---- (a) the moments are random around the mean ----

#[test]
fn the_gap_is_exponential_in_the_unit_and_never_below_the_least() {
    let near = |a: Duration, b: Duration| a.abs_diff(b) < Duration::from_micros(1);
    // The mean is at e^-1, twice the mean at e^-2, and so on.
    assert!(near(gap(MEAN, (-1.0_f64).exp()), MEAN));
    assert!(near(gap(MEAN, (-2.0_f64).exp()), MEAN * 2));
    assert!(near(
        gap(MEAN, 0.5),
        Duration::from_secs_f64(60.0 * 2.0_f64.ln())
    ));
    // Unit 1 is a gap of nothing, which the least gap lifts.
    assert_eq!(gap(MEAN, 1.0), MIN_GAP);
    // The least gap is never above the mean, so a short mean is not stretched.
    assert_eq!(
        gap(Duration::from_millis(20), 1.0),
        Duration::from_millis(20)
    );
    // A number that is no unit gives the mean, and never a panic.
    for odd in [0.0, -1.0, 2.0, f64::NAN, f64::INFINITY] {
        assert_eq!(gap(MEAN, odd), MEAN, "{odd}");
    }
}

/// A count as a number, for counts far below 2^52.
#[allow(clippy::cast_precision_loss)]
fn float(count: usize) -> f64 {
    count as f64
}

fn fraction(part: usize, whole: usize) -> f64 {
    float(part) / float(whole)
}

/// The moments of a schedule that is asked for each as the one before is made, from `start`.
fn moments(random: Arc<dyn Random>, start: Instant, count: usize) -> Vec<Instant> {
    let mut schedule = Schedule::new(MEAN, random, start);
    let mut last = start;
    (0..count)
        .map(|_| {
            last = schedule.next(last).unwrap();
            last
        })
        .collect()
}

#[test]
fn the_moments_are_random_around_the_mean() {
    let start = Instant::now();
    let moments = moments(Arc::new(SystemRandom), start, 50_000);
    let gaps: Vec<Duration> = std::iter::once(start)
        .chain(moments.iter().copied())
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| w[1] - w[0])
        .collect();
    let seconds: Vec<f64> = gaps.iter().map(Duration::as_secs_f64).collect();
    let mean = seconds.iter().sum::<f64>() / float(seconds.len());
    let spread =
        (seconds.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / float(seconds.len())).sqrt();
    // The mean of 50,000 draws is within 0.5% of the mean given; 3% is over six standard errors.
    assert!((mean / 60.0 - 1.0).abs() < 0.03, "mean {mean}");
    // An exponential gap has a spread as large as its mean: a fixed rhythm has none.
    assert!((spread / mean - 1.0).abs() < 0.1, "spread {spread}");
    // 1 - 1/e of the gaps are shorter than the mean.
    let shorter = fraction(seconds.iter().filter(|s| **s < 60.0).count(), seconds.len());
    assert!((shorter - 0.632).abs() < 0.02, "shorter {shorter}");
    assert!(gaps.iter().all(|g| *g >= MIN_GAP));
    // No two gaps are alike, as they would be at a fixed rhythm.
    let alike: HashSet<_> = gaps.iter().collect();
    assert!(alike.len() > 49_000, "{}", alike.len());
}

#[test]
fn the_moments_do_not_line_up_with_a_rhythm_of_the_person() {
    // A person who is at the computer for the first 10 seconds of every minute, which is the
    // mean time between the moments: a fixed rhythm of a minute would see them always or never,
    // random moments see them a sixth of the time, as long as they are there.
    let start = Instant::now();
    let moments = moments(Arc::new(SystemRandom), start, 20_000);
    let present = fraction(
        moments
            .iter()
            .filter(|m| (**m - start).as_secs_f64() % 60.0 < 10.0)
            .count(),
        moments.len(),
    );
    assert!((present - 1.0 / 6.0).abs() < 0.02, "{present}");
}

#[test]
fn the_schedule_follows_the_numbers_it_is_given() {
    let start = Instant::now();
    let units = Units::new(&[(-1.0_f64).exp(), (-2.0_f64).exp()]);
    let mut schedule = Schedule::new(MEAN, units.clone(), start);
    let first = schedule.next(start).unwrap();
    assert!(first.duration_since(start).abs_diff(MEAN) < Duration::from_millis(1));
    // Each gap counts from the moment before, not from when the work of it ended.
    let second = schedule.next(first + Duration::from_secs(3)).unwrap();
    assert!(second.duration_since(first).abs_diff(MEAN * 2) < Duration::from_millis(1));
    // No number: no moment.
    assert_eq!(schedule.next(second), None);
    assert_eq!(units.calls(), 3);
}

#[test]
fn a_moment_that_is_already_past_is_not_made_up_for() {
    let start = Instant::now();
    let mut schedule = Schedule::new(MEAN, Units::new(&[(-1.0_f64).exp()]), start);
    // The computer slept for an hour: the next moment is one gap after waking, not at once.
    let woke = start + Duration::from_hours(1);
    let due = schedule.next(woke).unwrap();
    assert!(due.duration_since(woke).abs_diff(MEAN) < Duration::from_millis(1));
}

#[test]
fn the_loop_takes_screenshots_at_moments_of_its_own_and_stops() {
    let rig = rig();
    let random = Arc::new(Counting::default());
    let shots = Screenshots::with_parts(
        rig.settings.clone(),
        rig.signals.clone(),
        rig.camera.clone(),
        rig.spy.clone(),
        rig.clock.clone(),
        random.clone(),
        Timing {
            mean: Duration::from_millis(30),
            ..timing(SECOND, SECOND)
        },
    );
    let alive = shots.spawn();
    assert!(wait_for(|| rig.spy.count() >= 4));
    drop(alive);
    thread::sleep(Duration::from_millis(300));
    let taken = rig.camera.captures();
    // Every moment came from a number of the random source, and each screenshot went to the reader.
    assert!(random.0.load(Ordering::SeqCst) >= taken);
    assert_eq!(rig.spy.count(), taken);
    // Nothing more comes once the loop is dropped.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.camera.captures(), taken);
}

#[test]
fn no_thread_is_started_where_nothing_can_be_taken() {
    let dirs = Dirs::new();
    let settings = dirs.settings();
    screen_on(&settings);
    let camera = FakeCamera::new();
    let signals = FakeSignals::new(false);
    let shots = Screenshots::with_parts(
        settings,
        signals.clone(),
        camera.clone(),
        Arc::new(Spy::default()),
        FakeClock::at_noon(),
        Arc::new(SystemRandom),
        Timing::with_mean(Duration::from_millis(10)),
    );
    let alive = shots.spawn();
    thread::sleep(Duration::from_millis(100));
    // A thread holds the receiver of the sender; with none started it is closed already.
    assert!(alive.send(()).is_err());
    assert_eq!(camera.captures(), 0);
    assert_eq!(signals.reads(), 0);
}

// ---- (b) nothing is taken while locked or away ----

#[test]
fn a_screenshot_is_taken_while_the_person_is_at_the_computer() {
    let rig = rig();
    rig.signals.person(0, false);
    assert_eq!(rig.shots.moment(), Moment::Taken);
    // The idle limit of the screen time stays 120 seconds: at it the person is still there.
    rig.signals.person(120, false);
    assert_eq!(rig.shots.moment(), Moment::Taken);
    assert_eq!(rig.camera.captures(), 2);
    assert_eq!(rig.spy.count(), 2);
}

#[test]
fn no_screenshot_is_taken_while_the_person_is_away() {
    let rig = rig();
    for idle in [121, 300, 3600, u64::MAX] {
        rig.signals.person(idle, false);
        assert_eq!(rig.shots.moment(), Moment::Absent, "{idle}");
    }
    assert_eq!(rig.camera.captures(), 0);
    assert_eq!(rig.spy.count(), 0);
}

#[test]
fn no_screenshot_is_taken_while_the_screen_is_locked() {
    let rig = rig();
    // Locked or dark, whatever the input says: even a screen that was just touched.
    for idle in [0, 5, 120, 500] {
        rig.signals.person(idle, true);
        assert_eq!(rig.shots.moment(), Moment::Absent, "{idle}");
    }
    assert_eq!(rig.camera.captures(), 0);
    assert_eq!(rig.spy.count(), 0);
}

#[test]
fn a_moment_that_passed_in_absence_is_not_made_up_for_when_the_person_returns() {
    let rig = rig();
    rig.signals.person(600, true);
    for _ in 0..10 {
        assert_eq!(rig.shots.moment(), Moment::Absent);
    }
    rig.signals.person(0, false);
    // One moment, one screenshot: nothing was kept back for the ten that passed.
    assert_eq!(rig.shots.moment(), Moment::Taken);
    assert_eq!(rig.camera.captures(), 1);
}

#[test]
fn nothing_is_taken_when_the_switch_is_off_and_the_signals_are_not_even_read() {
    let rig = rig();
    set(&rig.settings, r#"{"collection":{"screen":false}}"#);
    assert_eq!(rig.shots.moment(), Moment::Off);
    // The master switch turns it off too.
    set(
        &rig.settings,
        r#"{"collection":{"screen":true,"enabled":false}}"#,
    );
    assert_eq!(rig.shots.moment(), Moment::Off);
    assert_eq!(rig.camera.captures(), 0);
    assert_eq!(rig.signals.reads(), 0);
    // And back on, a moment takes one.
    set(&rig.settings, r#"{"collection":{"enabled":true}}"#);
    assert_eq!(rig.shots.moment(), Moment::Taken);
}

#[test]
fn the_switch_is_off_until_the_person_turns_it_on() {
    let dirs = Dirs::new();
    let camera = FakeCamera::new();
    let shots = Screenshots::with_parts(
        dirs.settings(),
        FakeSignals::new(true),
        camera.clone(),
        Arc::new(Spy::default()),
        FakeClock::at_noon(),
        Arc::new(SystemRandom),
        timing(SECOND, SECOND),
    );
    assert_eq!(shots.moment(), Moment::Off);
    assert_eq!(camera.captures(), 0);
}

#[test]
fn nothing_is_taken_before_the_person_answers_the_first_start_question() {
    let dirs = Dirs::new();
    // A fresh install: the switch is on, and the person has not answered yet.
    let settings = Settings::open(&dirs.root.join("config")).unwrap();
    screen_on(&settings);
    let signals = FakeSignals::new(true);
    let camera = FakeCamera::new();
    let shots = Screenshots::with_parts(
        settings.clone(),
        signals.clone(),
        camera.clone(),
        Arc::new(Spy::default()),
        FakeClock::at_noon(),
        Arc::new(SystemRandom),
        timing(SECOND, SECOND),
    );
    assert_eq!(shots.moment(), Moment::Off);
    assert_eq!(camera.captures(), 0);
    assert_eq!(signals.reads(), 0);

    // Once the person agrees, the switch they kept on takes effect.
    set(&settings, r#"{"answered":true}"#);
    assert_eq!(shots.moment(), Moment::Taken);
}

#[test]
fn nothing_is_taken_on_a_computer_that_cannot() {
    let rig = rig();
    let no_signals = Screenshots::with_parts(
        rig.settings.clone(),
        FakeSignals::new(false),
        rig.camera.clone(),
        rig.spy.clone(),
        rig.clock.clone(),
        Arc::new(SystemRandom),
        timing(SECOND, SECOND),
    );
    assert_eq!(no_signals.moment(), Moment::Off);
    let no_camera = Screenshots::with_parts(
        rig.settings.clone(),
        rig.signals.clone(),
        Arc::new(NoCamera),
        rig.spy.clone(),
        rig.clock.clone(),
        Arc::new(SystemRandom),
        timing(SECOND, SECOND),
    );
    assert_eq!(no_camera.moment(), Moment::Off);
    assert_eq!(rig.camera.captures(), 0);
    assert_eq!(rig.spy.count(), 0);
}

#[test]
fn signals_that_fail_take_no_screenshot() {
    let rig = rig();
    rig.signals.fail(Failure::Failed("idle"));
    assert_eq!(rig.shots.moment(), Moment::Failed("idle"));
    rig.signals.fail(Failure::NeedsPermission);
    assert_eq!(rig.shots.moment(), Moment::NeedsPermission);
    assert_eq!(rig.camera.captures(), 0);
}

#[test]
fn a_switch_that_goes_off_during_the_capture_lets_the_screenshot_go_unread() {
    let rig = rig();
    let settings = rig.settings.clone();
    *rig.camera.during.lock().unwrap() = Some(Box::new(move || {
        set(&settings, r#"{"collection":{"screen":false}}"#);
    }));
    assert_eq!(rig.shots.moment(), Moment::Off);
    assert_eq!(rig.camera.captures(), 1);
    assert_eq!(rig.spy.count(), 0);
}

// ---- the camera ----

#[test]
fn a_camera_that_needs_a_permission_or_fails_gives_nothing_to_the_reader() {
    let rig = rig();
    rig.camera.fail_with(Some(Failure::NeedsPermission));
    assert_eq!(rig.shots.moment(), Moment::NeedsPermission);
    rig.camera.fail_with(Some(Failure::Failed("no image")));
    assert_eq!(rig.shots.moment(), Moment::Failed("no image"));
    assert_eq!(rig.spy.count(), 0);
    // And once it works again, the next moment takes one.
    rig.camera.fail_with(None);
    assert_eq!(rig.shots.moment(), Moment::Taken);
    assert_eq!(rig.spy.count(), 1);
}

#[test]
fn a_camera_that_hangs_is_given_up_on_and_no_more_than_the_cap_pile_up() {
    let rig = rig_in(
        Dirs::new(),
        timing(SECOND, Duration::from_millis(50)),
        false,
    );
    rig.camera.hung.store(true, Ordering::SeqCst);
    // Three calls are given up on, one after the other: each is left on a thread of its own.
    for _ in 0..3 {
        assert_eq!(
            rig.shots.moment(),
            Moment::Failed("the camera did not answer in time")
        );
    }
    assert!(wait_for(|| rig.camera.captures() == 3));
    // The fourth is not even started: three are out.
    assert_eq!(
        rig.shots.moment(),
        Moment::Failed("the camera is still stuck")
    );
    thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.camera.captures(), 3);
    // Released, the calls end and give their places back.
    rig.camera.hung.store(false, Ordering::SeqCst);
    assert!(
        wait_for(|| rig.shots.moment() == Moment::Taken),
        "the places were not given back"
    );
    assert_eq!(rig.spy.count(), 1);
}

#[test]
fn signals_that_hang_are_given_up_on_and_no_more_than_the_cap_pile_up() {
    let rig = rig_in(
        Dirs::new(),
        timing(Duration::from_millis(50), SECOND),
        false,
    );
    rig.signals.hung.store(true, Ordering::SeqCst);
    // Three calls are given up on, one after the other: each is left on a thread of its own.
    for _ in 0..3 {
        assert_eq!(
            rig.shots.moment(),
            Moment::Failed("the signals did not answer in time")
        );
    }
    assert!(wait_for(|| rig.signals.reads() == 3));
    // The fourth is not even started: three are out.
    assert_eq!(
        rig.shots.moment(),
        Moment::Failed("the signals are still stuck")
    );
    thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.signals.reads(), 3);
    // Nothing was taken while the person could not be told to be there.
    assert_eq!(rig.camera.captures(), 0);
    // Released, the calls end and give their places back.
    rig.signals.hung.store(false, Ordering::SeqCst);
    assert!(
        wait_for(|| rig.shots.moment() == Moment::Taken),
        "the places were not given back"
    );
    assert_eq!(rig.spy.count(), 1);
}

#[test]
fn a_missing_random_number_costs_one_mean_and_the_loop_goes_on() {
    let rig = rig();
    // No number at first: no moment can be set, so the loop waits one mean and asks again.
    let random = Units::new(&[]);
    let mean = Duration::from_millis(30);
    let shots = Screenshots::with_parts(
        rig.settings.clone(),
        rig.signals.clone(),
        rig.camera.clone(),
        rig.spy.clone(),
        rig.clock.clone(),
        random.clone(),
        Timing {
            mean,
            ..timing(SECOND, SECOND)
        },
    );
    let alive = shots.spawn();
    assert!(
        wait_for(|| random.calls() >= 3),
        "the loop did not ask again"
    );
    // The source saw each ask: a wait of one mean lies between two, and a loop that spins on a
    // missing number would have asked again at once.
    for gap in &random.gaps()[..2] {
        assert!(
            *gap >= mean,
            "the loop asked again after {gap:?}, not after one mean"
        );
    }
    assert_eq!(rig.camera.captures(), 0);
    // Numbers come back: the loop takes its screenshots again.
    for _ in 0..10 {
        random.give(0.5);
    }
    assert!(wait_for(|| rig.spy.count() >= 1), "the loop did not go on");
    drop(alive);
}

#[test]
fn a_screenshot_never_shows_its_pixels_when_printed() {
    let printed = format!("{:?} {:#?}", picture(), picture());
    assert!(printed.contains("width: 4"));
    assert!(!printed.contains("pixels"));
    assert!(!printed.contains("WHAT"));
    // The first bytes of the pattern, as a derived Debug of a Vec<u8> would print them.
    assert!(!printed.contains("87, 72, 65, 84"));
}

#[test]
fn a_computer_without_a_camera_says_so_and_gives_nothing() {
    assert!(!NoCamera.supported());
    assert_eq!(
        NoCamera.capture().unwrap_err(),
        Failure::Failed("unsupported")
    );
    assert_eq!(
        construct_agent::screenshots::platform_camera().supported(),
        cfg!(target_os = "macos")
    );
}

// ---- (c) no image file is left in the data folder ----

/// Every file under `dir`, with its content.
fn files_under(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else {
            let content = fs::read(&path).unwrap();
            found.push((path, content));
        }
    }
    found
}

/// Whether `haystack` holds any run of `len` bytes of `needle`.
fn holds_a_run_of(haystack: &[u8], needle: &[u8], len: usize) -> bool {
    needle
        .windows(len)
        .any(|run| haystack.windows(len).any(|w| w == run))
}

/// The magic bytes at the start of the common image files.
const IMAGE_MAGIC: &[&[u8]] = &[
    b"\x89PNG",
    b"\xff\xd8\xff",
    b"GIF8",
    b"BM",
    b"II*\0",
    b"MM\0*",
    b"RIFF",
    b"\0\0\0\x0cJXL",
    b"\0\0\0 ftyp",
];

#[test]
fn no_image_file_is_left_in_the_data_folder() {
    let rig = rig_in(Dirs::new(), timing(SECOND, SECOND), true);
    // The shots of two days, with the screen locked and the person away in between.
    for step in 0..30_u32 {
        rig.signals
            .person(if step % 7 == 3 { 900 } else { 0 }, step % 11 == 5);
        let _moment = rig.shots.moment();
        rig.clock.advance(Duration::from_mins(45));
    }
    let taken = rig.camera.captures();
    assert!(taken >= 15, "{taken}");
    let files = files_under(&rig.dirs.data());
    assert!(files.len() >= 2, "two days, two files: {}", files.len());
    for (path, content) in &files {
        let shown = path.display();
        // Only the day files of the times are there, and no image extension anywhere.
        assert_eq!(
            path.extension().and_then(|e| e.to_str()),
            Some("jsonl"),
            "{shown}"
        );
        assert_eq!(path.parent().unwrap(), rig.dirs.times_dir(), "{shown}");
        // No pixel of the screen, not even a run of its bytes, and no image header.
        assert!(!holds_a_run_of(content, PIXELS, 8), "{shown}");
        assert!(
            IMAGE_MAGIC.iter().all(|magic| !content.starts_with(magic)),
            "{shown}"
        );
        // Plain short lines of text: a time and nothing else.
        for line in std::str::from_utf8(content).unwrap().lines() {
            let shot: Shot = serde_json::from_str(line).unwrap();
            let object: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(object.as_object().unwrap().len(), 1, "{line}");
            assert!(!shot.time.is_empty());
            assert!(line.len() < 64, "{line}");
        }
    }
    // One line for each screenshot that was taken, kept in the file of its day.
    let lines: usize = files
        .iter()
        .map(|(_, content)| content.split(|b| *b == b'\n').count() - 1)
        .sum();
    assert_eq!(lines, taken);
    // Outside the data folder only the settings were written.
    let others: Vec<_> = files_under(&rig.dirs.root)
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| !path.starts_with(rig.dirs.data()))
        .collect();
    assert!(
        others
            .iter()
            .all(|p| p.starts_with(rig.dirs.root.join("config"))),
        "{others:?}"
    );
}

fn write_time(times: &ShotTimes, at: SystemTime) {
    times.read(picture(), at).unwrap();
}

#[test]
fn the_times_are_one_line_each_in_the_file_of_the_day_in_order() {
    let dirs = Dirs::new();
    let times = ShotTimes::new(&dirs.data());
    let noon = local_noon();
    for minutes in [0, 3, 4] {
        write_time(&times, noon + Duration::from_secs(minutes * 60));
    }
    let files = files_under(&dirs.times_dir());
    assert_eq!(files.len(), 1);
    let shots = read_file(&files[0].0).unwrap();
    assert_eq!(shots.len(), 3);
    assert!(shots.windows(2).all(|w| w[0].time < w[1].time));
    // The file is the one the store names for its day.
    let day = files[0].0.file_stem().unwrap().to_str().unwrap();
    assert_eq!(files[0].0, times.day_path(day));
}

#[test]
fn the_files_and_folders_are_for_the_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let dirs = Dirs::new();
    write_time(&ShotTimes::new(&dirs.data()), local_noon());
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dirs.times_dir()), 0o700);
    assert_eq!(mode(&dirs.data().join("records")), 0o700);
    for (path, _) in files_under(&dirs.times_dir()) {
        assert_eq!(mode(&path), 0o600, "{}", path.display());
    }
}

#[test]
fn a_torn_last_line_is_left_alone_and_the_next_time_starts_on_a_line_of_its_own() {
    let dirs = Dirs::new();
    let times = ShotTimes::new(&dirs.data());
    write_time(&times, local_noon());
    let path = files_under(&dirs.times_dir()).remove(0).0;
    // A crash in the middle of a write left half a line.
    let mut content = fs::read(&path).unwrap();
    content.extend_from_slice(b"{\"time\":\"20");
    fs::write(&path, content).unwrap();
    write_time(&times, local_noon());
    assert_eq!(read_file(&path).unwrap().len(), 2);
}

#[test]
fn a_time_that_cannot_be_written_is_a_failed_moment_and_the_screenshot_is_let_go() {
    let dirs = Dirs::new();
    // The data directory is a file: nothing can be made under it.
    fs::write(dirs.data(), b"not a folder").unwrap();
    let rig = rig_in(dirs, timing(SECOND, SECOND), true);
    assert_eq!(
        rig.shots.moment(),
        Moment::Failed("the time of the screenshot could not be written")
    );
    assert_eq!(rig.camera.captures(), 1);
}

#[test]
fn the_times_are_not_session_records() {
    let dirs = Dirs::new();
    write_time(&ShotTimes::new(&dirs.data()), local_noon());
    assert!(
        FileSink::new(&dirs.data())
            .session_files()
            .unwrap()
            .is_empty()
    );
}

// ---- the erasure ----

#[test]
fn erasing_removes_the_times_and_only_them() {
    let dirs = Dirs::new();
    let times = ShotTimes::new(&dirs.data());
    let other = dirs.data().join("records").join("screen");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("2026-01-01.jsonl"), b"{}\n").unwrap();
    write_time(&times, local_noon());
    assert!(dirs.times_dir().exists());
    times.erase().unwrap();
    assert!(!dirs.times_dir().exists());
    // The files of another source are left alone, and erasing nothing is no error.
    assert!(other.join("2026-01-01.jsonl").exists());
    times.erase().unwrap();
    // After an erasure it keeps on: the next time makes the folder again.
    write_time(&times, local_noon());
    assert_eq!(files_under(&dirs.times_dir()).len(), 1);
}

#[test]
fn the_list_of_the_agents_own_stores_reaches_the_times() {
    use construct_agent::activity::Feed;
    use construct_agent::chat::Link;
    use construct_agent::follow::Erase;
    use construct_agent::manage::Manager;

    let dirs = Dirs::new();
    let times = ShotTimes::new(&dirs.data());
    write_time(&times, local_noon());
    assert!(dirs.times_dir().exists());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let manage =
        Manager::open(&dirs.root.join("manage"), dirs.settings(), Link::default()).unwrap();
    let sessions = Erase::new(&dirs.data(), &["claude-code", "codex"]);
    // The store of the looks removes the folder of the times of the screenshots too.
    let looks = construct_agent::looks::LookTimes::new(&dirs.data());
    let stores = own_stores(
        &sessions,
        None,
        &manage,
        &Feed::new(),
        None,
        None,
        Some(&looks),
        None,
        None,
        None,
        None,
        runtime.handle(),
    );
    let failed = stores.erase();
    assert!(failed.is_empty(), "{failed:?}");
    // Removing the times from the list makes this test fail.
    assert!(!dirs.times_dir().exists());
}

// ---- a real screenshot, on a Mac ----

/// One real screenshot on this Mac, taken in memory while the windows of the person are in front,
/// handed to the reader that keeps the time, and no file of it anywhere.
///
/// It needs the Screen Recording grant of the program that runs the test, which a run cannot
/// click: `cargo test --test screenshots -- --ignored`, with the grant given, on a Mac. Without
/// the grant it fails and says so, and takes nothing.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs the Screen Recording grant, which a run cannot give"]
fn a_real_screenshot_is_taken_in_memory_on_this_mac() {
    use construct_agent::mac_screenshot::{MacCamera, screen_recording_granted};

    assert!(
        screen_recording_granted(),
        "the Screen Recording grant is missing: give it in System Settings, Privacy and Security"
    );
    let dirs = Dirs::new();
    let settings = dirs.settings();
    screen_on(&settings);
    let signals = FakeSignals::new(true);
    signals.person(0, false);
    let shots = Screenshots::with_parts(
        settings,
        signals,
        Arc::new(MacCamera),
        Arc::new(ShotTimes::new(&dirs.data())),
        FakeClock::at_noon(),
        Arc::new(SystemRandom),
        Timing::with_mean(MEAN),
    );
    assert_eq!(shots.moment(), Moment::Taken);
    // Only the time of it is kept, and nothing that is an image, in the data folder.
    let files = files_under(&dirs.data());
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(read_file(&files[0].0).unwrap().len(), 1);
    assert!(files[0].1.len() < 64);

    // The camera by itself: a picture with a size and pixels that are not all one colour.
    let shot = MacCamera.capture().unwrap();
    assert!(shot.width >= 100 && shot.height >= 100, "{shot:?}");
    assert!(shot.pixels.len() >= shot.bytes_per_row * shot.height);
    let first = &shot.pixels[..4];
    let one_colour = shot
        .pixels
        .chunks(4)
        .take(shot.width * shot.height)
        .all(|px| px == first);
    assert!(!one_colour, "the picture is one colour: {shot:?}");
    eprintln!("real screenshot: {}x{} px", shot.width, shot.height);
}

/// The Mac's own answer to whether the person is there, which touches no window.
#[cfg(target_os = "macos")]
#[test]
fn the_mac_tells_whether_the_person_is_at_the_computer_without_asking_for_a_grant() {
    use construct_agent::mac_signals::MacSignals;
    let present = MacSignals::new().present();
    assert!(present.is_ok(), "{present:?}");
}
