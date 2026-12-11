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
