//! Reopen the screen-text queue with the same ledger and a controllable clock.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::erase::OwnStore;
use crate::settings::Update;
use crate::vault::checkpoint::{erase_for_test, flush_for_test};
use std::path::PathBuf;

struct TestClock(Mutex<SystemTime>);

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        *lock(&self.0)
    }
}

#[derive(Default)]
struct Host {
    posts: Mutex<Vec<Value>>,
    during_post: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    answers: Mutex<VecDeque<Answer>>,
}

impl Intake for Host {
    fn post(&self, _: &Connection, body: &str) -> Answer {
        lock(&self.posts).push(serde_json::from_str(body).unwrap());
        if let Some(during) = lock(&self.during_post).take() {
            during();
        }
        lock(&self.answers).pop_front().unwrap_or(Answer::Status {
            code: 202,
            body: String::new(),
        })
    }

    fn forget(&self, _: &Connection, _: &str) -> Answer {
        unreachable!()
    }
}

struct Rig {
    root: PathBuf,
    settings: Settings,
    host: Arc<Host>,
    clock: Arc<TestClock>,
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"answered":true,"collection":{"screen":true}}"#).unwrap())
            .unwrap();
        Self {
            root,
            settings,
            host: Arc::default(),
            clock: Arc::new(TestClock(Mutex::new(SystemTime::now()))),
        }
    }

    fn open(&self) -> ScreenRecords {
        let link = Link::default();
        link.set(Connection {
            port: 1234,
            token: String::new(),
            connector_token: String::new(),
        });
        let records = ScreenRecords::with_parts(
            self.settings.clone(),
            ScreenTexts::new(&self.root),
            SentRecords::new(&self.root),
            link,
            self.host.clone(),
            self.clock.clone(),
        );
        records.checkpoint(Slot::test(&self.root, "screen-records"));
        records
    }

    fn advance(&self, by: Duration) {
        *lock(&self.clock.0) += by;
    }

    fn flush(&self) {
        flush_for_test(&self.root);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).unwrap();
    }
}

fn read(app: &str, text: &str) -> ScreenText {
    ScreenText {
        time: "2026-12-20T10:00:00Z".into(),
        application: app.into(),
        bundle_id: format!("test.{app}"),
        title: "Notes".into(),
        address: None,
        private: false,
        text: text.into(),
    }
}

#[test]
fn pending_window_keeps_its_deadline_and_line_deduplication() {
    let rig = Rig::new();
    let records = rig.open();
    records.accept(&read("Editor", "first\nsecond"));
    records.accept(&read("Editor", "second"));
    rig.advance(WAIT / 2);
    rig.flush();
    let records = rig.open();
    records.accept(&read("Editor", "first\nsecond\nthird"));
    records.deliver();
    assert!(lock(&rig.host.posts).is_empty());
    rig.advance(WAIT / 2);
    records.deliver();
    assert_eq!(
        lock(&rig.host.posts)[0]["payload"]["text"],
        "first\nsecond\nthird"
    );
    rig.flush();
    let after = rig.open();
    after.deliver();
    assert_eq!(lock(&rig.host.posts).len(), 1);
    rig.flush();
}

#[test]
fn lock_during_post_resumes_exact_record_before_new_lines_without_renoting() {
    let rig = Rig::new();
    let records = rig.open();
    records.accept(&read("Editor", "first"));
    records.accept(&read("Mail", "other"));
    records.accept(&read("Chat", ""));
    let (observe, _alive) = records.spawn();
    let root = rig.root.clone();
    *lock(&rig.host.during_post) = Some(Box::new(move || {
        // Neither the reader nor the lock can wait for this reply.
        observe(&read("Editor", "first\nnew"));
        observe(&read("Chat", ""));
        flush_for_test(&root);
    }));
    records.deliver();
    assert_eq!(lock(&rig.host.posts).len(), 1);
    let after = rig.open();
    after.deliver();
    assert_eq!(lock(&rig.host.posts).len(), 2);
    rig.advance(CHECK_EVERY);
    after.deliver();
    let posts = lock(&rig.host.posts);
    assert_eq!(posts.len(), 4);
    assert_eq!(posts[0], posts[2]);
    assert_eq!(posts[1]["payload"]["text"], "other");
    assert_eq!(posts[3]["payload"]["text"], "new");
    assert_eq!(SentRecords::new(&rig.root).all().unwrap().len(), 3);
    rig.flush();
}

#[test]
fn retries_keep_their_delay_and_locked_time_does_not_exhaust_the_host_wait() {
    let rig = Rig::new();
    let records = rig.open();
    lock(&rig.host.answers).extend([Answer::Lost, Answer::NoConnection]);
    records.accept(&read("Editor", "pending"));
    records.accept(&read("Chat", ""));
    records.deliver();
    rig.flush();
    let records = rig.open();
    records.deliver();
    assert_eq!(lock(&rig.host.posts).len(), 1);
    rig.flush();
    rig.advance(GIVE_UP_AFTER * 2);
    let records = rig.open();
    records.deliver();
    rig.advance(CHECK_EVERY);
    records.deliver();
    let posts = lock(&rig.host.posts);
    assert_eq!(posts.len(), 3);
    assert_eq!(posts[0], posts[2]);
    assert_eq!(SentRecords::new(&rig.root).all().unwrap().len(), 1);
    rig.flush();
}

#[test]
fn erase_and_permissions_are_respected_on_both_sides_of_a_lock() {
    let rig = Rig::new();
    let records = rig.open();
    records.accept(&read("Editor", "erased"));
    erase_for_test(&rig.root);
    records.accept(&read("Editor", "wiped"));
    records.0.texts.erase().unwrap();
    records.accept(&read("Mail", "no longer allowed"));
    records.accept(&read("Editor", "allowed"));
    rig.flush();
    rig.settings
        .apply(
            Update::parse(
                r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":false}]}}"#,
            )
            .unwrap(),
        )
        .unwrap();
    let records = rig.open();
    rig.settings
        .apply(Update::parse(r#"{"reads":{"apps":[]}}"#).unwrap())
        .unwrap();
    rig.advance(WAIT);
    records.deliver();
    assert_eq!(lock(&rig.host.posts).len(), 1);
    assert_eq!(lock(&rig.host.posts)[0]["payload"]["text"], "allowed");
    records.accept(&read("Editor", "disabled"));
    rig.settings
        .apply(Update::parse(r#"{"collection":{"screen":false}}"#).unwrap())
        .unwrap();
    rig.flush();
    rig.settings
        .apply(Update::parse(r#"{"collection":{"screen":true}}"#).unwrap())
        .unwrap();
    let after = rig.open();
    rig.advance(WAIT);
    after.deliver();
    assert_eq!(lock(&rig.host.posts).len(), 1);
    rig.flush();
}
