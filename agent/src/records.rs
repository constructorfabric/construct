//! Where the records read from the coding tools' session logs are kept: JSON lines in
//! `records/<tool>/<session>.jsonl` in the agent's data directory, plus the read offset and
//! per-file state of every log file, and the ids of the records seen in a source kept as a
//! snapshot (the Claude app). Plain files, no database. A chat keeps its conversations
//! the same way, as the source `chat`, and is the only writer of tool call and tool result
//! records.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use connectors::{Author, FileState, Record, Role, Turn, compare_times, minute_of};
use serde::{Deserialize, Serialize};

use crate::follow::Observer;
use crate::ipc::absolute_env_path;

/// Called with every record a sink stores for the first time, on the writer's thread, after the
/// record is written. It must not block. Unlike an [`Observer`](crate::follow::Observer), which
/// hears of user turns, it hears of every kind of record.
pub type Recorder = std::sync::Arc<dyn Fn(&Record) + Send + Sync>;

const PROGRESS_FILE: &str = "connectors-progress.json";
const MAX_PLAIN_NAME: usize = 64;
const HASH_PREFIX: &str = "h-";
/// The folder of the screen samples, which are not session records.
pub(crate) const SCREEN_SOURCE: &str = "screen";
/// The folder of the times of the screenshots, which are not session records either.
pub(crate) const SCREENSHOT_SOURCE: &str = "screenshots";
/// The folder of the looks at the screen (the time and the chat each showed), which are not
/// session records either.
pub(crate) const LOOK_SOURCE: &str = "looks";
/// The folder of the ledger of the screen text records sent to the host, which are not session
/// records either.
pub(crate) const SENT_SOURCE: &str = "screen-records-sent";

/// `$XDG_DATA_HOME/construct` (default `~/.local/share/construct`), the same root as the
/// agent's database.
///
/// # Errors
/// Fails when `HOME` is not set.
pub fn data_dir() -> io::Result<PathBuf> {
    let data_home = match absolute_env_path("XDG_DATA_HOME") {
        Some(dir) => dir,
        None => absolute_env_path("HOME")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?
            .join(".local")
            .join("share"),
    };
    Ok(data_home.join("construct"))
}

/// Where a log file was read up to, and what the reader learned from it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileProgress {
    pub offset: u64,
    pub state: FileState,
}

/// The progress of every log file, by path, and the records seen of every snapshot source.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub files: BTreeMap<String, FileProgress>,
    /// By source, then session: the ids of every record read from the source since the last
    /// erasure. Progress saved before snapshot sources existed reads as none seen.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
}

pub use chat_core::records::SessionInfo;

/// What the readers write to and the rest of the agent reads from.
pub trait Sink {
    /// Adds a record. A session keeps one mark per minute: a mark in a minute that has one adds
    /// only the tool names the first lacks, and is dropped when it adds none. A turn is
    /// dropped when the same turn (time, role, text) is stored already, so a replay after a
    /// crash adds nothing. The record is on the disk once `save_progress` returned.
    /// Returns whether the record was stored, `false` for a dropped one.
    ///
    /// # Errors
    /// Fails when the file cannot be written.
    fn append(&mut self, record: &Record) -> io::Result<bool>;

    /// The last `limit` turns of a session before `before` (UTC RFC 3339), oldest first.
    ///
    /// # Errors
    /// Fails when the file cannot be read.
    fn turns_before(
        &self,
        tool: &str,
        session: &str,
        before: &str,
        limit: usize,
    ) -> io::Result<Vec<Turn>>;

    /// Makes the appended records durable, then saves the progress of every log file
    /// atomically (temporary file, rename, directory sync).
    ///
    /// # Errors
    /// Fails when the file cannot be written.
    fn save_progress(&mut self, progress: &Progress) -> io::Result<()>;

    /// The saved progress; empty when nothing was saved yet.
    ///
    /// # Errors
    /// Fails when the file is there but cannot be read or parsed.
    fn load_progress(&self) -> io::Result<Progress>;

    /// Forgets what the sink remembers of the records it stored, so that the files being gone
    /// does not leave a record dropped as a replay. The files are not touched.
    fn forget(&mut self);
}

/// Whether a session counts as unattended: it has prompts from scripts and none from a person or
/// from an author that is not known. This is the one rule of what is kept: the sessions it holds
/// are left out of Memory, of the Time tracker and of the suggestions. The counts are the prompts
/// of the user, by the author the log marks them with.
#[must_use]
pub fn is_unattended(person_prompts: i64, unattended_prompts: i64, unknown_prompts: i64) -> bool {
    unattended_prompts > 0 && person_prompts == 0 && unknown_prompts == 0
}

/// How many user prompts a session holds, by who wrote them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Prompts {
    person: i64,
    unattended: i64,
    unknown: i64,
}

impl Prompts {
    fn note(&mut self, turn: &Turn) {
        if turn.role != Role::User {
            return;
        }
        match turn.author {
            Author::Person => self.person += 1,
            Author::Unattended => self.unattended += 1,
            Author::Unknown => self.unknown += 1,
        }
    }

    /// Whether a person, or an author the log does not name, has written a prompt here. One such
    /// prompt, wherever it stands in the session, makes every prompt of the session a kept one: the
    /// scripts' prompts before it and after it are a part of the session the person is in.
    fn typed(self) -> bool {
        self.person + self.unknown > 0
    }

    /// The rule of what is kept (see [`is_unattended`]).
    fn nobody_typed(self) -> bool {
        is_unattended(self.person, self.unattended, self.unknown)
    }
}

/// Whether nobody typed in the session these records make: a script started it (`claude -p`, the
/// SDKs) and no prompt in it is a person's or of an unknown author. Such a session is not kept
/// in Memory, is no time of the Time tracker and starts no suggestion: the readers and the
/// tellings of [`FileSink`] leave it out, and the activity store does not list its minutes.
/// A session in which a person typed even once is kept whole, the prompts of the scripts before
/// that one and after it included.
#[must_use]
pub fn nobody_typed(records: &[Record]) -> bool {
    let mut prompts = Prompts::default();
    for record in records {
        if let Record::Turn(turn) = record {
            prompts.note(turn);
        }
    }
    prompts.nobody_typed()
}

/// What is known about one session file after it was first touched in this run.
struct SessionFile {
    /// The minutes that have a mark, with the tool names the marks of each name.
    marked: HashMap<String, HashSet<String>>,
    /// Keys of the stored turns and tool records.
    turns: HashSet<u64>,
    /// The user prompts of the stored turns, by author.
    prompts: Prompts,
}

impl SessionFile {
    fn has(&self, record: &Record) -> bool {
        match record {
            Record::Mark(m) => self
                .marked
                .get(minute_of(&m.time))
                .is_some_and(|known| m.tools.iter().all(|t| known.contains(t))),
            Record::Turn(t) => self.turns.contains(&turn_key(t)),
            Record::ToolCall(c) => self.turns.contains(&tool_key(record, &c.call_id)),
            Record::ToolResult(r) => self.turns.contains(&tool_key(record, &r.call_id)),
            // Nothing replays a window text, so none is checked against the file.
            Record::ScreenText(_) => false,
        }
    }

    /// A mark without the tool names its minute has already; any other record as it is.
    fn without_known_tools(&self, record: &Record) -> Record {
        match record {
            Record::Mark(m) => {
                let mut m = m.clone();
                if let Some(known) = self.marked.get(minute_of(&m.time)) {
                    m.tools.retain(|t| !known.contains(t));
                }
                Record::Mark(m)
            }
            other => other.clone(),
        }
    }

    fn note(&mut self, record: &Record) {
        match record {
            Record::Mark(m) => {
                self.marked
                    .entry(minute_of(&m.time).to_owned())
                    .or_default()
                    .extend(m.tools.iter().cloned());
            }
            Record::Turn(t) => {
                if self.turns.insert(turn_key(t)) {
                    self.prompts.note(t);
                }
            }
            Record::ToolCall(c) => {
                self.turns.insert(tool_key(record, &c.call_id));
            }
            Record::ToolResult(r) => {
                self.turns.insert(tool_key(record, &r.call_id));
            }
            Record::ScreenText(_) => {}
        }
    }
}

/// Puts `lines` in place of the file at `path` in one step (a new file, then a rename), so that a
/// crash leaves the old file or the new one. With no lines the file is removed.
fn replace_file(path: &Path, lines: &str) -> io::Result<()> {
    if lines.is_empty() {
        return fs::remove_file(path);
    }
    let temp = path.with_extension("tmp");
    let written = private_options()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(lines.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// [`Sink`] on plain files under a data directory.
pub struct FileSink {
    dir: PathBuf,
    sessions: HashMap<PathBuf, SessionFile>,
    /// Files written since the last `save_progress`, which makes them durable.
    unsynced: HashSet<PathBuf>,
    /// Told of every user turn this sink stores for the first time, except a script's prompt in a
    /// session nobody has typed in yet (see [`nobody_typed`]). The first prompt of a person in a
    /// session brings the scripts' prompts stored before it: they are told just before it.
    observer: Option<Observer>,
    /// Told of every record this sink stores for the first time.
    recorder: Option<Recorder>,
}

impl FileSink {
    /// A sink under `data_dir`; nothing is created until the first write.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.to_owned(),
            sessions: HashMap::new(),
            unsynced: HashSet::new(),
            observer: None,
            recorder: None,
        }
    }

    /// Tell `recorder` of every record this sink stores for the first time, whatever its
    /// kind, after it is written.
    #[must_use]
    pub fn with_recorder(mut self, recorder: Recorder) -> Self {
        self.set_recorder(recorder);
        self
    }

    /// Like [`FileSink::with_recorder`], for a sink that is built already.
    pub fn set_recorder(&mut self, recorder: Recorder) {
        self.recorder = Some(recorder);
    }

    /// Tell `observer` of every user turn this sink stores for the first time, whatever its
    /// source, after the turn is written. A script's prompt is told only once a person has typed in
    /// its session, and then the earlier ones of the session are told with the person's first
    /// prompt. It runs on the writer's thread and must not block.
    #[must_use]
    pub fn with_observer(mut self, observer: Observer) -> Self {
        self.set_observer(observer);
        self
    }

    /// Like [`FileSink::with_observer`], for a sink that is built already.
    pub fn set_observer(&mut self, observer: Observer) {
        self.observer = Some(observer);
    }

    fn source_dir(&self, tool: &str) -> PathBuf {
        self.dir.join("records").join(file_name(tool))
    }

    fn session_path(&self, tool: &str, session: &str) -> PathBuf {
        self.source_dir(tool)
            .join(format!("{}.jsonl", file_name(session)))
    }

    /// Makes one file and the entries above it durable, up to the data directory.
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        OpenOptions::new().append(true).open(path)?.sync_data()?;
        // A first write also created `records/<tool>` and maybe `records/` in the data
        // directory: make the whole chain of new entries durable, the data directory last.
        sync_chain(path, &self.dir)
    }

    /// The sessions of a source, newest last record first. The id comes from the first line
    /// of the file, so a session whose id is not a plain file name is listed as it is.
    ///
    /// # Errors
    /// Fails when the directory or a file cannot be read.
    pub fn list_sessions(&self, tool: &str) -> io::Result<Vec<SessionInfo>> {
        let files = jsonl_files(&self.source_dir(tool))?;
        let mut sessions = Vec::new();
        for path in files {
            let records = read_records(&path)?;
            let Some(first) = records.first() else {
                continue;
            };
            let last_time = records
                .iter()
                .map(Record::time)
                .max_by(|a, b| compare_times(a, b))
                .unwrap_or_default();
            let first_user_text = records.iter().find_map(|r| match r {
                Record::Turn(t) if t.role == Role::User => Some(t.text.clone()),
                _ => None,
            });
            sessions.push(SessionInfo {
                session: first.session().to_owned(),
                last_time: last_time.to_owned(),
                first_user_text: first_user_text.unwrap_or_default(),
                deleted_at: chat_core::handoff::deleted_at(&records),
            });
        }
        sessions.sort_by(|a, b| compare_times(&b.last_time, &a.last_time));
        Ok(sessions)
    }

    /// The user turns of every session of a source that is kept, oldest first (equal times in the
    /// order the files are listed). A session nobody typed in has none; one in which a person typed
    /// even once has all of them, the scripts' prompts included, whichever came first. These are
    /// the prompts [`Sink::append`] tells the observer of, as it comes to know them.
    ///
    /// # Errors
    /// Fails when the directory or a file cannot be read.
    pub fn user_turns(&self, tool: &str) -> io::Result<Vec<Turn>> {
        self.collect_user_turns(tool, false)
    }

    /// The user turns of every session of a source, the scripts' prompts of a session nobody typed
    /// in included, oldest first. For what must reach every prompt that was typed, such as an
    /// erasure: a person who types in such a session later brings those prompts in.
    ///
    /// # Errors
    /// Fails when the directory or a file cannot be read.
    pub fn all_user_turns(&self, tool: &str) -> io::Result<Vec<Turn>> {
        self.collect_user_turns(tool, true)
    }

    fn collect_user_turns(&self, tool: &str, nobody_typed_too: bool) -> io::Result<Vec<Turn>> {
        let files = jsonl_files(&self.source_dir(tool))?;
        let mut turns = Vec::new();
        for path in files {
            let mut prompts = Prompts::default();
            let mut found = Vec::new();
            for record in read_records(&path)? {
                if let Record::Turn(turn) = record
                    && turn.role == Role::User
                {
                    prompts.note(&turn);
                    found.push(turn);
                }
            }
            if nobody_typed_too || !prompts.nobody_typed() {
                turns.extend(found);
            }
        }
        turns.sort_by(|a, b| compare_times(&a.time, &b.time));
        Ok(turns)
    }

    /// Every record of a session in the order written; empty for an unknown session.
    ///
    /// # Errors
    /// Fails when the file cannot be read.
    pub fn read_session(&self, tool: &str, session: &str) -> io::Result<Vec<Record>> {
        read_records(&self.session_path(tool, session))
    }

    /// Every session file of every source except the screen, screenshot, look, window-text and
    /// sent-record folders, in no particular order. The window texts are left out because no reader of this
    /// list has a use for them and a day of them is large. A reader of the texts names the source,
    /// as for any other: [`FileSink::list_sessions`] and [`FileSink::read_session`].
    ///
    /// # Errors
    /// Fails when a directory cannot be read.
    pub fn session_files(&self) -> io::Result<Vec<PathBuf>> {
        let sources = match fs::read_dir(self.dir.join("records")) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut files = Vec::new();
        for source in sources {
            let source = source?.path();
            // The screen samples, the times of the screenshots, the looks, the window texts and
            // the ledger of the sent records are not records of conversations.
            if source.is_dir()
                && source.file_name().is_none_or(|n| {
                    n != SCREEN_SOURCE
                        && n != SCREENSHOT_SOURCE
                        && n != LOOK_SOURCE
                        && n != SENT_SOURCE
                        && n != connectors::SCREEN_TEXT
                })
            {
                files.extend(jsonl_files(&source)?);
            }
        }
        Ok(files)
    }

    /// The files of the screen samples, oldest day first; none when there are none.
    ///
    /// # Errors
    /// Fails when the directory cannot be read.
    pub fn screen_files(&self) -> io::Result<Vec<PathBuf>> {
        let mut files = jsonl_files(&self.dir.join("records").join(SCREEN_SOURCE))?;
        files.sort();
        Ok(files)
    }

    /// The files of the looks at the screen, oldest day first; none when there are none.
    ///
    /// # Errors
    /// Fails when the directory cannot be read.
    pub fn look_files(&self) -> io::Result<Vec<PathBuf>> {
        let mut files = jsonl_files(&self.dir.join("records").join(LOOK_SOURCE))?;
        files.sort();
        Ok(files)
    }

    /// Removes every session of a source and what this sink remembers of them. Other sources
    /// and the progress file are left alone.
    ///
    /// # Errors
    /// Fails when the directory cannot be removed.
    pub fn delete_source(&mut self, tool: &str) -> io::Result<()> {
        let dir = self.source_dir(tool);
        self.sessions.retain(|p, _| !p.starts_with(&dir));
        self.unsynced.retain(|p| !p.starts_with(&dir));
        match fs::remove_dir_all(&dir) {
            Ok(()) => dir.parent().map_or(Ok(()), sync_dir),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Rewrites every file of the source `tool` without the records `keep` refuses, and returns
    /// how many records went. A file is replaced in one step (a new file, then a rename), so a
    /// crash leaves the old file or the new one; a file left with no record is removed. A file
    /// that loses no record is not touched, and a line that is no record goes with the file's
    /// next rewrite.
    ///
    /// # Errors
    /// Fails when a file cannot be read, replaced or removed.
    pub fn retain_records(
        &mut self,
        tool: &str,
        keep: impl Fn(&Record) -> bool,
    ) -> io::Result<usize> {
        let dir = self.source_dir(tool);
        let mut removed = 0;
        for path in jsonl_files(&dir)? {
            let bytes = fs::read(&path)?;
            let text = String::from_utf8_lossy(&bytes);
            let mut kept = String::new();
            let mut dropped = 0;
            for line in text.lines() {
                match serde_json::from_str::<Record>(line) {
                    Ok(record) if keep(&record) => {
                        kept.push_str(line);
                        kept.push('\n');
                    }
                    Ok(_) => dropped += 1,
                    Err(_) => {}
                }
            }
            if dropped == 0 {
                continue;
            }
            self.unsynced.remove(&path);
            replace_file(&path, &kept)?;
            sync_dir(&dir)?;
            removed += dropped;
        }
        Ok(removed)
    }

    /// Replaces the records of one session with `records`, in one step (a new file, then a
    /// rename); a session left with no record has no file. What this sink remembers of the old
    /// file is forgotten.
    ///
    /// # Errors
    /// Fails when the file cannot be replaced or removed.
    pub fn replace_session(
        &mut self,
        tool: &str,
        session: &str,
        records: &[Record],
    ) -> io::Result<()> {
        let path = self.session_path(tool, session);
        self.sessions.remove(&path);
        self.unsynced.remove(&path);
        let mut lines = String::new();
        for record in records {
            lines.push_str(&serde_json::to_string(record)?);
            lines.push('\n');
        }
        match replace_file(&path, &lines) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && lines.is_empty() => return Ok(()),
            replaced => replaced?,
        }
        sync_dir(&self.source_dir(tool))
    }

    /// Removes the record files of the sources `tools` name, and the saved progress of the
    /// readers. A source that is not named is left alone, so each store clears only its own.
    /// Only files under the data directory of the agent are touched; the session files of the
    /// tools are never opened here. What this sink remembers is not forgotten: it is a sink of
    /// its own, made for this, and the follower forgets what it holds (see `Sink::forget`).
    ///
    /// # Errors
    /// Fails when a directory or a file cannot be removed.
    pub fn delete_collected(&mut self, tools: &[String]) -> io::Result<()> {
        for tool in tools {
            self.delete_source(tool)?;
        }
        for name in [PROGRESS_FILE.to_owned(), format!("{PROGRESS_FILE}.tmp")] {
            match fs::remove_file(self.dir.join(name)) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        match sync_dir(&self.dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Makes the records appended to one session durable, without saving the progress of the
    /// readers: a chat must never call `save_progress`.
    ///
    /// # Errors
    /// Fails when the file cannot be synced.
    pub fn flush_session(&mut self, tool: &str, session: &str) -> io::Result<()> {
        let path = self.session_path(tool, session);
        if self.unsynced.contains(&path) {
            self.sync_file(&path)?;
            self.unsynced.remove(&path);
        }
        Ok(())
    }
}

/// FNV-1a: fixed by definition, unlike the standard hasher, so names and keys stay stable.
pub(crate) fn fnv(parts: &[&str]) -> u64 {
    parts
        .iter()
        .flat_map(|p| p.bytes().chain(std::iter::once(0)))
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// A name that can only be a file name: short ids of lower-case letters, digits, `_` and `-`
/// as they are, anything else as a hash, so an id can never leave the directory. Upper case
/// is hashed too (ids differing only by case must not share a file on a case-insensitive
/// disk), and so is anything that looks like a hashed name, so a hash is never impersonated.
fn file_name(id: &str) -> String {
    let plain = !id.is_empty()
        && id.len() <= MAX_PLAIN_NAME
        && !id.starts_with(HASH_PREFIX)
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if plain {
        return id.to_owned();
    }
    format!("{HASH_PREFIX}{:016x}", fnv(&[id]))
}

/// The identity of a stored turn, for dropping a replayed one.
pub(crate) fn turn_key(t: &Turn) -> u64 {
    let role = match t.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    fnv(&[&t.time, role, &t.text])
}

/// The identity of a stored tool record: its time, its kind and its call id.
fn tool_key(record: &Record, call_id: &str) -> u64 {
    let kind = match record {
        Record::ToolCall(_) => "toolcall",
        _ => "toolresult",
    };
    fnv(&[record.time(), kind, call_id])
}

/// The `.jsonl` files of a directory; none when the directory is not there.
pub(crate) fn jsonl_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "jsonl") {
            files.push(path);
        }
    }
    Ok(files)
}

/// The records of a file; a line that does not parse (a torn last line) is skipped.
pub(crate) fn read_records(path: &Path) -> io::Result<Vec<Record>> {
    Ok(merge_marks(read_lines::<Record>(path)?.into_iter()))
}

/// The lines of a file that read as `T`, in order. A line that does not (a torn one) is skipped
/// and so is a byte that is no text, without hiding the other lines; a missing file has none.
pub(crate) fn read_lines<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Vec<T>> {
    let mut bytes = Vec::new();
    match File::open(path) {
        Ok(mut f) => {
            f.read_to_end(&mut bytes)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|l| serde_json::from_str::<T>(l).ok())
        .collect())
}

/// The records with the marks of one minute as one mark: the first, with the tool names of
/// the others added after its own.
fn merge_marks(records: impl Iterator<Item = Record>) -> Vec<Record> {
    let mut merged: Vec<Record> = Vec::new();
    let mut first: HashMap<String, usize> = HashMap::new();
    for record in records {
        if let Record::Mark(m) = &record {
            if let Some(&at) = first.get(minute_of(&m.time)) {
                if let Record::Mark(kept) = &mut merged[at] {
                    for tool in &m.tools {
                        if !kept.tools.contains(tool) {
                            kept.tools.push(tool.clone());
                        }
                    }
                }
                continue;
            }
            first.insert(minute_of(&m.time).to_owned(), merged.len());
        }
        merged.push(record);
    }
    merged
}

/// Makes the entries above `path` durable, up to `data_dir`, the data directory last.
pub(crate) fn sync_chain(path: &Path, data_dir: &Path) -> io::Result<()> {
    for dir in path.ancestors().skip(1) {
        sync_dir(dir)?;
        if dir == data_dir {
            break;
        }
    }
    Ok(())
}

/// Adds `line` (it ends with its own newline) to the file at `path` and makes it durable, for the
/// stores that sync every line. The folders from `data_dir` down to `dir` are made as user-only,
/// and made durable with the file when either of them is new. A torn last line (a crash in the
/// middle of a write) is left as it is: the readers skip it, and `line` starts on a line of its
/// own. Returns the offset at which `line` starts.
#[cfg(unix)]
pub(crate) fn append_line(
    data_dir: &Path,
    dir: &Path,
    path: &Path,
    line: &[u8],
) -> io::Result<u64> {
    let new_dir = !dir.exists();
    private_dirs(data_dir, dir)?;
    let mut file = private_options()
        .read(true)
        .append(true)
        .create(true)
        .open(path)?;
    let len = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(line.len() + 1);
    if !ends_cleanly(&mut file)? {
        bytes.push(b'\n');
    }
    let offset = len + bytes.len() as u64;
    bytes.extend_from_slice(line);
    file.write_all(&bytes)?;
    file.sync_data()?;
    if new_dir || len == 0 {
        sync_chain(path, data_dir)?;
    }
    Ok(offset)
}

/// Whether a file is empty or ends with a newline.
pub(crate) fn ends_cleanly(file: &mut File) -> io::Result<bool> {
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(true);
    }
    file.seek(SeekFrom::Start(len - 1))?;
    let mut last = [0_u8; 1];
    file.read_exact(&mut last)?;
    Ok(last[0] == b'\n')
}

/// Options for a file only the user can read: what the tools said is copied here. The mode
/// only counts for a file that is created.
pub(crate) fn private_options() -> OpenOptions {
    #[cfg(unix)]
    {
        let mut options = OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
    }
    #[cfg(not(unix))]
    OpenOptions::new()
}

/// Creates `dir` and every directory from `data_dir` down to it as user-only.
pub(crate) fn private_dirs(data_dir: &Path, dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let mut chain: Vec<&Path> = dir
            .ancestors()
            .take_while(|d| d.starts_with(data_dir))
            .collect();
        chain.reverse();
        for d in chain {
            crate::ipc::create_private_dir(d)?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = data_dir;
        fs::create_dir_all(dir)
    }
}

/// Makes a created or renamed entry of a directory durable. Windows cannot open a directory
/// for this and keeps such entries durable on its own.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(dir)?.sync_all()
    } else {
        Ok(())
    }
}

impl FileSink {
    /// Reads what a session file holds, once in a run, so that a replay is told from a new record.
    /// A window text is not read: the file of a day of them is large and nothing replays one.
    fn load(&mut self, path: &Path) -> io::Result<()> {
        if !self.sessions.contains_key(path) {
            let mut known = SessionFile {
                marked: HashMap::new(),
                turns: HashSet::new(),
                prompts: Prompts::default(),
            };
            for r in read_records(path)? {
                known.note(&r);
            }
            self.sessions.insert(path.to_owned(), known);
        }
        Ok(())
    }

    /// Stores `record` for the first time and makes nobody the wiser: the record as written, or
    /// `None` when the session holds it already. [`Sink::append`] adds the tellings.
    fn write(&mut self, record: &Record) -> io::Result<Option<Record>> {
        let path = self.session_path(record.tool(), record.session());
        if !matches!(record, Record::ScreenText(_)) {
            self.load(&path)?;
        }
        // A replay after a crash (the offset was saved before the last records) re-sends
        // what is stored already: drop it, so nothing is stored twice.
        if self.sessions.get(&path).is_some_and(|k| k.has(record)) {
            return Ok(None);
        }
        // A mark in a minute that has one is stored as the names it adds; reading merges it
        // into the first.
        let record = &self
            .sessions
            .get(&path)
            .map_or_else(|| record.clone(), |known| known.without_known_tools(record));
        if let Some(parent) = path.parent() {
            private_dirs(&self.dir, parent)?;
        }
        let mut file = private_options()
            .create(true)
            .append(true)
            .read(true)
            .open(&path)?;
        let mut line = String::new();
        // A crash can leave a half line; start on a fresh line so it stays the only damage.
        if !ends_cleanly(&mut file)? {
            line.push('\n');
        }
        line.push_str(&serde_json::to_string(record).map_err(io::Error::other)?);
        line.push('\n');
        // One write for the line and its newline, so lines of one file never interleave.
        file.write_all(line.as_bytes())?;
        self.unsynced.insert(path.clone());
        if let Some(known) = self.sessions.get_mut(&path) {
            known.note(record);
        }
        Ok(Some(record.clone()))
    }

    /// Whether a person, or an author the log does not name, has typed in the session of `turn`
    /// as far as this sink knows. A session it knows nothing of has not been typed in.
    fn is_typed(&self, turn: &Turn) -> bool {
        self.sessions
            .get(&self.session_path(&turn.tool, &turn.session))
            .is_some_and(|known| known.prompts.typed())
    }

    /// The prompts of scripts stored in a session before the first prompt of a person, when
    /// `record` is that prompt and someone listens: they were not told, and are told with it. It
    /// reads before anything is written, so that a failure leaves nothing half done to replay.
    fn held_back_by(&mut self, record: &Record) -> io::Result<Vec<Turn>> {
        let Record::Turn(turn) = record else {
            return Ok(Vec::new());
        };
        if self.observer.is_none() || turn.role != Role::User || turn.author == Author::Unattended {
            return Ok(Vec::new());
        }
        let path = self.session_path(&turn.tool, &turn.session);
        self.load(&path)?;
        if self.is_typed(turn) {
            return Ok(Vec::new());
        }
        Ok(read_records(&path)?
            .into_iter()
            .filter_map(|r| match r {
                Record::Turn(t) if t.role == Role::User && t.author == Author::Unattended => {
                    Some(t)
                }
                _ => None,
            })
            .collect())
    }

    /// Stores `record` as [`Sink::append`] does, but tells neither the observer nor the recorder:
    /// for a record that is a copy of one they were told of already (the earlier part of a
    /// conversation that was forked). `false` when the session holds it already.
    ///
    /// # Errors
    /// Fails when the record cannot be written.
    pub fn copy(&mut self, record: &Record) -> io::Result<bool> {
        Ok(self.write(record)?.is_some())
    }
}

impl Sink for FileSink {
    fn append(&mut self, record: &Record) -> io::Result<bool> {
        let held_back = self.held_back_by(record)?;
        let Some(record) = self.write(record)? else {
            return Ok(false);
        };
        if let Some(recorder) = &self.recorder {
            recorder(&record);
        }
        if let (Record::Turn(turn), Some(observer)) = (&record, &self.observer)
            && turn.role == Role::User
        {
            if turn.author == Author::Unattended {
                if self.is_typed(turn) {
                    observer(turn);
                }
            } else {
                for earlier in &held_back {
                    observer(earlier);
                }
                observer(turn);
            }
        }
        Ok(true)
    }

    fn turns_before(
        &self,
        tool: &str,
        session: &str,
        before: &str,
        limit: usize,
    ) -> io::Result<Vec<Turn>> {
        let mut turns: Vec<Turn> = read_records(&self.session_path(tool, session))?
            .into_iter()
            .filter_map(|r| match r {
                Record::Turn(t) if compare_times(&t.time, before).is_lt() => Some(t),
                _ => None,
            })
            .collect();
        let excess = turns.len().saturating_sub(limit);
        turns.drain(..excess);
        Ok(turns)
    }

    fn save_progress(&mut self, progress: &Progress) -> io::Result<()> {
        // The offset may only move past records that are on the disk.
        for path in &self.unsynced {
            self.sync_file(path)?;
        }
        self.unsynced.clear();
        private_dirs(&self.dir, &self.dir)?;
        let tmp = self.dir.join(format!("{PROGRESS_FILE}.tmp"));
        let mut file = private_options()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec(progress).map_err(io::Error::other)?)?;
        file.sync_all()?;
        fs::rename(&tmp, self.dir.join(PROGRESS_FILE))?;
        sync_dir(&self.dir)
    }

    fn load_progress(&self) -> io::Result<Progress> {
        match fs::read(self.dir.join(PROGRESS_FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Progress::default()),
            Err(e) => Err(e),
        }
    }

    fn forget(&mut self) {
        self.sessions.clear();
        self.unsynced.clear();
    }
}

#[cfg(test)]
mod tests {
    use connectors::{Author, Mark, Role, ToolCall, ToolResult};

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("records-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn turn(tool: &str, session: &str, time: &str, text: &str) -> Record {
        Record::Turn(Turn {
            tool: tool.into(),
            session: session.into(),
            time: time.into(),
            folder: "/work".into(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: text.into(),
            tools: Vec::new(),
        })
    }

    fn reply(tool: &str, session: &str, time: &str, text: &str) -> Record {
        let Record::Turn(user) = turn(tool, session, time, text) else {
            unreachable!()
        };
        Record::Turn(Turn {
            role: Role::Assistant,
            author: Author::Unknown,
            ..user
        })
    }

    fn mark(tool: &str, session: &str, time: &str) -> Record {
        Record::Mark(Mark {
            tool: tool.into(),
            session: session.into(),
            time: time.into(),
            folder: "/work".into(),
            branch: "main".into(),
            tools: Vec::new(),
        })
    }

    fn window_text(time: &str) -> Record {
        Record::ScreenText(connectors::ScreenText {
            bundle_id: String::new(),
            time: time.into(),
            application: "Safari".into(),
            title: "Issue 7".into(),
            address: None,
            private: false,
            text: "what the window showed".into(),
        })
    }

    fn texts(turns: &[Turn]) -> Vec<&str> {
        turns.iter().map(|t| t.text.as_str()).collect()
    }

    #[test]
    fn writing_a_window_text_does_not_read_the_file_of_its_day() {
        let dir = temp("window-text-not-read");
        FileSink::new(&dir)
            .append(&window_text("2026-12-03T10:00:00Z"))
            .unwrap();

        // A sink that starts later finds the day's file there and keeps nothing of it.
        let mut sink = FileSink::new(&dir);
        sink.append(&window_text("2026-12-03T10:00:30Z")).unwrap();
        assert!(sink.sessions.is_empty());
        let day = sink
            .read_session(connectors::SCREEN_TEXT, "2026-12-03")
            .unwrap();
        assert_eq!(day.len(), 2);

        // A turn's file is read, to find what a replay would store twice.
        sink.append(&turn("claude-code", "s", "2026-12-03T10:00:00Z", "q"))
            .unwrap();
        assert_eq!(sink.sessions.len(), 1);
    }

    #[test]
    fn appends_and_reads_back_in_order() {
        let mut sink = FileSink::new(&temp("order"));
        for (i, t) in ["10:00:01", "10:00:02", "10:00:03", "10:00:04"]
            .iter()
            .enumerate()
        {
            let time = format!("2026-11-11T{t}Z");
            sink.append(&turn("claude", "s1", &time, &i.to_string()))
                .unwrap();
        }
        let all = sink
            .turns_before("claude", "s1", "2026-11-11T11:00:00Z", 10)
            .unwrap();
        assert_eq!(texts(&all), ["0", "1", "2", "3"]);
        let before = sink
            .turns_before("claude", "s1", "2026-11-11T10:00:03Z", 10)
            .unwrap();
        assert_eq!(texts(&before), ["0", "1"]);
        let limited = sink
            .turns_before("claude", "s1", "2026-11-11T11:00:00Z", 2)
            .unwrap();
        assert_eq!(texts(&limited), ["2", "3"]);
    }

    #[test]
    fn sessions_and_tools_do_not_mix() {
        let mut sink = FileSink::new(&temp("mix"));
        let t = "2026-11-11T10:00:00Z";
        sink.append(&turn("claude", "s1", t, "a")).unwrap();
        sink.append(&turn("claude", "s2", t, "b")).unwrap();
        sink.append(&turn("codex", "s1", t, "c")).unwrap();
        let end = "2026-11-12T00:00:00Z";
        assert_eq!(
            texts(&sink.turns_before("claude", "s1", end, 9).unwrap()),
            ["a"]
        );
        assert_eq!(
            texts(&sink.turns_before("claude", "s2", end, 9).unwrap()),
            ["b"]
        );
        assert_eq!(
            texts(&sink.turns_before("codex", "s1", end, 9).unwrap()),
            ["c"]
        );
        assert!(sink.turns_before("codex", "s2", end, 9).unwrap().is_empty());
    }

    fn mark_with(session: &str, time: &str, tools: &[&str]) -> Record {
        let Record::Mark(m) = mark("claude", session, time) else {
            unreachable!()
        };
        Record::Mark(Mark {
            tools: tools.iter().map(|t| (*t).to_owned()).collect(),
            ..m
        })
    }

    fn marks_of(sink: &FileSink, session: &str) -> Vec<(String, Vec<String>)> {
        sink.read_session("claude", session)
            .unwrap()
            .into_iter()
            .filter_map(|r| match r {
                Record::Mark(m) => Some((m.time, m.tools)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn two_marks_of_a_minute_end_as_one_mark_with_both_names() {
        let dir = temp("mark-tools");
        let mut sink = FileSink::new(&dir);
        let first = mark_with("s1", "2026-11-11T10:00:05Z", &["Read"]);
        assert!(sink.append(&first).unwrap());
        assert!(
            sink.append(&mark_with(
                "s1",
                "2026-11-11T10:00:20Z",
                &["Read", "bash:gh"]
            ))
            .unwrap()
        );
        assert!(
            sink.append(&mark_with("s1", "2026-11-11T10:00:40Z", &["bash:glab"]))
                .unwrap()
        );
        assert!(
            sink.append(&mark_with("s1", "2026-11-11T10:01:00Z", &["Grep"]))
                .unwrap()
        );
        // The second and third mark are stored as only the names they add.
        let raw = fs::read_to_string(dir.join("records/claude/s1.jsonl")).unwrap();
        let ends: Vec<&str> = raw
            .lines()
            .map(|l| l.rsplit(r#""tools":"#).next().unwrap_or(l))
            .collect();
        assert_eq!(
            ends,
            [
                r#"["Read"]}"#,
                r#"["bash:gh"]}"#,
                r#"["bash:glab"]}"#,
                r#"["Grep"]}"#
            ]
        );
        let expected = vec![
            (
                "2026-11-11T10:00:05Z".to_owned(),
                vec![
                    "Read".to_owned(),
                    "bash:gh".to_owned(),
                    "bash:glab".to_owned(),
                ],
            ),
            ("2026-11-11T10:01:00Z".to_owned(), vec!["Grep".to_owned()]),
        ];
        assert_eq!(marks_of(&sink, "s1"), expected);
        // A restart reads the same marks, and a replay of the names adds nothing.
        let mut reopened = FileSink::new(&dir);
        assert_eq!(marks_of(&reopened, "s1"), expected);
        assert!(!reopened.append(&first).unwrap());
        assert!(
            !reopened
                .append(&mark_with(
                    "s1",
                    "2026-11-11T10:00:50Z",
                    &["bash:gh", "Read"]
                ))
                .unwrap()
        );
        assert!(
            !reopened
                .append(&mark_with("s1", "2026-11-11T10:00:51Z", &[]))
                .unwrap()
        );
        assert_eq!(marks_of(&reopened, "s1"), expected);
    }

    #[test]
    fn a_mark_stored_without_the_field_keeps_its_identity_and_takes_names_later() {
        let dir = temp("mark-old");
        let path = dir.join("records/claude/s1.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = r#"{"kind":"mark","tool":"claude","session":"s1","time":"2026-11-11T10:00:05Z","folder":"/work","branch":"main"}"#;
        fs::write(&path, format!("{old}\n")).unwrap();
        let mut sink = FileSink::new(&dir);
        assert!(
            !sink
                .append(&mark("claude", "s1", "2026-11-11T10:00:30Z"))
                .unwrap()
        );
        assert_eq!(
            marks_of(&sink, "s1"),
            [("2026-11-11T10:00:05Z".to_owned(), Vec::new())]
        );
        assert!(
            sink.append(&mark_with("s1", "2026-11-11T10:00:30Z", &["Read"]))
                .unwrap()
        );
        assert_eq!(
            marks_of(&sink, "s1"),
            [("2026-11-11T10:00:05Z".to_owned(), vec!["Read".to_owned()])]
        );
        let stored = fs::read_to_string(&path).unwrap();
        assert!(stored.lines().next().unwrap() == old && !stored.contains(r#""tools":[]"#));
    }

    #[test]
    fn second_mark_of_a_minute_is_dropped_even_after_reopen() {
        let dir = temp("marks");
        let mut sink = FileSink::new(&dir);
        sink.append(&mark("claude", "s1", "2026-11-11T10:00:05Z"))
            .unwrap();
        sink.append(&mark("claude", "s1", "2026-11-11T10:00:50Z"))
            .unwrap();
        sink.append(&mark("claude", "s1", "2026-11-11T10:01:00Z"))
            .unwrap();
        sink.append(&mark("claude", "s2", "2026-11-11T10:00:50Z"))
            .unwrap();
        let mut reopened = FileSink::new(&dir);
        reopened
            .append(&mark("claude", "s1", "2026-11-11T10:01:30Z"))
            .unwrap();
        let count = |s: &str| {
            let path = dir.join("records/claude").join(format!("{s}.jsonl"));
            fs::read_to_string(path).unwrap().lines().count()
        };
        assert_eq!(count("s1"), 2);
        assert_eq!(count("s2"), 1);
    }

    #[test]
    fn progress_is_saved_atomically_and_survives_reopen() {
        let dir = temp("progress");
        let mut sink = FileSink::new(&dir);
        assert_eq!(sink.load_progress().unwrap(), Progress::default());
        let mut progress = Progress::default();
        progress.files.insert(
            "/logs/a.jsonl".into(),
            FileProgress {
                offset: 42,
                state: FileState {
                    session: "s1".into(),
                    folder: "/work".into(),
                    branch: "main".into(),
                    author: Author::Person,
                },
            },
        );
        sink.save_progress(&progress).unwrap();
        // The temporary file is gone: it was renamed over the real one.
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, [PROGRESS_FILE]);
        assert_eq!(FileSink::new(&dir).load_progress().unwrap(), progress);
        progress.files.clear();
        sink.save_progress(&progress).unwrap();
        assert_eq!(FileSink::new(&dir).load_progress().unwrap(), progress);
    }

    #[test]
    fn torn_last_line_is_read_without_error_and_not_glued() {
        let dir = temp("torn");
        let mut sink = FileSink::new(&dir);
        sink.append(&turn("claude", "s1", "2026-11-11T10:00:00Z", "a"))
            .unwrap();
        let path = dir.join("records/claude/s1.jsonl");
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(br#"{"kind":"turn","tool":"cla"#).unwrap();
        let end = "2026-11-12T00:00:00Z";
        assert_eq!(
            texts(&sink.turns_before("claude", "s1", end, 9).unwrap()),
            ["a"]
        );
        let mut reopened = FileSink::new(&dir);
        reopened
            .append(&turn("claude", "s1", "2026-11-11T10:00:01Z", "b"))
            .unwrap();
        assert_eq!(
            texts(&reopened.turns_before("claude", "s1", end, 9).unwrap()),
            ["a", "b"]
        );
    }

    #[test]
    fn replaying_a_batch_stores_nothing_twice() {
        let dir = temp("replay");
        let mut sink = FileSink::new(&dir);
        let batch = [
            mark("claude", "s1", "2026-11-11T10:01:05Z"),
            turn("claude", "s1", "2026-11-11T10:01:06Z", "a"),
            mark("claude", "s1", "2026-11-11T10:02:05Z"),
            turn("claude", "s1", "2026-11-11T10:02:06Z", "b"),
        ];
        for r in &batch {
            sink.append(r).unwrap();
        }
        // A crash before the offset was saved: a new run reads the same lines again.
        let mut again = FileSink::new(&dir);
        for r in &batch {
            again.append(r).unwrap();
        }
        let path = dir.join("records/claude/s1.jsonl");
        assert_eq!(fs::read_to_string(path).unwrap().lines().count(), 4);
        let end = "2026-11-12T00:00:00Z";
        assert_eq!(
            texts(&again.turns_before("claude", "s1", end, 9).unwrap()),
            ["a", "b"]
        );
    }

    #[test]
    fn a_stored_person_turn_reads_back_and_a_replay_with_another_author_is_dropped() {
        let dir = temp("author");
        let mut sink = FileSink::new(&dir);
        let first = turn("claude", "s1", "2026-11-11T10:01:06Z", "a");
        sink.append(&first).unwrap();
        let path = dir.join("records/claude/s1.jsonl");
        let stored = fs::read_to_string(&path).unwrap();
        assert!(stored.contains(r#""author":"person""#));
        assert_eq!(
            serde_json::from_str::<Record>(stored.trim()).unwrap(),
            first
        );
        // The same turn read again, now without a mark of its author, is the same turn.
        let Record::Turn(t) = first else {
            unreachable!()
        };
        let again = Record::Turn(Turn {
            author: Author::Unknown,
            ..t
        });
        FileSink::new(&dir).append(&again).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap().lines().count(), 1);
    }

    #[test]
    fn saving_progress_makes_new_records_durable_first() {
        let dir = temp("sync");
        let mut sink = FileSink::new(&dir);
        sink.append(&turn("claude", "s1", "2026-11-11T10:00:00Z", "a"))
            .unwrap();
        assert_eq!(sink.unsynced.len(), 1);
        sink.save_progress(&Progress::default()).unwrap();
        assert!(sink.unsynced.is_empty());
    }

    #[test]
    fn names_are_plain_or_a_hash_that_no_id_can_imitate() {
        assert_eq!(file_name("abc-def_09"), "abc-def_09");
        let hashed = file_name("a/b");
        assert!(hashed.starts_with("h-") && hashed.len() == 18);
        // An id that already looks like a hashed name is hashed itself.
        assert_ne!(file_name(&hashed), hashed);
        // Ids that differ only by case do not share a file.
        assert_ne!(file_name("Abc"), file_name("abc"));
        for bad in ["../../etc/passwd", "a/b", "", "a.b", "..", &"x".repeat(200)] {
            let name = file_name(bad);
            assert!(name.starts_with("h-") && name.len() == 18, "{name}");
        }
        assert_eq!(file_name("a/b"), file_name("a/b"));
        assert_ne!(file_name("a/b"), file_name("a/c"));
    }

    #[test]
    fn session_ids_cannot_leave_the_directory() {
        let dir = temp("escape");
        let mut sink = FileSink::new(&dir);
        let id = "../../x";
        sink.append(&turn("claude", id, "2026-11-11T10:00:00Z", "a"))
            .unwrap();
        // From `records/claude/` the id would have landed here.
        assert!(!dir.join("x.jsonl").exists());
        let files: Vec<_> = fs::read_dir(dir.join("records/claude"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(files, [format!("{}.jsonl", file_name(id))]);
        assert!(files[0].starts_with("h-"));
        let found = sink
            .turns_before("claude", id, "2026-11-12T00:00:00Z", 9)
            .unwrap();
        assert_eq!(found.len(), 1);
    }

    fn call(session: &str, time: &str, id: &str, arguments: &str) -> Record {
        Record::ToolCall(ToolCall {
            tool: "chat".into(),
            session: session.into(),
            time: time.into(),
            call_id: id.into(),
            name: "search".into(),
            arguments: arguments.into(),
        })
    }

    fn result(session: &str, time: &str, id: &str, text: &str) -> Record {
        Record::ToolResult(ToolResult {
            tool: "chat".into(),
            session: session.into(),
            time: time.into(),
            call_id: id.into(),
            text: text.into(),
        })
    }

    #[test]
    fn sessions_list_newest_first_with_the_first_user_text() {
        let mut sink = FileSink::new(&temp("list"));
        sink.append(&reply(
            "chat",
            "old",
            "2026-11-11T09:59:59.000Z",
            "greeting",
        ))
        .unwrap();
        sink.append(&turn(
            "chat",
            "old",
            "2026-11-11T10:00:00.000Z",
            "first old",
        ))
        .unwrap();
        sink.append(&turn("chat", "old", "2026-11-11T10:00:01.000Z", "second"))
            .unwrap();
        sink.append(&turn(
            "chat",
            "new",
            "2026-11-12T09:00:00.000Z",
            "first new",
        ))
        .unwrap();
        sink.append(&result("new", "2026-11-12T09:00:00.500Z", "c1", "r"))
            .unwrap();
        sink.append(&turn("claude", "other", "2026-11-13T09:00:00Z", "x"))
            .unwrap();
        let listed = sink.list_sessions("chat").unwrap();
        assert_eq!(
            listed,
            [
                SessionInfo {
                    session: "new".into(),
                    last_time: "2026-11-12T09:00:00.500Z".into(),
                    first_user_text: "first new".into(),
                    deleted_at: None,
                },
                SessionInfo {
                    session: "old".into(),
                    last_time: "2026-11-11T10:00:01.000Z".into(),
                    first_user_text: "first old".into(),
                    deleted_at: None,
                },
            ]
        );
        assert!(sink.list_sessions("nothing").unwrap().is_empty());
    }

    #[test]
    fn a_session_with_an_odd_id_is_listed_with_its_real_id() {
        let mut sink = FileSink::new(&temp("odd-id"));
        let id = "Chat/2026 ../x";
        sink.append(&turn("chat", id, "2026-11-11T10:00:00Z", "hi"))
            .unwrap();
        let listed = sink.list_sessions("chat").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].session, id);
        assert_eq!(sink.read_session("chat", id).unwrap().len(), 1);
    }

    #[test]
    fn reading_a_session_returns_every_kind_in_order_and_skips_a_torn_line() {
        let dir = temp("read");
        let mut sink = FileSink::new(&dir);
        let records = [
            turn("chat", "s1", "2026-11-11T10:00:00.000Z", "q"),
            call(
                "s1",
                "2026-11-11T10:00:00.001Z",
                "c1",
                r#"{ "b": 1,  "a": 2 }"#,
            ),
            result("s1", "2026-11-11T10:00:00.002Z", "c1", "found"),
            mark("chat", "s1", "2026-11-11T10:00:00.003Z"),
        ];
        for r in &records {
            sink.append(r).unwrap();
        }
        let path = dir.join("records/chat/s1.jsonl");
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(br#"{"kind":"toolcall","tool":"ch"#).unwrap();
        let read = sink.read_session("chat", "s1").unwrap();
        assert_eq!(read, records);
        match &read[1] {
            Record::ToolCall(c) => assert_eq!(c.arguments, r#"{ "b": 1,  "a": 2 }"#),
            other => panic!("{other:?}"),
        }
        assert!(sink.read_session("chat", "none").unwrap().is_empty());
    }

    #[test]
    fn turns_before_skips_the_tool_records() {
        let mut sink = FileSink::new(&temp("context"));
        sink.append(&turn("chat", "s1", "2026-11-11T10:00:00.000Z", "a"))
            .unwrap();
        sink.append(&call("s1", "2026-11-11T10:00:00.001Z", "c1", "{}"))
            .unwrap();
        sink.append(&result("s1", "2026-11-11T10:00:00.002Z", "c1", "r"))
            .unwrap();
        sink.append(&turn("chat", "s1", "2026-11-11T10:00:00.003Z", "b"))
            .unwrap();
        let turns = sink
            .turns_before("chat", "s1", "2026-11-12T00:00:00Z", 9)
            .unwrap();
        assert_eq!(texts(&turns), ["a", "b"]);
    }

    #[test]
    fn deleting_a_source_leaves_other_sources_and_the_progress() {
        let dir = temp("delete-source");
        let mut sink = FileSink::new(&dir);
        let first = turn("chat", "s1", "2026-11-11T10:00:00Z", "a");
        sink.append(&first).unwrap();
        sink.append(&turn("claude", "s1", "2026-11-11T10:00:00Z", "b"))
            .unwrap();
        let mut progress = Progress::default();
        progress
            .files
            .insert("/logs/a".into(), FileProgress::default());
        sink.save_progress(&progress).unwrap();
        let saved = fs::read(dir.join(PROGRESS_FILE)).unwrap();
        // A write that is not synced yet when the source goes.
        sink.append(&turn("chat", "s2", "2026-11-11T10:00:01Z", "c"))
            .unwrap();
        sink.delete_source("chat").unwrap();
        assert!(!dir.join("records/chat").exists());
        assert!(sink.list_sessions("chat").unwrap().is_empty());
        assert_eq!(sink.read_session("claude", "s1").unwrap().len(), 1);
        // No file of the deleted source is waited for, and the progress is as it was.
        sink.save_progress(&progress).unwrap();
        assert_eq!(fs::read(dir.join(PROGRESS_FILE)).unwrap(), saved);
        // A source that is created again keeps its first records.
        assert!(sink.append(&first).unwrap());
        assert_eq!(sink.read_session("chat", "s1").unwrap(), [first]);
        sink.delete_source("never-there").unwrap();
    }

    #[test]
    fn ids_cannot_read_or_delete_outside_the_records_directory() {
        let dir = temp("traversal");
        let mut sink = FileSink::new(&dir);
        sink.append(&turn("chat", "s1", "2026-11-11T10:00:00Z", "a"))
            .unwrap();
        // Valid records where `../x` would land from `records/chat/` and from `records/`, and
        // in the data directory, which is what the source `..` would list.
        let planted = format!(
            "{}\n",
            serde_json::to_string(&turn("chat", "x", "2026-11-11T10:00:00Z", "outside")).unwrap()
        );
        let outside = [
            dir.join("records/x.jsonl"),
            dir.join("x.jsonl"),
            dir.join("records/chat/x.jsonl"),
        ];
        for path in &outside {
            fs::write(path, &planted).unwrap();
        }
        fs::create_dir_all(dir.join("x")).unwrap();
        fs::write(dir.join("x/y"), "keep").unwrap();
        assert!(sink.read_session("chat", "../x").unwrap().is_empty());
        assert!(sink.read_session("chat", "../../x").unwrap().is_empty());
        assert!(sink.list_sessions("..").unwrap().is_empty());
        assert!(sink.list_sessions("../x").unwrap().is_empty());
        sink.delete_source("../x").unwrap();
        sink.delete_source("..").unwrap();
        sink.delete_source("").unwrap();
        for path in &outside {
            assert_eq!(fs::read_to_string(path).unwrap(), planted, "{path:?}");
        }
        assert_eq!(fs::read(dir.join("x/y")).unwrap(), b"keep");
        assert_eq!(sink.read_session("chat", "s1").unwrap().len(), 1);
    }

    #[test]
    fn equal_messages_a_millisecond_apart_are_both_stored() {
        let dir = temp("millis");
        let mut sink = FileSink::new(&dir);
        assert!(
            sink.append(&turn("chat", "s1", "2026-11-11T10:00:00.001Z", "ok"))
                .unwrap()
        );
        assert!(
            sink.append(&turn("chat", "s1", "2026-11-11T10:00:00.002Z", "ok"))
                .unwrap()
        );
        // The same turn again is a replay.
        assert!(
            !sink
                .append(&turn("chat", "s1", "2026-11-11T10:00:00.002Z", "ok"))
                .unwrap()
        );
        // Tool records have their own identity: time, kind and call id.
        let time = "2026-11-11T10:00:00.003Z";
        assert!(sink.append(&call("s1", time, "c1", "{}")).unwrap());
        assert!(sink.append(&result("s1", time, "c1", "r")).unwrap());
        assert!(sink.append(&call("s1", time, "c2", "{}")).unwrap());
        assert!(!sink.append(&call("s1", time, "c1", "{}")).unwrap());
        let mut reopened = FileSink::new(&dir);
        assert!(!reopened.append(&result("s1", time, "c1", "r")).unwrap());
        assert_eq!(reopened.read_session("chat", "s1").unwrap().len(), 5);
    }

    /// `record` written by `author`.
    fn by(author: Author, record: Record) -> Record {
        let Record::Turn(turn) = record else {
            unreachable!()
        };
        Record::Turn(Turn { author, ..turn })
    }

    /// A sink that notes the text of every user turn its observer is told of.
    fn heard_by(sink: FileSink) -> (FileSink, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let note = std::sync::Arc::clone(&heard);
        let sink = sink.with_observer(std::sync::Arc::new(move |turn: &Turn| {
            note.lock().unwrap().push(turn.text.clone());
        }));
        (sink, heard)
    }

    #[test]
    fn a_scripts_prompt_is_told_only_once_a_person_typed_in_its_session_and_then_all_of_them() {
        let (mut sink, heard) = heard_by(FileSink::new(&temp("told")));
        let t = |n: u32| format!("2026-11-11T10:00:{n:02}Z");
        let script = |session: &str, n: u32, text: &str| {
            by(Author::Unattended, turn("claude", session, &t(n), text))
        };
        sink.append(&script("job", 1, "chore one")).unwrap();
        sink.append(&script("job", 2, "chore two")).unwrap();
        assert!(heard.lock().unwrap().is_empty());

        // The first prompt of a person in the session brings the scripts' prompts stored before
        // it, which are told just before it, and the ones that follow are the session's own.
        sink.append(&turn("claude", "job", &t(3), "typed")).unwrap();
        assert_eq!(*heard.lock().unwrap(), ["chore one", "chore two", "typed"]);
        sink.append(&script("job", 4, "chore three")).unwrap();
        // A second prompt of a person brings nothing twice.
        sink.append(&turn("claude", "job", &t(5), "typed again"))
            .unwrap();
        assert_eq!(
            *heard.lock().unwrap(),
            [
                "chore one",
                "chore two",
                "typed",
                "chore three",
                "typed again"
            ]
        );

        // Another session is not changed by it.
        heard.lock().unwrap().clear();
        sink.append(&script("other", 6, "other chore")).unwrap();
        // A prompt with no mark of an author is not a script's, and brings the scripts' prompts
        // before it as a person's does.
        sink.append(&script("old", 7, "old chore")).unwrap();
        sink.append(&by(
            Author::Unknown,
            turn("claude", "old", &t(8), "unmarked"),
        ))
        .unwrap();
        assert_eq!(*heard.lock().unwrap(), ["old chore", "unmarked"]);
        // The script's turns are stored all the same: a person may type in the session later.
        assert_eq!(sink.read_session("claude", "job").unwrap().len(), 5);
        assert_eq!(sink.read_session("claude", "other").unwrap().len(), 1);
    }

    #[test]
    fn a_session_nobody_typed_in_stays_untold_across_a_restart_and_a_person_brings_it_in() {
        let dir = temp("told-restart-scripts");
        let t = |n: u32| format!("2026-11-11T10:00:{n:02}Z");
        let script =
            |n: u32, text: &str| by(Author::Unattended, turn("claude", "job", &t(n), text));
        let mut first = FileSink::new(&dir);
        first.append(&script(1, "chore one")).unwrap();
        first.append(&script(2, "chore two")).unwrap();

        // The new sink reads the session's file the first time it writes to it: nobody typed in it.
        let (mut sink, heard) = heard_by(FileSink::new(&dir));
        sink.append(&script(3, "chore three")).unwrap();
        // A replay of what is stored tells nobody either.
        sink.append(&script(1, "chore one")).unwrap();
        assert!(heard.lock().unwrap().is_empty());

        // The prompts stored before the restart come with the first prompt of a person.
        sink.append(&turn("claude", "job", &t(4), "typed")).unwrap();
        assert_eq!(
            *heard.lock().unwrap(),
            ["chore one", "chore two", "chore three", "typed"]
        );
    }

    #[test]
    fn the_prompts_of_a_session_are_counted_again_after_a_restart() {
        let dir = temp("told-restart");
        let t = |n: u32| format!("2026-11-11T10:00:{n:02}Z");
        let script =
            |n: u32, text: &str| by(Author::Unattended, turn("claude", "job", &t(n), text));
        let mut first = FileSink::new(&dir);
        first.append(&script(1, "chore one")).unwrap();
        first
            .append(&turn("claude", "job", &t(2), "typed"))
            .unwrap();

        // The new sink reads the session's file the first time it writes to it.
        let (mut sink, heard) = heard_by(FileSink::new(&dir));
        sink.append(&script(3, "chore two")).unwrap();
        assert_eq!(*heard.lock().unwrap(), ["chore two"]);
        // A replay of what is stored tells nobody.
        sink.append(&script(1, "chore one")).unwrap();
        assert_eq!(*heard.lock().unwrap(), ["chore two"]);
    }

    #[test]
    fn user_turns_keep_a_session_a_person_typed_in_whole_and_leave_out_one_nobody_typed_in() {
        let mut sink = FileSink::new(&temp("user-turns"));
        let t = |n: u32| format!("2026-11-11T10:00:{n:02}Z");
        let script = |session: &str, n: u32, text: &str| {
            by(Author::Unattended, turn("claude", session, &t(n), text))
        };
        sink.append(&script("job", 1, "chore")).unwrap();
        sink.append(&reply("claude", "job", &t(2), "done")).unwrap();
        sink.append(&script("mixed", 3, "early chore")).unwrap();
        sink.append(&turn("claude", "mixed", &t(4), "typed"))
            .unwrap();
        sink.append(&script("mixed", 5, "late chore")).unwrap();
        sink.append(&by(
            Author::Unknown,
            turn("claude", "old", &t(6), "unmarked"),
        ))
        .unwrap();

        // A script's prompt from before the person's counts as the person's session does, as the
        // tellings of the sink count it: a restart and a backfill see what a live run saw.
        let turns = sink.user_turns("claude").unwrap();
        assert_eq!(
            texts(&turns),
            ["early chore", "typed", "late chore", "unmarked"]
        );
        // What an erasure reads has the prompts of the session nobody typed in as well.
        let every = sink.all_user_turns("claude").unwrap();
        assert_eq!(
            texts(&every),
            ["chore", "early chore", "typed", "late chore", "unmarked"]
        );
    }

    #[test]
    fn nobody_typed_in_a_session_of_scripts_and_replies_only() {
        let t = |n: u32| format!("2026-11-11T10:00:{n:02}Z");
        let script = by(Author::Unattended, turn("claude", "s", &t(1), "chore"));
        let reply = reply("claude", "s", &t(2), "done");
        let person = turn("claude", "s", &t(3), "typed");
        let unmarked = by(Author::Unknown, turn("claude", "s", &t(4), "unmarked"));
        assert!(nobody_typed(&[script.clone(), reply.clone()]));
        assert!(nobody_typed(&[mark("claude", "s", &t(0)), script.clone()]));
        assert!(!nobody_typed(&[script.clone(), person]));
        assert!(!nobody_typed(&[script, unmarked]));
        // A session with no prompt at all says nothing about who typed in it.
        assert!(!nobody_typed(&[reply]));
        assert!(!nobody_typed(&[]));
    }

    #[test]
    fn flushing_a_session_syncs_it_and_leaves_the_progress_alone() {
        let dir = temp("flush");
        let mut sink = FileSink::new(&dir);
        sink.append(&turn("chat", "s1", "2026-11-11T10:00:00Z", "a"))
            .unwrap();
        sink.append(&turn("chat", "s2", "2026-11-11T10:00:00Z", "b"))
            .unwrap();
        sink.flush_session("chat", "s1").unwrap();
        assert_eq!(sink.unsynced.len(), 1);
        assert!(!dir.join(PROGRESS_FILE).exists());
        sink.flush_session("chat", "unknown").unwrap();
    }
}
