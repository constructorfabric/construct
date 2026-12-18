//! The window texts that go to the host as screen text records: what is new in a window is
//! gathered while the person stays in it and sent when they leave or after five minutes, and the
//! records of a window the person switches off are forgotten in the host, with a fake intake and a
//! clock the test moves, and the real settings, store and ledger on a temporary directory.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::collections::{BTreeSet, VecDeque};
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
    Answer, CHECK_EVERY, FORGET_AGAIN_AFTER, GIVE_UP_AFTER, Intake, MAX_BATCH_BYTES, MAX_FORGOTTEN,
    MAX_TRIES, ScreenRecords, WAIT, new_lines,
};
use construct_agent::screen_text::ScreenTexts;
use construct_agent::sent_records::SentRecords;
use construct_agent::settings::{Settings, Update};
use construct_agent::spend::{Spend, WINDOW};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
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

/// An intake that keeps what it was sent and answers from a list, `202` when it is empty; its
/// forget route answers from a list of its own, `200` when it is empty.
struct FakeIntake {
    answers: Mutex<VecDeque<Answer>>,
    posts: Mutex<Vec<Post>>,
    during: Mutex<Option<During>>,
    forget_answers: Mutex<VecDeque<Answer>>,
    forgets: Mutex<Vec<ForgetCall>>,
}

struct Post {
    url: String,
    token: String,
    record: Value,
}

struct ForgetCall {
    url: String,
    token: String,
    body: Value,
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

    fn forget_answer(&self, answer: Answer) {
        self.forget_answers.lock().unwrap().push_back(answer);
    }

    fn forget_status(&self, code: u16, body: &str) {
        self.forget_answer(Answer::Status {
            code,
            body: body.to_owned(),
        });
    }

    /// How many calls to forget were made.
    fn forget_count(&self) -> usize {
        self.forgets.lock().unwrap().len()
    }

    /// The records of every call to forget, oldest call first.
    fn forgotten(&self) -> Vec<Vec<Value>> {
        self.forgets
            .lock()
            .unwrap()
            .iter()
            .map(|call| call.body["records"].as_array().unwrap().clone())
            .collect()
    }

    /// The provenances of the records of every call to forget, oldest call first.
    fn forgotten_provenances(&self) -> Vec<Vec<String>> {
        self.forgotten()
            .iter()
            .map(|call| {
                call.iter()
                    .map(|record| record["provenance"].as_str().unwrap().to_owned())
                    .collect()
            })
            .collect()
    }

    /// The provenances of the records sent so far, oldest first.
    fn provenances(&self) -> Vec<String> {
        self.records()
            .iter()
            .map(|record| record["provenance"].as_str().unwrap().to_owned())
            .collect()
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

    fn forget(&self, connection: &Connection, body: &str) -> Answer {
        self.forgets.lock().unwrap().push(ForgetCall {
            url: connection.forget_url(),
            token: connection.connector_token.clone(),
            body: serde_json::from_str(body).unwrap(),
        });
        self.forget_answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Answer::Status {
                code: 200,
                body: r#"{"removed":0,"kept":0,"under_review":0}"#.to_owned(),
            })
    }
}

struct Rig {
    dirs: Dirs,
    settings: Settings,
    texts: ScreenTexts,
    sent: SentRecords,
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
        let sent = SentRecords::new(&dirs.0.join("data"));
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
            forget_answers: Mutex::new(VecDeque::new()),
            forgets: Mutex::new(Vec::new()),
        });
        let records = ScreenRecords::with_parts(
            settings.clone(),
            texts.clone(),
            sent.clone(),
            link.clone(),
            intake.clone(),
            clock.clone(),
        );
        Self {
            dirs,
            settings,
            texts,
            sent,
            link,
            clock,
            intake,
            records,
        }
    }

    /// A gatherer started again over what the first one left on the disk, as after a restart.
    fn restarted(&self) -> ScreenRecords {
        ScreenRecords::with_parts(
            self.settings.clone(),
            self.texts.clone(),
            self.sent.clone(),
            self.link.clone(),
            self.intake.clone(),
            self.clock.clone(),
        )
    }

    /// The ledger's files, as they are on the disk, in one text.
    fn ledger_files(&self) -> String {
        let dir = self.dirs.0.join("data/records/screen-records-sent");
        let mut names: Vec<_> = fs::read_dir(dir)
            .map(|entries| entries.map(|e| e.unwrap().path()).collect())
            .unwrap_or_default();
        names.sort();
        names
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect()
    }

    /// What the person does: the reads they allow change, and the gatherer is told, as
    /// `keep_forgetting` does it.
    fn allow(&self, json: &str) {
        set(&self.settings, json);
        self.records.forget_unallowed_places();
    }

    /// A read of `window`, then one of another window, so that its lines are sent.
    fn send(&self, read: &ScreenText) {
        self.records.accept(read);
        self.records.accept(&window("Chess", "Game", TIME_TWO, ""));
        self.records.deliver();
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

const MAIL_OFF: &str = r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":false}]}}"#;
const MAIL_ON: &str = r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":true}]}}"#;

fn connection() -> Connection {
    Connection {
        port: 4321,
        token: "person-token".into(),
        connector_token: CONNECTOR_TOKEN.into(),
    }
}

/// The titles of the windows the ledger's lines name, in order.
fn ledger_titles(rig: &Rig) -> Vec<String> {
    rig.sent
        .all()
        .unwrap()
        .into_iter()
        .map(|line| line.title)
        .collect()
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
        // The record that was not sent has no line in the ledger.
        assert_eq!(ledger_titles(&rig), ["Plan"], "{name}");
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

#[test]
fn a_record_is_noted_in_the_ledger_before_it_is_sent_and_the_line_has_no_text() {
    let rig = Rig::new();
    let in_ledger = Arc::new(Mutex::new(Vec::new()));
    let ledger = rig.sent.clone();
    let seen = Arc::clone(&in_ledger);
    *rig.intake.during.lock().unwrap() = Some(Box::new(move || {
        *seen.lock().unwrap() = ledger
            .all()
            .unwrap()
            .into_iter()
            .map(|line| line.provenance)
            .collect::<Vec<_>>();
    }));
    let mut read = window("Safari", "Issue 7", TIME_ONE, "first line\nsecond line");
    read.bundle_id = "com.apple.Safari".into();
    read.address = Some("https://user:secret@www.Example.org/issues/7?token=abc#top".into());
    rig.send(&read);

    assert_eq!(rig.intake.count(), 1);
    assert_eq!(
        *in_ledger.lock().unwrap(),
        rig.intake.provenances(),
        "the line was there when the host got the record"
    );
    let sent = &rig.intake.records()[0];
    let lines = rig.sent.all().unwrap();
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(sent["provenance"], line.provenance);
    assert_eq!(sent["version"], line.version);
    let sent_at = OffsetDateTime::from(rig.clock.now())
        .format(&Rfc3339)
        .unwrap();
    assert_eq!(line.sent_at, sent_at);
    assert_eq!(
        (
            line.application.as_str(),
            line.bundle_id.as_str(),
            line.title.as_str(),
            line.site.as_str()
        ),
        ("Safari", "com.apple.Safari", "Issue 7", "example.org")
    );
    // The file is named by the day, and holds the header and no text, path, query or credentials.
    let file = rig
        .dirs
        .0
        .join("data/records/screen-records-sent")
        .join(format!("{}.jsonl", &sent_at[..10]));
    assert!(file.exists());
    let raw = rig.ledger_files();
    for secret in ["first line", "second line", "issues", "token", "secret"] {
        assert!(!raw.contains(secret), "{secret}");
    }
    let stored: Value = serde_json::from_str(raw.trim()).unwrap();
    let keys: BTreeSet<&str> = stored
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "application",
            "bundle_id",
            "provenance",
            "sent_at",
            "site",
            "title",
            "version"
        ])
    );
}

#[test]
fn the_ledger_is_judged_as_the_read_gate_judges_the_window() {
    let mut safari = window("Safari", "Issue 7", TIME_ONE, "a page");
    safari.bundle_id = "com.apple.Safari".into();
    safari.address = Some("https://www.example.org/issues/7?tab=1".into());
    let mut other = safari.clone();
    other.title = "Other page".into();
    other.address = Some("https://other.example/".into());
    let windows = [
        window("Mail", "Inbox", TIME_ONE, "a mail"),
        window("Zulip", "Ann", TIME_ONE, "hello"),
        window("Zulip", "Bob", TIME_ONE, "hi"),
        safari,
        other,
    ];
    let cases: [(&str, &str, usize); 4] = [
        ("an application off", MAIL_OFF, 1),
        (
            "a site off",
            r#"{"reads":{"hosts":[{"host":"example.org","on":false}]}}"#,
            1,
        ),
        (
            "an application narrowed to a chat",
            r#"{"reads":{"apps":[{"bundle_id":"test.Zulip","chats":["ann"]}]}}"#,
            1,
        ),
        (
            "nothing off",
            r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":true}]}}"#,
            0,
        ),
    ];
    for (name, change, forgotten) in cases {
        let rig = Rig::new();
        for read in &windows {
            rig.send(read);
        }
        assert_eq!(rig.sent.all().unwrap().len(), windows.len(), "{name}");
        rig.allow(change);
        let refused: BTreeSet<String> = windows
            .iter()
            .filter(|read| !rig.settings.permits_text(read))
            .map(|read| read.title.clone())
            .collect();
        let marked: BTreeSet<String> = rig
            .sent
            .forgetting()
            .unwrap()
            .into_iter()
            .map(|line| line.title)
            .collect();
        assert_eq!(marked, refused, "{name}");
        assert_eq!(marked.len(), forgotten, "{name}");
    }
}

#[test]
fn the_forget_goes_to_the_forget_route_as_the_connector_with_the_records_as_they_were_sent() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    rig.allow(MAIL_OFF);
    rig.records.deliver();

    let sent = &rig.intake.records()[0];
    let calls = rig.intake.forgets.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].token, CONNECTOR_TOKEN);
    assert!(
        calls[0]
            .url
            .starts_with("http://127.0.0.1:4321/construct/v1/records/forget?tenant="),
        "{}",
        calls[0].url
    );
    assert_eq!(
        calls[0].body,
        json!({ "records": [{
            "subject_id": DEFAULT_SUBJECT_ID.to_string(),
            "provenance": sent["provenance"],
            "version": sent["version"],
        }] })
    );
}

#[test]
fn the_records_of_a_window_switched_off_are_forgotten_a_hundred_at_a_time() {
    let rig = Rig::new();
    for n in 0..250 {
        rig.read("Mail", &format!("Thread {n}"), "a mail");
    }
    rig.read("Notes", "Plan", "a note");
    rig.read("Chess", "Game", "");
    assert_eq!(rig.intake.count(), 251);
    rig.allow(MAIL_OFF);
    rig.records.deliver();

    let calls = rig.intake.forgotten_provenances();
    let sizes: Vec<usize> = calls.iter().map(Vec::len).collect();
    assert_eq!(sizes, [MAX_FORGOTTEN, MAX_FORGOTTEN, 50]);
    let mut forgotten = calls.concat();
    forgotten.sort();
    let mut mail: Vec<String> = rig
        .intake
        .records()
        .iter()
        .filter(|record| record["payload"]["application"] == "Mail")
        .map(|record| record["provenance"].as_str().unwrap().to_owned())
        .collect();
    mail.sort();
    assert_eq!(forgotten, mail, "every Mail record, and the note stays");

    rig.pass(FORGET_AGAIN_AFTER);
    assert_eq!(rig.intake.forget_count(), 6);
    assert_eq!(ledger_titles(&rig), ["Plan"]);
}

#[test]
fn each_batch_is_forgotten_once_more_after_ten_minutes_and_then_its_line_goes() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "a note");
    rig.read("Chess", "Game", "");
    rig.allow(MAIL_OFF);
    rig.records.deliver();
    assert_eq!(rig.intake.forget_count(), 1);
    assert_eq!(rig.sent.all().unwrap().len(), 2);

    rig.pass(
        FORGET_AGAIN_AFTER
            .checked_sub(Duration::from_secs(1))
            .unwrap(),
    );
    assert_eq!(rig.intake.forget_count(), 1, "not before ten minutes");
    rig.pass(Duration::from_secs(1));
    let calls = rig.intake.forgotten_provenances();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], calls[1]);
    assert_eq!(ledger_titles(&rig), ["Plan"], "the note's line stays");

    rig.pass(FORGET_AGAIN_AFTER * 3);
    assert_eq!(rig.intake.forget_count(), 2, "only twice");
}

#[test]
fn a_host_that_does_not_take_the_forget_gets_the_same_call_at_the_next_check() {
    for answer in [
        Answer::Status {
            code: 503,
            body: "{}".to_owned(),
        },
        Answer::Status {
            code: 429,
            body: "{}".to_owned(),
        },
        Answer::Status {
            code: 500,
            body: String::new(),
        },
        Answer::Lost,
        Answer::NoConnection,
    ] {
        let rig = Rig::new();
        let name = format!("{answer:?}");
        rig.intake.forget_answer(answer);
        rig.read("Mail", "Inbox", "a mail");
        rig.read("Notes", "Plan", "");
        rig.allow(MAIL_OFF);
        rig.records.deliver();
        assert_eq!(rig.intake.forget_count(), 1, "{name}");
        rig.pass(Duration::from_secs(1));
        assert_eq!(
            rig.intake.forget_count(),
            1,
            "{name}: not before the next check"
        );
        rig.pass(CHECK_EVERY);
        let calls = rig.intake.forgotten();
        assert_eq!(calls.len(), 2, "{name}");
        assert_eq!(calls[0], calls[1], "{name}");
        // It was taken then: the next call is the one after ten minutes.
        rig.pass(CHECK_EVERY * 10);
        assert_eq!(rig.intake.forget_count(), 2, "{name}");
    }
}

#[test]
fn a_host_that_never_takes_the_forget_is_asked_again_and_again() {
    let rig = Rig::new();
    for _ in 0..MAX_TRIES * 3 {
        rig.intake.forget_status(503, "{}");
    }
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    rig.allow(MAIL_OFF);
    rig.records.deliver();
    for _ in 0..MAX_TRIES * 3 {
        rig.pass(CHECK_EVERY);
    }
    assert_eq!(
        rig.intake.forget_count(),
        usize::try_from(MAX_TRIES * 3).unwrap() + 1
    );
}

#[test]
fn the_forget_waits_for_the_connection() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    rig.link.clear();
    rig.allow(MAIL_OFF);
    for _ in 0..MAX_TRIES * 2 {
        rig.pass(CHECK_EVERY);
    }
    assert_eq!(rig.intake.forget_count(), 0);
    rig.link.set(connection());
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.forget_count(), 1);
}

#[test]
fn a_forget_the_host_refuses_is_let_go_with_its_lines() {
    for code in [400, 422] {
        let rig = Rig::new();
        rig.intake.forget_status(code, "{}");
        rig.read("Mail", "Inbox", "a mail");
        rig.read("Notes", "Plan", "a note");
        rig.read("Chess", "Game", "");
        rig.allow(MAIL_OFF);
        rig.records.deliver();
        assert_eq!(rig.intake.forget_count(), 1, "{code}");
        assert_eq!(ledger_titles(&rig), ["Plan"], "{code}");
        rig.pass(FORGET_AGAIN_AFTER * 2);
        assert_eq!(rig.intake.forget_count(), 1, "{code}");
    }
}

#[test]
fn a_forget_answered_with_another_error_than_a_refusal_of_the_call_is_made_again() {
    for code in [401, 403, 404, 405, 413] {
        let rig = Rig::new();
        rig.intake.forget_status(code, "{}");
        rig.read("Mail", "Inbox", "a mail");
        rig.read("Notes", "Plan", "a note");
        rig.read("Chess", "Game", "");
        rig.allow(MAIL_OFF);
        rig.records.deliver();
        assert_eq!(rig.intake.forget_count(), 1, "{code}");
        assert_eq!(ledger_titles(&rig), ["Inbox", "Plan"], "{code}");

        rig.pass(CHECK_EVERY);
        let calls = rig.intake.forgotten();
        assert_eq!(calls.len(), 2, "{code}");
        assert_eq!(calls[0], calls[1], "{code}");
        rig.pass(FORGET_AGAIN_AFTER);
        assert_eq!(rig.intake.forget_count(), 3, "{code}");
        assert_eq!(ledger_titles(&rig), ["Plan"], "{code}");
    }
}

#[test]
fn a_restart_continues_the_forget_it_left() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "a note");
    rig.read("Chess", "Game", "");
    // The host is not there when the person switches Mail off.
    rig.link.clear();
    rig.allow(MAIL_OFF);
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.forget_count(), 0);

    let restarted = rig.restarted();
    rig.link.set(connection());
    restarted.deliver();
    assert_eq!(rig.intake.forget_count(), 1);

    // Another restart, after the first call: the second one is still to come.
    let again = rig.restarted();
    again.deliver();
    assert_eq!(rig.intake.forget_count(), 1);
    rig.clock.advance(FORGET_AGAIN_AFTER);
    again.deliver();
    assert_eq!(rig.intake.forget_count(), 2);
    assert_eq!(ledger_titles(&rig), ["Plan"]);
}

#[test]
fn a_record_whose_outcome_is_unknown_is_forgotten_too() {
    let rig = Rig::new();
    rig.intake.answer(Answer::Lost);
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 1);
    // The record is waiting to be sent again, and the person switches Mail off.
    rig.allow(MAIL_OFF);
    rig.pass(CHECK_EVERY * 2);
    assert_eq!(rig.intake.count(), 1, "the record is not sent again");
    assert_eq!(
        rig.intake.forgotten_provenances(),
        [rig.intake.provenances()]
    );
    assert_eq!(
        ledger_titles(&rig),
        ["Inbox"],
        "the line waits for the second call"
    );
}

#[test]
fn a_record_that_did_not_reach_the_host_or_was_refused_leaves_no_line() {
    let rig = Rig::new();
    rig.intake.status(
        422,
        r#"{"context":{"field_violations":[{"field":"/payload/text","reason":"SCHEMA_VIOLATION"}]}}"#,
    );
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 1);
    assert!(rig.sent.all().unwrap().is_empty());

    // Nothing listens at the host's port: the line is there while it is tried, and goes when the
    // record is given up.
    let rig = Rig::new();
    rig.intake.answer(Answer::NoConnection);
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(ledger_titles(&rig), ["Ann"]);
    rig.link.clear();
    rig.pass(GIVE_UP_AFTER);
    assert!(rig.sent.all().unwrap().is_empty());
}

#[test]
fn a_record_the_host_may_have_taken_keeps_its_line_when_it_is_given_up() {
    let rig = Rig::new();
    for _ in 0..MAX_TRIES {
        rig.intake.status(503, "{}");
    }
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    for _ in 0..MAX_TRIES {
        rig.pass(CHECK_EVERY);
    }
    assert_eq!(rig.intake.count(), usize::try_from(MAX_TRIES).unwrap());
    assert_eq!(ledger_titles(&rig), ["Ann"]);
}

#[test]
fn a_record_refused_after_an_unknown_outcome_keeps_its_line() {
    let rig = Rig::new();
    rig.intake.answer(Answer::Lost);
    rig.intake.status(403, "{}");
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 1);
    assert_eq!(ledger_titles(&rig), ["Ann"]);
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.count(), 2);
    assert_eq!(
        ledger_titles(&rig),
        ["Ann"],
        "the first try may have been taken"
    );
}

#[test]
fn a_record_given_up_for_want_of_a_host_after_an_unknown_outcome_keeps_its_line() {
    let rig = Rig::new();
    rig.intake.answer(Answer::Lost);
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    rig.link.clear();
    rig.pass(GIVE_UP_AFTER);
    assert_eq!(rig.intake.count(), 1);
    assert_eq!(ledger_titles(&rig), ["Ann"]);
}

/// The calls on Claude Code cost `dollars` in the last hour, on the rig's clock, and the gatherer is
/// told. The cap is the person's, so it is set in the settings.
fn spent(rig: &Rig, dollars: f64) {
    let spend = Spend::with_clock(rig.clock.clone());
    spend.add(dollars);
    rig.records.set_spend(spend);
}

const CAP_ONE_DOLLAR: &str = r#"{"chat":{"spend_cap_usd_per_hour":1.0}}"#;

#[test]
fn a_batch_waits_over_the_cap_with_all_its_tries_and_is_sent_once_the_hour_has_freed_it() {
    let rig = Rig::new();
    set(&rig.settings, CAP_ONE_DOLLAR);
    spent(&rig, 2.0);
    for _ in 0..MAX_TRIES - 1 {
        rig.intake.status(503, "{}");
    }
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    for _ in 0..MAX_TRIES * 3 {
        rig.pass(CHECK_EVERY);
    }
    assert_eq!(rig.intake.count(), 0, "a record was sent over the cap");
    assert_eq!(ledger_titles(&rig), Vec::<String>::new());
    // The hour has passed: every try is still there, so the last of them takes the record.
    rig.pass(WINDOW);
    for _ in 0..MAX_TRIES {
        rig.pass(CHECK_EVERY);
    }
    assert_eq!(rig.intake.count(), usize::try_from(MAX_TRIES).unwrap());
    assert_eq!(rig.intake.texts().last().unwrap(), "hello");
}

#[test]
fn the_wait_for_the_cap_does_not_age_a_batch_towards_giving_up() {
    let rig = Rig::new();
    set(&rig.settings, CAP_ONE_DOLLAR);
    spent(&rig, 2.0);
    rig.link.clear();
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    // Checks every 20 seconds, as the thread makes them, until the cost leaves the hour.
    rig.pass(CHECK_EVERY);
    rig.pass(WINDOW.checked_sub(CHECK_EVERY * 2).unwrap());
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.count(), 0);
    rig.link.set(connection());
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.texts(), ["hello"]);
}

#[test]
fn the_time_collection_was_off_is_no_wait_for_the_cap_of_a_later_batch() {
    let rig = Rig::new();
    set(&rig.settings, CAP_ONE_DOLLAR);
    let spend = Spend::with_clock(rig.clock.clone());
    spend.add(2.0);
    rig.records.set_spend(spend.clone());
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    // Collection goes off while the spend is at the cap and stays off for hours.
    set(&rig.settings, r#"{"collection":{"screen":false}}"#);
    rig.pass(CHECK_EVERY);
    rig.pass(WINDOW * 5);
    set(&rig.settings, r#"{"collection":{"screen":true}}"#);
    spend.add(2.0);
    rig.link.clear();
    rig.read("Zulip", "Ann", "again");
    rig.read("Notes", "Plan", "");
    rig.pass(CHECK_EVERY);
    // The cost leaves the hour; the batch has waited no longer than GIVE_UP_AFTER with no host.
    rig.pass(WINDOW);
    rig.link.set(connection());
    rig.pass(CHECK_EVERY);
    assert_eq!(rig.intake.count(), 0);
}

#[test]
fn forgetting_records_goes_on_over_the_cap() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 1);
    set(&rig.settings, CAP_ONE_DOLLAR);
    spent(&rig, 2.0);
    rig.allow(MAIL_OFF);
    rig.read("Zulip", "Ann", "hello");
    rig.read("Chess", "Game", "");
    assert_eq!(rig.intake.forget_count(), 1);
    assert_eq!(rig.intake.count(), 1, "a record was sent over the cap");
}

#[test]
fn with_no_cap_set_no_record_waits_however_much_was_spent() {
    let rig = Rig::new();
    spent(&rig, 500.0);
    rig.read("Zulip", "Ann", "hello");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.texts(), ["hello"]);
}

#[test]
fn a_batch_that_is_not_sent_yet_is_dropped_with_its_window_and_has_no_line() {
    let rig = Rig::new();
    rig.records
        .accept(&window("Mail", "Inbox", TIME_ONE, "a mail"));
    rig.allow(MAIL_OFF);
    rig.read("Notes", "Plan", "");
    rig.pass(WAIT * 2);
    assert_eq!(rig.intake.count(), 0);
    assert_eq!(rig.intake.forget_count(), 0);
    assert!(rig.sent.all().unwrap().is_empty());
}

#[test]
fn switching_the_screen_off_forgets_nothing_in_the_host() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "a note");
    rig.read("Chess", "Game", "");
    set(&rig.settings, r#"{"collection":{"screen":false}}"#);
    rig.pass(FORGET_AGAIN_AFTER * 2);
    assert_eq!(rig.intake.forget_count(), 0);
    assert_eq!(rig.sent.all().unwrap().len(), 2);
}

#[test]
fn a_place_switched_off_while_the_screen_is_off_is_still_forgotten() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    set(&rig.settings, r#"{"collection":{"screen":false}}"#);
    rig.allow(MAIL_OFF);
    rig.records.deliver();
    assert_eq!(rig.intake.forget_count(), 1);
}

#[test]
fn a_place_switched_off_and_on_again_is_still_forgotten() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    rig.allow(MAIL_OFF);
    rig.allow(MAIL_ON);
    rig.records.deliver();
    assert_eq!(rig.intake.forget_count(), 1);
}

#[test]
fn the_settings_make_the_gatherer_forget_what_it_sent_of_a_place_switched_off() {
    let rig = Rig::new();
    keep_forgetting(
        &rig.settings,
        Some(rig.texts.clone()),
        None,
        Some(rig.records.clone()),
    );
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "a note");
    rig.read("Chess", "Game", "");
    set(&rig.settings, MAIL_OFF);
    rig.records.deliver();
    let mail = &rig.intake.provenances()[0];
    assert_eq!(rig.intake.forgotten_provenances(), [[mail.clone()]]);
}

#[test]
fn a_record_sent_twice_is_forgotten_once_and_both_lines_go() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    // More windows than are remembered: the same text of Mail is new again, and is the same record.
    for n in 0..9 {
        rig.read("Zulip", &format!("Chat {n}"), "a line");
    }
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    let provenances = rig.intake.provenances();
    assert_eq!(provenances.len(), 11);
    assert_eq!(provenances[0], provenances[10]);

    rig.allow(MAIL_OFF);
    rig.records.deliver();
    assert_eq!(
        rig.intake.forgotten_provenances(),
        [[provenances[0].clone()]]
    );
    rig.pass(FORGET_AGAIN_AFTER);
    assert_eq!(rig.intake.forget_count(), 2);
    assert_eq!(rig.sent.all().unwrap().len(), 9);
}

#[test]
fn a_record_sent_again_is_forgotten_once_more_ten_minutes_after_its_own_forget() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    rig.allow(MAIL_OFF);
    rig.records.deliver();
    assert_eq!(rig.intake.forget_count(), 1);

    // Mail is allowed again, and the same text is sent again: the same record, a second line.
    rig.pass(Duration::from_mins(3));
    rig.allow(MAIL_ON);
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    let provenances = rig.intake.provenances();
    assert_eq!(provenances.len(), 2);
    assert_eq!(provenances[0], provenances[1]);

    rig.pass(Duration::from_mins(1));
    rig.allow(MAIL_OFF);
    rig.records.deliver();
    assert_eq!(rig.intake.forget_count(), 2);

    // Ten minutes after the first line was forgotten: only that line is done with.
    rig.pass(Duration::from_mins(6));
    assert_eq!(rig.intake.forget_count(), 3);
    assert_eq!(ledger_titles(&rig), ["Inbox"]);

    // Ten minutes after the second.
    rig.pass(Duration::from_mins(4) - Duration::from_secs(1));
    assert_eq!(rig.intake.forget_count(), 3);
    rig.pass(Duration::from_secs(1));
    assert_eq!(rig.intake.forget_count(), 4);
    assert!(rig.sent.all().unwrap().is_empty());
}

#[test]
fn a_record_sent_again_after_its_window_was_allowed_again_is_not_forgotten_once_more() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    rig.allow(MAIL_OFF);
    rig.records.deliver();
    assert_eq!(rig.intake.forget_count(), 1);

    rig.pass(Duration::from_mins(2));
    rig.allow(MAIL_ON);
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    assert_eq!(rig.intake.count(), 2);

    rig.pass(Duration::from_mins(8));
    assert_eq!(rig.intake.forget_count(), 1, "Mail is allowed");
    assert_eq!(ledger_titles(&rig), ["Inbox"]);
    assert!(rig.sent.forgetting().unwrap().is_empty());
    rig.pass(FORGET_AGAIN_AFTER * 3);
    assert_eq!(rig.intake.forget_count(), 1);
}

#[test]
fn an_erasure_empties_the_ledger_and_stops_the_forgets_that_were_due() {
    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    rig.link.clear();
    rig.allow(MAIL_OFF);
    assert_eq!(rig.sent.forgetting().unwrap().len(), 1);

    rig.texts.erase().unwrap();
    rig.sent.erase().unwrap();
    assert!(rig.sent.all().unwrap().is_empty());
    assert!(rig.ledger_files().is_empty());
    assert!(!rig.dirs.0.join("data/records/screen-records-sent").exists());
    rig.link.set(connection());
    rig.pass(FORGET_AGAIN_AFTER * 2);
    assert_eq!(rig.intake.forget_count(), 0);
}

#[test]
fn the_list_of_the_agents_own_stores_reaches_the_ledger() {
    use construct_agent::activity::Feed;
    use construct_agent::erase::own_stores;
    use construct_agent::follow::Erase;
    use construct_agent::manage::Manager;

    let rig = Rig::new();
    rig.read("Mail", "Inbox", "a mail");
    rig.read("Notes", "Plan", "");
    assert!(!rig.sent.all().unwrap().is_empty());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let manage = Manager::open(
        &rig.dirs.0.join("manage"),
        rig.settings.clone(),
        rig.link.clone(),
    )
    .unwrap();
    let sessions = Erase::new(&rig.dirs.0.join("data"), &["claude-code", "codex"]);
    let stores = own_stores(
        &sessions,
        None,
        &manage,
        &Feed::new(),
        None,
        None,
        None,
        Some(&rig.texts),
        Some(&rig.sent),
        None,
        None,
        runtime.handle(),
    );
    let failed = stores.erase();
    assert!(failed.is_empty(), "{failed:?}");
    // Removing the ledger from the list makes this test fail.
    assert!(rig.sent.all().unwrap().is_empty());
}
