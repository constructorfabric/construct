//! The looks at the front window: the sampler on a fake clock, fake signals, a fake window and fake
//! random numbers, the store that keeps the looks, and the erasure, with real settings on a
//! temporary directory.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use construct_agent::activity::rules::Look;
use construct_agent::chat_match::ChatIndex;
use construct_agent::erase::{OwnStore, own_stores};
use construct_agent::looks::{
    LookLine, LookTimes, Looks, MEAN, Moment, NoWindowText, Timing, WindowText, read_file,
};
use construct_agent::screen::{Clock, Failure, Grant, Reading, Signals};
use construct_agent::screenshots::Random;
use construct_agent::settings::{Settings, Update};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// What the fake window shows: words that no file may ever hold.
const WINDOW: &str = "account 4417 balance transfer pending, the parser drops the trailing comma \
                      when the list has one element, and a private message from nobody";
/// What a chat said, in part the same words.
const SAID: &str = "the parser drops the trailing comma when the list has one element";

/// A directory of its own, with the settings in `config` and the data in `data`.
struct Dirs {
    root: PathBuf,
}

impl Dirs {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "construct-looks-{}-{}",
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

    fn looks_dir(&self) -> PathBuf {
        self.data().join("records").join("looks")
    }

    fn screenshots_dir(&self) -> PathBuf {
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

fn screen_off(settings: &Settings) {
    set(settings, r#"{"collection":{"screen":false}}"#);
}

/// Noon of a local day, so that a test of a few hours does not cross local midnight.
fn local_noon() -> SystemTime {
    use chrono::{Local, TimeZone};
    let around =
        chrono::DateTime::<Local>::from(SystemTime::UNIX_EPOCH + Duration::from_hours(500_004));
    let noon = around.date_naive().and_hms_opt(12, 0, 0).unwrap();
    SystemTime::from(Local.from_local_datetime(&noon).earliest().unwrap())
}

fn seconds(at: SystemTime) -> i64 {
    i64::try_from(at.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs()).unwrap()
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
}

impl FakeSignals {
    fn new(supported: bool) -> Arc<Self> {
        Arc::new(Self {
            supported,
            state: Mutex::new(Ok(Reading::default())),
            reads: AtomicUsize::new(0),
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
        self.state.lock().unwrap().clone()
    }
}

/// A front window the test drives: the text it shows, and whether a read fails or hangs.
struct FakeWindow {
    supported: bool,
    shows: Mutex<Result<String, Failure>>,
    reads: AtomicUsize,
    /// While set, a read does not return.
    hung: AtomicBool,
    /// Run in the middle of each read, before it returns.
    during: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl FakeWindow {
    fn showing(text: &str) -> Arc<Self> {
        Arc::new(Self {
            supported: true,
            shows: Mutex::new(Ok(text.to_owned())),
            reads: AtomicUsize::new(0),
            hung: AtomicBool::new(false),
            during: Mutex::new(None),
        })
    }

    fn show(&self, text: &str) {
        *self.shows.lock().unwrap() = Ok(text.to_owned());
    }

    fn fail(&self, failure: Failure) {
        *self.shows.lock().unwrap() = Err(failure);
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl WindowText for FakeWindow {
    fn supported(&self) -> bool {
        self.supported
    }

    fn read(&self) -> Result<String, Failure> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        while self.hung.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        if let Some(during) = &*self.during.lock().unwrap() {
            during();
        }
        self.shows.lock().unwrap().clone()
    }
}

/// Random numbers that are always one half.
struct Half;

impl Random for Half {
    fn unit(&self) -> Option<f64> {
        Some(0.5)
    }
}

fn timing() -> Timing {
    Timing {
        mean: MEAN,
        signals_limit: Duration::from_secs(1),
        read_limit: Duration::from_secs(1),
    }
}

/// Everything a test of the sampler needs, with one chat stored in the index at noon.
struct Rig {
    dirs: Dirs,
    settings: Settings,
    signals: Arc<FakeSignals>,
    window: Arc<FakeWindow>,
    clock: Arc<FakeClock>,
    chats: Arc<ChatIndex>,
    times: LookTimes,
    seen: Arc<Mutex<Vec<Look>>>,
    looks: Looks,
}

fn rig() -> Rig {
    let dirs = Dirs::new();
    let settings = dirs.settings();
    screen_on(&settings);
    let signals = FakeSignals::new(true);
    signals.person(0, false);
    let window = FakeWindow::showing(WINDOW);
    let clock = FakeClock::at_noon();
    let chats = Arc::new(ChatIndex::new());
    chats.add("claude-code", "chat-a", seconds(local_noon()), SAID);
    let times = LookTimes::new(&dirs.data());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&seen);
    times.set_observer(Arc::new(move |look| {
        heard.lock().unwrap().push(look.clone());
    }));
    let looks = Looks::with_parts(
        settings.clone(),
        signals.clone(),
        window.clone(),
        Arc::clone(&chats),
        times.clone(),
        clock.clone(),
        Arc::new(Half),
        timing(),
    );
    Rig {
        dirs,
        settings,
        signals,
        window,
        clock,
        chats,
        times,
        seen,
        looks,
    }
}

/// What the files of the looks hold, in the order of the days and of the lines.
fn kept(dirs: &Dirs) -> Vec<Look> {
    let mut files: Vec<PathBuf> = fs::read_dir(dirs.looks_dir())
        .map(|entries| entries.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    files.sort();
    files
        .iter()
        .flat_map(|file| read_file(file).unwrap())
        .collect()
}

fn chat_a() -> (String, String) {
    ("claude-code".to_owned(), "chat-a".to_owned())
}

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
            found.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
    found
}

// ---- what a look keeps ----

#[test]
fn a_window_that_shows_a_chat_is_kept_with_that_chat() {
    let rig = rig();
    assert_eq!(rig.looks.moment(), Moment::Named);
    let at = seconds(local_noon());
    assert_eq!(
        kept(&rig.dirs),
        vec![Look {
            second: at,
            chat: Some(chat_a())
        }]
    );
    // The observer heard of the same look.
    assert_eq!(*rig.seen.lock().unwrap(), kept(&rig.dirs));
}

#[test]
fn a_window_that_shows_no_known_chat_is_kept_with_no_chat() {
    let rig = rig();
    rig.window
        .show("a page about something else entirely, with words in it");
    assert_eq!(rig.looks.moment(), Moment::Unnamed);
    assert_eq!(
        kept(&rig.dirs),
        vec![Look {
            second: seconds(local_noon()),
            chat: None
        }]
    );
}

#[test]
fn an_empty_window_is_kept_with_no_chat() {
    let rig = rig();
    rig.window.show("");
    assert_eq!(rig.looks.moment(), Moment::Unnamed);
    assert_eq!(kept(&rig.dirs).len(), 1);
    assert_eq!(kept(&rig.dirs)[0].chat, None);
}

#[test]
fn a_person_who_is_away_is_kept_with_no_chat_and_the_window_is_not_read() {
    let rig = rig();
    // A window was read and worked, so an absence says that no chat was in front of the person.
    assert_eq!(rig.looks.moment(), Moment::Named);
    for (idle, locked) in [(121, false), (3600, false), (0, true)] {
        rig.signals.person(idle, locked);
        rig.clock.advance(Duration::from_secs(40));
        assert_eq!(rig.looks.moment(), Moment::Away, "{idle} {locked}");
    }
    assert_eq!(rig.window.reads(), 1);
    let looks = kept(&rig.dirs);
    assert_eq!(looks.len(), 4);
    assert!(looks[1..].iter().all(|look| look.chat.is_none()));
}

#[test]
fn an_absence_with_no_read_that_worked_is_kept_nowhere() {
    // The agent starts while the person is away: no window was read yet.
    let rig = rig();
    rig.signals.person(3600, false);
    assert_eq!(rig.looks.moment(), Moment::Waiting);
    assert!(kept(&rig.dirs).is_empty());
    assert!(!rig.dirs.looks_dir().exists());
    assert!(rig.seen.lock().unwrap().is_empty());
    // The person is back and a read works: now an absence counts.
    rig.signals.person(0, false);
    assert_eq!(rig.looks.moment(), Moment::Named);
    rig.signals.person(3600, false);
    rig.clock.advance(Duration::from_secs(40));
    assert_eq!(rig.looks.moment(), Moment::Away);
}

#[test]
fn an_absence_after_a_read_that_failed_or_lacked_the_permission_is_kept_nowhere() {
    for failure in [Failure::NeedsPermission, Failure::Failed("no window")] {
        let rig = rig();
        assert_eq!(rig.looks.moment(), Moment::Named);
        rig.window.fail(failure);
        rig.clock.advance(Duration::from_secs(40));
        let _moment = rig.looks.moment();
        // The person goes away: no look may say that nobody was in a chat.
        rig.signals.person(3600, false);
        rig.clock.advance(Duration::from_secs(40));
        assert_eq!(rig.looks.moment(), Moment::Waiting);
        assert_eq!(kept(&rig.dirs).len(), 1);
    }
}

#[test]
fn an_absence_after_the_switch_was_off_waits_for_a_read_that_works() {
    let rig = rig();
    assert_eq!(rig.looks.moment(), Moment::Named);
    screen_off(&rig.settings);
    assert_eq!(rig.looks.moment(), Moment::Off);
    screen_on(&rig.settings);
    rig.signals.person(3600, false);
    assert_eq!(rig.looks.moment(), Moment::Waiting);
    assert_eq!(kept(&rig.dirs).len(), 1);
}

#[test]
fn the_idle_limit_of_the_screen_time_is_the_limit_of_being_present() {
    let rig = rig();
    rig.signals.person(120, false);
    assert_eq!(rig.looks.moment(), Moment::Named);
}

#[test]
fn nothing_is_kept_or_read_while_the_switch_is_off() {
    let rig = rig();
    screen_off(&rig.settings);
    assert_eq!(rig.looks.moment(), Moment::Off);
    assert_eq!(rig.signals.reads(), 0);
    assert_eq!(rig.window.reads(), 0);
    assert!(kept(&rig.dirs).is_empty());
    assert!(!rig.dirs.looks_dir().exists());
    // Switched on again, the next moment keeps a look.
    screen_on(&rig.settings);
    assert_eq!(rig.looks.moment(), Moment::Named);
}

#[test]
fn nothing_is_kept_while_the_permission_is_missing() {
    let rig = rig();
    rig.window.fail(Failure::NeedsPermission);
    assert_eq!(rig.looks.moment(), Moment::NeedsPermission);
    rig.signals.fail(Failure::NeedsPermission);
    assert_eq!(rig.looks.moment(), Moment::NeedsPermission);
    assert!(kept(&rig.dirs).is_empty());
    // The permission comes: looks are kept again.
    rig.signals.person(0, false);
    rig.window.show(WINDOW);
    assert_eq!(rig.looks.moment(), Moment::Named);
}

#[test]
fn nothing_is_kept_when_a_read_fails() {
    let rig = rig();
    rig.window.fail(Failure::Failed("no window"));
    assert_eq!(rig.looks.moment(), Moment::Failed("no window"));
    rig.signals.fail(Failure::Failed("no signals"));
    assert_eq!(rig.looks.moment(), Moment::Failed("no signals"));
    assert!(kept(&rig.dirs).is_empty());
}

#[test]
fn a_window_that_does_not_answer_in_time_keeps_no_look() {
    let rig = rig();
    rig.window.hung.store(true, Ordering::SeqCst);
    let looks = Looks::with_parts(
        rig.settings.clone(),
        rig.signals.clone(),
        rig.window.clone(),
        Arc::new(ChatIndex::new()),
        rig.times.clone(),
        rig.clock.clone(),
        Arc::new(Half),
        Timing {
            read_limit: Duration::from_millis(50),
            ..timing()
        },
    );
    assert_eq!(
        looks.moment(),
        Moment::Failed("the reader of the window did not answer in time")
    );
    assert!(kept(&rig.dirs).is_empty());
    rig.window.hung.store(false, Ordering::SeqCst);
}

#[test]
fn a_switch_that_goes_off_during_the_read_keeps_no_look() {
    let rig = rig();
    let settings = rig.settings.clone();
    *rig.window.during.lock().unwrap() = Some(Box::new(move || screen_off(&settings)));
    assert_eq!(rig.looks.moment(), Moment::Off);
    assert!(kept(&rig.dirs).is_empty());
}

#[test]
fn the_look_of_each_moment_is_kept_at_its_own_time() {
    let rig = rig();
    for _ in 0..3 {
        assert_eq!(rig.looks.moment(), Moment::Named);
        rig.clock.advance(Duration::from_secs(40));
    }
    let at = seconds(local_noon());
    let times: Vec<i64> = kept(&rig.dirs).iter().map(|look| look.second).collect();
    assert_eq!(times, vec![at, at + 40, at + 80]);
}

// ---- what the files hold ----

#[test]
fn no_file_holds_a_word_of_the_window_or_of_the_chat() {
    let rig = rig();
    for _ in 0..3 {
        let _moment = rig.looks.moment();
        rig.clock.advance(Duration::from_secs(40));
    }
    let files = files_under(&rig.dirs.data());
    assert!(!files.is_empty());
    for (path, content) in files {
        let text = String::from_utf8_lossy(&content).to_lowercase();
        for word in ["account", "4417", "balance", "parser", "comma", "private"] {
            assert!(!text.contains(word), "{} holds {word}", path.display());
        }
    }
}

#[test]
fn a_line_holds_the_time_the_tool_and_the_session() {
    let rig = rig();
    let _moment = rig.looks.moment();
    let files = files_under(&rig.dirs.looks_dir());
    assert_eq!(files.len(), 1);
    let line = String::from_utf8(files[0].1.clone()).unwrap();
    let parsed: LookLine = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(parsed.tool, "claude-code");
    assert_eq!(parsed.session, "chat-a");
    assert!(parsed.time.ends_with('Z'), "{}", parsed.time);
    // A look of a person who is away holds the time only.
    rig.signals.person(600, false);
    rig.clock.advance(Duration::from_secs(40));
    let _moment = rig.looks.moment();
    let files = files_under(&rig.dirs.looks_dir());
    let text = String::from_utf8(files[0].1.clone()).unwrap();
    let last = text.lines().last().unwrap();
    let fields: serde_json::Value = serde_json::from_str(last).unwrap();
    assert_eq!(fields.as_object().unwrap().len(), 1, "{last}");
    assert!(fields.get("time").is_some(), "{last}");
}

#[test]
fn the_files_are_for_the_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let rig = rig();
    let _moment = rig.looks.moment();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&rig.dirs.looks_dir()) & 0o077, 0);
    for (path, _) in files_under(&rig.dirs.looks_dir()) {
        assert_eq!(mode(&path) & 0o077, 0, "{}", path.display());
    }
}

#[test]
fn the_reader_skips_a_torn_line_and_a_line_with_no_time() {
    let dirs = Dirs::new();
    fs::create_dir_all(dirs.data()).unwrap();
    let path = dirs.data().join("day.jsonl");
    fs::write(
        &path,
        concat!(
            "{\"time\":\"2026-12-02T10:00:00Z\",\"tool\":\"codex\",\"session\":\"s\"}\n",
            "{\"time\":\"not a time\"}\n",
            "{\"time\":\"2026-12-02T10:00:40Z\"}\n",
            "{\"time\":\"2026-12-02T10:01:2",
        ),
    )
    .unwrap();
    let looks = read_file(&path).unwrap();
    assert_eq!(looks.len(), 2);
    assert_eq!(looks[0].chat, Some(("codex".to_owned(), "s".to_owned())));
    assert_eq!(looks[1].chat, None);
    assert_eq!(looks[1].second - looks[0].second, 40);
    // A missing file has none.
    assert!(
        read_file(&dirs.data().join("none.jsonl"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_looks_are_not_session_records() {
    use construct_agent::records::FileSink;
    let rig = rig();
    let _moment = rig.looks.moment();
    let sink = FileSink::new(&rig.dirs.data());
    assert!(sink.session_files().unwrap().is_empty());
    assert_eq!(sink.look_files().unwrap().len(), 1);
}

#[test]
fn the_index_loads_the_chats_stored_on_this_computer() {
    use connectors::{Author, Record, Role, Turn};
    use construct_agent::chat_match::second_of;
    use construct_agent::records::{FileSink, Sink};

    let dirs = Dirs::new();
    let mut sink = FileSink::new(&dirs.data());
    let time = "2026-12-02T10:00:00Z";
    for (session, text) in [
        ("chat-a", SAID),
        ("chat-b", "some other words about nothing here"),
    ] {
        sink.append(&Record::Turn(Turn {
            tool: "claude-code".into(),
            session: session.into(),
            time: time.into(),
            folder: "/work/x".into(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: text.into(),
            tools: Vec::new(),
        }))
        .unwrap();
    }
    let index = ChatIndex::new();
    index.load(&sink);
    assert_eq!(index.name(WINDOW, second_of(time).unwrap()), Some(chat_a()));
    // Loading the same files again changes nothing.
    index.load(&sink);
    assert_eq!(index.name(WINDOW, second_of(time).unwrap()), Some(chat_a()));
}

// ---- the erasure ----

#[test]
fn erasing_removes_the_looks_and_the_old_times_of_screenshots_and_keeps_on() {
    let rig = rig();
    let _moment = rig.looks.moment();
    fs::create_dir_all(rig.dirs.screenshots_dir()).unwrap();
    fs::write(rig.dirs.screenshots_dir().join("2026-12-01.jsonl"), b"{}\n").unwrap();
    assert!(rig.dirs.looks_dir().exists());
    rig.times.erase().unwrap();
    assert!(!rig.dirs.looks_dir().exists());
    assert!(!rig.dirs.screenshots_dir().exists());
    // Erasing what is not there is no error.
    rig.times.erase().unwrap();
    // After an erasure it keeps on: the next look makes the folder again.
    rig.clock.advance(Duration::from_secs(40));
    let _moment = rig.looks.moment();
    assert_eq!(files_under(&rig.dirs.looks_dir()).len(), 1);
}

#[test]
fn the_list_of_the_agents_own_stores_reaches_the_looks() {
    use construct_agent::activity::Feed;
    use construct_agent::chat::Link;
    use construct_agent::follow::Erase;
    use construct_agent::manage::Manager;

    let rig = rig();
    let _moment = rig.looks.moment();
    assert!(rig.dirs.looks_dir().exists());
    // The old screenshot times of an earlier version go too.
    fs::create_dir_all(rig.dirs.screenshots_dir()).unwrap();
    fs::write(rig.dirs.screenshots_dir().join("2026-12-01.jsonl"), b"{}\n").unwrap();
    let feed = Feed::new();
    feed.set_chats(Arc::clone(&rig.chats));
    assert_eq!(
        rig.chats.name(WINDOW, seconds(local_noon())),
        Some(chat_a())
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let manage = Manager::open(
        &rig.dirs.root.join("manage"),
        rig.dirs.settings(),
        Link::default(),
    )
    .unwrap();
    let sessions = Erase::new(&rig.dirs.data(), &["claude-code", "codex"]);
    let stores = own_stores(
        &sessions,
        None,
        &manage,
        &feed,
        None,
        None,
        Some(&rig.times),
        None,
        None,
        None,
        None,
        runtime.handle(),
    );
    let failed = stores.erase();
    assert!(failed.is_empty(), "{failed:?}");
    // Removing the looks from the list makes this test fail.
    assert!(!rig.dirs.looks_dir().exists());
    assert!(!rig.dirs.screenshots_dir().exists());
    // The words of the chats went with the record files they came from: a window that showed a
    // chat then names none now.
    assert_eq!(rig.chats.name(WINDOW, seconds(local_noon())), None);
}

// ---- the loop ----

#[test]
fn the_loop_looks_at_each_moment_until_it_is_dropped() {
    let rig = rig();
    let looks = Looks::with_parts(
        rig.settings.clone(),
        rig.signals.clone(),
        rig.window.clone(),
        Arc::new(ChatIndex::new()),
        rig.times.clone(),
        rig.clock.clone(),
        Arc::new(Half),
        Timing {
            mean: Duration::from_millis(20),
            ..timing()
        },
    );
    let alive = looks.spawn();
    assert!(wait_for(|| rig.window.reads() >= 3));
    drop(alive);
    thread::sleep(Duration::from_millis(200));
    let reads = rig.window.reads();
    // Nothing more comes once the loop is dropped.
    thread::sleep(Duration::from_millis(200));
    assert_eq!(rig.window.reads(), reads);
    // Every read was kept as a look (the fake clock stands still, so they share a second).
    assert_eq!(rig.seen.lock().unwrap().len(), reads);
}

#[test]
fn no_thread_is_started_where_nothing_can_be_read() {
    let rig = rig();
    let unsupported = Looks::with_parts(
        rig.settings.clone(),
        rig.signals.clone(),
        Arc::new(NoWindowText),
        Arc::new(ChatIndex::new()),
        rig.times.clone(),
        rig.clock.clone(),
        Arc::new(Half),
        Timing {
            mean: Duration::from_millis(10),
            ..timing()
        },
    );
    let alive = unsupported.spawn();
    thread::sleep(Duration::from_millis(100));
    // A thread holds the receiver of the sender; with none started it is closed already.
    assert!(alive.send(()).is_err());
    assert_eq!(rig.signals.reads(), 0);
    assert!(kept(&rig.dirs).is_empty());
}

#[test]
fn the_mean_of_the_looks_is_forty_seconds() {
    assert_eq!(MEAN, Duration::from_secs(40));
}
