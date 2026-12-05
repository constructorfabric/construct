//! Naming the chat a window shows, from the words of the window and the text of the chats stored
//! on this computer.
//!
//! The text of a window and the text of a chat are cut into runs of [`SHINGLE_WORDS`] words. The
//! window shows the chat that has the most of its runs, when it has at least [`MIN_HITS`] of them
//! and no other chat has as many. Otherwise it shows none: another application, a chat this
//! computer has no text of (one the agent does not read), or a page that mentions no chat.
//!
//! This is way c of the reference run (`scripts/reading-ways`), in the same words and numbers.
//!
//! The text of a window is only in memory: it is cut into hashes of runs, matched, and let go.
//! What the index keeps of a chat is the hashes of its runs, and for how long a chat is kept the
//! index decides ([`KEEP_SECONDS`]). A hash is not logged and the words cannot be got back
//! from it.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use connectors::Record;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::erase::OwnStore;
use crate::records::{FileSink, read_records};
use crate::sync::lock;

/// How many words a run has.
pub const SHINGLE_WORDS: usize = 3;
/// How many runs of a window a chat must have to be named.
pub const MIN_HITS: usize = 3;
/// The log of a chat is written a little after the window shows what it holds: a text stored up to
/// this many seconds after a look may be in the window of the look.
pub const LOG_LAG_SECONDS: i64 = 120;
/// How long the index keeps the text of a chat, in seconds after it was said: a window shows
/// something that was said lately.
pub const KEEP_SECONDS: i64 = 36 * 60 * 60;
/// The most characters of one text that are read. A window of a long page, or a turn that holds a
/// whole file, is read up to here.
pub const MAX_CHARS: usize = 200_000;

/// The runs of words of a text, as hashes.
///
/// A word is three or more lowercase letters or digits (`a` to `z`, `0` to `9`) in a row; the
/// markers of the reference run (`refsess:...`, `/work/cc-1`) are not words, or a chat would be
/// named by its own path.
#[must_use]
pub fn shingles(text: &str) -> HashSet<u64> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let lower: String = text
        .chars()
        .take(MAX_CHARS)
        .collect::<String>()
        .to_lowercase();
    let mut rest = lower.as_str();
    while let Some(char) = rest.chars().next() {
        if let Some(skipped) = marker(rest) {
            flush(&mut word, &mut words);
            rest = &rest[skipped..];
            continue;
        }
        if char.is_ascii_lowercase() || char.is_ascii_digit() {
            word.push(char);
        } else {
            flush(&mut word, &mut words);
        }
        rest = &rest[char.len_utf8()..];
    }
    flush(&mut word, &mut words);
    words
        .windows(SHINGLE_WORDS)
        .map(|run| {
            let mut hasher = DefaultHasher::new();
            run.hash(&mut hasher);
            hasher.finish()
        })
        .collect()
}

fn flush(word: &mut String, words: &mut Vec<String>) {
    if word.len() >= 3 {
        words.push(std::mem::take(word));
    } else {
        word.clear();
    }
}

/// The length of the marker of the reference run at the start of `text`, if one is there:
/// `refsess:` and the rest of the word, or `/work/cc-`, `/work/cx-` or `/work/ca-` with its digits.
fn marker(text: &str) -> Option<usize> {
    if let Some(after) = text.strip_prefix("refsess:") {
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        return Some("refsess:".len() + end);
    }
    let after = text.strip_prefix("/work/")?;
    let kind = after.get(..3)?;
    if !matches!(kind, "cc-" | "cx-" | "ca-") {
        return None;
    }
    let digits = after[3..].bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0).then(|| "/work/".len() + 3 + digits)
}

/// The second, since the epoch, of an RFC 3339 time; `None` when it is not one.
#[must_use]
pub fn second_of(time: &str) -> Option<i64> {
    OffsetDateTime::parse(time, &Rfc3339)
        .ok()
        .map(OffsetDateTime::unix_timestamp)
}

#[derive(Default)]
struct Inner {
    /// The `(tool, session)` of each chat, by its number.
    chats: Vec<(String, String)>,
    numbers: HashMap<(String, String), usize>,
    /// For each run of words, the chats it was said in, and when.
    runs: HashMap<u64, Vec<(usize, i64)>>,
    /// The latest time a text was added for, to know what is too old.
    latest: i64,
    /// The `latest` at the last time what is too old was dropped.
    dropped_at: i64,
}

/// The runs of words of the chats stored on this computer. Clones are not made: it is shared by
/// reference.
#[derive(Default)]
pub struct ChatIndex(Mutex<Inner>);

impl ChatIndex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds what a record says, when it is a turn: its runs of words, in its chat, at its time.
    pub fn learn(&self, record: &Record) {
        let Record::Turn(turn) = record else { return };
        if turn.tool == crate::chat::SOURCE {
            return;
        }
        let Some(second) = second_of(&turn.time) else {
            return;
        };
        self.add(&turn.tool, &turn.session, second, &turn.text);
    }

    /// Adds the runs of words of a text said in a chat at `second`.
    pub fn add(&self, tool: &str, session: &str, second: i64, text: &str) {
        let runs = shingles(text);
        let mut inner = lock(&self.0);
        if second < inner.latest - KEEP_SECONDS {
            return;
        }
        let key = (tool.to_owned(), session.to_owned());
        let number = if let Some(number) = inner.numbers.get(&key) {
            *number
        } else {
            let number = inner.chats.len();
            inner.chats.push(key.clone());
            inner.numbers.insert(key, number);
            number
        };
        for run in runs {
            let said = inner.runs.entry(run).or_default();
            // The same text may come twice (read at the start, and heard again as a new record).
            if !said.contains(&(number, second)) {
                said.push((number, second));
            }
        }
        inner.latest = inner.latest.max(second);
        if inner.latest > inner.dropped_at + 3600 {
            // About once an hour of chat time: drop what is too old to be in any window.
            inner.dropped_at = inner.latest;
            let oldest = inner.latest - KEEP_SECONDS;
            inner.runs.retain(|_, said| {
                said.retain(|(_, when)| *when >= oldest);
                !said.is_empty()
            });
        }
    }

    /// Forgets every chat and every run of words.
    pub fn clear(&self) {
        *lock(&self.0) = Inner::default();
    }

    /// Adds the turns of the record files of `sink` that were written lately: a file that was not
    /// changed for [`KEEP_SECONDS`] holds nothing a window can show. A file that cannot be read is
    /// left out: the index is then short of that chat, and a window of it names none.
    pub fn load(&self, sink: &FileSink) {
        let Ok(files) = sink.conversation_files() else {
            return;
        };
        let oldest = SystemTime::now() - Duration::from_secs(KEEP_SECONDS.unsigned_abs());
        for file in files {
            let lately = std::fs::metadata(&file)
                .and_then(|meta| meta.modified())
                .is_ok_and(|changed| changed >= oldest);
            if !lately {
                continue;
            }
            for record in read_records(&file).unwrap_or_default() {
                self.learn(&record);
            }
        }
    }

    /// The `(tool, session)` of the chat the text of a window shows at `second`, or `None`. Only
    /// what was said up to [`LOG_LAG_SECONDS`] after `second` counts.
    #[must_use]
    pub fn name(&self, window: &str, second: i64) -> Option<(String, String)> {
        let screen = shingles(window);
        let inner = lock(&self.0);
        let until = second + LOG_LAG_SECONDS;
        let mut hits: HashMap<usize, usize> = HashMap::new();
        for run in &screen {
            let Some(said) = inner.runs.get(run) else {
                continue;
            };
            let mut counted: Vec<usize> = Vec::new();
            for (chat, when) in said {
                if *when <= until && !counted.contains(chat) {
                    counted.push(*chat);
                    *hits.entry(*chat).or_default() += 1;
                }
            }
        }
        let mut ranked: Vec<(usize, usize)> = hits.into_iter().map(|(c, n)| (n, c)).collect();
        ranked.sort_unstable_by(|a, b| b.cmp(a));
        let (best, chat) = *ranked.first()?;
        if best < MIN_HITS || ranked.get(1).is_some_and(|(next, _)| *next == best) {
            return None;
        }
        inner.chats.get(chat).cloned()
    }
}

impl OwnStore for ChatIndex {
    fn name(&self) -> &'static str {
        "the words of the chats the looks name a chat by"
    }

    fn erase(&self) -> Result<(), String> {
        self.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIX: &str = "the parser drops the trailing comma when the list has one element";
    const CACHE: &str = "invalidate the cache after the migration finished writing rows";

    #[test]
    fn a_run_is_three_words_of_three_letters_or_more() {
        assert_eq!(shingles("one two").len(), 0);
        assert_eq!(shingles("one two three").len(), 1);
        // Short words are not words: they are left out, and the words around them are joined.
        assert_eq!(shingles("one to two to three"), shingles("one two three"));
        assert_eq!(shingles("to be or not to be").len(), 0);
        assert_eq!(shingles("One, TWO; three!"), shingles("one two three"));
    }

    #[test]
    fn the_markers_of_the_reference_run_are_not_words() {
        assert_eq!(
            shingles("refsess:abc-123 /work/cc-7 one two three"),
            shingles("one two three")
        );
    }

    #[test]
    fn the_chat_with_the_most_runs_in_common_is_named() {
        let index = ChatIndex::new();
        index.add("claude-code", "a", 1000, FIX);
        index.add("codex", "b", 1000, CACHE);
        let named = index.name(&format!("terminal  {FIX}  prompt"), 1000);
        assert_eq!(named, Some(("claude-code".to_owned(), "a".to_owned())));
    }

    #[test]
    fn no_chat_is_named_for_a_window_with_few_runs_in_common() {
        let index = ChatIndex::new();
        index.add("claude-code", "a", 1000, FIX);
        assert_eq!(index.name("the parser drops the", 1000), None);
        assert_eq!(
            index.name("a page about something else entirely", 1000),
            None
        );
    }

    #[test]
    fn two_chats_with_the_same_text_name_none() {
        let index = ChatIndex::new();
        index.add("claude-code", "a", 1000, FIX);
        index.add("codex", "b", 1000, FIX);
        assert_eq!(index.name(FIX, 1000), None);
    }

    #[test]
    fn a_text_said_long_after_the_look_is_not_in_the_window() {
        let index = ChatIndex::new();
        index.add("claude-code", "a", 1000 + LOG_LAG_SECONDS + 1, FIX);
        assert_eq!(index.name(FIX, 1000), None);
        index.add("claude-code", "b", 1000 + LOG_LAG_SECONDS, FIX);
        assert_eq!(
            index.name(FIX, 1000),
            Some(("claude-code".to_owned(), "b".to_owned()))
        );
    }

    #[test]
    fn a_turn_is_learned_and_a_chat_of_this_agent_is_not() {
        use connectors::{Author, Role, Turn};
        let turn = |tool: &str| {
            Record::Turn(Turn {
                tool: tool.into(),
                session: "s".into(),
                time: "2026-12-02T10:00:00Z".into(),
                folder: "/x".into(),
                branch: String::new(),
                role: Role::User,
                author: Author::default(),
                text: FIX.into(),
                tools: Vec::new(),
            })
        };
        let index = ChatIndex::new();
        index.learn(&turn(crate::chat::SOURCE));
        let at = second_of("2026-12-02T10:00:00Z").unwrap();
        assert_eq!(index.name(FIX, at), None);
        index.learn(&turn("claude-code"));
        assert_eq!(
            index.name(FIX, at),
            Some(("claude-code".to_owned(), "s".to_owned()))
        );
    }
}
