//! The window texts in the record store: a text kept and read back, found with the other sources'
//! files, and left out of what names a chat.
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
fn a_reader_of_all_sources_finds_the_texts_with_no_case_of_its_own() {
    let data = Data::new();
    let mut sink = FileSink::new(&data.0);
    sink.append(&Record::Turn(user_turn(
        "2026-12-03T09:00:00Z",
        "a question",
    )))
    .unwrap();
    ScreenTexts::new(&data.0)
        .keep(read("2026-12-03T10:00:00Z", WORDS))
        .unwrap();

    let sources = |files: Vec<PathBuf>| -> Vec<String> {
        let mut sources: Vec<String> = files
            .iter()
            .map(|path| {
                path.parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into()
            })
            .collect();
        sources.sort();
        sources
    };

    assert_eq!(
        sources(sink.session_files().unwrap()),
        ["claude-code", "screen-text"]
    );
    // What reads what is said in conversations has no use for the texts, and a day of them is large.
    assert_eq!(sources(sink.conversation_files().unwrap()), ["claude-code"]);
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
