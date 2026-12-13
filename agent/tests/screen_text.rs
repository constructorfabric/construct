//! The window texts in the record store: a text kept, read back by the name of its source, and left
//! out of the session files and of what names a chat.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use connectors::{Author, Record, Role, SCREEN_TEXT, ScreenText, Turn};
use construct_agent::chat_match::{ChatIndex, second_of};
use construct_agent::erase::OwnStore;
use construct_agent::records::{FileSink, Sink};
use construct_agent::screen_text::ScreenTexts;

static NEXT: AtomicUsize = AtomicUsize::new(0);

const WORDS: &str = "the parser drops the trailing comma when the list has one element";

/// A data directory that removes itself.
struct Data(PathBuf);

impl Data {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cb-screen-text-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(time: &str, text: &str) -> ScreenText {
    ScreenText {
        bundle_id: String::new(),
        time: time.into(),
        application: "Safari".into(),
        title: "Issue 7".into(),
        address: Some("https://example.org/issues/7".into()),
        private: false,
        text: text.into(),
    }
}

/// The texts of a UTC day, read as the store of any source reads a session.
fn day(data: &Path, day: &str) -> Vec<ScreenText> {
    FileSink::new(data)
        .read_session(SCREEN_TEXT, day)
        .unwrap()
        .into_iter()
        .map(|record| match record {
            Record::ScreenText(text) => text,
            other => panic!("not a window text: {other:?}"),
        })
        .collect()
}

fn user_turn(time: &str, text: &str) -> Turn {
    Turn {
        tool: "claude-code".into(),
        session: "s".into(),
        time: time.into(),
        folder: "/w".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: text.into(),
        tools: Vec::new(),
    }
}

#[test]
fn a_text_kept_is_read_back_the_same_by_its_day() {
    let data = Data::new();
    let store = ScreenTexts::new(&data.0);
    let first = read(
        "2026-12-03T10:00:00Z",
        "first line\nsecond line, \u{1F600} 日本語",
    );
    let second = ScreenText {
        bundle_id: String::new(),
        address: None,
        private: true,
        title: String::new(),
        ..read("2026-12-03T10:00:30Z", "another window")
    };
    let next_day = read("2026-12-04T00:00:01Z", "a new day");
    for kept in [&first, &second, &next_day] {
        store.keep(kept.clone()).unwrap();
    }

    assert_eq!(day(&data.0, "2026-12-03"), [first, second]);
    assert_eq!(day(&data.0, "2026-12-04"), [next_day]);
    assert!(day(&data.0, "2026-12-05").is_empty());
    assert!(
        data.0
            .join("records/screen-text/2026-12-03.jsonl")
            .is_file()
    );
    assert_eq!(
        FileSink::new(&data.0)
            .list_sessions(SCREEN_TEXT)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn a_torn_last_line_does_not_hide_the_texts_kept_after_it() {
    let data = Data::new();
    let store = ScreenTexts::new(&data.0);
    store.keep(read("2026-12-03T10:00:00Z", "before")).unwrap();
    let file = data.0.join("records/screen-text/2026-12-03.jsonl");
    let mut torn = fs::read(&file).unwrap();
    torn.extend_from_slice(b"{\"kind\":\"screentext\",\"time\":\"2026-12-03T10:00:");
    fs::write(&file, torn).unwrap();

    store.keep(read("2026-12-03T10:01:00Z", "after")).unwrap();

    let texts: Vec<String> = day(&data.0, "2026-12-03")
        .into_iter()
        .map(|kept| kept.text)
        .collect();
    assert_eq!(texts, ["before", "after"]);
}

#[test]
fn the_session_files_leave_out_the_texts_and_a_reader_gets_them_by_the_name_of_the_source() {
    let data = Data::new();
    let mut sink = FileSink::new(&data.0);
    sink.append(&Record::Turn(user_turn(
        "2026-12-03T09:00:00Z",
        "a question",
    )))
    .unwrap();
    let kept = read("2026-12-03T10:00:00Z", WORDS);
    ScreenTexts::new(&data.0).keep(kept.clone()).unwrap();

    // What reads the session files (the rebuild of the activity store, the index of the chats) has
    // no use for the texts, and a day of them is large.
    let files = sink.session_files().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].parent().unwrap().file_name().unwrap(),
        "claude-code"
    );

    // A reader that names the source gets them like those of any source.
    let sessions = sink.list_sessions(SCREEN_TEXT).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        sink.read_session(SCREEN_TEXT, &sessions[0].session)
            .unwrap(),
        [Record::ScreenText(kept)]
    );
}

#[test]
fn a_text_that_shows_the_words_of_a_chat_is_not_a_chat_and_does_not_hide_it() {
    let data = Data::new();
    let at = "2026-12-03T10:00:00Z";
    let mut sink = FileSink::new(&data.0);
    sink.append(&Record::Turn(user_turn(at, WORDS))).unwrap();
    // The window shows the chat's words; two chats with the same words would name none.
    ScreenTexts::new(&data.0).keep(read(at, WORDS)).unwrap();

    let index = ChatIndex::new();
    index.load(&sink);

    assert_eq!(
        index.name(WORDS, second_of(at).unwrap()),
        Some(("claude-code".to_owned(), "s".to_owned()))
    );

    // With only the text, no chat is known.
    let alone = Data::new();
    ScreenTexts::new(&alone.0).keep(read(at, WORDS)).unwrap();
    let index = ChatIndex::new();
    index.load(&FileSink::new(&alone.0));
    assert_eq!(index.name(WORDS, second_of(at).unwrap()), None);
}

#[test]
fn erasing_leaves_no_text_and_the_next_text_is_kept_again() {
    let data = Data::new();
    let store = ScreenTexts::new(&data.0);
    store.keep(read("2026-12-03T10:00:00Z", "one")).unwrap();
    store.keep(read("2026-12-04T10:00:00Z", "two")).unwrap();
    let mut sink = FileSink::new(&data.0);
    sink.append(&Record::Turn(user_turn(
        "2026-12-03T09:00:00Z",
        "a question",
    )))
    .unwrap();

    OwnStore::erase(&store).unwrap();

    assert!(!data.0.join("records/screen-text").exists());
    assert!(day(&data.0, "2026-12-03").is_empty());
    // Another source is left alone.
    assert_eq!(sink.session_files().unwrap().len(), 1);
    store.keep(read("2026-12-03T11:00:00Z", "three")).unwrap();
    assert_eq!(day(&data.0, "2026-12-03").len(), 1);
}

#[test]
fn the_observer_is_told_of_a_kept_text_once_it_is_on_the_disk_and_the_store_is_free() {
    use std::sync::{Arc, Mutex};

    let data = Data::new();
    let texts = ScreenTexts::new(&data.0);
    let told: Arc<Mutex<Vec<(String, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let (seen, store) = (told.clone(), texts.clone());
    texts.set_observer(Arc::new(move |text: &ScreenText| {
        // The file has the text already, and the store can be read from here.
        let on_disk = store.day(text.day()).unwrap().len();
        seen.lock().unwrap().push((text.text.clone(), on_disk));
    }));
    texts.keep(read("2026-11-11T10:00:00Z", WORDS)).unwrap();
    texts.keep(read("2026-11-11T10:01:00Z", "another")).unwrap();
    // A second observer changes nothing.
    texts.set_observer(Arc::new(|_: &ScreenText| panic!("replaced")));
    texts.keep(read("2026-11-11T10:02:00Z", "third")).unwrap();
    assert_eq!(
        *told.lock().unwrap(),
        [
            (WORDS.to_owned(), 1),
            ("another".to_owned(), 2),
            ("third".to_owned(), 3)
        ]
    );
}

#[test]
fn a_presence_is_told_to_the_observer_with_no_text_and_nothing_is_written() {
    use std::sync::{Arc, Mutex};

    let data = Data::new();
    let texts = ScreenTexts::new(&data.0);
    let told: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = told.clone();
    texts.set_observer(Arc::new(move |text: &ScreenText| {
        seen.lock()
            .unwrap()
            .push((text.time.clone(), text.text.clone()));
    }));
    texts.present(read("2026-11-11T10:00:00Z", WORDS));
    assert_eq!(
        *told.lock().unwrap(),
        [("2026-11-11T10:00:00Z".to_owned(), String::new())]
    );
    assert!(texts.day("2026-11-11").unwrap().is_empty());
}

fn entry(id: &str, name: &str, on: bool, chats: &[&str]) -> construct_agent::allowed::Entry {
    construct_agent::allowed::Entry {
        id: id.into(),
        name: name.into(),
        on,
        chats: chats.iter().map(|c| (*c).to_owned()).collect(),
    }
}

/// A read of an application, with its bundle id unless that is empty.
fn app_read(time: &str, name: &str, bundle_id: &str, title: &str) -> ScreenText {
    ScreenText {
        bundle_id: bundle_id.into(),
        application: name.into(),
        title: title.into(),
        address: None,
        ..read(time, "some words")
    }
}

fn applications(data: &Path) -> Vec<String> {
    day(data, "2026-12-03")
        .iter()
        .map(|t| format!("{}/{}", t.application, t.title))
        .collect()
}

fn forgetting(data: &Data, lists: &construct_agent::allowed::Allowed) -> (usize, Vec<ScreenText>) {
    let store = ScreenTexts::new(&data.0);
    let before = store.erasures();
    for read in [
        app_read("2026-12-03T10:00:00Z", "Zulip", "com.example.Zulip", "Ann"),
        app_read("2026-12-03T10:01:00Z", "Zulip", "com.example.Zulip", "Bob"),
        // Kept before the bundle id was noted.
        app_read("2026-12-03T10:02:00Z", "Notes", "", "Plans"),
        app_read("2026-12-03T10:03:00Z", "Mail", "com.example.Mail", "Inbox"),
        read("2026-12-03T10:04:00Z", "a page"),
        ScreenText {
            address: Some("https://other.example/x".into()),
            ..read("2026-12-03T10:05:00Z", "another page")
        },
    ] {
        store.keep(read).unwrap();
    }
    let removed = store
        .forget(|t| {
            !lists.keeps(&construct_agent::allowed::Place {
                application: &t.application,
                bundle_id: &t.bundle_id,
                title: &t.title,
                address: t.address.as_deref(),
                private: t.private,
            })
        })
        .unwrap();
    assert_eq!(store.erasures() > before, removed > 0);
    (removed, day(&data.0, "2026-12-03"))
}

fn everything_on() -> construct_agent::allowed::Allowed {
    construct_agent::allowed::Allowed {
        apps: vec![
            entry("com.example.Zulip", "Zulip", true, &[]),
            entry("com.example.Notes", "Notes", true, &[]),
            entry("com.example.Mail", "Mail", true, &[]),
        ],
        hosts: vec![
            entry("example.org", "example.org", true, &[]),
            entry("other.example", "other.example", true, &[]),
        ],
    }
}

#[test]
fn switching_an_application_off_removes_its_records_and_keeps_the_others() {
    let data = Data::new();
    let mut lists = everything_on();
    lists.apps[0].on = false;
    let (removed, kept) = forgetting(&data, &lists);
    assert_eq!(removed, 2);
    let names: Vec<_> = kept.iter().map(|t| t.application.as_str()).collect();
    assert_eq!(names, ["Notes", "Mail", "Safari", "Safari"]);
}

#[test]
fn a_record_with_no_bundle_id_is_matched_by_the_name_of_its_application() {
    let data = Data::new();
    let mut lists = everything_on();
    lists.apps[1].on = false;
    let (removed, kept) = forgetting(&data, &lists);
    assert_eq!(removed, 1);
    assert!(kept.iter().all(|t| t.application != "Notes"));
    // The name decides, whatever its case; an application that is not in the lists is not allowed.
    let data = Data::new();
    let mut lists = everything_on();
    lists.apps[1].name = "NOTES".into();
    assert_eq!(forgetting(&data, &lists).0, 0);
    let data = Data::new();
    lists.apps.remove(1);
    assert_eq!(forgetting(&data, &lists).0, 1);
}

#[test]
fn switching_a_host_off_removes_the_records_of_its_pages_and_keeps_the_others() {
    let data = Data::new();
    let mut lists = everything_on();
    lists.hosts[0].on = false;
    let (removed, kept) = forgetting(&data, &lists);
    assert_eq!(removed, 1);
    assert!(
        kept.iter()
            .all(|t| t.address.as_deref() != Some("https://example.org/issues/7"))
    );
    assert_eq!(kept.len(), 5);
}

#[test]
fn typing_chats_removes_the_records_of_the_other_windows_of_the_application() {
    let data = Data::new();
    let mut lists = everything_on();
    lists.apps[0].chats = vec!["ann".into()];
    let (removed, kept) = forgetting(&data, &lists);
    assert_eq!(removed, 1);
    assert!(kept.iter().all(|t| t.title != "Bob"));
    assert!(kept.iter().any(|t| t.title == "Ann"));
}

#[test]
fn a_private_window_and_what_nothing_allows_are_removed() {
    let data = Data::new();
    let (removed, kept) = forgetting(&data, &construct_agent::allowed::Allowed::default());
    assert_eq!((removed, kept.len()), (6, 0));
    // A day with nothing left has no file.
    assert!(!data.0.join("records/screen-text/2026-12-03.jsonl").exists());
}

#[test]
fn nothing_is_rewritten_when_nothing_goes() {
    let data = Data::new();
    let (removed, kept) = forgetting(&data, &everything_on());
    assert_eq!((removed, kept.len()), (0, 6));
    assert_eq!(applications(&data.0).len(), 6);
}

#[test]
fn the_first_start_removes_the_records_of_what_is_off() {
    let data = Data::new();
    let config = data.0.join("config");
    let settings = construct_agent::settings::Settings::open(&config).unwrap();
    settings
        .apply(
            construct_agent::settings::Update::parse(
                r#"{"reads":{"apps":[
                    {"bundle_id":"com.example.Zulip","name":"Zulip","on":true},
                    {"bundle_id":"com.example.Mail","name":"Mail","on":false}],
                  "hosts":[{"host":"example.org","on":true}]}}"#,
            )
            .unwrap(),
        )
        .unwrap();
    let store = ScreenTexts::new(&data.0);
    for read in [
        app_read("2026-12-03T10:00:00Z", "Zulip", "com.example.Zulip", "Ann"),
        app_read("2026-12-03T10:02:00Z", "Notes", "", "Plans"),
        app_read("2026-12-03T10:03:00Z", "Mail", "com.example.Mail", "Inbox"),
        read("2026-12-03T10:04:00Z", "a page"),
    ] {
        store.keep(read).unwrap();
    }
    construct_agent::forget::keep_forgetting(&settings, Some(&store), None);
    assert_eq!(applications(&data.0), ["Zulip/Ann", "Safari/Issue 7"]);
    // And when a switch is turned off later.
    settings
        .apply(
            construct_agent::settings::Update::parse(
                r#"{"reads":{"hosts":[{"host":"example.org","on":false}]}}"#,
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(applications(&data.0), ["Zulip/Ann"]);
}
