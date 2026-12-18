//! What the person no longer allows to be read is forgotten: the kept window texts of an
//! application, a website or a chat that goes off are deleted at once, and at every start.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use connectors::ScreenText;
use construct_agent::forget::keep_forgetting;
use construct_agent::screen_text::ScreenTexts;
use construct_agent::settings::{Settings, Update};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const DAY_ONE: &str = "2026-12-05T10:00:00Z";
const DAY_TWO: &str = "2026-12-06T10:00:00Z";

/// A data directory with the settings and the store of the window texts in it; it removes itself.
struct Rig {
    root: PathBuf,
    settings: Settings,
    texts: ScreenTexts,
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cb-forget-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self {
            settings: Settings::open(&root.join("config")).unwrap(),
            texts: ScreenTexts::new(&root.join("data")),
            root,
        }
    }

    fn reads(&self, json: &str) {
        self.settings.apply(Update::parse(json).unwrap()).unwrap();
    }

    fn keep(&self, time: &str, application: &str, bundle_id: &str, title: &str, address: &str) {
        self.texts
            .keep(ScreenText {
                bundle_id: bundle_id.into(),
                time: time.into(),
                application: application.into(),
                title: title.into(),
                address: (!address.is_empty()).then(|| address.into()),
                private: false,
                text: format!("text of {application} {title} {address}"),
            })
            .unwrap();
    }

    /// The applications and titles kept on `day`, in order.
    fn kept(&self, day: &str) -> Vec<String> {
        self.texts
            .day(day)
            .unwrap()
            .into_iter()
            .map(|read| {
                format!("{} {}", read.application, read.title)
                    .trim()
                    .to_owned()
            })
            .collect()
    }

    fn day_file(&self, day: &str) -> PathBuf {
        self.root
            .join("data/records/screen-text")
            .join(format!("{day}.jsonl"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const NOTES_AND_MAIL: &str = r#"{"reads":{"apps":[
    {"bundle_id":"test.Notes","name":"Notes","on":true},
    {"bundle_id":"test.Mail","name":"Mail","on":true}]}}"#;

#[test]
fn switching_an_application_off_removes_its_records_and_keeps_the_others() {
    let rig = Rig::new();
    rig.reads(NOTES_AND_MAIL);
    keep_forgetting(&rig.settings, Some(rig.texts.clone()), None, None);
    for time in [DAY_ONE, DAY_TWO] {
        rig.keep(time, "Notes", "test.Notes", "Shopping", "");
        rig.keep(time, "Mail", "test.Mail", "Inbox", "");
    }
    rig.reads(r#"{"reads":{"apps":[{"bundle_id":"test.Notes","on":false}]}}"#);
    for day in ["2026-12-05", "2026-12-06"] {
        assert_eq!(rig.kept(day), ["Mail Inbox"]);
    }
}

#[test]
fn switching_a_host_off_removes_the_pages_of_that_host_only() {
    let rig = Rig::new();
    rig.reads(
        r#"{"reads":{"hosts":[{"host":"a.example","on":true},{"host":"b.example","on":true}]}}"#,
    );
    keep_forgetting(&rig.settings, Some(rig.texts.clone()), None, None);
    rig.keep(
        DAY_ONE,
        "Safari",
        "com.apple.Safari",
        "A",
        "https://www.a.example/x",
    );
    rig.keep(
        DAY_ONE,
        "Google Chrome",
        "com.google.Chrome",
        "B",
        "https://b.example/y",
    );
    rig.keep(
        DAY_ONE,
        "Safari",
        "com.apple.Safari",
        "A again",
        "https://a.example/z",
    );
    assert_eq!(rig.kept("2026-12-05").len(), 3);
    rig.reads(r#"{"reads":{"hosts":[{"host":"a.example","on":false}]}}"#);
    assert_eq!(rig.kept("2026-12-05"), ["Google Chrome B"]);
}

#[test]
fn typing_the_chats_of_an_application_removes_the_texts_of_the_other_chats() {
    let rig = Rig::new();
    rig.reads(r#"{"reads":{"apps":[{"bundle_id":"test.Zulip","name":"Zulip","on":true}]}}"#);
    keep_forgetting(&rig.settings, Some(rig.texts.clone()), None, None);
    rig.keep(DAY_ONE, "Zulip", "test.Zulip", "Ann", "");
    rig.keep(DAY_ONE, "Zulip", "test.Zulip", "Bob", "");
    rig.keep(DAY_ONE, "Zulip", "test.Zulip", "Ann and Bob", "");
    assert_eq!(rig.kept("2026-12-05").len(), 3);
    rig.reads(r#"{"reads":{"apps":[{"bundle_id":"test.Zulip","chats":["ann"]}]}}"#);
    assert_eq!(rig.kept("2026-12-05"), ["Zulip Ann", "Zulip Ann and Bob"]);
}

#[test]
fn a_record_without_a_bundle_id_is_matched_by_its_application_name() {
    let rig = Rig::new();
    rig.reads(r#"{"reads":{"apps":[{"bundle_id":"test.Mail","name":"Mail","on":false}]}}"#);
    keep_forgetting(&rig.settings, Some(rig.texts.clone()), None, None);
    rig.keep(DAY_ONE, "notes", "", "Shopping", "");
    rig.keep(DAY_ONE, "MAIL", "", "Inbox", "");
    rig.keep(DAY_ONE, "Chess", "", "Game", "");
    rig.reads(r#"{"reads":{"apps":[{"bundle_id":"test.Notes","name":"Notes","on":false}]}}"#);
    // The one of a name that has no entry stays.
    assert_eq!(rig.kept("2026-12-05"), ["Chess Game"]);
}

#[test]
fn a_record_of_an_application_or_host_with_no_entry_is_never_forgotten() {
    let rig = Rig::new();
    rig.reads(r#"{"reads":{"apps":[{"bundle_id":"test.Mail","on":false}]}}"#);
    keep_forgetting(&rig.settings, Some(rig.texts.clone()), None, None);
    rig.keep(DAY_ONE, "Chess", "test.Chess", "Game", "");
    rig.keep(
        DAY_ONE,
        "Safari",
        "com.apple.Safari",
        "D",
        "https://d.example/x",
    );
    rig.reads(r#"{"reads":{"hosts":[{"host":"b.example","on":false}]}}"#);
    assert_eq!(rig.kept("2026-12-05"), ["Chess Game", "Safari D"]);
}

#[test]
fn the_start_removes_the_records_of_what_is_off_and_the_rewritten_file_stays_private() {
    let rig = Rig::new();
    rig.reads(
        r#"{"reads":{"apps":[{"bundle_id":"test.Notes","name":"Notes","on":true},
            {"bundle_id":"test.Mail","name":"Mail","on":false}],
            "hosts":[{"host":"a.example","on":true}]}}"#,
    );
    rig.keep(DAY_ONE, "Notes", "test.Notes", "Shopping", "");
    rig.keep(DAY_ONE, "Mail", "test.Mail", "Inbox", "");
    rig.keep(
        DAY_ONE,
        "Safari",
        "com.apple.Safari",
        "A",
        "https://a.example/x",
    );
    rig.keep(
        DAY_ONE,
        "Safari",
        "com.apple.Safari",
        "Other",
        "https://b.example/x",
    );
    rig.keep(DAY_ONE, "Safari", "com.apple.Safari", "No address", "");
    rig.texts
        .keep(ScreenText {
            bundle_id: "com.apple.Safari".into(),
            time: DAY_ONE.into(),
            application: "Safari".into(),
            title: "Private".into(),
            address: Some("https://a.example/secret".into()),
            private: true,
            text: "secret".into(),
        })
        .unwrap();
    rig.keep(DAY_TWO, "Mail", "test.Mail", "Inbox", "");
    keep_forgetting(&rig.settings, Some(rig.texts.clone()), None, None);
    // What has no entry (the other host) stays; a private tab and a tab with no address go.
    assert_eq!(
        rig.kept("2026-12-05"),
        ["Notes Shopping", "Safari A", "Safari Other"]
    );
    // A day with nothing left has no file.
    assert!(rig.kept("2026-12-06").is_empty());
    assert!(!rig.day_file("2026-12-06").exists());
    let mode = fs::metadata(rig.day_file("2026-12-05"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // The new file left no temporary one behind.
    let names: Vec<_> = fs::read_dir(rig.day_file("2026-12-05").parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["2026-12-05.jsonl"]);
}
