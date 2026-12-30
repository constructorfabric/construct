//! The dashboard setup as one background job of the agent: it writes the session files, runs the
//! setup session over them, keeps what the session found as facts and tells the activity time to
//! use it. The window starts it and looks at it with `dashboard-setup-start`,
//! `dashboard-setup-status` and `dashboard-setup-cancel`; the job runs on a thread of the agent,
//! and its state is there when the window opens again.
//!
//! `dashboard-setup-estimate` says, before a run, what it would take: how many sessions it would
//! read, how long, what it would cost and who pays (see [`cost`]). It is worked out on this machine
//! from the sessions as they are stored: it asks no model and writes nothing. The status says what
//! a run has used, while it goes and once it has ended.
//!
//! One run at a time. The steps of a run are `writing_files` (the session files of the period; it
//! waits first, and the status says `loading`, while the sessions are still being collected),
//! `reading_and_building` (the session reads them and writes the findings, the report and the
//! dashboard; the findings are then kept as facts and the activity time is told to read them) and
//! the ends `done`, `failed` and `cancelled`. A run ends `cancelled` when the person cancels it and
//! when collection is switched off while it goes, at any of its steps.
//!
//! A run that ends any way but `done` leaves the dashboard, the findings and the report as they
//! were before it. They are kept aside in the data directory while the run goes, so that a run the
//! agent did not live to end is undone the same way at the next start, which also removes the
//! session files. When the files cannot all be put back, the run is `failed` with that reason and
//! the copy stays aside for the next start. A run that is `done` changes only the hidden projects and
//! the names of the projects in the dashboard: the layout is as it was before the run, and what the
//! person hid or named stays (see [`merge`]). The dashboard it leaves, kept in the data directory
//! only when the run is `done`, is what the next run measures the person's changes from. The session
//! writes the dashboard in place while it goes, so the page shows what is there so far, and a change
//! the person makes meanwhile is not kept: the run rebuilds the page from the state at its start.
//!
//! The sessions are read for the patterns of the person (see [`crate::pattern_calls`]). A full read
//! wipes the profile and reads every session of the period; a read after it takes only the sessions
//! that are new or have new turns, and tells the profile what changed: the patterns that are new
//! as facts, the ones written again and the ones that no longer hold as corrections of their facts.
//! What a read leaves ([`pattern_calls::FILE`]) is true only while the profile is as the read left
//! it, so it is put back when a run does not end `done`, and removed when the profile is wiped,
//! when a read could not build what it found into facts, and by an erase: the next read is then a
//! full one.
//!
//! A host that does not take the facts of a read (a timeout, a refusal) does not undo it: the read
//! stays, and the facts the host did not take are kept in a file of the data directory (see
//! [`outbox`]) and sent first by the next run, which sends only them when it reads no new session.
//! A full read drops them with the state, as the profile it builds starts from nothing. The status
//! says how many wait and why the last sending ended.
//!
//! The run lives as long as the worker that holds the memory. A lock of the memory (the window
//! closes, the screen locks, the computer sleeps) ends the worker, which stops the run first (see
//! [`SetupJob::interrupt`]): the files are put back, the notes of the sessions read so far stay, and
//! the state says that the run was going. The next worker starts it again (see
//! [`SetupJob::resume`]), and it reads only what has no notes yet. Its counts go on from those of
//! the run it starts again.
//!
//! The state of the last run is kept in a file, written at each step. The answers hold counts and
//! states, the report the session wrote and fixed texts; never the text of a session file.

mod cost;
mod facts;
mod material;
mod merge;
mod outbox;

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::activity::Feed;
use crate::activity::label::Ask;
use crate::chat::setup::{CONVERSATION, Outcome, SetupFiles, Wrong};
use crate::chat::{Chat, Counter, ToolCount, Usage};
use crate::claude_code::{Billing, Health};
use crate::dashboard::{ACTIVITY_FILE, Violation, validate_activity};
use crate::dashboard_document::MAX_BYTES;
use crate::erase::OwnStore;
use crate::follow::Stats;
use crate::host::write_private;
use crate::ipc::error_response;
use crate::manage::Manager;
use crate::model::{Flow, ModelState, Target};
use crate::pattern_calls;
use crate::profile_build;
use crate::records::FileSink;
use crate::session_files::{self, SessionFiles};
use crate::session_notes;
use crate::settings::{Harness, Settings, TOOLS};
use crate::spend::Used;
use crate::sync::lock;
use crate::workspace::{Error as WorkspaceError, Workspace};
use cost::{Payer, Runner, Spent};
use outbox::Outbox;

/// The file of the last run's state, in the data directory.
pub const STATE_FILE: &str = "setup-run.json";
/// The dashboard the last finished run left, in the data directory.
const BASELINE_FILE: &str = "setup-baseline.json";
/// What a run that goes would undo, in the data directory.
const BEFORE_FILE: &str = "setup-before.json";
/// What the session writes, in the workspace.
const FINDINGS_FILE: &str = "findings.json";
const REPORT_FILE: &str = "setup-report.md";
/// The most of the findings and the report that is read.
const MAX_FINDINGS: u64 = 1024 * 1024;
const MAX_REPORT: u64 = 64 * 1024;
/// How long a run waits for a tool call that is still running when the session has ended.
const TOOLS_SETTLE: Duration = Duration::from_secs(10);
/// How long a run waits for the Construct host: a worker that has just started has none yet, and
/// a run that it starts again needs the person's profile at once.
const HOST_WAIT: Duration = Duration::from_secs(180);
/// How many times a run that the agent did not live to end starts again by itself. Without a bound
/// a run that brings the agent down would start over for ever. A run that a lock of the memory
/// stopped is not one: it starts again however often that happens.
const MAX_RESUMES: u32 = 3;
/// How long a counted estimate is told again before the sessions are counted anew.
const ESTIMATE_KEPT: Duration = Duration::from_secs(60);
/// How many bytes sent to a model are about one token, for a model that does not say.
const BYTES_PER_TOKEN: u64 = 4;
/// How often the collection switch is looked at while the session runs.
const WATCH_EVERY: Duration = Duration::from_millis(200);

/// Where a run is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// No run has been started yet.
    #[default]
    Idle,
    WritingFiles,
    ReadingAndBuilding,
    Done,
    Failed,
    Cancelled,
}

impl Step {
    /// The word `dashboard-setup-status` answers.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::WritingFiles => "writing_files",
            Self::ReadingAndBuilding => "reading_and_building",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Whether a run is going.
    #[must_use]
    pub fn running(self) -> bool {
        matches!(self, Self::WritingFiles | Self::ReadingAndBuilding)
    }
}

/// What is kept of a run.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Run {
    step: Step,
    /// The session files written, and the bytes of text in them.
    sessions: u64,
    text_bytes: u64,
    /// The bytes sent to the model and received from it; while the run goes they are read from the
    /// meter.
    sent: u64,
    received: u64,
    /// The part of them that was counted before the run was started again: the meter does not
    /// hold it.
    sent_before: u64,
    received_before: u64,
    error: Option<String>,
    /// How many facts the host stored, and why it did not take them all.
    facts_stored: Option<u64>,
    facts_error: Option<String>,
    /// How many facts wait for a later run to send them (see [`outbox`]). A new run starts with
    /// them and the reason they wait.
    facts_waiting: u64,
    /// What the read of the sessions did, once it has.
    read: Option<ReadRun>,
    /// What the run was started with, so that a run the agent did not live to end (the memory was
    /// locked, the agent restarted) can start again. None in a state an older agent wrote.
    request: Option<Started>,
    /// How many times the run has started again after the agent stopped under it.
    resumes: u32,
    /// The worker ended while the run was going, and stopped it: the next one starts it again.
    interrupted: bool,
    /// The profile of the person was wiped for a run, and no run has built it again since.
    wiped: bool,
    /// What the run has used up to its last change of state, over all its pauses.
    spent: Spent,
    /// How many sessions of the read are read, of how many; not saved when it changes, only with
    /// the next change of the state.
    progress: Option<(u64, u64)>,
}

impl Run {
    /// Takes what the meter of this run has counted, over what was counted before it.
    fn count(&mut self, sent: u64, received: u64) {
        self.sent = self.sent_before + sent;
        self.received = self.received_before + received;
    }
}

/// The period and kind of read a run was started with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Started {
    days: Option<u32>,
    full: bool,
}

/// What the read of the sessions of a run did.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ReadRun {
    /// Every session of the period was read, after the profile was wiped.
    full: bool,
    /// The sessions that were read: all of them for a full read.
    new_sessions: u64,
    /// The patterns written in a call of their own.
    patterns_written: u64,
}

/// The arguments of `dashboard-setup-start` and `dashboard-setup-estimate`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct StartRequest {
    /// The period of the sessions to read, in days.
    days: Option<u32>,
    /// Read every session of the period again, after the profile is wiped, though an earlier read
    /// left its state. Without it a read takes the sessions that are new.
    full: bool,
}

impl StartRequest {
    /// The run `argument` asks for: empty, or a JSON object; or why it cannot be one.
    fn parse(argument: &str) -> Result<Started, &'static str> {
        let request: Self = if argument.trim().is_empty() {
            Self::default()
        } else {
            serde_json::from_str(argument)
                .map_err(|_| "the arguments of the dashboard setup are not valid")?
        };
        if request.days == Some(0) {
            return Err("days must be positive");
        }
        Ok(Started {
            days: request.days,
            full: request.full,
        })
    }
}

/// The count of what the run that goes uses, from its start or from the end of its last pause.
struct Counting {
    since: Instant,
    /// What it had used before.
    before: Spent,
    /// What the calls of the setup had used when it began (see [`crate::spend::Spend::setup`]).
    calls: Used,
    /// What the turns of the session on Claude Code used.
    session: Used,
    /// The bytes counted when the session began on the person's own model, which does not say how
    /// many tokens it took.
    own_from: Option<Usage>,
    /// What the planner of the host had used when the run began to send its facts, which the
    /// planner writes to the profile (see [`crate::spend::Spend::planner`]); `None` while it sends
    /// none. A prompt of the person that is planned meanwhile is counted with them, as the host
    /// does not say which call was for what.
    facts_from: Option<Used>,
    /// What the facts it has sent used.
    facts: Used,
}

/// The estimate that was asked for last.
#[derive(Default)]
struct Estimate {
    /// What it is of: the run, and the tools whose sessions it reads.
    of: Option<(Started, Vec<&'static str>)>,
    /// Goes up when what was counted no longer holds, so that a count that still goes is dropped.
    turn: u64,
    counting: bool,
    /// Only the count is kept: who pays, and on which model, may change at any moment.
    counted: Option<(Instant, Counted)>,
}

/// What a run started now would read.
#[derive(Clone, Copy)]
enum Counted {
    Failed,
    /// No session is kept of the period.
    Empty,
    Sessions {
        sessions: usize,
        text_bytes: u64,
        ahead: session_notes::Ahead,
    },
}

/// What a run changes in the workspace, as it was before the run.
#[derive(Serialize, Deserialize)]
struct Before {
    dashboard: Option<String>,
    findings: Option<String>,
    report: Option<String>,
    /// What the last read left (see [`pattern_calls::FILE`]), for a run that reads what is new.
    /// None for a full read: whatever it ends as, the profile is not as that state says.
    #[serde(default)]
    patterns: Option<String>,
    /// The files the end of a run has dealt with: put back, left alone because the run did not
    /// write them or they changed after it did. A later put-back of the kept copy leaves them as
    /// they are, so it only touches what is still to be put back.
    #[serde(default)]
    settled: Vec<String>,
}

impl Before {
    /// The files as they are, a missing one as none. A file that is there and cannot be read (it
    /// is too long, or not text) cannot be put back as it was, so the run does not start.
    fn take(workspace: &Workspace) -> Result<Self, ()> {
        let read = |path: &str| match workspace.read_whole(path, MAX_BYTES) {
            Ok(text) => Ok(Some(text)),
            Err(WorkspaceError::NotFound) => Ok(None),
            Err(_) => Err(()),
        };
        Ok(Self {
            dashboard: read(ACTIVITY_FILE)?,
            findings: read(FINDINGS_FILE)?,
            report: read(REPORT_FILE)?,
            // Not a file the run needs to read: one that cannot be read is no state.
            patterns: workspace
                .read_whole(pattern_calls::FILE, pattern_calls::MAX_FILE)
                .ok(),
            settled: Vec::new(),
        })
    }

    /// Puts the files back as they were; whether all are back.
    fn restore(&self, workspace: &Workspace) -> bool {
        let mut all = true;
        for (path, text) in [
            (ACTIVITY_FILE, &self.dashboard),
            (FINDINGS_FILE, &self.findings),
            (REPORT_FILE, &self.report),
            (pattern_calls::FILE, &self.patterns),
        ] {
            if self.settled.iter().any(|settled| settled == path) {
                continue;
            }
            let done = match text {
                Some(text) => workspace.write(path, text),
                None => workspace.remove_all(path),
            };
            if done.is_err() {
                eprintln!("setup: a file could not be put back");
                all = false;
            }
        }
        all
    }

    /// Puts back what the run wrote, as it was before it, and only where the file is still as the
    /// run left it: a change made since (the person's, or an edit of the chat) stays. A file the
    /// run did not write is left as it is. Answers whether all the files that had to be are back.
    fn restore_run(&mut self, workspace: &Workspace) -> bool {
        let mut all = true;
        for (path, text) in [
            (ACTIVITY_FILE, &self.dashboard),
            (FINDINGS_FILE, &self.findings),
            (REPORT_FILE, &self.report),
            (pattern_calls::FILE, &self.patterns),
        ] {
            if self.settled.iter().any(|settled| settled == path) {
                continue;
            }
            let settled = match workspace.left(path) {
                // The run did not write it: it is not the run's to put back.
                None => true,
                Some(left) => match workspace.read_whole(path, u64::MAX) {
                    Ok(now) if now != left => true,
                    Err(WorkspaceError::NotFound) if text.is_some() => {
                        // The run removed nothing: a file gone is a change made since.
                        true
                    }
                    Ok(_) | Err(WorkspaceError::NotFound) => {
                        let done = match text {
                            Some(text) => workspace.write(path, text),
                            None => workspace.remove_all(path),
                        };
                        if done.is_err() {
                            eprintln!("setup: a file could not be put back");
                        }
                        done.is_ok()
                    }
                    Err(_) => false,
                },
            };
            if settled {
                self.settled.push(path.to_owned());
            } else {
                all = false;
            }
        }
        all
    }

    /// Keeps the files aside, for the user only.
    fn keep(&self, data_dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string(self).map_err(std::io::Error::other)?;
        write_private(&data_dir.join(BEFORE_FILE), text.as_bytes())
    }

    fn load(data_dir: &Path) -> Option<Self> {
        let text = fs::read_to_string(data_dir.join(BEFORE_FILE)).ok()?;
        serde_json::from_str(&text).ok()
    }
}

/// What the last read left, from the text of its file; `None` when it is not one.
fn last_read(state: &str) -> Option<pattern_calls::State> {
    serde_json::from_str(state).ok()
}

/// How a run ended.
enum End {
    Done,
    Cancelled,
    Failed(String),
}

struct Inner {
    settings: Settings,
    chat: Chat,
    workspace: Arc<Workspace>,
    data_dir: PathBuf,
    feed: Option<Feed>,
    facts: Option<Manager>,
    run: Mutex<Run>,
    /// The count of the run that goes.
    meter: Mutex<Counter>,
    cancel: AtomicBool,
    /// The worker is ending: the run stops, for the next worker to start it again.
    interrupted: AtomicBool,
    /// Held while the state is changed and written, so that the file never goes back to an older
    /// state than the one in `run`.
    saving: Mutex<()>,
    /// How long a run waits for the Construct host.
    host_wait: Duration,
    /// Called as each step begins; the tests hold a run there.
    on_step: Option<Arc<dyn Fn(Step) + Send + Sync>>,
    /// How long a run waits for a tool call that is still running when the session has ended.
    tool_wait: Duration,
    /// The tool calls of the session of the run, which a stopped session leaves running.
    tools: ToolCount,
    /// Whether the thread of a run is still at work, up to its last write.
    active: AtomicBool,
    /// What reads the sessions for the notes: the model the person chose, whatever the harness.
    /// Without it a run reads no notes and builds the dashboard as it always did.
    notes: Option<Arc<dyn Ask>>,
    /// What writes the profile from the notes. Without it the reader of the sessions does.
    profile: Option<Arc<dyn Ask>>,
    /// Where the person's agents keep their rules, copied into the run's folder. Without it no
    /// rules are copied.
    rules: Option<crate::rules_files::Roots>,
    /// How far the reader of the session files is with each tool.
    scan: Option<Stats>,
    /// The run the agent did not live to end, to start again by [`SetupJob::resume`], with how many
    /// times it has started again and what it had used.
    resume: Mutex<Option<(Started, u32, Spent)>>,
    /// How Claude Code is signed in, and what the calls used. Without it the status says only what
    /// the session used.
    models: Option<ModelState>,
    counting: Mutex<Option<Counting>>,
    estimate: Mutex<Estimate>,
}

/// The setup job. Cheap to clone.
#[derive(Clone)]
pub struct SetupJob {
    inner: Arc<Inner>,
}

impl SetupJob {
    /// The job over the chat that runs the session and the workspace it writes. The state of the
    /// last run is read from `data_dir`. A run that was going is `failed`: what it had changed is
    /// put back and the session files are removed.
    #[must_use]
    pub fn open(
        settings: Settings,
        chat: Chat,
        workspace: Arc<Workspace>,
        data_dir: &Path,
    ) -> Self {
        let mut run: Run = fs::read_to_string(data_dir.join(STATE_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let job = Self {
            inner: Arc::new(Inner {
                settings,
                chat,
                workspace,
                data_dir: data_dir.to_owned(),
                feed: None,
                facts: None,
                run: Mutex::new(Run::default()),
                meter: Mutex::new(Counter::default()),
                cancel: AtomicBool::new(false),
                interrupted: AtomicBool::new(false),
                saving: Mutex::new(()),
                host_wait: HOST_WAIT,
                on_step: None,
                tool_wait: TOOLS_SETTLE,
                tools: ToolCount::default(),
                active: AtomicBool::new(false),
                notes: None,
                profile: None,
                rules: None,
                scan: None,
                resume: Mutex::new(None),
                models: None,
                counting: Mutex::new(None),
                estimate: Mutex::new(Estimate::default()),
            }),
        };
        // Files kept aside are put back whatever the state says: a run that ended could not put
        // them back, or the agent stopped before it did.
        if let Some(before) = Before::load(data_dir)
            && before.restore(&job.inner.workspace)
        {
            let _ = fs::remove_file(data_dir.join(BEFORE_FILE));
        }
        if run.step.running() {
            if job.inner.workspace.remove_all(session_files::DIR).is_err() {
                eprintln!("setup: the session files could not be removed");
            }
            run.step = Step::Failed;
            run.error = Some("the agent stopped while the setup was running".into());
            if let Some(request) = run.request {
                let spent = run.spent.clone();
                if run.interrupted {
                    *lock(&job.inner.resume) = Some((request, run.resumes, spent));
                } else if run.resumes < MAX_RESUMES {
                    *lock(&job.inner.resume) = Some((request, run.resumes + 1, spent));
                }
            }
            run.interrupted = false;
            job.inner.save(&run);
        }
        *lock(&job.inner.run) = run;
        job
    }

    /// Start again the run that the agent did not live to end, as the person started it: a lock of
    /// the memory replaces the agent's worker, and the run that went in the old one with it. Call
    /// it once the job has what its runs need (the feed, the facts, the notes). A run is started
    /// again whenever the old worker stopped it (see [`Self::interrupt`]), and up to
    /// [`MAX_RESUMES`] times when the old worker died under it; after that, or when the start is
    /// refused (collection is off), the run stays `failed` and the person starts it again. Answers
    /// whether a run started.
    #[must_use]
    pub fn resume(&self) -> bool {
        let Some((request, resumes, spent)) = lock(&self.inner.resume).take() else {
            return false;
        };
        if let Err(reason) = self.inner.begin(request, resumes, Some(spent)) {
            eprintln!("setup: the run was not started again: {reason}");
            return false;
        }
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || inner.execute(request));
        true
    }

    /// The worker is ending: stop the run that goes, and keep it for the next worker to start again.
    /// What the run needs (the runtime, the host, the database) goes with the worker, so call this
    /// before any of them does, and [`Self::wait_ended`] after. No run starts from here on.
    pub fn interrupt(&self) {
        let inner = &self.inner;
        inner.interrupted.store(true, Ordering::SeqCst);
        // Kept at once: the worker may be killed before the run has ended.
        let usage = lock(&inner.meter).total();
        inner.update(|run| {
            run.interrupted = run.step.running();
            if run.interrupted {
                run.count(usage.sent, usage.received);
            }
        });
        let _ = inner.chat.stop(CONVERSATION);
    }

    /// Wait until no run is at work, at most `limit`. Answers whether none is.
    #[must_use]
    pub fn wait_ended(&self, limit: Duration) -> bool {
        let end = std::time::Instant::now() + limit;
        while self.inner.active.load(Ordering::SeqCst) {
            if std::time::Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Read the sessions in rounds for notes (see [`crate::session_notes`]) through `ask`, before
    /// the session builds the dashboard. `ask` must be the answerer the person chose: the text of
    /// the sessions goes to it.
    #[must_use]
    pub fn with_notes(mut self, ask: Arc<dyn Ask>) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.notes = Some(ask);
        }
        self
    }

    /// Write the profile through `ask` instead of the answerer of [`Self::with_notes`]. The notes go
    /// to it, so it must be the person's choice as well.
    #[must_use]
    pub fn with_profile(mut self, ask: Arc<dyn Ask>) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.profile = Some(ask);
        }
        self
    }

    /// Copy the rules files of the person's agents (see [`crate::rules_files`]) into the run's
    /// folder, next to the session files.
    #[must_use]
    pub fn with_rules(mut self, roots: crate::rules_files::Roots) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.rules = Some(roots);
        }
        self
    }

    /// Wait, at the start of a run, until the reader of the session files has gone through the
    /// tools the person chose (see [`Stats::loading`]). Without it a run reads what is stored.
    #[must_use]
    pub fn with_scan(mut self, scan: Stats) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.scan = Some(scan);
        }
        self
    }

    /// Say what a run uses and who pays for it, by what this state knows of the calls and of the
    /// person's Claude Code.
    #[must_use]
    pub fn with_model_state(mut self, models: ModelState) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.models = Some(models);
        }
        self
    }

    /// Tell this feed to read the findings when a run is done.
    #[must_use]
    pub fn with_feed(mut self, feed: Feed) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.feed = Some(feed);
        }
        self
    }

    /// Keep the findings as facts through this manager's route when a run is done.
    #[must_use]
    pub fn with_facts(mut self, manager: Manager) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.facts = Some(manager);
        }
        self
    }

    /// Wait this long for a tool call that is still running when the session has ended, in place
    /// of [`TOOLS_SETTLE`]; for the tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_tool_wait(mut self, wait: Duration) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.tool_wait = wait;
        }
        self
    }

    /// Call `hook` as each step of a run begins, on the thread of the run; for the tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_step_hook(mut self, hook: impl Fn(Step) + Send + Sync + 'static) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.on_step = Some(Arc::new(hook));
        }
        self
    }

    /// The `dashboard-setup-start` command: `argument` is empty or a JSON object with `days`, the
    /// period to read. The answer is the status once the run has started, or an error.
    #[must_use]
    pub fn start(&self, argument: &str) -> String {
        let started = match StartRequest::parse(argument) {
            Ok(started) => started,
            Err(message) => return error_response(message),
        };
        match self.inner.begin(started, 0, None) {
            Ok(()) => {
                let inner = Arc::clone(&self.inner);
                std::thread::spawn(move || inner.execute(started));
                self.status_line()
            }
            Err(message) => error_response(message),
        }
    }

    /// The `dashboard-setup-estimate` command, with the arguments of [`Self::start`]: what a run
    /// started now would take. `state` is `loading` while the sessions are still being collected,
    /// `counting` until they are counted (ask again), `empty` with no session in the period,
    /// `failed` when they could not be counted, and `ready` with the counts, the ranges and who
    /// pays.
    #[must_use]
    pub fn estimate(&self, argument: &str) -> String {
        match StartRequest::parse(argument) {
            Ok(request) => Inner::estimate(&self.inner, request).to_string(),
            Err(message) => error_response(message),
        }
    }

    /// The `dashboard-setup-cancel` command: stops the run that goes, at whichever step it is at.
    /// The run is `cancelled` once it has put the files back, which `dashboard-setup-status`
    /// shows. A fact the host has taken stays taken.
    #[must_use]
    pub fn cancel(&self) -> String {
        if !lock(&self.inner.run).step.running() {
            return error_response("no setup run is going");
        }
        self.inner.cancel.store(true, Ordering::SeqCst);
        // A session that is running ends at once; one that is not yet ends when it starts.
        let _ = self.inner.chat.stop(CONVERSATION);
        self.status_line()
    }

    /// The `dashboard-setup-status` command.
    #[must_use]
    pub fn status(&self) -> Value {
        self.inner.status()
    }

    /// [`Self::status`] as the line the socket sends.
    #[must_use]
    pub fn status_line(&self) -> String {
        self.status().to_string()
    }
}

impl Inner {
    /// Why a run may not start now, or the start of one. A run that is started again has
    /// `spent`, what it had used before: it goes on with that and with the counts of the last one.
    fn begin(
        &self,
        request: Started,
        resumes: u32,
        spent: Option<Spent>,
    ) -> Result<(), &'static str> {
        if self.interrupted.load(Ordering::SeqCst) {
            return Err("Construct is closing the memory; start the setup when it is open again");
        }
        if !self.settings.collects(crate::chat::SOURCE) {
            return Err("collection is off, so the setup does not run");
        }
        // With Claude Code chosen the session runs on it, and no model needs to be set.
        if self.settings.harness() != Harness::ClaudeCode
            && Target::from_settings(&self.settings.model()).is_none()
        {
            return Err("no model is set: save its address, name and key in the settings");
        }
        let _saving = lock(&self.saving);
        let started = {
            let mut run = lock(&self.run);
            if run.step.running() {
                return Err(
                    "a setup run is already going; look at it with dashboard-setup-status or stop it with dashboard-setup-cancel",
                );
            }
            // The facts that wait still wait, for the same reason, until this run sends them.
            let waiting = run.facts_waiting;
            let why = if waiting > 0 {
                run.facts_error.take()
            } else {
                None
            };
            let last = if spent.is_some() {
                run.clone()
            } else {
                Run::default()
            };
            let spent = spent.unwrap_or_default();
            *run = Run {
                step: Step::WritingFiles,
                sessions: last.sessions,
                text_bytes: last.text_bytes,
                sent: last.sent,
                received: last.received,
                sent_before: last.sent,
                received_before: last.received,
                progress: last.progress,
                facts_waiting: waiting,
                facts_error: why,
                request: Some(request),
                resumes,
                wiped: run.wiped,
                spent: spent.clone(),
                ..Run::default()
            };
            *lock(&self.counting) = Some(Counting {
                since: Instant::now(),
                before: spent,
                calls: self.setup_calls(),
                session: Used::default(),
                own_from: None,
                facts_from: None,
                facts: Used::default(),
            });
            self.cancel.store(false, Ordering::SeqCst);
            self.workspace.forget_left();
            *lock(&self.meter) = Counter::default();
            self.active.store(true, Ordering::SeqCst);
            run.clone()
        };
        self.forget_estimate();
        self.save(&started);
        Ok(())
    }

    fn status(&self) -> Value {
        let run = lock(&self.run).clone();
        let (sent, received) = if run.step.running() {
            let usage = lock(&self.meter).total();
            (
                run.sent_before + usage.sent,
                run.received_before + usage.received,
            )
        } else {
            (run.sent, run.received)
        };
        let mut reply = json!({
            "state": run.step.as_str(),
            "sessions": run.sessions,
            "text_bytes": run.text_bytes,
            "sent": sent,
            "received": received,
        });
        if run.step != Step::Idle {
            // What an ended run used is in its state; the count may be of a run that began since.
            let now = run.step.running().then(|| self.spent_now()).flatten();
            reply["used"] = now.unwrap_or(run.spent).to_json();
        }
        if let Some(error) = &run.error {
            reply["error"] = error.clone().into();
        }
        if run.step == Step::Done {
            reply["report"] = self
                .workspace
                .read_whole(REPORT_FILE, MAX_REPORT)
                .unwrap_or_default()
                .into();
        }
        if run.step == Step::WritingFiles && self.loading() {
            reply["loading"] = true.into();
        }
        if let Some((read, total)) = run.progress
            && run.step.running()
        {
            reply["progress"] = json!({ "read": read, "total": total });
        }
        if run.wiped {
            // The profile is empty, or holds only what came in since: the window says so.
            reply["memory"] = if run.step.running() {
                "rebuilding"
            } else {
                "incomplete"
            }
            .into();
        }
        if let Some(read) = &run.read {
            reply["read"] = json!({
                "full": read.full,
                "new_sessions": read.new_sessions,
                "patterns_written": read.patterns_written,
            });
        }
        if run.facts_stored.is_some() || run.facts_error.is_some() || run.facts_waiting > 0 {
            reply["facts"] = json!({
                "stored": run.facts_stored.unwrap_or(0),
                "waiting": run.facts_waiting,
            });
            if let Some(error) = &run.facts_error {
                reply["facts"]["error"] = error.clone().into();
            }
        }
        reply
    }

    fn save(&self, run: &Run) {
        let written = serde_json::to_string(run)
            .map_err(std::io::Error::other)
            .and_then(|text| write_private(&self.data_dir.join(STATE_FILE), text.as_bytes()));
        if let Err(e) = written {
            eprintln!("setup: the state of the run could not be saved: {e}");
        }
    }

    /// Changes the state and keeps it in its file, outside the lock the answers wait for.
    fn update(&self, change: impl FnOnce(&mut Run)) {
        let _saving = lock(&self.saving);
        let run = {
            let mut run = lock(&self.run);
            change(&mut run);
            if let Some(spent) = self.spent_now() {
                run.spent = spent;
            }
            // The count stops with the run, under the lock a next one starts under: later it would
            // still go in the answers of this one, or stop the count of the next.
            if !run.step.running() || run.interrupted {
                *lock(&self.counting) = None;
            }
            run.clone()
        };
        self.save(&run);
    }

    /// What the calls that read the sessions have used since the agent started.
    fn setup_calls(&self) -> Used {
        self.models
            .as_ref()
            .map(|models| models.spend().setup())
            .unwrap_or_default()
    }

    /// What the planner of the host has used since the agent started.
    fn planner_calls(&self) -> Used {
        self.models
            .as_ref()
            .map(|models| models.spend().planner())
            .unwrap_or_default()
    }

    /// Runs `work`, which sends facts of the run to the host, and counts what the planner uses for
    /// them with the run, while it goes too.
    fn counting_facts<T>(&self, work: impl FnOnce() -> T) -> T {
        if let Some(counting) = lock(&self.counting).as_mut() {
            counting.facts_from = Some(self.planner_calls());
        }
        let done = work();
        if let Some(counting) = lock(&self.counting).as_mut()
            && let Some(from) = counting.facts_from.take()
        {
            counting.facts = counting.facts.plus(self.planner_calls().since(from));
        }
        done
    }

    /// What the run that goes has used so far, its pauses left out; `None` when none goes.
    fn spent_now(&self) -> Option<Spent> {
        let counting = lock(&self.counting);
        let counting = counting.as_ref()?;
        let mut used = counting
            .before
            .used
            .plus(self.setup_calls().since(counting.calls))
            .plus(counting.session)
            .plus(counting.facts);
        if let Some(from) = counting.facts_from {
            used = used.plus(self.planner_calls().since(from));
        }
        if let Some(from) = counting.own_from {
            let now = lock(&self.meter).total();
            used = used.plus(Used {
                calls: 1,
                prompt: now.sent.saturating_sub(from.sent) / BYTES_PER_TOKEN,
                answer: now.received.saturating_sub(from.received) / BYTES_PER_TOKEN,
                usd: 0.0,
                unpriced: 1,
            });
        }
        Some(Spent {
            used,
            seconds: counting.before.seconds + counting.since.elapsed().as_secs(),
            payer: counting.before.payer.clone(),
        })
    }

    /// Who pays for the calls. It may start `claude`, so never under a lock.
    fn payer(&self) -> Payer {
        if self.settings.harness() != Harness::ClaudeCode {
            return Payer::Model;
        }
        match self
            .models
            .as_ref()
            .map(|models| models.claude_code().get())
        {
            Some(Health::Works { with, billing, .. }) => match billing {
                Billing::Plan => Payer::Plan(with),
                Billing::PerCall => Payer::Key,
                Billing::Unknown => Payer::Account,
            },
            _ => Payer::Account,
        }
    }

    /// The tools whose sessions a run reads.
    fn sources(&self) -> Vec<&'static str> {
        TOOLS
            .into_iter()
            .filter(|tool| self.settings.collects(tool))
            .collect()
    }

    /// What was counted no longer holds.
    fn forget_estimate(&self) {
        let mut estimate = lock(&self.estimate);
        *estimate = Estimate {
            turn: estimate.turn + 1,
            ..Estimate::default()
        };
    }

    /// See [`SetupJob::estimate`]. The count goes on a thread of its own: it reads every session of
    /// the period.
    fn estimate(this: &Arc<Self>, request: Started) -> Value {
        if this.loading() {
            return json!({ "state": "loading" });
        }
        let of = (request, this.sources());
        let mut estimate = lock(&this.estimate);
        if estimate.of.as_ref() != Some(&of) {
            *estimate = Estimate {
                of: Some(of.clone()),
                turn: estimate.turn + 1,
                ..Estimate::default()
            };
        }
        let kept = estimate
            .counted
            .is_some_and(|(at, _)| at.elapsed() < ESTIMATE_KEPT);
        if !kept && !estimate.counting {
            estimate.counting = true;
            let turn = estimate.turn;
            let inner = Arc::clone(this);
            std::thread::spawn(move || {
                // A count that panics is one that failed, not one that goes for ever.
                let counted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    inner.count(of.0, &of.1)
                }))
                .unwrap_or(Counted::Failed);
                let mut estimate = lock(&inner.estimate);
                if estimate.turn == turn {
                    estimate.counting = false;
                    estimate.counted = Some((Instant::now(), counted));
                }
            });
        }
        let counted = estimate.counted;
        drop(estimate);
        match counted {
            None => json!({ "state": "counting" }),
            Some((_, Counted::Failed)) => json!({ "state": "failed" }),
            Some((_, Counted::Empty)) => json!({ "state": "empty" }),
            Some((
                _,
                Counted::Sessions {
                    sessions,
                    text_bytes,
                    ahead,
                },
            )) => {
                let mut reply = cost::estimate(ahead, this.runner());
                reply["state"] = "ready".into();
                reply["sessions"] = sessions.into();
                reply["text_bytes"] = text_bytes.into();
                this.payer().tell(&mut reply);
                reply
            }
        }
    }

    /// What the calls of a run started now would go to.
    fn runner(&self) -> Runner {
        if self.settings.harness() == Harness::ClaudeCode {
            Runner::Claude(self.settings.claude_model(Flow::SessionNotes))
        } else {
            Runner::Own
        }
    }

    /// What a run started now would read.
    fn count(&self, request: Started, sources: &[&str]) -> Counted {
        let sink = FileSink::new(&self.data_dir);
        let days = request.days.and_then(NonZeroU32::new);
        let Ok(mut sessions) =
            session_files::measure(&sink, sources, days, OffsetDateTime::now_utc())
        else {
            return Counted::Failed;
        };
        if sessions.is_empty() {
            return Counted::Empty;
        }
        let kept = self
            .workspace
            .read_whole(pattern_calls::FILE, pattern_calls::MAX_FILE)
            .ok();
        if let Some(state) = kept.as_deref().and_then(last_read)
            && !request.full
        {
            sessions.retain(|session| !state.read.contains(&session_notes::session_key(session)));
        }
        // Without a reader of the sessions a run only builds the dashboard.
        let ahead = if self.notes.is_some() {
            session_notes::ahead(&self.workspace, &sessions, session_notes::Limits::default())
        } else {
            session_notes::Ahead::default()
        };
        Counted::Sessions {
            sessions: sessions.len(),
            text_bytes: sessions.iter().map(|session| session.bytes as u64).sum(),
            ahead,
        }
    }

    /// Whether the person ended the run: it was cancelled, or collection was switched off.
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst) || !self.settings.collects(crate::chat::SOURCE)
    }

    /// Whether the run is to end: the person ended it, or the worker is ending.
    fn stopped(&self) -> bool {
        self.interrupted.load(Ordering::SeqCst) || self.cancelled()
    }

    /// What `work` answers, or `None` once the run is to end.
    fn unless_stopped<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let stopped = || self.stopped();
        self.chat.handle().block_on(async {
            tokio::select! {
                biased;
                () = session_notes::until_stopped(&stopped) => None,
                out = work => Some(out),
            }
        })
    }

    /// Waits until the Construct host is up, for a run that a worker starts as it starts itself.
    /// Without it the run would fail to wipe the profile, or lose what it reads for it. A host that
    /// does not come up in time is told of where it is needed.
    fn wait_for_host(&self) {
        let Some(manager) = &self.facts else {
            return;
        };
        let end = std::time::Instant::now() + self.host_wait;
        while !manager.host_ready() && !self.stopped() && std::time::Instant::now() < end {
            std::thread::sleep(WATCH_EVERY);
        }
    }

    /// Whether the sessions of a tool the person chose are still being read into the store.
    fn loading(&self) -> bool {
        self.scan.as_ref().is_some_and(|scan| {
            TOOLS
                .into_iter()
                .any(|tool| self.settings.collects(tool) && scan.loading(tool))
        })
    }

    /// Waits until the sessions the run is to read are stored: right after the person allows a tool
    /// its files are still being read, and a run would find no session, or only some of them. A tool
    /// that cannot be read is not waited for. Answers `false` when the run is to end instead.
    fn wait_for_sessions(&self) -> bool {
        while self.loading() && !self.stopped() {
            std::thread::sleep(WATCH_EVERY);
        }
        !self.stopped()
    }

    fn step(&self, step: Step) {
        self.update(|run| run.step = step);
        if let Some(hook) = &self.on_step {
            hook(step);
        }
    }

    /// The whole run, on its own thread.
    fn execute(&self, request: Started) {
        // Cleared however the run ends, a panic included, or an erase would wait for it for good.
        let _idle = Idle(&self.active);
        let payer = self.payer();
        if let Some(counting) = lock(&self.counting).as_mut() {
            counting.before.payer = Some(payer);
        }
        self.run_all(request.days.and_then(NonZeroU32::new), request.full);
        // What is left to read has changed.
        self.forget_estimate();
    }

    fn run_all(&self, days: Option<NonZeroU32>, full: bool) {
        // Files an earlier run kept aside and could not put back are put back first: the files
        // as they are now are half undone, and a copy of them must not take the place of the
        // aside one.
        if let Some(aside) = Before::load(&self.data_dir) {
            if aside.restore(&self.workspace) {
                let _ = fs::remove_file(self.data_dir.join(BEFORE_FILE));
            } else {
                self.finish(&End::Failed(
                    "the files an earlier run kept aside could not all be put back, so this run did not start; they stay aside".into(),
                ));
                return;
            }
        }
        let Ok(mut before) = Before::take(&self.workspace) else {
            self.finish(&End::Failed(
                "a file of the workspace could not be read, so the run did not start".into(),
            ));
            return;
        };
        // With no state of an earlier read there is nothing to take the new sessions from: the
        // read is a full one.
        let full = full || before.patterns.as_deref().and_then(last_read).is_none();
        if full {
            before.patterns = None;
        }
        // Without a copy of the files kept aside a run could not be undone, so it does not start.
        let mut end = if let Err(e) = before.keep(&self.data_dir) {
            eprintln!("setup: the files could not be kept aside: {e}");
            End::Failed("the files of the run could not be kept aside".into())
        } else {
            // A panic must not leave the run `going` for ever, with nothing to end it.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if !self.wait_for_sessions() {
                    return End::Cancelled;
                }
                self.work(days, full, before.findings.is_some(), &before)
            }));
            if result.is_err() {
                // `work` did not get to wait for the tool calls of the session.
                let _ = self.tools.wait(self.tool_wait);
            }
            result.unwrap_or_else(|_| End::Failed("an error inside Construct stopped it".into()))
        };
        // A run that is done has nothing to put back.
        if matches!(end, End::Done) || before.restore_run(&self.workspace) {
            let _ = fs::remove_file(self.data_dir.join(BEFORE_FILE));
        } else {
            // The copy stays aside with only the files still to be put back, and the next start
            // puts those back. A copy that cannot be written again would put back files that are
            // settled already, over what the person changed since: it is removed instead.
            end = if before.keep(&self.data_dir).is_ok() {
                End::Failed(
                    "the old files could not all be put back; they are kept aside and put back at the next start of the agent or of a run"
                        .into(),
                )
            } else {
                let _ = fs::remove_file(self.data_dir.join(BEFORE_FILE));
                End::Failed("the old files could not all be put back, and the copy of them could not be kept".into())
            };
        }
        self.finish(&end);
    }

    /// Records how a run ended.
    fn finish(&self, end: &End) {
        let usage = lock(&self.meter).total();
        // Whatever a run says of itself while its worker ends, a panic included, is the end of the
        // worker: it is kept as a run that was going, for the next worker to start again.
        if self.interrupted.load(Ordering::SeqCst) && !matches!(end, End::Done) && !self.cancelled()
        {
            self.update(|run| {
                run.count(usage.sent, usage.received);
                run.interrupted = true;
            });
            crate::diagnostics::Event::Setup("paused until the memory opens again").emit();
            return;
        }
        // A read that was not kept, or whose facts wait, has not built the profile again.
        let rebuilt = self
            .workspace
            .read_whole(pattern_calls::FILE, pattern_calls::MAX_FILE)
            .is_ok();
        self.update(|run| {
            run.count(usage.sent, usage.received);
            run.interrupted = false;
            if matches!(end, End::Done) && rebuilt && run.facts_waiting == 0 {
                run.wiped = false;
            }
            match end {
                End::Done => run.step = Step::Done,
                End::Cancelled => run.step = Step::Cancelled,
                End::Failed(reason) => {
                    run.step = Step::Failed;
                    run.error = Some(reason.clone());
                }
            }
        });
        let run = lock(&self.run).clone();
        // The line says how it ended and counts, from which the estimate can be drawn closer.
        crate::diagnostics::Event::SetupEnded {
            step: run.step.as_str(),
            sessions: run.sessions,
            text_bytes: run.text_bytes,
            seconds: run.spent.seconds,
            used: run.spent.used,
        }
        .emit();
    }

    /// Writes the session files of the period and counts them for the status; `Err` is how the run
    /// ends instead of going on.
    fn write_sessions(&self, days: Option<NonZeroU32>) -> Result<SessionFiles<'_>, End> {
        let sources = self.sources();
        let sink = FileSink::new(&self.data_dir);
        // A run that was started again shows the counts of before until it has passed them.
        let (sessions_before, bytes_before) = {
            let run = lock(&self.run);
            (run.sessions, run.text_bytes)
        };
        let mut count = (0, 0);
        let written = SessionFiles::write(
            &self.workspace,
            &sink,
            &sources,
            days,
            OffsetDateTime::now_utc(),
            &mut |sessions, bytes| {
                // Not saved: the answers read it from here, and a run that dies is `failed`.
                count = (sessions as u64, bytes);
                let mut run = lock(&self.run);
                run.sessions = count.0.max(sessions_before);
                run.text_bytes = count.1.max(bytes_before);
                drop(run);
                !self.stopped()
            },
        );
        let files = match written {
            Ok(Some(files)) => files,
            Ok(None) => return Err(End::Cancelled),
            Err(_) => {
                return Err(End::Failed("the session files could not be written".into()));
            }
        };
        {
            let mut run = lock(&self.run);
            (run.sessions, run.text_bytes) = count;
        }
        Ok(files)
    }

    fn work(&self, days: Option<NonZeroU32>, full: bool, again: bool, before: &Before) -> End {
        if let Some(hook) = &self.on_step {
            hook(Step::WritingFiles);
        }
        let files = match self.write_sessions(days) {
            Ok(files) => files,
            Err(end) => return end,
        };
        if files.sessions() == 0 {
            return End::Failed(
                "there is no session to read in this period: sessions nobody typed in (scripts, jobs of agents) are left out"
                    .into(),
            );
        }
        if let Some(roots) = &self.rules {
            // Only a help to the session: a failure here leaves the run as it was without it.
            let mut roots = roots.clone();
            roots.claude_on = self.settings.collects("claude-code");
            roots.codex_on = self.settings.collects("codex");
            if files.add_rules(&roots).is_err() {
                eprintln!("setup run: the rules files could not all be copied");
            }
        }
        if self.stopped() {
            return End::Cancelled;
        }
        self.wait_for_host();
        if self.stopped() {
            let _ = files.close();
            return End::Cancelled;
        }
        if full && let Some(end) = self.wipe_for_full_read() {
            let _ = files.close();
            return end;
        }
        self.step(Step::ReadingAndBuilding);
        if self.stopped() {
            return End::Cancelled;
        }
        let mut new_sessions = None;
        if let Some(ask) = &self.notes {
            match self.read_notes(ask.as_ref(), &files, full) {
                Ok(read) => new_sessions = Some(read),
                Err(end) => {
                    let _ = files.close();
                    return end;
                }
            }
        }
        // The notes are in the folder that `close` removes, so the profile is asked for now. A
        // read that took no session has no notes to build it from.
        let asked = if new_sessions == Some(0) {
            Err(String::new())
        } else {
            self.ask_profile()
        };
        let material = material::text(&self.workspace, files.listed());
        let outcome = self.session(again, material.as_deref());
        // A stopped session leaves the tool call it waited for running, and what that writes
        // lands later: it is waited for, so that the files are put back after it and the folder
        // that holds the person's text is removed after it.
        let settled = self.tools.wait(self.tool_wait);
        let _ = files.close();
        if !settled {
            return End::Failed(
                "a tool call of the session was still running when the session ended, so a file may have changed after the old ones were put back".into(),
            );
        }
        match outcome {
            Ok(Outcome::Done) if !self.stopped() => {}
            Ok(Outcome::Done | Outcome::Stopped) => return End::Cancelled,
            Err(reason) => return End::Failed(plain_reason(&reason)),
        }
        let left = match self.check_and_keep(before) {
            Ok(left) => left,
            Err(reason) => return End::Failed(reason.into()),
        };
        if !self.keep_facts(asked, before) {
            return End::Cancelled;
        }
        // Only a run that is done moves the baseline, so that one that is undone leaves it as it
        // was, as it leaves the dashboard.
        self.keep_baseline(&left);
        // The notes go with the session files, but only once the run is done: one that stopped or
        // failed leaves them for the next run to go on from.
        if self.notes.is_some() && session_notes::remove(&self.workspace).is_err() {
            eprintln!("setup: the notes could not be removed");
        }
        if let Some(feed) = &self.feed {
            feed.findings_changed();
        }
        End::Done
    }

    /// Drops the facts that wait for a later run: a profile that is built again from nothing has no
    /// use for them.
    fn drop_waiting_facts(&self) -> Result<(), String> {
        Outbox::clear(&self.data_dir)
            .map_err(|_| "the facts that were waiting could not be removed".to_owned())?;
        self.update(|run| {
            run.facts_waiting = 0;
            run.facts_error = None;
        });
        Ok(())
    }

    /// A full read builds the profile again from what it finds: the state of the last read and the
    /// facts that wait for a run to send them are dropped, so that every session is read again, and
    /// the profile of the person is wiped first, before anything is written to it, because the
    /// state says nothing true once the profile is gone. A run without facts has no profile to
    /// wipe, but still reads every session. The Time tracker and the agent's own stores are not
    /// touched. `Some` is how the run ends when the wipe fails.
    fn wipe_for_full_read(&self) -> Option<End> {
        // Without the notes no session is read for the patterns, so there is nothing to start over.
        self.notes.as_ref()?;
        let reason = self
            .workspace
            .remove_all(pattern_calls::FILE)
            .map_err(|_| "the state of the last read could not be removed".to_owned())
            .and_then(|()| self.drop_waiting_facts())
            .and_then(|()| match &self.facts {
                Some(manager) => manager
                    .wipe_profile(&|| self.update(|run| run.wiped = true), &|| !self.stopped()),
                None => Ok(()),
            })
            .err()?;
        Some(if self.stopped() {
            End::Cancelled
        } else {
            End::Failed(format!(
                "the profile could not be wiped, so nothing was read: {}",
                plain_reason(&reason)
            ))
        })
    }

    /// Reads the sessions of the files that are new for the patterns (see
    /// [`crate::pattern_calls`]), and writes their notes into the folder of the files. Answers how
    /// many sessions it read; `Err` is how the run ends instead of going on.
    fn read_notes(&self, ask: &dyn Ask, files: &SessionFiles<'_>, full: bool) -> Result<u64, End> {
        let meter = lock(&self.meter).clone();
        let read = self.unless_stopped(pattern_calls::read_new(
            &self.workspace,
            files.listed(),
            ask,
            session_notes::Limits::default(),
            &Reading(self),
            &meter,
            // No profile is handed over yet: the rebuild of the profile supplies it.
            &crate::session_guesses::Guessing::default(),
        ));
        let Some(read) = read else {
            return Err(End::Cancelled);
        };
        match read {
            Ok(report) if report.stopped => Err(End::Cancelled),
            Ok(report) => {
                // The run wrote the state, so a run that does not end `done` puts the old one back.
                self.workspace.note_left(pattern_calls::FILE);
                let new_sessions = report.new_sessions as u64;
                self.update(|run| {
                    run.read = Some(ReadRun {
                        full,
                        new_sessions,
                        patterns_written: report.rewritten.len() as u64,
                    });
                });
                Ok(new_sessions)
            }
            Err(session_notes::Error::Unavailable) => Err(End::Failed(
                "the model gave no answer while the sessions were read".into(),
            )),
            Err(session_notes::Error::Workspace) => Err(End::Failed(
                "the notes of the sessions could not be written".into(),
            )),
            Err(session_notes::Error::Refused) => {
                Err(End::Failed("the model refused to read the sessions".into()))
            }
        }
    }

    /// The setup session. While it runs the collection switch is looked at, and a session that
    /// would send text with collection off is stopped.
    fn session(&self, again: bool, material: Option<&str>) -> Result<Outcome, String> {
        let meter = lock(&self.meter).clone();
        if self.settings.harness() != Harness::ClaudeCode
            && let Some(counting) = lock(&self.counting).as_mut()
        {
            counting.own_from = Some(meter.total());
        }
        let over = AtomicBool::new(false);
        // The watcher ends however the session does, a panic included.
        std::thread::scope(|scope| {
            let _over = Over(&over);
            scope.spawn(|| {
                while !over.load(Ordering::SeqCst) {
                    if self.stopped() {
                        let _ = self.chat.stop(CONVERSATION);
                    }
                    std::thread::sleep(WATCH_EVERY);
                }
            });
            self.chat.setup_with(
                again,
                &meter,
                &self.tools,
                &|| self.stopped(),
                self,
                material,
            )
        })
    }
}

/// The read of the sessions of a run, which stops with it and tells it how far it is.
struct Reading<'a>(&'a Inner);

impl session_notes::Watch for Reading<'_> {
    fn stop(&self) -> bool {
        self.0.stopped()
    }

    fn progress(&self, read: usize, total: usize) {
        // Not saved: the answers read it from here.
        lock(&self.0.run).progress = Some((read as u64, total as u64));
    }
}

impl SetupFiles for Inner {
    /// What [`Inner::check_files`] finds wrong, said to a session; `None` when nothing is.
    fn problems(&self) -> Option<Wrong> {
        let (first, rest) = self.check_files().err()?;
        let all = || std::iter::once(&first).chain(&rest);
        Some(Wrong {
            told: all().map(Problem::told).collect::<Vec<_>>().join(" "),
            unwritten: all().any(|p| matches!(p, Problem::NoFindings | Problem::NoDashboard)),
        })
    }

    fn wrote(&self, path: &str) {
        self.workspace.note_left(path);
    }

    fn used(&self, used: Used) {
        // Numbers only, for the question of what a run spent its tokens on.
        eprintln!(
            "setup run: dashboard session in={} out={} cost={:.4}",
            used.prompt, used.answer, used.usd
        );
        if let Some(counting) = lock(&self.counting).as_mut() {
            counting.session = counting.session.plus(used);
        }
    }
}

/// What is wrong in a file the session wrote.
enum Problem {
    NoFindings,
    FindingsNotObject,
    /// The status reads the report with the limit of `MAX_REPORT`: one it could not read is
    /// refused, so that it is not left in the workspace.
    ReportUnreadable,
    NoDashboard,
    DashboardNotJson,
    DashboardInvalid(Violation),
}

impl Problem {
    /// The reason a run that leaves it fails with.
    fn reason(&self) -> &'static str {
        match self {
            Self::NoFindings => "the session wrote no findings",
            Self::FindingsNotObject => "the findings the session wrote are not a JSON object",
            Self::ReportUnreadable => "the report the session wrote is too long, or not text",
            Self::NoDashboard => "the session left no dashboard",
            Self::DashboardNotJson | Self::DashboardInvalid(_) => {
                "the dashboard the session wrote does not pass its type"
            }
        }
    }

    /// What the session is told, so that it fixes it.
    fn told(&self) -> String {
        match self {
            Self::NoFindings => format!("`{FINDINGS_FILE}` is missing or cannot be read."),
            Self::FindingsNotObject => format!("`{FINDINGS_FILE}` is not a JSON object."),
            Self::ReportUnreadable => format!(
                "`{REPORT_FILE}` is longer than {} KB, or not text.",
                MAX_REPORT / 1024
            ),
            Self::NoDashboard => format!("`{ACTIVITY_FILE}` is missing or cannot be read."),
            Self::DashboardNotJson => format!("`{ACTIVITY_FILE}` is not JSON."),
            Self::DashboardInvalid(violation) => {
                format!("`{ACTIVITY_FILE}` does not pass its type: {violation}.")
            }
        }
    }
}

impl Inner {
    /// Checks the files the session wrote: the text and the document of the dashboard, or every
    /// problem found, in the order of the files: the first, and the rest.
    fn check_files(&self) -> Result<(String, Value), (Problem, Vec<Problem>)> {
        let mut problems = Vec::new();
        match self.workspace.read_whole(FINDINGS_FILE, MAX_FINDINGS) {
            Ok(findings) => match serde_json::from_str::<Value>(&findings) {
                Ok(value) if value.is_object() => {}
                // Empty or cut off: what is missing is not in the file to be put right.
                Err(e) if e.is_eof() => problems.push(Problem::NoFindings),
                _ => problems.push(Problem::FindingsNotObject),
            },
            Err(_) => problems.push(Problem::NoFindings),
        }
        match self.workspace.read_whole(REPORT_FILE, MAX_REPORT) {
            Ok(_) | Err(WorkspaceError::NotFound) => {}
            Err(_) => problems.push(Problem::ReportUnreadable),
        }
        match self.dashboard_written() {
            Ok(dashboard) if problems.is_empty() => Ok(dashboard),
            Ok(_) => Err((problems.remove(0), problems)),
            Err(problem) => {
                problems.push(problem);
                Err((problems.remove(0), problems))
            }
        }
    }

    /// The text and the document of the dashboard the session wrote.
    fn dashboard_written(&self) -> Result<(String, Value), Problem> {
        let text = self
            .workspace
            .read_whole(ACTIVITY_FILE, MAX_BYTES)
            .map_err(|_| Problem::NoDashboard)?;
        let document = serde_json::from_str::<Value>(&text).map_err(|e| {
            if e.is_eof() {
                Problem::NoDashboard
            } else {
                Problem::DashboardNotJson
            }
        })?;
        validate_activity(&document).map_err(Problem::DashboardInvalid)?;
        Ok((text, document))
    }

    /// Checks what the session wrote, and leaves the layout of the dashboard as it was before the
    /// run (see [`merge::page`]). Answers the text of the dashboard that is left.
    fn check_and_keep(&self, before: &Before) -> Result<String, &'static str> {
        let (dashboard, document) = self.check_files().map_err(|(first, _)| first.reason())?;
        let baseline = fs::read_to_string(self.data_dir.join(BASELINE_FILE)).ok();
        let page = merge::page(before.dashboard.as_deref(), baseline.as_deref(), &document);
        if page == document {
            return Ok(dashboard);
        }
        let mut text = serde_json::to_string_pretty(&page)
            .map_err(|_| "the dashboard could not be written")?;
        text.push('\n');
        if text.len() as u64 > MAX_BYTES {
            return Err("the dashboard would be too long with the person's changes");
        }
        self.workspace
            .write(ACTIVITY_FILE, &text)
            .map_err(|_| "the dashboard could not be written")?;
        // The run wrote this too: a later failure puts the old page back over it.
        self.workspace.note_left(ACTIVITY_FILE);
        Ok(text)
    }

    /// What a run that is done leaves is what the next run measures the person's changes from.
    /// A baseline that cannot be written is removed: an old one would tell the next run that what
    /// the person changed is what the session wrote since. With none, every project that is hidden
    /// or named on the page of the last run counts as the person's, which keeps their changes and
    /// freezes the session's earlier ones: the price of a missing baseline.
    fn keep_baseline(&self, dashboard: &str) {
        let file = self.data_dir.join(BASELINE_FILE);
        if let Err(e) = write_private(&file, dashboard.as_bytes()) {
            eprintln!("setup: the baseline of the dashboard could not be saved: {e}");
            let _ = fs::remove_file(file);
        }
    }

    /// Sends what the run found to the facts route: the findings, the profile the model built, the
    /// patterns that are new as facts, and a correction for each fact of a pattern that was written
    /// again or no longer holds (the state of the read before the run is in `before`); the new
    /// text of a replace that finds no fact to replace is sent as a fact. The facts an earlier run
    /// found and the host did not take go first.
    ///
    /// A host that does not take them does not undo the run, and the read stays: what it did not
    /// take is kept (see [`outbox`]) for the next run, and the status says how many wait and why.
    /// A fact the host refuses for itself is dropped and the rest goes on; the status says how
    /// many were dropped.
    /// The state of the read is removed, and the next read is a full one, only when it is not true
    /// of the profile whatever is sent later: the profile or its kinds could not be built, or what
    /// waits could not be kept. Answers `false` when the run was stopped meanwhile; what waited
    /// stays as it was then.
    fn keep_facts(&self, asked: Result<profile_build::Built, String>, before: &Before) -> bool {
        let mut lines = self
            .workspace
            .read_whole(FINDINGS_FILE, MAX_FINDINGS)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|findings| facts::lines(&findings))
            .unwrap_or_default();
        let mut built_error = None;
        let mut kinds = Vec::new();
        match (&self.facts, asked) {
            (Some(manager), Ok(built)) => {
                // A stop that came after the session ended changes nothing in the host.
                if self.stopped() {
                    return false;
                }
                let added = built.kinds.is_empty()
                    || match manager
                        .change_profile_schema(&profile_build::schema_changes(&built.kinds))
                    {
                        Ok(()) => true,
                        Err(reason) => {
                            built_error = Some(format!(
                                "the kinds of the profile could not be added: {}",
                                plain_reason(&reason)
                            ));
                            false
                        }
                    };
                // A kind that is not there cannot be named for a pattern.
                if added {
                    kinds = built.kinds;
                }
                lines.extend(built.statements);
            }
            (_, Err(error)) if !error.is_empty() => built_error = Some(error),
            _ => {}
        }
        let held = before
            .patterns
            .as_deref()
            .and_then(last_read)
            .unwrap_or_default();
        let (patterns, corrections) =
            facts::pattern_facts(&held, &pattern_calls::load(&self.workspace), &kinds);
        lines.extend(patterns);
        // A file of waiting facts that cannot be read is dropped, and nothing says what the read
        // lost: it starts again.
        let mut problem = built_error;
        let mut waiting = Outbox::load(&self.data_dir).unwrap_or_else(|()| {
            let _ = Outbox::clear(&self.data_dir);
            problem.get_or_insert_with(|| "the facts that were waiting could not be read".into());
            Outbox::default()
        });
        if lines.is_empty() && corrections.is_empty() && waiting.is_empty() {
            if let Some(error) = problem {
                self.facts_failed(error);
            }
            return !self.stopped();
        }
        let Some(manager) = &self.facts else {
            self.facts_failed("facts are not available".into());
            return !self.stopped();
        };
        let waited = waiting.count();
        waiting.add(corrections, lines);
        let sent = self.counting_facts(|| waiting.send(manager, &|| !self.stopped()));
        // Read once: a run that was stopped is undone, and leaves what waited as it was.
        let stopped = self.stopped();
        let mut forget = problem.is_some();
        let mut error = sent.error.or(problem);
        if let Some(refused) = sent.refused {
            // Dropped, and no reason to forget the read: a full read would be refused the same.
            let noted = format!(
                "the host refused {} of the facts and they were dropped: {}",
                refused.count, refused.reason
            );
            error = Some(match error {
                Some(error) => format!("{error}; {noted}"),
                None => noted,
            });
        }
        if !stopped && waiting.keep(&self.data_dir).is_err() {
            // What waits cannot be sent later, so the read cannot be kept.
            error.get_or_insert_with(|| "the facts that wait could not be kept".into());
            forget = true;
        }
        let left = if stopped { waited } else { waiting.count() };
        self.update(|run| {
            run.facts_stored = Some(sent.stored);
            run.facts_waiting = left;
            run.facts_error = error;
        });
        if forget {
            self.forget_read();
        }
        !stopped
    }

    /// Keeps why the profile did not get what the run found, and forgets the read.
    fn facts_failed(&self, error: String) {
        self.update(|run| run.facts_error = Some(error));
        self.forget_read();
    }

    /// Removes the state of the read: the profile is not as it says, so the next read starts again.
    fn forget_read(&self) {
        if self.workspace.remove_all(pattern_calls::FILE).is_err() {
            eprintln!("setup: the state of the read could not be removed");
        }
    }

    /// The profile the model builds from the notes, the patterns and the rules, for the kinds the
    /// person's schema does not have yet. Nothing is changed here: the kinds are added once the
    /// run is kept. An empty error means there was nothing to ask.
    fn ask_profile(&self) -> Result<profile_build::Built, String> {
        let (Some(manager), Some(ask)) =
            (&self.facts, self.profile.as_ref().or(self.notes.as_ref()))
        else {
            return Err(String::new());
        };
        let guesses = crate::session_guesses::merge(&self.workspace)
            .map_err(|_| "the patterns could not be read".to_owned())?;
        let existing = manager
            .profile_kinds()
            .map_err(|reason| plain_reason(&reason))?;
        let meter = lock(&self.meter).clone();
        // A run that is stopped here is ended by the session, which does not start.
        self.unless_stopped(profile_build::build(
            &self.workspace,
            &guesses,
            &existing,
            ask.as_ref(),
            &meter,
        ))
        .ok_or_else(String::new)?
        .map_err(|_| "the profile could not be built from the notes".to_owned())
    }
}

/// How long an erase waits for a run it has stopped to end.
const ERASE_WAIT: Duration = Duration::from_secs(60);

/// The job keeps things about the person in the data directory that the files of the workspace do
/// not: the dashboard the last run left, and the files a run keeps aside while it goes. An erase
/// stops a run that goes, waits for it, and removes these, the notes a stopped or failed run kept,
/// the state of the last read, the facts that wait for a run to send them and the state of the last
/// run. The files
/// of the workspace (the dashboard, the findings, the report) are the person's own and stay, as
/// the workspace does for the erase of the rest. Files a run kept aside are put back before they
/// are removed; when that fails they stay, and the store is reported as not erased.
impl OwnStore for SetupJob {
    fn name(&self) -> &'static str {
        "the dashboard setup"
    }

    fn erase(&self) -> Result<(), String> {
        let inner = &self.inner;
        if lock(&inner.run).step.running() {
            inner.cancel.store(true, Ordering::SeqCst);
            let _ = inner.chat.stop(CONVERSATION);
        }
        let end = std::time::Instant::now() + ERASE_WAIT;
        while inner.active.load(Ordering::SeqCst) {
            if std::time::Instant::now() >= end {
                return Err("a setup run did not end".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // Files a run kept aside and could not put back are the only copy of the person's own: they
        // are put back first, and when that fails they are kept and the store is not erased.
        if let Some(aside) = Before::load(&inner.data_dir)
            && !aside.restore(&inner.workspace)
        {
            return Err(
                "files an earlier run kept aside could not be put back, so they are kept".into(),
            );
        }
        inner.forget_estimate();
        // What a read left says the sessions were read into a profile that an erase empties.
        if inner.workspace.remove_all(pattern_calls::FILE).is_err() {
            return Err("the state of the read could not be removed".into());
        }
        for file in [BASELINE_FILE, BEFORE_FILE, STATE_FILE, outbox::FILE] {
            for name in [file.to_owned(), file.replace(".json", ".tmp")] {
                match fs::remove_file(inner.data_dir.join(name)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err("a file of the setup could not be removed".into()),
                }
            }
        }
        // The notes of a run that stopped or failed hold the person's quotes: they go too.
        if session_notes::remove(&inner.workspace).is_err() {
            return Err("the notes of the sessions could not be removed".into());
        }
        *lock(&inner.run) = Run::default();
        Ok(())
    }
}

/// Marks the thread of a run as no longer at work when it is dropped.
struct Idle<'a>(&'a AtomicBool);

impl Drop for Idle<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Ends the watcher of a session when it is dropped.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// The reason of a failed session in words for the person; it never holds what the provider said.
fn plain_reason(reason: &str) -> String {
    match reason {
        "no model" => "no model is set: save its address, name and key in the settings".into(),
        "no tools" => "the setup has no tools to read and write the files".into(),
        other => format!("the session failed: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_of_the_chat_is_said_in_plain_words() {
        assert!(plain_reason("no model").starts_with("no model is set"));
        assert!(plain_reason("no tools").contains("no tools"));
        assert_eq!(plain_reason("timeout"), "the session failed: timeout");
    }
}
