//! What a run is doing, as it goes: a bounded transcript of the coding agent's stream.
//!
//! The agent's `stream-json` output is read line by line while a run (or a reply) goes on. Of it
//! the transcript keeps the assistant's text blocks and one short line per tool call ("Reading
//! README.md", "Running git push", "Using skill create-ticket"), in order. Never a tool result,
//! never a file's content, never the arguments a call carried besides the one that names what it
//! works on. The transcript is in memory only: it is not written to the suggestions file, the
//! log or the status, and it goes when the suggestion is dismissed or the data is erased.
//!
//! It is bounded by the number of entries ([`MAX_ENTRIES`]) and their size ([`MAX_BYTES`]): the
//! oldest go first. Every entry has a sequence number that only grows, so a reader that has seen
//! up to one asks for what came after it.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use serde_json::Value;

/// The most entries a transcript keeps.
pub const MAX_ENTRIES: usize = 200;
/// The most bytes of text a transcript keeps.
pub const MAX_BYTES: usize = 64 * 1024;
/// The most characters of one text entry.
const MAX_TEXT: usize = 1_000;
/// The most characters of the line of one tool call.
const MAX_LINE: usize = 120;
/// The most characters of the thing a line names (a path, a command, a query).
const MAX_SUBJECT: usize = 90;

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A text block of the assistant, as it wrote it.
    Text,
    /// A tool call, as one short line.
    Tool,
    /// The person's reply went to the session: what follows is the work on it. No text; the
    /// window words it.
    Reply,
}

/// One step of a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// Grows with every entry of a transcript, from 1; never reused.
    pub seq: u64,
    pub kind: Kind,
    pub text: String,
}

/// What the entries after a sequence number are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// The session whose steps these are; a new run has a new one.
    pub session: String,
    /// The sequence number of the latest entry, 0 when there is none yet.
    pub last: u64,
    pub entries: Vec<Entry>,
}

struct State {
    session: String,
    last: u64,
    entries: VecDeque<Entry>,
    bytes: usize,
    began: bool,
    /// How many tool calls the stream has shown, but the search for tools.
    calls: u32,
    /// The data was erased: nothing more is kept.
    wiped: bool,
}

/// Counts the transcripts made, so the oldest one is known.
static MADE: AtomicU64 = AtomicU64::new(0);

/// The transcript of one session. Cheap to clone: the clones are one transcript, so the reader
/// of the stream and the one who asks what it holds share it.
#[derive(Clone)]
pub struct Progress {
    state: Arc<Mutex<State>>,
    made: u64,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Progress {
    /// An empty transcript of `session`.
    #[must_use]
    pub fn new(session: &str) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                session: session.to_owned(),
                last: 0,
                entries: VecDeque::new(),
                bytes: 0,
                began: false,
                calls: 0,
                wiped: false,
            })),
            made: MADE.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The session it is of.
    #[must_use]
    pub fn session(&self) -> String {
        lock(&self.state).session.clone()
    }

    /// Which transcript is older: the number grows with each one made.
    #[must_use]
    pub fn made(&self) -> u64 {
        self.made
    }

    /// Whether a line of the stream has come: the agent started, so its session exists.
    #[must_use]
    pub fn began(&self) -> bool {
        lock(&self.state).began
    }

    /// How many tool calls the stream has shown so far. The search for tools does not count: it
    /// only loads what a tool is, and does nothing in the world. A run that never called one has
    /// changed nothing in the world, whatever else it did or did not say.
    #[must_use]
    pub fn called(&self) -> u32 {
        lock(&self.state).calls
    }

    /// Reads one line of the stream: what it says of the work becomes entries, `folder` is the
    /// folder the agent works in (a path inside it is shown without it). Anything else is let go.
    pub fn read(&self, line: &str, folder: &Path) {
        if line.trim().is_empty() {
            return;
        }
        let steps = steps_of(line, folder);
        let calls = calls_in(line);
        let mut state = lock(&self.state);
        state.began = true;
        state.calls = state.calls.saturating_add(calls);
        for (kind, text) in steps {
            push(&mut state, kind, text);
        }
    }

    /// Notes that a reply of the person goes to the session: its work follows.
    pub fn reply(&self) {
        push(&mut lock(&self.state), Kind::Reply, String::new());
    }

    /// The entries that came after `after` (all of them for 0), and the number of the latest.
    #[must_use]
    pub fn since(&self, after: u64) -> Page {
        let state = lock(&self.state);
        Page {
            session: state.session.clone(),
            last: state.last,
            entries: state
                .entries
                .iter()
                .filter(|e| e.seq > after)
                .cloned()
                .collect(),
        }
    }

    /// Forgets everything, and keeps nothing more: the data was erased or the suggestion
    /// dismissed while a stream was still being read.
    pub fn wipe(&self) {
        let mut state = lock(&self.state);
        state.entries.clear();
        state.bytes = 0;
        state.wiped = true;
    }
}

fn push(state: &mut State, kind: Kind, text: String) {
    if state.wiped {
        return;
    }
    state.last += 1;
    state.bytes += text.len();
    let seq = state.last;
    state.entries.push_back(Entry { seq, kind, text });
    // The oldest go first; the latest entry stays whatever its size.
    while state.entries.len() > 1 && (state.entries.len() > MAX_ENTRIES || state.bytes > MAX_BYTES)
    {
        if let Some(gone) = state.entries.pop_front() {
            state.bytes -= gone.text.len();
        }
    }
}

/// The name of the tool that only looks for other tools.
const TOOL_SEARCH: &str = "ToolSearch";

/// How many tool calls one line of the stream makes, but the search for tools: the `tool_use`
/// blocks of an `assistant` message.
fn calls_in(line: &str) -> u32 {
    if !line.contains("\"tool_use\"") {
        return 0;
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return 0;
    };
    if value.get("type").and_then(Value::as_str) != Some("assistant") {
        return 0;
    }
    let blocks = value
        .pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let calls = blocks
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
        .filter(|b| b.get("name").and_then(Value::as_str) != Some(TOOL_SEARCH))
        .count();
    u32::try_from(calls).unwrap_or(u32::MAX)
}

/// What one line of the stream says of the work: the text blocks and the tool calls of an
/// `assistant` message, in order. A line of any other kind (the tool results of a `user` message
/// first of all) gives nothing, and so does a line that is not JSON.
#[must_use]
pub fn steps_of(line: &str, folder: &Path) -> Vec<(Kind, String)> {
    // Most lines are not the assistant's, and some are large: they are not parsed.
    if !line.contains("\"assistant\"") {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    if value.get("type").and_then(Value::as_str) != Some("assistant") {
        return Vec::new();
    }
    let blocks = value
        .pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let mut steps = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                let text = block
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if !text.is_empty() && text != "(no content)" {
                    steps.push((Kind::Text, clip(text, MAX_TEXT)));
                }
            }
            Some("tool_use") => {
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let input = block.get("input").unwrap_or(&Value::Null);
                steps.push((Kind::Tool, tool_line(name, input, folder)));
            }
            _ => {}
        }
    }
    steps
}

/// The line of one tool call: what it does and to what, from the tool's name and its main
/// argument. The rest of the arguments, and everything a call returns, stay out of it.
fn tool_line(name: &str, input: &Value, folder: &Path) -> String {
    let text = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let path = |key: &str| text(key).map(|p| shown_path(p, folder));
    let one_line = |key: &str| {
        text(key).map(|t| {
            clip(
                &t.split_whitespace().collect::<Vec<_>>().join(" "),
                MAX_SUBJECT,
            )
        })
    };
    let say = |verb: &str, subject: Option<String>, otherwise: &str| match subject {
        Some(subject) => format!("{verb} {subject}"),
        None => otherwise.to_owned(),
    };
    let line = match name {
        "Read" => say("Reading", path("file_path"), "Reading a file"),
        "Edit" | "MultiEdit" => say("Editing", path("file_path"), "Editing a file"),
        "Write" => say("Writing", path("file_path"), "Writing a file"),
        "NotebookEdit" => say("Editing", path("notebook_path"), "Editing a notebook"),
        "LS" => say("Listing", path("path"), "Listing a folder"),
        "Bash" => say(
            "Running",
            text("command").map(|c| {
                // The first line only: a long script is not shown.
                let first = c.lines().next().unwrap_or_default();
                clip(
                    &first.split_whitespace().collect::<Vec<_>>().join(" "),
                    MAX_SUBJECT,
                )
            }),
            "Running a command",
        ),
        "Grep" => say("Searching for", one_line("pattern"), "Searching the files"),
        "Glob" => say("Finding files", one_line("pattern"), "Finding files"),
        "WebFetch" => say(
            "Fetching",
            text("url").map(|u| host_of(u).to_owned()),
            "Fetching a page",
        ),
        "WebSearch" => say(
            "Searching the web for",
            one_line("query"),
            "Searching the web",
        ),
        "Skill" => say("Using skill", one_line("skill"), "Using a skill"),
        "Task" | "Agent" => say("Delegating:", one_line("description"), "Delegating a task"),
        "TodoWrite" => "Updating the to-do list".to_owned(),
        "ToolSearch" => "Looking up tools".to_owned(),
        other => other_line(other),
    };
    clip(&line, MAX_LINE)
}

/// The line of a tool this table does not know: a tool of an MCP server is named with its server;
/// any other by its name, with only the characters a name has.
fn other_line(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("mcp__") {
        let (server, tool) = rest.rsplit_once("__").unwrap_or(("", rest));
        let tool = tool.replace('_', " ");
        return if server.is_empty() {
            format!("Using {tool}")
        } else {
            format!("Using {server}: {tool}")
        };
    }
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(40)
        .collect();
    if name.is_empty() {
        "Using a tool".to_owned()
    } else {
        format!("Using {name}")
    }
}

/// A path as the person knows it: inside the folder the agent works in, without the folder;
/// otherwise as it is, its end kept when it is long.
fn shown_path(path: &str, folder: &Path) -> String {
    let shown = Path::new(path)
        .strip_prefix(folder)
        .ok()
        .and_then(|p| p.to_str())
        .filter(|p| !p.is_empty())
        .unwrap_or(path);
    let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = shown.chars().count();
    if count <= MAX_SUBJECT {
        return shown;
    }
    let tail: String = shown.chars().skip(count - (MAX_SUBJECT - 1)).collect();
    format!("…{tail}")
}

/// The host of a web address; the address as it is when it has none.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    // A user and a password in front of the host are not shown.
    host.rsplit('@').next().unwrap_or(host)
}

/// `text` cut to `max` characters, with an ellipsis when it was longer.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assistant(content: &Value) -> String {
        serde_json::json!({ "type": "assistant", "message": { "content": content } }).to_string()
    }

    fn call(name: &str, input: &Value) -> String {
        assistant(
            &serde_json::json!([{ "type": "tool_use", "id": "t", "name": name, "input": input }]),
        )
    }

    fn lines(progress: &Progress) -> Vec<String> {
        progress
            .since(0)
            .entries
            .into_iter()
            .map(|e| e.text)
            .collect()
    }

    const FOLDER: &str = "/work/atlas";

    #[test]
    fn text_blocks_and_tool_calls_come_in_order() {
        let progress = Progress::new("s");
        progress.read(
            &assistant(&serde_json::json!([
                { "type": "text", "text": "  I will read the readme first.  " },
                { "type": "tool_use", "id": "a", "name": "Read",
                  "input": { "file_path": "/work/atlas/README.md" } },
                { "type": "text", "text": "Then run the tests." },
            ])),
            Path::new(FOLDER),
        );
        let page = progress.since(0);
        assert_eq!(
            page.entries
                .iter()
                .map(|e| (e.seq, e.kind, e.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, Kind::Text, "I will read the readme first."),
                (2, Kind::Tool, "Reading README.md"),
                (3, Kind::Text, "Then run the tests."),
            ]
        );
        assert_eq!((page.last, page.session.as_str()), (3, "s"));
    }

    #[test]
    fn the_lines_of_several_tools_name_what_they_work_on() {
        let folder = Path::new(FOLDER);
        for (name, input, line) in [
            (
                "Read",
                serde_json::json!({ "file_path": "/work/atlas/src/main.rs" }),
                "Reading src/main.rs",
            ),
            (
                "Read",
                serde_json::json!({ "file_path": "/etc/hosts" }),
                "Reading /etc/hosts",
            ),
            (
                "Edit",
                serde_json::json!({ "file_path": "/work/atlas/a.rs", "old_string": "secret", "new_string": "x" }),
                "Editing a.rs",
            ),
            (
                "Write",
                serde_json::json!({ "file_path": "/work/atlas/notes.md", "content": "private text" }),
                "Writing notes.md",
            ),
            (
                "Bash",
                serde_json::json!({ "command": "git push origin main" }),
                "Running git push origin main",
            ),
            (
                "Bash",
                serde_json::json!({ "command": "git commit -m \"$(cat <<'EOF'\nthe long message\nEOF\n)\"" }),
                "Running git commit -m \"$(cat <<'EOF'",
            ),
            (
                "Grep",
                serde_json::json!({ "pattern": "fn main", "path": "src" }),
                "Searching for fn main",
            ),
            (
                "Glob",
                serde_json::json!({ "pattern": "**/*.rs" }),
                "Finding files **/*.rs",
            ),
            (
                "Skill",
                serde_json::json!({ "skill": "create-ticket" }),
                "Using skill create-ticket",
            ),
            (
                "WebFetch",
                serde_json::json!({ "url": "https://user:pw@docs.example.com/a/b?q=1" }),
                "Fetching docs.example.com",
            ),
            (
                "WebSearch",
                serde_json::json!({ "query": "rust  tokio\ntimeout" }),
                "Searching the web for rust tokio timeout",
            ),
            (
                "Task",
                serde_json::json!({ "description": "Survey the tests", "prompt": "a very long prompt" }),
                "Delegating: Survey the tests",
            ),
            (
                "TodoWrite",
                serde_json::json!({ "todos": [{ "content": "private" }] }),
                "Updating the to-do list",
            ),
            (
                "mcp__tracker__get_issue",
                serde_json::json!({ "id": "X-1" }),
                "Using tracker: get issue",
            ),
            ("Teleport", serde_json::json!({}), "Using Teleport"),
            ("Read", serde_json::json!({}), "Reading a file"),
            ("We ird\n tool", serde_json::json!({}), "Using Weirdtool"),
        ] {
            assert_eq!(tool_line(name, &input, folder), line, "{name}");
        }
    }

    #[test]
    fn no_tool_result_and_no_content_is_kept() {
        let progress = Progress::new("s");
        let secret = "SECRET-FILE-CONTENT";
        // The result of a call comes in a `user` message.
        progress.read(
            &serde_json::json!({ "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": "a", "content": secret }
            ] } })
            .to_string(),
            Path::new(FOLDER),
        );
        // An `assistant` message of the stream may name the result in a text of its own kind only.
        progress.read(
            &call(
                "Write",
                &serde_json::json!({ "file_path": "/work/atlas/x", "content": secret }),
            ),
            Path::new(FOLDER),
        );
        // Thinking is not shown either.
        progress.read(
            &assistant(&serde_json::json!([{ "type": "thinking", "thinking": secret }])),
            Path::new(FOLDER),
        );
        progress.read(
            &serde_json::json!({ "type": "result", "result": secret }).to_string(),
            Path::new(FOLDER),
        );
        let all = lines(&progress);
        assert_eq!(all, ["Writing x"]);
        assert!(!all.concat().contains(secret));
    }

    #[test]
    fn a_line_that_is_not_the_assistants_is_let_go() {
        let progress = Progress::new("s");
        assert!(!progress.began());
        for line in [
            "",
            "   ",
            "not json at all \"assistant\"",
            "{\"type\":\"assistant\"",
            "{\"type\":\"system\",\"subtype\":\"init\"}",
            "{\"type\":\"assistant\",\"message\":{\"content\":\"a string\"}}",
            "{\"type\":\"assistant\",\"message\":{}}",
            "{\"type\":\"user\",\"text\":\"assistant\"}",
            "[1,2,3]",
        ] {
            progress.read(line, Path::new(FOLDER));
        }
        assert!(progress.since(0).entries.is_empty());
        // A line of any kind that is not blank shows the agent started.
        assert!(progress.began());
    }

    #[test]
    fn blank_text_and_the_empty_marker_are_not_entries() {
        let progress = Progress::new("s");
        progress.read(
            &assistant(&serde_json::json!([
                { "type": "text", "text": "   " },
                { "type": "text", "text": "(no content)" },
                { "type": "text" },
            ])),
            Path::new(FOLDER),
        );
        assert!(lines(&progress).is_empty());
    }

    #[test]
    fn a_long_text_and_a_long_line_are_cut() {
        let progress = Progress::new("s");
        progress.read(
            &assistant(&serde_json::json!([{ "type": "text", "text": "x".repeat(5_000) }])),
            Path::new(FOLDER),
        );
        progress.read(
            &call("Bash", &serde_json::json!({ "command": "y".repeat(5_000) })),
            Path::new(FOLDER),
        );
        progress.read(
            &call(
                "Read",
                &serde_json::json!({ "file_path": format!("/a/{}/end.rs", "d".repeat(500)) }),
            ),
            Path::new(FOLDER),
        );
        let all = lines(&progress);
        assert_eq!(all[0].chars().count(), MAX_TEXT);
        assert!(all[0].ends_with('…'));
        assert!(all[1].chars().count() <= MAX_LINE, "{}", all[1]);
        assert!(all[1].starts_with("Running yyy") && all[1].ends_with('…'));
        // A long path keeps its end, where the file is.
        assert!(
            all[2].starts_with("Reading …") && all[2].ends_with("end.rs"),
            "{}",
            all[2]
        );
    }

    #[test]
    fn the_entries_are_capped_in_number_and_the_oldest_go_first() {
        let progress = Progress::new("s");
        for n in 0..(MAX_ENTRIES + 25) {
            progress.read(
                &call(
                    "Read",
                    &serde_json::json!({ "file_path": format!("/work/atlas/f{n}") }),
                ),
                Path::new(FOLDER),
            );
        }
        let page = progress.since(0);
        assert_eq!(page.entries.len(), MAX_ENTRIES);
        assert_eq!(page.entries[0].text, "Reading f25");
        assert_eq!(page.entries[0].seq, 26);
        assert_eq!(page.last, (MAX_ENTRIES + 25) as u64);
        assert_eq!(page.entries.last().map(|e| e.seq), Some(page.last));
    }

    #[test]
    fn the_entries_are_capped_in_size() {
        let progress = Progress::new("s");
        for _ in 0..200 {
            progress.read(
                &assistant(&serde_json::json!([{ "type": "text", "text": "z".repeat(900) }])),
                Path::new(FOLDER),
            );
        }
        let page = progress.since(0);
        let size: usize = page.entries.iter().map(|e| e.text.len()).sum();
        assert!(size <= MAX_BYTES, "{size}");
        assert!(page.entries.len() < MAX_ENTRIES);
        assert_eq!(page.entries.last().map(|e| e.seq), Some(200));
    }

    #[test]
    fn a_reader_asks_for_what_came_after_the_last_it_saw() {
        let progress = Progress::new("s");
        for n in 1..=5 {
            progress.read(
                &call(
                    "Read",
                    &serde_json::json!({ "file_path": format!("/work/atlas/f{n}") }),
                ),
                Path::new(FOLDER),
            );
        }
        let newer = progress.since(3);
        assert_eq!(
            newer.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [4, 5]
        );
        assert_eq!(newer.last, 5);
        // Nothing new: no entries, and the number to ask after stays.
        let none = progress.since(5);
        assert!(none.entries.is_empty());
        assert_eq!(none.last, 5);
        // A reader that is ahead of what there is (an older run's number) gets no entries.
        assert!(progress.since(900).entries.is_empty());
    }

    #[test]
    fn a_reply_is_marked_and_the_numbers_go_on() {
        let progress = Progress::new("s");
        progress.read(
            &call("Read", &serde_json::json!({ "file_path": "/work/atlas/a" })),
            Path::new(FOLDER),
        );
        progress.reply();
        progress.read(
            &call("Read", &serde_json::json!({ "file_path": "/work/atlas/b" })),
            Path::new(FOLDER),
        );
        let kinds: Vec<_> = progress
            .since(0)
            .entries
            .iter()
            .map(|e| (e.seq, e.kind))
            .collect();
        assert_eq!(kinds, [(1, Kind::Tool), (2, Kind::Reply), (3, Kind::Tool)]);
    }

    #[test]
    fn a_wiped_transcript_keeps_nothing_more() {
        let progress = Progress::new("s");
        let reader = progress.clone();
        reader.read(
            &call("Read", &serde_json::json!({ "file_path": "/work/atlas/a" })),
            Path::new(FOLDER),
        );
        progress.wipe();
        assert!(progress.since(0).entries.is_empty());
        // The stream is still being read when the data is erased: what it says is dropped.
        reader.read(
            &call("Read", &serde_json::json!({ "file_path": "/work/atlas/b" })),
            Path::new(FOLDER),
        );
        reader.reply();
        assert!(progress.since(0).entries.is_empty());
    }

    #[test]
    fn the_tool_calls_are_counted_but_not_the_search_for_tools_nor_the_lines_without_one() {
        let progress = Progress::new("s");
        let folder = Path::new(FOLDER);
        // Starting, saying something, and looking for a tool change nothing in the world.
        progress.read(r#"{"type":"system","subtype":"init"}"#, folder);
        progress.read(
            &assistant(&serde_json::json!([{ "type": "text", "text": "I will log it." }])),
            folder,
        );
        progress.read(
            &call("ToolSearch", &serde_json::json!({ "query": "log work" })),
            folder,
        );
        // A user line that merely holds the text "tool_use" is no call.
        progress.read(
            r#"{"type":"user","message":{"content":"a \"tool_use\" block"}}"#,
            folder,
        );
        assert!(progress.began());
        assert_eq!(progress.called(), 0);
        progress.read(
            &call(
                "mcp__tracker__log_work",
                &serde_json::json!({ "issueId": "A-1" }),
            ),
            folder,
        );
        assert_eq!(progress.called(), 1);
        progress.read(
            &assistant(&serde_json::json!([
                { "type": "tool_use", "id": "a", "name": "Read", "input": {} },
                { "type": "tool_use", "id": "b", "name": "mcp__tracker__log_work", "input": {} },
            ])),
            folder,
        );
        assert_eq!(progress.called(), 3);
        // Erasing the transcript does not make the calls unseen.
        progress.wipe();
        assert_eq!(progress.called(), 3);
    }

    #[test]
    fn the_transcripts_are_told_apart_by_age() {
        let (first, second) = (Progress::new("a"), Progress::new("b"));
        assert!(first.made() < second.made());
    }
}
