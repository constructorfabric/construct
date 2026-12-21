//! The window texts that go to the host as screen text records: what is new in a window is
//! gathered while the person stays in it and sent when they leave or after five minutes, with a
//! fake intake and a clock the test moves, and the real settings and store on a temporary
//! directory.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use connectors::ScreenText;
use construct_agent::chat::Link;
use construct_agent::erase::OwnStore;
use construct_agent::forget::keep_forgetting;
use construct_agent::host::Connection;
use construct_agent::screen::Clock;
use construct_agent::screen_records::{
    Answer, CHECK_EVERY, GIVE_UP_AFTER, Intake, MAX_BATCH_BYTES, MAX_TRIES, ScreenRecords, WAIT,
    new_lines,
};
use construct_agent::screen_text::ScreenTexts;
use construct_agent::settings::{Settings, Update};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use toolkit_security::constants::DEFAULT_SUBJECT_ID;

static NEXT: AtomicUsize = AtomicUsize::new(0);

const RECORD_TYPE: &str = "gts.cf.connectors.core.record.v1~cf.construct.screen.text.v1~";
const CONNECTOR_TOKEN: &str = "connector-token";
const TIME_ONE: &str = "2026-12-05T10:00:00Z";
const TIME_TWO: &str = "2026-12-05T10:00:30Z";

struct Dirs(PathBuf);

impl Dirs {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "construct-records-{}-{}",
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

/// A clock the test moves.
struct StepClock(Mutex<SystemTime>);

impl StepClock {
    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for StepClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap()
    }
}

/// Something the person does while the first record is being sent.
type During = Box<dyn FnOnce() + Send>;

/// A change the person makes, named, built for one rig.
type Change = (&'static str, fn(&Rig) -> During);

/// An intake that keeps what it was sent and answers from a list, `202` when it is empty.
struct FakeIntake {
    answers: Mutex<VecDeque<Answer>>,
    posts: Mutex<Vec<Post>>,
    during: Mutex<Option<During>>,
}

struct Post {
    url: String,
    token: String,
    record: Value,
}

impl FakeIntake {
    fn answer(&self, answer: Answer) {
        self.answers.lock().unwrap().push_back(answer);
    }

    fn status(&self, code: u16, body: &str) {
        self.answer(Answer::Status {
            code,
            body: body.to_owned(),
        });
    }

    fn count(&self) -> usize {
        self.posts.lock().unwrap().len()
    }

    /// The records sent so far, oldest first.
    fn records(&self) -> Vec<Value> {
        self.posts
            .lock()
            .unwrap()
            .iter()
            .map(|post| post.record.clone())
            .collect()
    }

    /// The texts of the records sent so far.
    fn texts(&self) -> Vec<String> {
        self.records()
            .iter()
            .map(|record| record["payload"]["text"].as_str().unwrap().to_owned())
            .collect()
    }
}

impl Intake for FakeIntake {
    fn post(&self, connection: &Connection, body: &str) -> Answer {
        self.posts.lock().unwrap().push(Post {
            url: connection.records_url(),
            token: connection.connector_token.clone(),
            record: serde_json::from_str(body).unwrap(),
        });
        let during = self.during.lock().unwrap().take();
        if let Some(during) = during {
            during();
        }
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Answer::Status {
                code: 202,
                body: r#"{"outcome":"received"}"#.to_owned(),
            })
    }
}

struct Rig {
    _dirs: Dirs,
    settings: Settings,
    texts: ScreenTexts,
    link: Link,
    clock: Arc<StepClock>,
    intake: Arc<FakeIntake>,
    records: ScreenRecords,
}

impl Rig {
    fn new() -> Self {
        let dirs = Dirs::new();
        let settings = Settings::open(&dirs.0.join("config")).unwrap();
        set(&settings, r#"{"answered":true}"#);
        set(&settings, r#"{"collection":{"screen":true}}"#);
        let texts = ScreenTexts::new(&dirs.0.join("data"));
        let link = Link::default();
        link.set(Connection {
            port: 4321,
            token: "person-token".into(),
            connector_token: CONNECTOR_TOKEN.into(),
        });
        let clock = Arc::new(StepClock(Mutex::new(
            SystemTime::UNIX_EPOCH + Duration::from_hours(500_000),
        )));
        let intake = Arc::new(FakeIntake {
            answers: Mutex::new(VecDeque::new()),
            posts: Mutex::new(Vec::new()),
            during: Mutex::new(None),
        });
        let records = ScreenRecords::with_parts(
            settings.clone(),
            texts.clone(),
            link.clone(),
            intake.clone(),
            clock.clone(),
        );
        Self {
            _dirs: dirs,
            settings,
            texts,
            link,
            clock,
            intake,
            records,
        }
    }

    /// A read of `app`'s window `title` with `text`, then the check that sends what is due.
    fn read(&self, app: &str, title: &str, text: &str) {
        self.records.accept(&window(app, title, TIME_ONE, text));
        self.records.deliver();
    }

    fn pass(&self, by: Duration) {
        self.clock.advance(by);
        self.records.deliver();
    }
}

fn window(app: &str, title: &str, time: &str, text: &str) -> ScreenText {
    ScreenText {
        time: time.into(),
        application: app.into(),
        bundle_id: format!("test.{app}"),
        title: title.into(),
        address: None,
        private: false,
        text: text.into(),
    }
}

fn digest(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

#[test]
fn a_first_read_gives_every_line_and_a_scroll_only_the_new_ones() {
    assert_eq!(new_lines(None, "a\n b \n\n\nc\n"), ["a", "b", "c"]);
    // A chat that scrolled: the lines of the new bottom.
    assert_eq!(
        new_lines(Some("one\ntwo\nthree\nfour"), "three\nfour\nfive\nsix"),
        ["five", "six"]
    );
    // An edited line in the middle is new, whole.
    assert_eq!(
        new_lines(Some("one\ntwo\nthree"), "one\ntwo, edited\nthree"),
        ["two, edited"]
    );
    // The same text again has nothing new, and an empty one has no lines.
    assert!(new_lines(Some("one\ntwo"), "two\none\n").is_empty());
    assert!(new_lines(None, " \n\n").is_empty());
}

#[test]
fn leaving_a_window_sends_its_new_lines_as_one_record() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello\nare you there");
    assert_eq!(rig.intake.count(), 0, "the person is still in the window");
    rig.records.accept(&window("Notes", "Plan", TIME_TWO, ""));
    rig.records.deliver();
    assert_eq!(rig.intake.texts(), ["hello\nare you there"]);
    // Nothing is sent twice.
    rig.pass(WAIT * 2);
    assert_eq!(rig.intake.count(), 1);
}

#[test]
fn the_reads_of_a_window_are_one_record_with_no_line_twice() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello\nare you there");
    rig.read("Zulip", "Ann", "are you there\nyes\nhello");
    rig.read("Zulip", "Ann", "yes\nhello\nsee you");
    rig.read("Notes", "Plan", "");
    assert_eq!(
        rig.intake.texts(),
        ["hello\nare you there\nyes\nsee you"],
        "one record, in the order the lines came"
    );
}

#[test]
fn a_window_that_shows_nothing_new_sends_nothing() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 1);
    // Back in the window with the same text: no new line, so no batch, so no record.
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 1);
}

#[test]
fn a_window_the_person_stays_in_is_sent_after_five_minutes() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello");
    rig.pass(WAIT.checked_sub(Duration::from_secs(1)).unwrap());
    assert_eq!(rig.intake.count(), 0);
    rig.pass(Duration::from_secs(1));
    assert_eq!(rig.intake.texts(), ["hello"]);
    // What comes after goes in the next record.
    rig.read("Zulip", "Ann", "hello\nagain");
    rig.pass(WAIT);
    assert_eq!(rig.intake.texts(), ["hello", "again"]);
}

#[test]
fn a_mark_of_another_window_makes_the_batch_due() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello");
    // Another title of the same application is another window.
    rig.records.accept(&window("Zulip", "Bob", TIME_TWO, ""));
    rig.records.deliver();
    assert_eq!(rig.intake.texts(), ["hello"]);
}

#[test]
fn a_private_tab_is_never_gathered_or_sent() {
    let rig = Rig::new();
    let mut private = window("Safari", "Bank", TIME_ONE, "account 4417 balance");
    private.private = true;
    rig.records.accept(&private);
    rig.records.deliver();
    rig.read("Notes", "Plan", "");
    rig.pass(WAIT * 2);
    assert_eq!(rig.intake.count(), 0);
    // And what it showed is not remembered: the same text in an open tab is all new.
    rig.read("Safari", "Bank", "account 4417 balance");
    rig.pass(WAIT);
    assert_eq!(rig.intake.texts(), ["account 4417 balance"]);
}

#[test]
fn the_apps_own_windows_and_windows_without_an_application_are_not_sent() {
    let rig = Rig::new();
    rig.read("Construct Browser", "Suggestions", "a suggestion");
    rig.read("", "", "a window of nobody");
    rig.read("Notes", "Plan", "");
    rig.pass(WAIT);
    assert_eq!(rig.intake.count(), 0);
}

#[test]
fn switching_the_screen_off_drops_what_is_gathered() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello");
    set(&rig.settings, r#"{"collection":{"screen":false}}"#);
    rig.pass(WAIT * 2);
    set(&rig.settings, r#"{"collection":{"screen":true}}"#);
    rig.read("Notes", "Plan", "");
    rig.pass(WAIT);
    assert_eq!(rig.intake.count(), 0);
    // The text that was remembered went too: the same text is all new again.
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.texts(), ["hello"]);
}

#[test]
fn switching_all_collection_off_drops_what_is_gathered() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello");
    set(&rig.settings, r#"{"collection":{"enabled":false}}"#);
    rig.read("Notes", "Plan", "");
    set(&rig.settings, r#"{"collection":{"enabled":true}}"#);
    rig.pass(WAIT * 2);
    assert_eq!(rig.intake.count(), 0);
}

#[test]
fn an_erasure_of_the_window_texts_drops_what_is_gathered() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello");
    rig.texts.erase().unwrap();
    rig.read("Notes", "Plan", "");
    rig.pass(WAIT * 2);
    assert_eq!(rig.intake.count(), 0);
    // The remembered text went too.
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.texts(), ["hello"]);
}

#[test]
fn a_place_the_person_switches_off_is_forgotten_and_the_rest_stays() {
    let rig = Rig::new();
    keep_forgetting(
        &rig.settings,
        Some(rig.texts.clone()),
        None,
        Some(rig.records.clone()),
    );
    // The store keeps the Mail text, so the switch deletes one from it too; the Notes line is
    // still waiting when Mail is switched off.
    let mail = window("Mail", "Inbox", TIME_ONE, "a mail");
    rig.texts.keep(mail.clone()).unwrap();
    rig.records.accept(&mail);
    rig.records
        .accept(&window("Notes", "Plan", TIME_ONE, "a note"));
    set(
        &rig.settings,
        r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":false}]}}"#,
    );
    rig.read("Chess", "Game", "");
    assert_eq!(rig.intake.texts(), ["a note"]);
    // Mail is remembered no more: when it is allowed again its text is new.
    set(
        &rig.settings,
        r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":true}]}}"#,
    );
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Chess", "Game", "");
    assert_eq!(rig.intake.texts(), ["a note", "a mail"]);
}

#[test]
fn what_changes_while_another_record_is_sent_stops_the_records_after_it() {
    let cases: [Change; 3] = [
        ("Mail switched off", |rig| {
            let settings = rig.settings.clone();
            Box::new(move || {
                set(
                    &settings,
                    r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":false}]}}"#,
                );
            })
        }),
        ("screen switched off", |rig| {
            let settings = rig.settings.clone();
            Box::new(move || set(&settings, r#"{"collection":{"screen":false}}"#))
        }),
        ("texts erased", |rig| {
            let texts = rig.texts.clone();
            Box::new(move || texts.erase().unwrap())
        }),
    ];
    for (name, during) in cases {
        let rig = Rig::new();
        rig.records
            .accept(&window("Notes", "Plan", TIME_ONE, "a note"));
        rig.records
            .accept(&window("Mail", "Inbox", TIME_ONE, "a secret mail"));
        rig.records.accept(&window("Chess", "Game", TIME_TWO, ""));
        // Both batches are due; the change comes while the first goes out, before the forgetting
        // or the next check could see it.
        *rig.intake.during.lock().unwrap() = Some(during(&rig));
        rig.records.deliver();
        rig.pass(CHECK_EVERY * 10);
        assert_eq!(rig.intake.texts(), ["a note"], "{name}");
    }
}

#[test]
fn a_read_that_comes_while_its_window_is_switched_off_is_never_sent() {
    let rig = Rig::new();
    let off = r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":false}]}}"#;
    set(&rig.settings, off);
    // A read queued before the switch reaches the gatherer after it, and the person switches the
    // window on again before the next check.
    rig.records.accept(&window(
        "Mail",
        "Inbox",
        TIME_ONE,
        "a mail queued before the switch",
    ));
    set(&rig.settings, &off.replace("false", "true"));
    rig.read("Notes", "Plan", "");
    rig.pass(WAIT * 2);
    assert_eq!(rig.intake.count(), 0);
}

#[test]
fn a_window_switched_off_and_on_again_before_the_next_check_sends_nothing_it_showed_before() {
    let rig = Rig::new();
    keep_forgetting(&rig.settings, None, None, Some(rig.records.clone()));
    let off = r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":false}]}}"#;
    rig.records
        .accept(&window("Mail", "Inbox", TIME_ONE, "a mail"));
    set(&rig.settings, off);
    set(&rig.settings, &off.replace("false", "true"));
    rig.read("Notes", "Plan", "");
    rig.pass(WAIT * 2);
    assert_eq!(rig.intake.count(), 0);
}

#[test]
fn only_the_last_eight_windows_are_remembered() {
    let rig = Rig::new();
    for n in 0..9 {
        rig.read("Zulip", &format!("Chat {n}"), "same line");
    }
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 9);
    // The ninth window pushed the first out; the second is still remembered.
    rig.read("Zulip", "Chat 1", "same line");
    rig.read("Zulip", "Chat 0", "same line");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 10);
}

#[test]
fn the_record_has_the_gears_shape() {
    let rig = Rig::new();
    let mut read = window("Safari", "Issue 7", TIME_ONE, "first line\nsecond line");
    read.address = Some("https://user:secret@example.org/issues/7?token=abc#top".into());
    rig.records.accept(&read);
    let mut later = read.clone();
    later.time = TIME_TWO.into();
    later.text = "first line\nsecond line\nthird line".into();
    rig.records.accept(&later);
    rig.read("Notes", "Plan", "");

    let text = "first line\nsecond line\nthird line";
    let version = format!("sha256:{}", digest(text));
    let subject = DEFAULT_SUBJECT_ID.to_string();
    let records = rig.intake.records();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record["type"], RECORD_TYPE);
    assert_eq!(record["version"], version);
    assert_eq!(record["subject_id"], subject);
    assert_eq!(record["observed_at"], TIME_TWO);
    assert_eq!(
        record["payload"],
        json!({
            "application": "Safari",
            "title": "Issue 7",
            "address": "https://example.org/issues/7",
            "text": text,
        })
    );
    // The provenance is the subject, a digest of the window, and the version.
    let provenance = record["provenance"].as_str().unwrap();
    let window_part = provenance
        .strip_prefix(&format!("{subject}/"))
        .and_then(|rest| rest.strip_suffix(&format!("/{version}")))
        .unwrap();
    assert_eq!(window_part.len(), 64);
    assert!(
        window_part
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    for secret in ["Issue 7", "example.org", "first line"] {
        assert!(!provenance.contains(secret), "{provenance}");
    }
}

#[test]
fn the_record_goes_to_the_records_route_as_the_connector() {
    let rig = Rig::new();
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    let posts = rig.intake.posts.lock().unwrap();
    assert_eq!(posts[0].token, CONNECTOR_TOKEN);
    assert!(
        posts[0]
            .url
            .starts_with("http://127.0.0.1:4321/construct/v1/records?tenant="),
        "{}",
        posts[0].url
    );
}

#[test]
fn an_address_that_is_not_http_or_https_or_is_missing_is_left_out() {
    let rig = Rig::new();
    for (title, address) in [
        ("File", Some("file:///Users/me/notes.txt")),
        ("Nothing", None),
        ("Garbage", Some("not an address")),
    ] {
        let mut read = window("Safari", title, TIME_ONE, "a line");
        read.address = address.map(str::to_owned);
        rig.records.accept(&read);
    }
    rig.read("Notes", "Plan", "");
    let records = rig.intake.records();
    assert_eq!(records.len(), 3);
    for record in records {
        assert!(record["payload"].get("address").is_none(), "{record}");
    }
}

#[test]
fn a_window_without_a_title_sends_an_empty_title() {
    let rig = Rig::new();
    rig.read("Notes", "", "a line");
    rig.read("Zulip", "Ann", "");
    assert_eq!(rig.intake.records()[0]["payload"]["title"], "");
}

#[test]
fn received_and_repeat_are_done_and_not_sent_again() {
    for code in [202, 200] {
        let rig = Rig::new();
        rig.intake.status(code, "{}");
        rig.read("Zulip", "Ann", "hello");
        rig.read("Notes", "Plan", "");
        rig.pass(CHECK_EVERY * 10);
        assert_eq!(rig.intake.count(), 1, "{code}");
    }
}

#[test]
fn a_host_that_is_busy_or_throttling_gets_the_same_record_at_the_next_check() {
    for code in [503, 429] {
        let rig = Rig::new();
        rig.intake.status(code, "{}");
        rig.read("Zulip", "Ann", "hello");
        rig.read("Notes", "Plan", "");
        assert_eq!(rig.intake.count(), 1, "{code}");
        // Not again before the next check.
        rig.pass(Duration::from_secs(1));
        assert_eq!(rig.intake.count(), 1, "{code}");
        rig.pass(CHECK_EVERY);
        assert_eq!(rig.intake.count(), 2, "{code}");
        let records = rig.intake.records();
        assert_eq!(records[0], records[1], "{code}");
        // It was taken: it is not sent a third time.
        rig.pass(CHECK_EVERY * 10);
        assert_eq!(rig.intake.count(), 2, "{code}");
    }
}

#[test]
fn a_host_that_never_takes_the_record_is_given_up_on_after_a_few_tries() {
    let rig = Rig::new();
    for _ in 0..MAX_TRIES * 2 {
        rig.intake.status(503, "{}");
    }
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    for _ in 0..MAX_TRIES * 2 {
        rig.pass(CHECK_EVERY);
    }
    assert_eq!(rig.intake.count(), usize::try_from(MAX_TRIES).unwrap());
}

#[test]
fn a_record_waits_for_the_connection_and_is_sent_once_there_is_one() {
    let rig = Rig::new();
    rig.link.clear();
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    // A host that takes long to start is not a host that refuses: waiting is not a try.
    for _ in 0..MAX_TRIES * 2 {
        rig.pass(CHECK_EVERY);
    }
    assert_eq!(rig.intake.count(), 0);
    rig.link.set(Connection {
        port: 4321,
        token: "person-token".into(),
        connector_token: CONNECTOR_TOKEN.into(),
    });
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.texts(), ["hello"]);
}

#[test]
fn a_connection_that_is_refused_keeps_the_record_for_the_next_check() {
    let rig = Rig::new();
    for _ in 0..MAX_TRIES * 2 {
        rig.intake.answer(Answer::NoConnection);
    }
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    for _ in 0..MAX_TRIES * 2 {
        rig.pass(CHECK_EVERY);
    }
    let tries = usize::try_from(MAX_TRIES * 2).unwrap();
    assert_eq!(
        rig.intake.count(),
        tries + 1,
        "refused connections are not tries"
    );
    assert_eq!(rig.intake.texts()[tries], "hello");
}

#[test]
fn a_record_is_let_go_after_an_hour_without_a_host() {
    let rig = Rig::new();
    rig.link.clear();
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    rig.pass(GIVE_UP_AFTER);
    rig.link.set(Connection {
        port: 4321,
        token: "person-token".into(),
        connector_token: CONNECTOR_TOKEN.into(),
    });
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.count(), 0);
}

#[test]
fn records_tried_again_keep_their_order() {
    let rig = Rig::new();
    rig.intake.status(503, "{}");
    rig.intake.status(503, "{}");
    rig.records
        .accept(&window("Zulip", "Ann", TIME_ONE, "first"));
    rig.records
        .accept(&window("Notes", "Plan", TIME_ONE, "second"));
    rig.read("Chess", "Game", "");
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.texts(), ["first", "second", "first", "second"]);

    // A record tried again goes before one gathered after it in another window.
    let rig = Rig::new();
    rig.intake.status(503, "{}");
    rig.read("Zulip", "Ann", "older");
    rig.read("Notes", "Plan", "newer");
    rig.pass(WAIT);
    assert_eq!(rig.intake.texts(), ["older", "older", "newer"]);
}

#[test]
fn a_record_tried_again_takes_no_new_line_and_goes_before_the_newer_one() {
    let rig = Rig::new();
    rig.intake.status(503, "{}");
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    // Back in the window before the next check: the new line goes in a record of its own, which
    // waits for the older one of the window.
    rig.read("Zulip", "Ann", "hello\nagain");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.texts(), ["hello"]);
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.texts(), ["hello", "hello", "again"]);
}

#[test]
fn a_refused_record_is_dropped_and_not_sent_again() {
    let rig = Rig::new();
    rig.intake.status(
        422,
        r#"{"context":{"field_violations":[{"field":"/payload/text","reason":"SCHEMA_VIOLATION"}]}}"#,
    );
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    rig.pass(CHECK_EVERY * 10);
    assert_eq!(rig.intake.count(), 1);
}

#[test]
fn a_server_error_a_timeout_and_a_lost_answer_send_the_same_record_again() {
    for answer in [
        Answer::Status {
            code: 500,
            body: String::new(),
        },
        Answer::Status {
            code: 408,
            body: String::new(),
        },
        Answer::Lost,
    ] {
        let rig = Rig::new();
        let name = format!("{answer:?}");
        rig.intake.answer(answer);
        rig.read("Zulip", "Ann", "hello");
        rig.read("Notes", "Plan", "");
        rig.pass(CHECK_EVERY * 10);
        let records = rig.intake.records();
        assert_eq!(records.len(), 2, "{name}");
        assert_eq!(records[0], records[1], "{name}");
    }
}

#[test]
fn a_client_error_drops_the_record() {
    let rig = Rig::new();
    rig.intake.status(403, "not json");
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    rig.pass(CHECK_EVERY * 10);
    assert_eq!(rig.intake.count(), 1);
}

#[test]
fn a_long_page_is_split_into_records_of_at_most_the_largest_size() {
    let rig = Rig::new();
    let lines: Vec<String> = (0..4000)
        .map(|n| format!("line number {n} of a long page {}", "x".repeat(30)))
        .collect();
    // One read of the whole page: the full records go at once, the rest when the wait is over.
    // The first is not taken at once, and the others wait for it.
    rig.intake.status(503, "{}");
    rig.read("Notes", "Plan", &lines.join("\n"));
    assert_eq!(rig.intake.count(), 1);
    rig.pass(WAIT);
    let texts = rig.intake.texts();
    assert!(texts.len() >= 4, "{}", texts.len());
    assert!(texts.iter().all(|text| text.len() <= MAX_BATCH_BYTES));
    assert_eq!(texts[0], texts[1]);
    assert_eq!(
        texts[1..].join("\n"),
        lines.join("\n"),
        "every line once, in order"
    );
}

#[test]
fn a_line_longer_than_a_record_is_cut() {
    let rig = Rig::new();
    let line = "é".repeat(MAX_BATCH_BYTES);
    rig.read("Notes", "Plan", &line);
    rig.read("Zulip", "Ann", "");
    let texts = rig.intake.texts();
    assert_eq!(texts.len(), 1);
    assert!(texts[0].len() <= MAX_BATCH_BYTES);
    assert!(line.starts_with(&texts[0]));
}

#[test]
fn the_thread_gathers_and_sends_what_the_store_tells_it() {
    let rig = Rig::new();
    let (observer, _stop) = rig.records.spawn();
    let started = Instant::now();
    observer(&window("Zulip", "Ann", TIME_ONE, "hello"));
    observer(&window("Notes", "Plan", TIME_TWO, ""));
    // The observer only queued the reads; the thread sends them.
    while rig.intake.count() == 0 && started.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(rig.intake.texts(), ["hello"]);
}
