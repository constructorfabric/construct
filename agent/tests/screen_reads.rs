//! The reads of the window in front: the reader on fake signals, a fake window, fake random
//! numbers and a step clock the test moves, with real settings and the real store on a temporary
//! directory.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use construct_agent::chat_match::MAX_CHARS;
use construct_agent::erase::OwnStore;
use construct_agent::looks::WindowText;
use construct_agent::screen::{App, Clock, Failure, Grant, Reading, Signals, Tab};
use construct_agent::screen_reads::{Outcome, ScreenReads, SharedText, Timing};
use construct_agent::screen_text::ScreenTexts;
use construct_agent::screenshots::Random;
use construct_agent::settings::{Settings, Update};
use construct_agent::window_walk::{Bounds, MAX_ELEMENTS, Node, walk};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Words that no log, error or status may ever hold.
const WORDS: &str = "account 4417 balance transfer pending, the parser drops the trailing comma";

struct Dirs(PathBuf);

impl Dirs {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "construct-reads-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn set(settings: &Settings, json: &str) {
    settings.apply(Update::parse(json).unwrap()).unwrap();
}

struct FakeClock;

impl Clock for FakeClock {
    fn now(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_hours(500_000)
    }
}

/// Signals the test drives: what is in front, and whether the person is there.
struct FakeSignals {
    supported: bool,
    state: Mutex<Result<Reading, Failure>>,
}

impl FakeSignals {
    fn new(supported: bool) -> Arc<Self> {
        let signals = Arc::new(Self {
            supported,
            state: Mutex::new(Ok(Reading::default())),
        });
        signals.front("Notes", "Plan");
        signals
    }

    fn front(&self, app: &str, title: &str) {
        *self.state.lock().unwrap() = Ok(Reading {
            app: Some(App {
                name: app.to_owned(),
                bundle_id: format!("test.{app}"),
            }),
            window_title: Some(title.to_owned()),
            ..Reading::default()
        });
    }

    fn edit(&self, change: impl FnOnce(&mut Reading)) {
        if let Ok(reading) = &mut *self.state.lock().unwrap() {
            change(reading);
        }
    }

    fn fail(&self, failure: Failure) {
        *self.state.lock().unwrap() = Err(failure);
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
        self.state.lock().unwrap().clone()
    }
}

struct FakeWindow {
    shows: Mutex<Result<String, Failure>>,
    reads: AtomicUsize,
    hung: AtomicBool,
    /// Runs once during the next read, to change what is in front while the window is read.
    during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl FakeWindow {
    fn showing(text: &str) -> Arc<Self> {
        Arc::new(Self {
            shows: Mutex::new(Ok(text.to_owned())),
            reads: AtomicUsize::new(0),
            hung: AtomicBool::new(false),
            during: Mutex::new(None),
        })
    }

    fn show(&self, text: &str) {
        *self.shows.lock().unwrap() = Ok(text.to_owned());
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl WindowText for FakeWindow {
    fn supported(&self) -> bool {
        true
    }

    fn read(&self) -> Result<String, Failure> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let during = self.during.lock().unwrap().take();
        if let Some(during) = during {
            during();
        }
        while self.hung.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        self.shows.lock().unwrap().clone()
    }
}

/// Random numbers that are always one half: a gap of the mean times ln 2, 20.8 s at a mean of 30.
struct Half;

impl Random for Half {
    fn unit(&self) -> Option<f64> {
        Some(0.5)
    }
}

struct Rig {
    #[allow(dead_code)] // kept so the folder lives as long as the rig
    dirs: Dirs,
    settings: Settings,
    signals: Arc<FakeSignals>,
    window: Arc<FakeWindow>,
    store: ScreenTexts,
    reads: ScreenReads,
    start: Instant,
}

fn rig() -> Rig {
    rig_with_file("")
}

/// A rig whose settings file starts as `file` (nothing when empty).
fn rig_with_file(file: &str) -> Rig {
    let dirs = Dirs::new();
    let config = dirs.0.join("config");
    if !file.is_empty() {
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join(construct_agent::settings::FILE_NAME), file).unwrap();
    }
    let settings = Settings::open(&config).unwrap();
    set(&settings, r#"{"answered":true}"#);
    set(&settings, r#"{"collection":{"screen":true}}"#);
    set(
        &settings,
        r#"{"reads":{"apps":[{"bundle_id":"test.Notes","name":"Notes","on":true},{"bundle_id":"test.Mail","name":"Mail","on":true}]}}"#,
    );
    let signals = FakeSignals::new(true);
    let window = FakeWindow::showing(WORDS);
    let store = ScreenTexts::new(&dirs.0.join("data"));
    let reads = ScreenReads::with_parts(
        settings.clone(),
        signals.clone(),
        window.clone(),
        store.clone(),
        Arc::new(FakeClock),
        Arc::new(Half),
        Timing {
            poll: Duration::from_secs(1),
            signals_limit: Duration::from_secs(1),
            read_limit: Duration::from_secs(1),
        },
    );
    Rig {
        dirs,
        settings,
        signals,
        window,
        store,
        reads,
        start: Instant::now(),
    }
}

impl Rig {
    fn step(&self, second: u64) -> Outcome {
        self.reads.step(self.start + Duration::from_secs(second))
    }

    fn kept(&self) -> Vec<connectors::ScreenText> {
        // The fake clock is one day.
        self.store.day("2027-01-15").unwrap()
    }

    /// The seconds, from 1 to `until`, at which a step stored a text.
    fn stored_at(&self, from: u64, until: u64) -> Vec<u64> {
        (from..=until)
            .filter(|second| self.step(*second) == Outcome::Stored)
            .collect()
    }
}

#[test]
fn a_switch_held_for_five_seconds_stores_one_record() {
    let rig = rig();
    assert_eq!(rig.step(0), Outcome::Waiting);
    for second in 1..5 {
        assert_eq!(rig.step(second), Outcome::Waiting, "second {second}");
    }
    assert_eq!(rig.step(5), Outcome::Stored);
    let kept = rig.kept();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].application, "Notes");
    assert_eq!(kept[0].title, "Plan");
    assert_eq!(kept[0].text, WORDS);
    assert_eq!(kept[0].address, None);
}

#[test]
fn a_tab_gives_its_address_and_whether_it_is_private() {
    let rig = rig();
    rig.signals.edit(|reading| {
        reading.tab = Some(Tab {
            title: "Issue 7".into(),
            url: "https://example.org/issues/7".into(),
            private: true,
            others: Vec::new(),
        });
    });
    rig.step(0);
    assert_eq!(rig.step(5), Outcome::Stored);
    let kept = rig.kept();
    assert_eq!(
        kept[0].address.as_deref(),
        Some("https://example.org/issues/7")
    );
    assert!(kept[0].private);
}

#[test]
fn a_switch_left_sooner_stores_none() {
    let rig = rig();
    rig.step(0);
    rig.step(3);
    // Another window comes to the front at 4: the first is never read.
    rig.signals.front("Mail", "Inbox");
    for second in 4..9 {
        assert_eq!(rig.step(second), Outcome::Waiting, "second {second}");
    }
    assert!(rig.kept().is_empty());
    assert_eq!(rig.window.reads(), 0);
    // The second one has stayed for five seconds at 9.
    assert_eq!(rig.step(9), Outcome::Stored);
    assert_eq!(rig.kept()[0].application, "Mail");
}

#[test]
fn a_window_that_stays_is_read_again_at_random_moments() {
    let rig = rig();
    let texts = ["one", "two", "three", "four"];
    let mut stored = Vec::new();
    for second in 0..=70 {
        // The text changes with every read, so each read is stored.
        rig.window.show(texts[stored.len().min(3)]);
        if rig.step(second) == Outcome::Stored {
            stored.push(second);
        }
    }
    // Held 5 seconds, then a gap of 20.8 s from the first read, and again.
    assert_eq!(stored, vec![5, 26, 47, 68]);
    let kept = rig.kept();
    assert_eq!(kept.len(), 4);
    assert_eq!(kept[3].text, "four");
}

#[test]
fn a_read_with_the_text_of_the_last_one_is_not_stored() {
    let rig = rig();
    assert_eq!(rig.stored_at(0, 60), vec![5]);
    assert_eq!(rig.kept().len(), 1);
    assert!(rig.window.reads() >= 3, "it was read again");
    // A change of the text is stored, a return to the earlier one too, as the last was another.
    rig.window.show("something else");
    assert_eq!(rig.stored_at(61, 90).len(), 1);
    rig.window.show(WORDS);
    assert_eq!(rig.stored_at(91, 120).len(), 1);
    assert_eq!(rig.kept().len(), 3);
}

#[test]
fn a_read_with_the_text_of_the_last_one_still_tells_the_place_and_the_time_and_no_text() {
    let rig = rig();
    let told: Arc<Mutex<Vec<connectors::ScreenText>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = told.clone();
    rig.store
        .set_observer(Arc::new(move |read: &connectors::ScreenText| {
            seen.lock().unwrap().push(read.clone());
        }));
    assert_eq!(rig.stored_at(0, 60), vec![5]);
    let told = told.lock().unwrap();
    // The text once, kept; then every read of the same text tells where the person is, with no
    // text, and nothing is written for it.
    assert_eq!(rig.kept().len(), 1);
    assert_eq!(told[0].text, WORDS);
    let marks: Vec<_> = told.iter().skip(1).collect();
    assert!(!marks.is_empty(), "{told:?}");
    assert!(marks.iter().all(|mark| mark.text.is_empty()));
    assert!(
        marks
            .iter()
            .all(|mark| (&mark.application, &mark.title) == (&told[0].application, &told[0].title))
    );
    assert!(marks.iter().all(|mark| mark.time == told[0].time));
    assert!(!format!("{marks:?}").contains(WORDS));
}

#[test]
fn a_window_that_shows_no_text_tells_its_place_and_stores_none() {
    let rig = rig();
    let told: Arc<Mutex<Vec<connectors::ScreenText>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = told.clone();
    rig.store
        .set_observer(Arc::new(move |read: &connectors::ScreenText| {
            seen.lock().unwrap().push(read.clone());
        }));
    rig.window.show("  \n");
    rig.step(0);
    assert_eq!(rig.step(5), Outcome::Empty);
    assert!(rig.kept().is_empty());
    let told = told.lock().unwrap();
    assert_eq!(told.len(), 1);
    assert!(told[0].text.is_empty());
}

#[test]
fn the_same_text_in_another_window_is_stored() {
    let rig = rig();
    assert_eq!(rig.stored_at(0, 10), vec![5]);
    rig.signals.front("Mail", "Inbox");
    assert_eq!(rig.stored_at(11, 20), vec![16]);
}

#[test]
fn a_window_that_shows_no_text_stores_none() {
    let rig = rig();
    rig.window.show("  \n");
    rig.step(0);
    assert_eq!(rig.step(5), Outcome::Empty);
    assert!(rig.kept().is_empty());
}

#[test]
fn a_person_who_is_locked_or_away_stores_none() {
    let rig = rig();
    rig.signals.edit(|reading| reading.locked = true);
    for second in 0..=30 {
        assert_eq!(rig.step(second), Outcome::Absent);
    }
    rig.signals.edit(|reading| {
        reading.locked = false;
        reading.idle_seconds = 600;
    });
    for second in 31..=60 {
        assert_eq!(rig.step(second), Outcome::Absent);
    }
    assert!(rig.kept().is_empty());
    assert_eq!(rig.window.reads(), 0);
    // Back at the computer: the window has to stay for the hold again.
    rig.signals.edit(|reading| reading.idle_seconds = 0);
    assert_eq!(rig.step(61), Outcome::Waiting);
    assert_eq!(rig.step(66), Outcome::Stored);
}

#[test]
fn a_switch_that_is_off_stores_none() {
    let rig = rig();
    set(&rig.settings, r#"{"collection":{"screen":false}}"#);
    for second in 0..=30 {
        assert_eq!(rig.step(second), Outcome::Off);
    }
    assert!(rig.kept().is_empty());
    assert_eq!(rig.window.reads(), 0);
    assert_eq!(rig.reads.status()["state"], "off");
    assert_eq!(rig.reads.status()["reason"], "switched off");
    // Collection off as a whole, the same.
    set(
        &rig.settings,
        r#"{"collection":{"screen":true,"enabled":false}}"#,
    );
    assert_eq!(rig.step(31), Outcome::Off);
    assert_eq!(rig.reads.status()["reason"], "all collection is off");
}

#[test]
fn a_system_prompt_is_never_read_with_no_entry_for_it() {
    let rig = rig();
    rig.signals.edit(|reading| {
        reading.app = Some(App {
            name: "SecurityAgent".to_owned(),
            bundle_id: "com.apple.SecurityAgent".to_owned(),
        });
        reading.window_title = Some("Password".to_owned());
    });
    for second in 0..=10 {
        assert_ne!(rig.step(second), Outcome::Stored, "second {second}");
    }
    assert!(rig.kept().is_empty());
    assert_eq!(rig.window.reads(), 0);
}

#[test]
fn a_missing_grant_stores_none_and_the_status_says_why() {
    let rig = rig();
    rig.signals.fail(Failure::NeedsPermission);
    for second in 0..=30 {
        assert_eq!(rig.step(second), Outcome::NeedsPermission);
    }
    assert!(rig.kept().is_empty());
    let status = rig.reads.status();
    assert_eq!(status["state"], "needs_permission");
    assert_eq!(status["reason"], "a permission is missing");

    // The signals work but the window cannot be read: the same.
    rig.signals.front("Notes", "Plan");
    *rig.window.shows.lock().unwrap() = Err(Failure::NeedsPermission);
    rig.step(31);
    assert_eq!(rig.step(36), Outcome::NeedsPermission);
    assert!(rig.kept().is_empty());
    assert_eq!(rig.reads.status()["state"], "needs_permission");

    // The grant is given: it reads, and the status is collecting again.
    rig.window.show(WORDS);
    assert_eq!(rig.stored_at(37, 80).len(), 1);
    assert_eq!(rig.reads.status()["state"], "collecting");
}

#[test]
fn a_read_that_does_not_answer_in_time_is_given_up() {
    let rig = rig();
    rig.window.hung.store(true, Ordering::SeqCst);
    rig.step(0);
    let began = Instant::now();
    let outcome = rig.step(5);
    assert!(began.elapsed() < Duration::from_secs(3));
    assert_eq!(
        outcome,
        Outcome::Failed("the reader of the window did not answer in time")
    );
    assert!(rig.kept().is_empty());
    rig.window.hung.store(false, Ordering::SeqCst);
    assert_eq!(rig.reads.status()["state"], "failed");
}

#[test]
fn the_text_is_in_no_status_and_no_debug_output() {
    let rig = rig();
    rig.step(0);
    assert_eq!(rig.step(5), Outcome::Stored);
    let status = rig.reads.status().to_string();
    assert!(
        !status.contains("4417") && !status.contains("parser"),
        "{status}"
    );
    assert!(status.contains("last_read"));
    let debug = format!("{:?} {:?}", rig.kept(), rig.step(6));
    assert!(
        !debug.contains("4417") && !debug.contains("parser"),
        "{debug}"
    );
}

#[test]
fn what_was_erased_is_forgotten_with_it() {
    let rig = rig();
    assert_eq!(rig.stored_at(0, 10), vec![5]);
    rig.store.erase().unwrap();
    assert!(rig.kept().is_empty());
    // The same text is stored again: the memory of the last read went with the data.
    assert_eq!(rig.stored_at(11, 40).len(), 1);
}

#[test]
fn a_text_forgotten_by_the_lists_is_kept_again_when_read_again() {
    let rig = rig();
    assert_eq!(rig.stored_at(0, 10), vec![5]);
    assert!(rig.store.forget(|_| false).unwrap() > 0);
    assert!(rig.kept().is_empty());
    // The same text is stored again: the memory of the last read went with the forgotten texts.
    assert_eq!(rig.stored_at(11, 40).len(), 1);
}

#[test]
fn a_computer_that_cannot_read_starts_nothing() {
    let dirs = Dirs::new();
    let settings = Settings::open(&dirs.0.join("config")).unwrap();
    let reads = ScreenReads::new(
        settings,
        FakeSignals::new(false),
        FakeWindow::showing(WORDS),
        ScreenTexts::new(&dirs.0.join("data")),
    );
    assert_eq!(reads.step(Instant::now()), Outcome::Off);
    assert_eq!(reads.status()["reason"], "not supported on this computer");
}

#[test]
fn one_read_serves_two_readers_of_the_same_window() {
    let window = FakeWindow::showing(WORDS);
    let shared = Arc::new(SharedText::with_ttl(
        window.clone(),
        Duration::from_secs(30),
    ));
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let shared = Arc::clone(&shared);
            thread::spawn(move || shared.read().unwrap())
        })
        .collect();
    for reader in readers {
        assert_eq!(reader.join().unwrap(), WORDS);
    }
    assert_eq!(window.reads(), 1);
    // Past its time an answer serves no more.
    let fresh = SharedText::with_ttl(window.clone(), Duration::ZERO);
    let _ = fresh.read();
    let _ = fresh.read();
    assert_eq!(window.reads(), 3);
}

#[test]
fn a_text_read_while_the_window_changed_is_let_go() {
    let rig = rig();
    rig.step(0);
    let signals = Arc::clone(&rig.signals);
    *rig.window.during.lock().unwrap() = Some(Box::new(move || signals.front("Mail", "Inbox")));
    assert_eq!(rig.step(5), Outcome::Changed);
    assert!(rig.kept().is_empty());
}

#[test]
fn a_window_returned_to_is_remembered_with_its_last_text() {
    let rig = rig();
    assert_eq!(rig.stored_at(0, 10), vec![5]);
    rig.signals.front("Mail", "Inbox");
    rig.window.show("mail text");
    assert_eq!(rig.stored_at(11, 20), vec![16]);
    // Back to the first window, which shows what it showed: not stored a second time.
    rig.signals.front("Notes", "Plan");
    rig.window.show(WORDS);
    assert!(rig.stored_at(21, 30).is_empty());
    assert!(rig.window.reads() >= 3, "it was read, and found the same");
    assert_eq!(rig.kept().len(), 2);
}

#[test]
fn the_hold_and_the_mean_come_from_the_settings() {
    let rig = rig_with_file(r#"{"screen_text":{"mean_seconds":45,"hold_seconds":8}}"#);
    rig.step(0);
    assert_eq!(rig.step(7), Outcome::Waiting);
    assert_eq!(rig.step(8), Outcome::Stored);
    // A gap of 45 s times ln 2, 31.2 s, from the first read.
    for second in 9..39 {
        assert_eq!(rig.step(second), Outcome::Waiting, "second {second}");
    }
    assert_eq!(rig.window.reads(), 1);
    assert_eq!(rig.step(40), Outcome::Same);
    assert_eq!(rig.window.reads(), 2);
}

#[test]
fn a_switch_turned_off_makes_the_agent_forget_the_texts_it_remembered() {
    let rig = rig();
    assert_eq!(rig.stored_at(0, 10), vec![5]);
    // `memory-erase` turns the switch off before it erases: the memory goes with the switch.
    set(&rig.settings, r#"{"collection":{"screen":false}}"#);
    assert_eq!(rig.step(11), Outcome::Off);
    rig.store.erase().unwrap();
    set(&rig.settings, r#"{"collection":{"screen":true}}"#);
    assert_eq!(rig.stored_at(12, 30).len(), 1);
}

#[test]
fn a_shared_answer_never_outlives_the_shortest_hold() {
    // A read that began before a switch is older than the hold when the new window is due, so it
    // is never served to it.
    let shortest = *construct_agent::settings::SCREEN_TEXT_HOLD_SECONDS.start();
    assert!(construct_agent::screen_reads::SHARE_FOR <= Duration::from_secs(shortest));
}

/// A window of plain data, for the walk to read. The tests of `window_walk` have one of their own;
/// it is compiled for that module's tests only, so an integration test cannot use it and this one
/// is written again.
#[derive(Clone)]
struct Tree {
    lines: Vec<String>,
    below: Vec<Tree>,
}

impl Node for Tree {
    fn lines(&self) -> Vec<String> {
        self.lines.clone()
    }

    fn below(&self) -> Vec<Self> {
        self.below.clone()
    }
}

fn leaf(line: &str) -> Tree {
    Tree {
        lines: vec![line.to_owned()],
        below: Vec::new(),
    }
}

fn node(below: Vec<Tree>) -> Tree {
    Tree {
        lines: Vec::new(),
        below,
    }
}

/// A topic of a chat: a title, and per message a sender, a sentence with a piece in the middle of
/// it, and a time.
fn chat(pieces: &[&str]) -> Tree {
    let message = |piece: &&str| {
        node(vec![
            leaf("Ann"),
            node(vec![leaf("Read"), leaf(piece), leaf("again")]),
            leaf("10:01"),
        ])
    };
    Tree {
        lines: vec!["Topic".to_owned()],
        below: pieces.iter().map(message).collect(),
    }
}

/// What the walk reads from a window, with the bounds of the agent. Of the Mac reader this is only
/// the walk and its bounds written out by hand: `MacWindowText` is not in the tests that use it.
fn walked(tree: Tree) -> String {
    let bounds = Bounds {
        elements: MAX_ELEMENTS,
        chars: MAX_CHARS,
        deadline: Instant::now() + Duration::from_secs(60),
    };
    walk(tree, bounds).text
}

/// A message that comes into a held topic goes from the walk through the sampler into the store.
/// The topic is small, so no bound is reached here (the bounds are tested in `window_walk`), and
/// the reader of a Mac is not in it: that read is only seen on a Mac.
#[test]
fn a_message_that_arrives_in_a_held_topic_is_in_the_text_the_walk_returns_and_is_stored() {
    let rig = rig();
    let mut pieces = vec!["walk()", "limit"];
    rig.window.show(&walked(chat(&pieces)));
    assert_eq!(rig.stored_at(0, 30), vec![5]);
    // The title of the window does not change, as the person is reading the topic: only the
    // read at a random moment can see the message.
    pieces.push("the new message");
    let text = walked(chat(&pieces));
    assert!(text.ends_with("Read\nthe new message\nagain\n10:01\n"));
    rig.window.show(&text);
    assert_eq!(rig.stored_at(31, 60).len(), 1);
    let kept = rig.kept();
    assert_eq!(kept.len(), 2);
    assert!(!kept[0].text.contains("the new message"));
    assert!(kept[1].text.contains("the new message"));
}

fn chrome(rig: &Rig, url: &str, title: &str, private: bool) {
    rig.signals.front("Chrome", "Window");
    rig.signals.edit(|reading| {
        reading.app = Some(App {
            name: "Chrome".into(),
            bundle_id: "com.google.Chrome".into(),
        });
        reading.tab = Some(Tab {
            title: title.into(),
            url: url.into(),
            private,
            others: Vec::new(),
        });
    });
}

/// Steps until the window has stayed for the hold; the outcome of the read.
fn read_after_hold(rig: &Rig) -> Outcome {
    rig.step(0);
    rig.step(5)
}

/// What the store was told, mark or text.
fn told(rig: &Rig) -> Arc<Mutex<Vec<connectors::ScreenText>>> {
    let told: Arc<Mutex<Vec<connectors::ScreenText>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = told.clone();
    rig.store
        .set_observer(Arc::new(move |read: &connectors::ScreenText| {
            seen.lock().unwrap().push(read.clone());
        }));
    told
}

#[test]
fn an_application_with_no_entry_is_read() {
    let rig = rig();
    rig.signals.front("Zulip", "Chat");
    assert_eq!(read_after_hold(&rig), Outcome::Stored);
    assert_eq!(rig.kept().len(), 1);
}

#[test]
fn an_application_that_is_switched_off_is_not_read_but_tells_its_presence() {
    let rig = rig();
    let told = told(&rig);
    set(
        &rig.settings,
        r#"{"reads":{"apps":[{"bundle_id":"test.Zulip","name":"Zulip","on":false}]}}"#,
    );
    rig.signals.front("Zulip", "Chat");
    assert_eq!(read_after_hold(&rig), Outcome::NotAllowed);
    assert!(rig.window.reads() == 0 && rig.kept().is_empty());
    {
        let told = told.lock().unwrap();
        assert_eq!(told.len(), 1);
        assert_eq!(
            (told[0].application.as_str(), told[0].bundle_id.as_str()),
            ("Zulip", "test.Zulip")
        );
        assert!(told[0].title.is_empty() && told[0].text.is_empty() && told[0].address.is_none());
    }
    // Switched on again, it is read.
    set(
        &rig.settings,
        r#"{"reads":{"apps":[{"bundle_id":"test.Zulip","on":true}]}}"#,
    );
    assert_eq!(rig.step(10), Outcome::Waiting);
    rig.signals.front("Zulip", "Chat 2");
    assert_eq!(read_after_hold(&rig), Outcome::Stored);
    assert_eq!(rig.kept().len(), 1);
}

#[test]
fn chrome_is_read_by_the_host_of_its_tab_alone() {
    let rig = rig();
    // The application switch of the browser does nothing.
    set(
        &rig.settings,
        r#"{"reads":{"apps":[{"bundle_id":"com.google.Chrome","name":"Chrome","on":false}]}}"#,
    );
    chrome(&rig, "https://google.com/search", "Search", false);
    assert_eq!(read_after_hold(&rig), Outcome::Stored);
    set(
        &rig.settings,
        r#"{"reads":{"hosts":[{"host":"youtrack.example.org","on":true},{"host":"google.com","on":false}]}}"#,
    );
    chrome(&rig, "https://google.com/other", "Search", false);
    assert_eq!(rig.step(20), Outcome::Waiting);
    assert_eq!(rig.step(25), Outcome::NotAllowed);
    chrome(&rig, "https://youtrack.example.org/issue/1", "Issue", false);
    assert_eq!(rig.step(30), Outcome::Waiting);
    assert_eq!(rig.step(35), Outcome::Stored);
    assert_eq!(rig.kept()[0].bundle_id, "com.google.Chrome");
}

#[test]
fn a_private_tab_and_a_window_with_no_address_are_not_read() {
    let rig = rig();
    set(
        &rig.settings,
        r#"{"reads":{"hosts":[{"host":"youtrack.example.org","on":true}]}}"#,
    );
    chrome(&rig, "https://youtrack.example.org/issue/1", "Issue", true);
    assert_eq!(read_after_hold(&rig), Outcome::NotAllowed);
    rig.signals.edit(|reading| reading.tab = None);
    assert_eq!(rig.step(10), Outcome::Waiting);
    assert_eq!(rig.step(15), Outcome::NotAllowed);
    assert!(rig.kept().is_empty());
}

#[test]
fn a_title_must_hold_a_typed_chat_when_there_is_one() {
    let rig = rig();
    set(
        &rig.settings,
        r#"{"reads":{"hosts":[{"host":"chat.example.org","on":true,"chats":["Yehor Komarov"]}]}}"#,
    );
    chrome(
        &rig,
        "https://chat.example.org/#dm",
        "yehor KOMAROV - Chat",
        false,
    );
    assert_eq!(read_after_hold(&rig), Outcome::Stored);
    chrome(
        &rig,
        "https://chat.example.org/#stream",
        "general > topic - Chat",
        false,
    );
    assert_eq!(rig.step(10), Outcome::Waiting);
    assert_eq!(rig.step(15), Outcome::NotAllowed);
    // With no chat typed, every window is read.
    set(
        &rig.settings,
        r#"{"reads":{"hosts":[{"host":"chat.example.org","chats":[]}]}}"#,
    );
    chrome(
        &rig,
        "https://chat.example.org/#other",
        "another - Chat",
        false,
    );
    assert_eq!(rig.step(20), Outcome::Waiting);
    assert_eq!(rig.step(25), Outcome::Stored);
}

#[test]
fn the_answer_lists_what_was_in_front_lately_on_and_keeps_what_was_set() {
    let rig = rig();
    let dir = rig.dirs.0.join("data").join("records").join("screen");
    fs::create_dir_all(&dir).unwrap();
    rig.settings.set_screen_dir(&dir);
    let now = SystemTime::now();
    let at = |ago: Duration| {
        time::OffsetDateTime::from(now - ago)
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    };
    let line = |ago: Duration, reading: Reading| construct_agent::screen::Line {
        time: at(ago),
        until: at(ago),
        samples: 1,
        reading,
    };
    let app = |name: &str, id: &str| {
        Some(App {
            name: name.into(),
            bundle_id: id.into(),
        })
    };
    let tab = |url: &str, private| {
        Some(Tab {
            title: String::new(),
            url: url.into(),
            private,
            others: Vec::new(),
        })
    };
    let lines = [
        line(
            Duration::from_hours(1),
            Reading {
                app: app("Zulip", "chat.zulip"),
                ..Reading::default()
            },
        ),
        line(
            Duration::from_hours(2),
            Reading {
                app: app("Chrome", "com.google.Chrome"),
                tab: tab("https://www.example.org/a", false),
                ..Reading::default()
            },
        ),
        line(
            Duration::from_hours(3),
            Reading {
                app: app("Chrome", "com.google.Chrome"),
                tab: tab("https://secret.example/", true),
                ..Reading::default()
            },
        ),
        line(
            Duration::from_hours(24 * 9),
            Reading {
                app: app("Old", "old.app"),
                ..Reading::default()
            },
        ),
    ];
    let body: Vec<String> = lines
        .iter()
        .map(|l| serde_json::to_string(l).unwrap())
        .collect();
    fs::write(dir.join("2026-01-01.jsonl"), body.join("\n")).unwrap();
    let answer: serde_json::Value = serde_json::from_str(&rig.settings.get_response()).unwrap();
    let apps = answer["reads"]["apps"].as_array().unwrap();
    let ids: Vec<_> = apps
        .iter()
        .map(|a| a["bundle_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 3);
    let zulip = apps
        .iter()
        .find(|a| a["bundle_id"] == "chat.zulip")
        .unwrap();
    assert_eq!(
        (zulip["on"].as_bool(), zulip["name"].as_str()),
        (Some(true), Some("Zulip"))
    );
    assert!(!ids.contains(&"old.app") && !ids.contains(&"com.google.Chrome"));
    assert!(
        apps.iter()
            .find(|a| a["bundle_id"] == "test.Notes")
            .unwrap()["on"]
            .as_bool()
            .unwrap()
    );
    let hosts: Vec<_> = answer["reads"]["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (h["host"].as_str().unwrap(), h["on"].as_bool().unwrap()))
        .collect();
    assert_eq!(hosts, [("example.org", true)]);
}

#[test]
fn an_application_switched_off_by_the_name_the_settings_show_stays_off_by_the_name_of_its_windows()
{
    let rig = rig();
    let dir = rig.dirs.0.join("data").join("records").join("screen");
    fs::create_dir_all(&dir).unwrap();
    rig.settings.set_screen_dir(&dir);
    let sampled = |ago: Duration| {
        let time = time::OffsetDateTime::from(SystemTime::now() - ago)
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let line = construct_agent::screen::Line {
            time: time.clone(),
            until: time,
            samples: 1,
            reading: Reading {
                app: Some(App {
                    name: "Code".into(),
                    bundle_id: "test.code".into(),
                }),
                ..Reading::default()
            },
        };
        serde_json::to_string(&line).unwrap()
    };
    // Last in front a little under a week and a day ago: the answer that listed it was
    // a day older than this change, and the change still finds it.
    let ago = Duration::from_hours(24 * 7 + 20);
    fs::write(dir.join("2026-01-01.jsonl"), sampled(ago)).unwrap();
    // The settings show the application by the name the system gives; the toggle sends it back.
    set(
        &rig.settings,
        r#"{"reads":{"apps":[{"bundle_id":"test.code","name":"Visual Studio Code","on":false}]}}"#,
    );
    assert!(!rig.settings.permits_place(r#"Code, "main.rs""#));
}

#[test]
fn the_titles_of_the_tabs_that_are_switched_off_are_not_kept_with_the_text() {
    let rig = rig();
    set(
        &rig.settings,
        r#"{"reads":{"hosts":[{"host":"off.example","on":false}]}}"#,
    );
    chrome(&rig, "https://on.example/docs", "Docs", false);
    rig.signals.edit(|reading| {
        if let Some(tab) = reading.tab.as_mut() {
            tab.others = vec![
                ("Docs".into(), "https://on.example/docs".into()),
                ("Secret plans".into(), "https://off.example/plans".into()),
            ];
        }
    });
    rig.window.show("Docs\nSecret plans\nQuarterly numbers\n");
    assert_eq!(read_after_hold(&rig), Outcome::Stored);
    let kept = rig.kept();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].text, "Docs\nQuarterly numbers\n");
}

#[test]
fn a_tab_that_turns_into_a_switched_off_site_during_the_read_has_its_title_cut_too() {
    let rig = rig();
    set(
        &rig.settings,
        r#"{"reads":{"hosts":[{"host":"off.example","on":false}]}}"#,
    );
    chrome(&rig, "https://on.example/docs", "Docs", false);
    let tabs = |second: &str| {
        vec![
            ("Docs".to_owned(), "https://on.example/docs".to_owned()),
            ("Plans".to_owned(), second.to_owned()),
        ]
    };
    rig.signals.edit(|reading| {
        if let Some(tab) = reading.tab.as_mut() {
            tab.others = tabs("https://on.example/plans");
        }
    });
    rig.window.show("Docs\nPlans\nQuarterly numbers\n");
    // While the window is read, the other tab goes to a site that is switched off.
    let signals = rig.signals.clone();
    *rig.window.during.lock().unwrap() = Some(Box::new(move || {
        signals.edit(|reading| {
            if let Some(tab) = reading.tab.as_mut() {
                tab.others = tabs("https://off.example/plans");
            }
        });
    }));
    assert_eq!(read_after_hold(&rig), Outcome::Stored);
    assert_eq!(rig.kept()[0].text, "Docs\nQuarterly numbers\n");
}
