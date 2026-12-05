//! The suggestions of the agent, kept in `suggestions.json` of its data directory.
//!
//! A suggestion holds a quote of what the person's records said, so the file stays on this
//! computer and `memory-erase` removes it (see the impl of [`OwnStore`] on [`Suggester`]).
//! Dismissed and closed suggestions stay in the file, so the same request seen again does not
//! come back.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::sync::lock;

const FILE: &str = "suggestions.json";
/// The extension a file that does not parse is renamed to.
const BROKEN: &str = "broken";
/// The most suggestions kept, whatever their state.
pub const MAX_SUGGESTIONS: usize = 500;
/// The most other places one suggestion remembers it was seen in.
pub const MAX_ALSO: usize = 5;

/// What a suggestion is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Someone asked the person for something.
    Request,
    /// The person said they would do it, and no later session did.
    Idea,
}

/// Where a suggestion stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Open,
    /// The person said no. It does not come back.
    Dismissed,
    /// It was done (by a run, by the person, or by a later session).
    Closed,
}

/// What can be done about a suggestion.
pub const DO_IT: &str = "do_it";
pub const CREATE_TASK: &str = "create_task";
pub const ADD_ITEM: &str = "add_item";
pub const DISMISS: &str = "dismiss";

/// The label the person sees for an option, or `None` for a name that is no option.
#[must_use]
pub fn label_of(id: &str) -> Option<&'static str> {
    Some(match id {
        DO_IT => "Do it",
        CREATE_TASK => "Create a task in the tracker",
        ADD_ITEM => "Add as my item",
        DISMISS => "Dismiss",
        _ => return None,
    })
}

/// One option of a suggestion, with one line of what it does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub does: String,
}

/// Another place the same request was seen in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub source: String,
    pub session: String,
    pub time: String,
}

/// A thing of the person's profile a suggestion is about, by its id there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The node's id in the profile (its fact id).
    pub id: String,
    /// The node's kind: `person`, `project`, `product`, `ticket` or `commitment`.
    pub kind: String,
    /// The node's name when it was linked.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub kind: Kind,
    /// Who asked; "you" for an idea.
    pub from: String,
    pub what: String,
    /// One line of what Construct would do.
    pub line: String,
    /// Where it was first seen: the source, the session and when, with a quote.
    pub source: String,
    pub session: String,
    pub time: String,
    pub quote: String,
    #[serde(default)]
    pub also: Vec<Seen>,
    pub choices: Vec<Choice>,
    /// The things of the profile it is about; each is a node that was in the profile when the
    /// suggestion was found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    #[serde(default)]
    pub state: State,
    /// The last run of an option on this suggestion, if one was started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
}

/// How a run of an option stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    Done,
    /// It failed or was stopped; `message` says which, in one line. The option can be chosen again.
    Failed,
}

/// A run of the person's coding agent for one option of a suggestion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The option that was chosen.
    pub option: String,
    /// The agent's source name, as the record store knows its sessions.
    pub tool: String,
    /// The agent's session; a reply resumes it.
    pub session: String,
    /// The folder the agent works in; a reply resumes the session there.
    pub folder: String,
    pub status: RunStatus,
    /// The agent's final message while `Done` (a reply replaces it); one line of why while `Failed`.
    pub message: String,
}

/// What [`Suggestions::begin_run`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Begin {
    Started,
    /// A run is going on this suggestion.
    Busy,
    /// No open suggestion has this id.
    Missing,
}

/// What [`Suggestions::put`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Put {
    Added,
    /// The suggestion was known already (in any state).
    Known,
    /// The person's data was erased since the pass began: nothing is kept.
    Erased,
    /// The file is full.
    Full,
}

#[derive(Default)]
struct Inner {
    list: Vec<Suggestion>,
    /// Counts the erasures, so a pass that began before one keeps nothing.
    epoch: u64,
}

/// The suggestions of this computer, kept in a file.
#[derive(Clone, Default)]
pub struct Suggestions {
    path: Option<PathBuf>,
    inner: Arc<Mutex<Inner>>,
}

impl Suggestions {
    /// The suggestions kept under `data_dir`; none when the file is not there or unreadable.
    #[must_use]
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE);
        let list = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // A file that does not parse is kept aside, not overwritten by the next write: it
                // holds the ids of the dismissed suggestions. `erase` removes it too.
                let _ = fs::rename(&path, path.with_extension(BROKEN));
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        // A run cannot outlive the process that went with it.
        let mut list: Vec<Suggestion> = list;
        for run in list.iter_mut().filter_map(|s| s.run.as_mut()) {
            if run.status == RunStatus::Running {
                run.status = RunStatus::Failed;
                "Interrupted".clone_into(&mut run.message);
            }
        }
        Self {
            path: Some(path),
            inner: Arc::new(Mutex::new(Inner { list, epoch: 0 })),
        }
    }

    /// All suggestions, any state, oldest first.
    #[must_use]
    pub fn all(&self) -> Vec<Suggestion> {
        lock(&self.inner).list.clone()
    }

    /// The open suggestions, newest first.
    #[must_use]
    pub fn open_ones(&self) -> Vec<Suggestion> {
        let mut open: Vec<Suggestion> = lock(&self.inner)
            .list
            .iter()
            .filter(|s| s.state == State::Open)
            .cloned()
            .collect();
        open.reverse();
        open
    }

    /// The number of erasures so far; a pass notes it before it asks.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        lock(&self.inner).epoch
    }

    /// Adds `suggestion` when none with its id is kept. `epoch` is what [`Self::epoch`] said when
    /// the pass began.
    ///
    /// # Errors
    /// When the file cannot be written; nothing is then changed.
    pub fn put(&self, epoch: u64, suggestion: Suggestion) -> io::Result<Put> {
        let mut inner = lock(&self.inner);
        if inner.epoch != epoch {
            return Ok(Put::Erased);
        }
        if inner.list.iter().any(|s| s.id == suggestion.id) {
            return Ok(Put::Known);
        }
        if inner.list.len() >= MAX_SUGGESTIONS {
            return Ok(Put::Full);
        }
        let mut next = inner.list.clone();
        next.push(suggestion);
        self.write(&next)?;
        inner.list = next;
        Ok(Put::Added)
    }

    /// Notes that the open suggestion `id` was seen again in another place.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn seen_again(&self, epoch: u64, id: &str, seen: Seen) -> io::Result<()> {
        self.change(epoch, id, |s| {
            let here = (&s.source, &s.session) == (&seen.source, &seen.session);
            let known = s
                .also
                .iter()
                .any(|a| (&a.source, &a.session) == (&seen.source, &seen.session));
            if s.state == State::Open && !here && !known && s.also.len() < MAX_ALSO {
                s.also.push(seen);
                true
            } else {
                false
            }
        })
        .map(|_| ())
    }

    /// Moves an open suggestion to `state`. A dismissed or closed one stays as it is.
    ///
    /// Returns the suggestion after the change, `None` when no open one has this id.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn settle(&self, id: &str, state: State) -> io::Result<Option<Suggestion>> {
        let epoch = self.epoch();
        let mut done = None;
        let changed = self.change(epoch, id, |s| {
            if s.state != State::Open {
                return false;
            }
            s.state = state;
            done = Some(s.clone());
            true
        })?;
        Ok(if changed { done } else { None })
    }

    /// Closes the open suggestion `id` as kept in the profile, with `commitment` added to its links
    /// when the profile shows one. Returns the suggestion after the change, `None` when no open
    /// one has this id.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn keep_item(&self, id: &str, commitment: Option<&Link>) -> io::Result<Option<Suggestion>> {
        let epoch = self.epoch();
        self.change(epoch, id, |s| {
            if s.state != State::Open {
                return false;
            }
            s.state = State::Closed;
            if let Some(link) = commitment
                && !s.links.iter().any(|l| l.id == link.id)
            {
                s.links.push(link.clone());
            }
            true
        })?;
        Ok(lock(&self.inner)
            .list
            .iter()
            .find(|s| s.id == id && s.state == State::Closed)
            .cloned())
    }

    /// Notes that a run of `option` begins on the open suggestion `id`. A suggestion with no run, or
    /// with a failed one, can start one; a running or finished one cannot (a finished one is
    /// replied to, see [`Self::resume_run`]).
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn begin_run(&self, id: &str, run: Run) -> io::Result<Begin> {
        let epoch = self.epoch();
        let mut busy = false;
        let changed = self.change(epoch, id, |s| {
            if s.state != State::Open {
                return false;
            }
            if s.run
                .as_ref()
                .is_some_and(|r| r.status != RunStatus::Failed)
            {
                busy = true;
                return false;
            }
            s.run = Some(run);
            true
        })?;
        Ok(if changed {
            Begin::Started
        } else if busy {
            Begin::Busy
        } else {
            Begin::Missing
        })
    }

    /// Notes that a reply goes to the finished run of the open suggestion `id`: it is running
    /// again. Returns that run, `None` when the suggestion has no finished run to reply to.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn resume_run(&self, id: &str, allowed: impl Fn(&Run) -> bool) -> io::Result<Option<Run>> {
        let epoch = self.epoch();
        let mut found = None;
        self.change(epoch, id, |s| {
            if s.state != State::Open {
                return false;
            }
            match s.run.as_mut() {
                Some(r) if r.status == RunStatus::Done && allowed(r) => {
                    r.status = RunStatus::Running;
                    found = Some(r.clone());
                    true
                }
                _ => false,
            }
        })?;
        Ok(found)
    }

    /// Ends the running run of `id` with `status` and `message`. The run ends in memory even when
    /// the file cannot be written, so the suggestion is never left `Running` for good; the write
    /// error is returned.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn end_run(&self, id: &str, status: RunStatus, message: &str) -> io::Result<()> {
        let epoch = self.epoch();
        self.change_with(epoch, id, true, |s| match s.run.as_mut() {
            Some(r) if r.status == RunStatus::Running => {
                r.status = status;
                message.clone_into(&mut r.message);
                true
            }
            _ => false,
        })
        .map(|_| ())
    }

    fn change(
        &self,
        epoch: u64,
        id: &str,
        edit: impl FnOnce(&mut Suggestion) -> bool,
    ) -> io::Result<bool> {
        self.change_with(epoch, id, false, edit)
    }

    /// `keep` keeps the change in memory when the file cannot be written.
    fn change_with(
        &self,
        epoch: u64,
        id: &str,
        keep: bool,
        edit: impl FnOnce(&mut Suggestion) -> bool,
    ) -> io::Result<bool> {
        let mut inner = lock(&self.inner);
        if inner.epoch != epoch {
            return Ok(false);
        }
        let mut next = inner.list.clone();
        let Some(found) = next.iter_mut().find(|s| s.id == id) else {
            return Ok(false);
        };
        if !edit(found) {
            return Ok(false);
        }
        let written = self.write(&next);
        if written.is_ok() || keep {
            inner.list = next;
        }
        written.map(|()| true)
    }

    /// Removes the files and forgets every suggestion.
    ///
    /// # Errors
    /// When a file cannot be removed.
    pub fn erase(&self) -> io::Result<()> {
        let mut inner = lock(&self.inner);
        inner.epoch += 1;
        inner.list.clear();
        let Some(path) = &self.path else {
            return Ok(());
        };
        // The file, what a failed write left, and what an unreadable file was moved to.
        let mut failed = None;
        for file in [
            path.clone(),
            path.with_extension("tmp"),
            path.with_extension(BROKEN),
        ] {
            match fs::remove_file(&file) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => failed = Some(e),
            }
        }
        failed.map_or(Ok(()), Err)
    }

    fn write(&self, list: &[Suggestion]) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            crate::ipc::create_private_dir(dir)?;
        }
        crate::host::write_private(path, &serde_json::to_vec(list).map_err(io::Error::other)?)
    }
}
