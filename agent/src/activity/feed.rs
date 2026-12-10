//! Keeps the activity store up to date while the follower writes records.
//!
//! The follower pushes every record it stores to a [`Feed`], a queue that never blocks: the
//! read loop only takes a short lock. A task of its own ([`Feed::run`]) builds the store from
//! the record files first, in the background, and then applies the queued records one by one.
//! A write that fails is counted and tried again; a record that keeps failing, and a queue that
//! overflowed, are made good by building the store again from the files, which stay the single
//! source.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use connectors::Record;
use tokio::sync::Notify;

use super::Store;
use super::findings::Findings;
use super::rules::Look;
use crate::chat_match::ChatIndex;
use crate::records::{FileSink, Recorder};
use crate::screen::{self, Line};
use crate::sync::lock;
use crate::workspace::Workspace;

/// Records the queue holds, and the bytes of text they carry (a turn is queued whole, for the
/// store keys it by a hash of its text). A push past either limit is dropped, and the next turn
/// of the task builds the store again from the files, which hold what the queue lost.
const MAX_QUEUED: usize = 100_000;
/// The runs of screen samples the queue holds. A run that grows replaces its own entry, so the
/// queue is bounded by the runs that were not applied yet.
const MAX_QUEUED_RUNS: usize = 10_000;
/// The looks at the screen the queue holds, which come one in about forty seconds.
const MAX_QUEUED_LOOKS: usize = 10_000;
/// The most turn text the queue holds.
const MAX_QUEUED_BYTES: usize = 64 * 1024 * 1024;
/// The file of the setup findings in the workspace.
pub(crate) const FINDINGS_FILE: &str = "findings.json";
/// How often the file of the findings is looked at while no record comes.
pub const FINDINGS_POLL: Duration = Duration::from_secs(5);

/// The pause after the next failed build: the first one after a build that worked, then twice
/// the last, up to [`MAX_REBUILD_RETRY`].
fn next_rebuild_pause(last: Duration, built: bool) -> Duration {
    if built {
        REBUILD_RETRY
    } else {
        (last * 2).min(MAX_REBUILD_RETRY)
    }
}

/// What a queued record costs besides its text, roughly.
const RECORD_OVERHEAD: usize = 256;
/// Tries a record gets before the store is built again instead. One writer talks to a local
/// socket, so the pauses need no jitter; a longer outage is the build's to ride out.
const MAX_ATTEMPTS: u32 = 5;
/// Pause after a failed write; it doubles on every try.
const FIRST_RETRY: Duration = Duration::from_millis(500);
/// Pause after a failed build; it doubles on every failure, up to [`MAX_REBUILD_RETRY`], so a
/// record the database always refuses does not make the agent read all history every 30 s.
const REBUILD_RETRY: Duration = Duration::from_secs(30);
/// The longest pause between two builds.
const MAX_REBUILD_RETRY: Duration = Duration::from_mins(10);

/// Where the store is, as `status` tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The database is not up yet.
    Waiting,
    /// The store is being built from the record files.
    ReadingHistory,
    /// Records are applied as they arrive.
    Ready,
    /// The store is behind and the last build failed; the task tries again.
    Behind,
    /// The store cannot be opened; the agent runs without it.
    Off,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::ReadingHistory => "reading_history",
            Self::Ready => "ready",
            Self::Behind => "behind",
            Self::Off => "off",
        }
    }
}

/// How far the store is, for the dashboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    /// The store is being built from the record files; `records_done` of them are read.
    Reading { records_done: u64 },
    /// The store can be read.
    Ready,
    /// The store cannot be read and is not being built.
    Unavailable,
}

/// What a queued record costs: its text and a fixed share for the rest.
fn weight(record: &Record) -> usize {
    RECORD_OVERHEAD
        + match record {
            Record::Turn(turn) => turn.text.len(),
            _ => 0,
        }
}

struct Queue {
    records: VecDeque<Record>,
    /// The latest state of each run of screen samples not applied yet, by its first sample.
    runs: BTreeMap<String, Line>,
    /// The looks at the screen not applied yet, in the order they were taken.
    looks: VecDeque<Look>,
    /// Bytes the queued records weigh, as [`weight`] counts them.
    bytes: usize,
    /// The store may miss records: the queue overflowed or a record could not be applied.
    stale: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Notify,
    state: Mutex<(Phase, Option<String>)>,
    /// Records of the current build that were read.
    history_done: AtomicU64,
    /// Writes that failed, since the agent started.
    failed_writes: AtomicU64,
    /// The store, once a build of it has finished, for the answers that read it.
    store: Mutex<Option<Store>>,
    /// The workspace that holds the findings of the setup, when there is one.
    findings: Mutex<Option<Arc<Workspace>>>,
    /// How many times the file of the findings was read.
    findings_reads: AtomicU64,
    /// Held while a forgotten activity is added to its file.
    forgetting: Mutex<()>,
    /// The store [`Feed::run`] works on, from the moment the task starts, built or not.
    opened: Mutex<Option<Store>>,
    /// How long the feed waits before it looks at the findings by itself, in milliseconds.
    findings_poll: AtomicU64,
    /// Set when the findings file has just changed: the next look is not held back.
    look_now: AtomicBool,
    /// The urgent requests, once the agent has opened them.
    urgent: Mutex<Option<super::urgent::Urgent>>,
    /// The words of the chats on this computer, which the looks at the screen name a chat by. It
    /// learns from every turn pushed, whatever the store is doing.
    chats: Mutex<Option<Arc<ChatIndex>>>,
}

/// The queue between the follower and the activity store, and what `status` shows of it.
#[derive(Clone)]
pub struct Feed(Arc<Shared>);

impl Default for Feed {
    fn default() -> Self {
        Self::new()
    }
}

impl Feed {
    /// An empty feed. The store is built from the files first.
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(Shared {
            queue: Mutex::new(Queue {
                records: VecDeque::new(),
                runs: BTreeMap::new(),
                looks: VecDeque::new(),
                bytes: 0,
                stale: true,
            }),
            wake: Notify::new(),
            state: Mutex::new((Phase::Waiting, None)),
            history_done: AtomicU64::new(0),
            failed_writes: AtomicU64::new(0),
            store: Mutex::new(None),
            findings: Mutex::new(None),
            findings_reads: AtomicU64::new(0),
            forgetting: Mutex::new(()),
            opened: Mutex::new(None),
            findings_poll: AtomicU64::new(FINDINGS_POLL.as_secs() * 1000),
            look_now: AtomicBool::new(false),
            urgent: Mutex::new(None),
            chats: Mutex::new(None),
        }))
    }

    /// Has every turn pushed from now on taught to `chats`, so that a look at the screen can name
    /// the chat a window shows by it.
    pub fn set_chats(&self, chats: Arc<ChatIndex>) {
        *lock(&self.0.chats) = Some(chats);
    }

    /// The words of the chats once they are set: the erasure clears them with the rest.
    #[must_use]
    pub fn chats(&self) -> Option<Arc<ChatIndex>> {
        lock(&self.0.chats).clone()
    }

    /// Remembers the urgent requests, which the numbers take time for.
    pub fn set_urgent(&self, urgent: super::urgent::Urgent) {
        *lock(&self.0.urgent) = Some(urgent);
    }

    /// What the PM told the agent, once it is set.
    #[must_use]
    pub fn urgent(&self) -> Option<super::urgent::Urgent> {
        lock(&self.0.urgent).clone()
    }

    /// The urgent requests now; none until [`Feed::set_urgent`].
    #[must_use]
    pub fn urgent_requests(&self) -> Vec<super::urgent::Request> {
        lock(&self.0.urgent)
            .as_ref()
            .map(super::urgent::Urgent::list)
            .unwrap_or_default()
    }

    /// Remembers the workspace that holds `findings.json`; [`Feed::run`] reads the file from it.
    pub fn watch_findings(&self, workspace: Arc<Workspace>) {
        *lock(&self.0.findings) = Some(workspace);
    }

    fn findings_poll(&self) -> Duration {
        Duration::from_millis(self.0.findings_poll.load(Ordering::Relaxed))
    }

    /// How long the feed waits before it looks at the findings by itself; for the tests, which
    /// make it long to see that a change is read because the feed was told of it.
    pub fn set_findings_poll(&self, every: Duration) {
        let millis = u64::try_from(every.as_millis()).unwrap_or(u64::MAX);
        self.0.findings_poll.store(millis, Ordering::Relaxed);
    }

    /// Tells the feed that the findings file has just changed, so it reads it now and does not
    /// wait for its next look.
    pub fn findings_changed(&self) {
        self.0.look_now.store(true, Ordering::SeqCst);
        self.0.wake.notify_one();
    }

    /// Gives the store the findings in the workspace when they are not the ones it has, looking
    /// at the file at most every [`FINDINGS_POLL`]. A missing file holds no findings. A file that
    /// cannot be used (too long, unreadable, not a JSON object, for example half written) leaves
    /// the last good findings in place, and is logged once; the next change is read as usual. Only
    /// the sessions the change touches are assigned again.
    async fn refresh_findings(&self, store: &Store, watch: &mut FindingsWatch) {
        let Some(workspace) = lock(&self.0.findings).clone() else {
            return;
        };
        let told = self.0.look_now.swap(false, Ordering::SeqCst);
        if !told
            && watch
                .checked
                .is_some_and(|at| at.elapsed() < self.findings_poll())
        {
            return;
        }
        watch.checked = Some(Instant::now());
        self.0.findings_reads.fetch_add(1, Ordering::Relaxed);
        let read = tokio::task::spawn_blocking(move || {
            let findings =
                workspace.read_whole(FINDINGS_FILE, crate::dashboard_document::MAX_BYTES);
            // The labels the agent made itself; a missing or unreadable file holds none.
            let labels = workspace
                .read_whole(
                    super::label::LABELS_FILE,
                    crate::dashboard_document::MAX_BYTES,
                )
                .unwrap_or_default();
            // What the person forgot; a file that cannot be read is kept out of the way below,
            // not taken for an empty one.
            let forgotten = super::forgotten::Forgotten::load(&workspace);
            (findings, labels, forgotten)
        })
        .await;
        let (text, labels, forgotten) = match read {
            Ok((Ok(text), labels, forgotten)) => (text, labels, forgotten),
            Ok((Err(crate::workspace::Error::NotFound), labels, forgotten)) => {
                (String::new(), labels, forgotten)
            }
            Ok((Err(e), _, _)) => return Self::unusable(watch, &format!("{e}")),
            Err(_) => return,
        };
        // A forgotten list that cannot be used leaves the last good findings in place.
        let forgotten = match forgotten {
            Ok(forgotten) => forgotten,
            Err(why) => return Self::unusable(watch, &why),
        };
        // What was applied is all three files: a change in any is read.
        let seen = format!("{text}\0{labels}\0{}", forgotten.text());
        if watch.seen.as_deref() == Some(seen.as_str()) {
            return;
        }
        let findings = if text.is_empty() {
            Findings::default()
        } else if let Some(found) = Findings::try_parse(&text) {
            found
        } else {
            watch.seen = Some(seen);
            return Self::unusable(watch, "it is not a JSON object");
        };
        let findings = match serde_json::from_str::<serde_json::Value>(&labels) {
            Ok(root) => findings.with_labels(super::tasks::parse(&root)),
            Err(_) => findings,
        }
        .without_forgotten(&forgotten);
        match store.set_findings(findings).await {
            Ok(changed) => {
                Self::log(&format!(
                    "setup findings read, {} sessions assigned again",
                    changed.len()
                ));
                watch.seen = Some(seen);
            }
            // The next look tries again.
            Err(e) => Self::log(&format!("setup findings not applied: {e}")),
        }
    }

    /// Forgets an activity: the tasks the Time tracker counts under it now count as not classified,
    /// and the time stays. Sessions labelled with the activity later count under it again. Answers
    /// how many sessions it was taken off.
    ///
    /// # Errors
    /// The reason, in plain words: the name cannot be forgotten, there is no workspace or store to
    /// work on yet, or the file could not be saved.
    pub fn forget_activity(&self, activity: &str) -> Result<usize, String> {
        use super::forgotten::Forgotten;
        if !Forgotten::can_forget(activity) {
            return Err("that name is not an activity that can be forgotten".to_owned());
        }
        let workspace = lock(&self.0.findings)
            .clone()
            .ok_or("the activity time has no workspace")?;
        let store = self.readable_store().map_err(str::to_owned)?;
        // One at a time, so two forgets do not write over each other.
        let _one = lock(&self.0.forgetting);
        let sessions = store.sessions_of_activity(activity);
        let mut forgotten = Forgotten::load(&workspace)?;
        let count = sessions.len();
        forgotten.add(activity, sessions);
        // A long list follows the sessions there are, so it does not grow without end.
        forgotten.prune(|tool, session| store.has_tasks(tool, session));
        forgotten.save(&workspace)?;
        self.findings_changed();
        Ok(count)
    }

    /// How many times the file of the findings was read. Only the tests use it, to tell that a
    /// look was made after a write.
    #[doc(hidden)]
    #[must_use]
    pub fn findings_reads(&self) -> u64 {
        self.0.findings_reads.load(Ordering::Relaxed)
    }

    fn unusable(watch: &mut FindingsWatch, why: &str) {
        if watch.complained.as_deref() != Some(why) {
            Self::log(&format!("setup findings kept as they were: {why}"));
            watch.complained = Some(why.to_owned());
        }
    }

    /// What the sinks that write record files call with each new record.
    #[must_use]
    pub fn recorder(&self) -> Recorder {
        let feed = self.clone();
        Arc::new(move |record| feed.push(record))
    }

    /// Like [`Feed::recorder`], for a sink that stores its records whether collection is on or
    /// off (the chat): a record is pushed only while `counts` says so when it is stored. A build
    /// reads the files and counts them all.
    #[must_use]
    pub fn recorder_while(&self, counts: impl Fn() -> bool + Send + Sync + 'static) -> Recorder {
        let feed = self.clone();
        Arc::new(move |record| {
            if counts() {
                feed.push(record);
            }
        })
    }

    /// Queues a record that is on the disk. It never waits for the store. A record the store
    /// ignores is not queued, and none is while nothing drains the queue: before the first build,
    /// while a failed build waits to be tried again, and when the store cannot be opened (the
    /// build reads the files).
    pub fn push(&self, record: &Record) {
        if let Some(chats) = lock(&self.0.chats).as_ref() {
            chats.learn(record);
        }
        if !super::is_activity(record)
            || matches!(
                lock(&self.0.state).0,
                Phase::Waiting | Phase::Behind | Phase::Off
            )
        {
            return;
        }
        {
            let mut queue = lock(&self.0.queue);
            let bytes = weight(record);
            if queue.records.len() >= MAX_QUEUED || queue.bytes + bytes > MAX_QUEUED_BYTES {
                queue.stale = true;
            } else {
                queue.bytes += bytes;
                queue.records.push_back(record.clone());
            }
        }
        self.0.wake.notify_one();
    }

    /// What the screen sampler calls with the open run each time it stores a sample. Like
    /// [`Feed::push`] it never waits for the store.
    #[must_use]
    pub fn screen_observer(&self) -> screen::Observer {
        let feed = self.clone();
        Arc::new(move |line| feed.push_run(line))
    }

    /// What the sampler of the looks calls with each look it has written. Like
    /// [`Feed::push`] it never waits for the store.
    #[must_use]
    pub fn look_observer(&self) -> crate::looks::Observer {
        let feed = self.clone();
        Arc::new(move |look| feed.push_look(look))
    }

    /// Queues a look at the screen that is on the disk.
    pub fn push_look(&self, look: &Look) {
        if matches!(
            lock(&self.0.state).0,
            Phase::Waiting | Phase::Behind | Phase::Off
        ) {
            return;
        }
        {
            let mut queue = lock(&self.0.queue);
            if queue.looks.len() >= MAX_QUEUED_LOOKS {
                queue.stale = true;
            } else {
                queue.looks.push_back(look.clone());
            }
        }
        self.0.wake.notify_one();
    }

    /// Queues a run of screen samples that is on the disk; a later state of the same run
    /// replaces it.
    pub fn push_run(&self, line: &Line) {
        if matches!(
            lock(&self.0.state).0,
            Phase::Waiting | Phase::Behind | Phase::Off
        ) {
            return;
        }
        {
            let mut queue = lock(&self.0.queue);
            if queue.runs.len() >= MAX_QUEUED_RUNS && !queue.runs.contains_key(&line.time) {
                queue.stale = true;
            } else {
                queue.runs.insert(line.time.clone(), line.clone());
            }
        }
        self.0.wake.notify_one();
    }

    /// The store to read from, once a build of it has finished. While the store is behind it still
    /// holds the last good state, which the answer is then of.
    ///
    /// # Errors
    /// The reason, in plain words, that there is nothing to read yet.
    pub fn readable_store(&self) -> Result<Store, &'static str> {
        let phase = lock(&self.0.state).0;
        match phase {
            Phase::Ready | Phase::Behind => lock(&self.0.store)
                .clone()
                .ok_or("the activity time is not ready"),
            Phase::Waiting | Phase::ReadingHistory => Err("the activity time is being built"),
            Phase::Off => Err("the activity time is not available"),
        }
    }

    /// How far the store is. Before the first build has started it counts as reading, with no
    /// record done.
    #[must_use]
    pub fn readiness(&self) -> Readiness {
        let phase = lock(&self.0.state).0;
        let built = lock(&self.0.store).is_some();
        match phase {
            Phase::Waiting | Phase::ReadingHistory => Readiness::Reading {
                records_done: self.0.history_done.load(Ordering::Relaxed),
            },
            Phase::Ready | Phase::Behind if built => Readiness::Ready,
            Phase::Ready | Phase::Behind | Phase::Off => Readiness::Unavailable,
        }
    }

    /// Says the store cannot be opened, with the reason.
    pub fn off(&self, reason: &str) {
        self.set(Phase::Off, Some(reason.to_owned()));
    }

    fn log(message: &str) {
        eprintln!("activity store: {message}");
    }

    /// The `activity` object of the `status` answer.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let (phase, error) = lock(&self.0.state).clone();
        let mut value = serde_json::json!({ "state": phase.as_str() });
        if phase == Phase::ReadingHistory {
            value["records_done"] = self.0.history_done.load(Ordering::Relaxed).into();
        }
        let failed = self.0.failed_writes.load(Ordering::Relaxed);
        if failed > 0 {
            value["failed_writes"] = failed.into();
        }
        if let Some(error) = error {
            value["error"] = error.into();
        }
        value
    }

    fn set(&self, phase: Phase, error: Option<String>) {
        *lock(&self.0.state) = (phase, error);
    }

    fn set_error(&self, error: Option<String>) {
        lock(&self.0.state).1 = error;
    }

    /// The next queued record; when the store may miss some, a build is due instead and the
    /// queue is emptied, for the files hold all that was queued before it.
    fn next(&self) -> Next {
        let mut queue = lock(&self.0.queue);
        if queue.stale {
            queue.stale = false;
            queue.records.clear();
            queue.runs.clear();
            queue.looks.clear();
            queue.bytes = 0;
            return Next::Rebuild;
        }
        if let Some(record) = queue.records.pop_front() {
            queue.bytes -= weight(&record);
            return Next::Record(record);
        }
        if let Some(look) = queue.looks.pop_front() {
            return Next::Look(look);
        }
        match queue.runs.pop_first() {
            Some((_, line)) => Next::Run(line),
            None => Next::Empty,
        }
    }

    fn mark_stale(&self) {
        lock(&self.0.queue).stale = true;
    }

    /// Removes every row of the store, for the person's erasure, after the record files are gone.
    /// What is queued is dropped, and the store is built again from the files, which are empty,
    /// so a record that was being applied meanwhile does not stay. A store that is not open yet
    /// holds nothing that can be read: its first build reads the files.
    ///
    /// # Errors
    /// The reason the rows could not be removed.
    async fn erase(&self) -> Result<(), String> {
        {
            let mut queue = lock(&self.0.queue);
            queue.records.clear();
            queue.runs.clear();
            queue.looks.clear();
            queue.bytes = 0;
            queue.stale = true;
        }
        let store = lock(&self.0.opened).clone();
        let cleared = match store {
            Some(store) => store.clear().await.map_err(|e| e.to_string()),
            None => Ok(()),
        };
        self.0.wake.notify_one();
        cleared
    }

    /// Builds the store from the files, with the count of records read shown in `status`.
    async fn rebuild(&self, store: &Store, files: &FileSink, retry: Duration) -> bool {
        self.0.history_done.store(0, Ordering::Relaxed);
        self.set(Phase::ReadingHistory, None);
        Self::log("building from the record files");
        match store.rebuild_counting(files, &self.0.history_done).await {
            Ok(applied) => {
                Self::log(&format!("ready: {applied} records applied"));
                *lock(&self.0.store) = Some(store.clone());
                self.set(Phase::Ready, None);
                true
            }
            Err(e) => {
                Self::log(&format!(
                    "build failed, trying again in {} s: {e}",
                    retry.as_secs()
                ));
                self.0.failed_writes.fetch_add(1, Ordering::Relaxed);
                self.set(Phase::Behind, Some(e.to_string()));
                false
            }
        }
    }

    /// Runs a write on the store, trying again after a pause; `None` when it keeps failing.
    async fn retry<T, Fut>(&self, what: &str, mut write: impl FnMut() -> Fut) -> Option<T>
    where
        Fut: std::future::Future<Output = Result<T, crate::database::Error>>,
    {
        let mut pause = FIRST_RETRY;
        for attempt in 1..=MAX_ATTEMPTS {
            match write().await {
                Ok(done) => {
                    self.set_error(None);
                    return Some(done);
                }
                Err(e) => {
                    self.0.failed_writes.fetch_add(1, Ordering::Relaxed);
                    self.set_error(Some(e.to_string()));
                    Self::log(&format!(
                        "write failed (try {attempt} of {MAX_ATTEMPTS}): {e}"
                    ));
                    if attempt < MAX_ATTEMPTS {
                        tokio::time::sleep(pause).await;
                        pause *= 2;
                    } else {
                        Self::log(&format!(
                            "giving up on {what}, building again from the files"
                        ));
                    }
                }
            }
        }
        None
    }

    /// Applies one record; false when the store needs a build instead: the record keeps failing,
    /// or it changed the projects the store knows, which the time on screen is named by.
    async fn apply(&self, store: &Store, record: &Record) -> bool {
        matches!(
            self.retry("a record", || store.apply(record)).await,
            Some(false)
        )
    }

    /// Applies one look at the screen; false when it keeps failing.
    async fn apply_look(&self, store: &Store, look: &Look) -> bool {
        self.retry("a look at the screen", || store.apply_look(look))
            .await
            .is_some()
    }

    /// Applies one run of screen samples; false when it keeps failing.
    async fn apply_run(&self, store: &Store, line: &Line) -> bool {
        self.retry("a run of screen samples", || store.apply_screen(line))
            .await
            .is_some()
    }

    /// Builds `store` from `files`, then applies every record pushed to the feed, for as long as
    /// the task runs. Nothing here ends the agent: a failure shows in `status`.
    pub async fn run(&self, store: &Store, files: &FileSink) {
        *lock(&self.0.opened) = Some(store.clone());
        let mut retry = REBUILD_RETRY;
        let mut watch = FindingsWatch::default();
        self.refresh_findings(store, &mut watch).await;
        loop {
            match self.next() {
                Next::Rebuild => {
                    let built = self.rebuild(store, files, retry).await;
                    if !built {
                        // The queue was dropped for the build, which reads the files; try again.
                        self.mark_stale();
                        tokio::time::sleep(retry).await;
                    }
                    retry = next_rebuild_pause(retry, built);
                }
                Next::Record(record) => {
                    if !self.apply(store, &record).await {
                        self.mark_stale();
                    }
                }
                Next::Run(line) => {
                    if !self.apply_run(store, &line).await {
                        self.mark_stale();
                    }
                }
                Next::Look(look) => {
                    if !self.apply_look(store, &look).await {
                        self.mark_stale();
                    }
                }
                Next::Empty => {
                    // Woken by a record, or by the pause, to look at the findings again.
                    let _ =
                        tokio::time::timeout(self.findings_poll(), self.0.wake.notified()).await;
                    self.refresh_findings(store, &mut watch).await;
                }
            }
        }
    }
}

/// What [`Feed::run`] knows of the file of the findings.
#[derive(Default)]
struct FindingsWatch {
    /// When the file was last looked at.
    checked: Option<Instant>,
    /// The text the store has the findings of.
    seen: Option<String>,
    /// The last reason the file was not usable, so that it is logged once.
    complained: Option<String>,
}

/// The activity time store as a store the person can have erased. It goes after the record
/// files in the list, for it is made from them.
pub struct ActivityStore {
    feed: Feed,
    runtime: tokio::runtime::Handle,
}

impl ActivityStore {
    #[must_use]
    pub fn new(feed: &Feed, runtime: &tokio::runtime::Handle) -> Self {
        Self {
            feed: feed.clone(),
            runtime: runtime.clone(),
        }
    }
}

impl crate::erase::OwnStore for ActivityStore {
    fn name(&self) -> &'static str {
        "the activity time"
    }

    /// Runs on a thread that is not one of the runtime's.
    fn erase(&self) -> Result<(), String> {
        self.runtime
            .block_on(self.feed.erase())
            .map_err(|_| "the activity rows could not be removed".to_owned())
    }
}

enum Next {
    Rebuild,
    Record(Record),
    Run(Line),
    Look(Look),
    Empty,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_tells_the_phase_and_the_failures() {
        let feed = Feed::new();
        assert_eq!(feed.to_json(), serde_json::json!({ "state": "waiting" }));
        feed.set(Phase::ReadingHistory, None);
        feed.0.history_done.store(42, Ordering::Relaxed);
        assert_eq!(
            feed.to_json(),
            serde_json::json!({ "state": "reading_history", "records_done": 42 })
        );
        feed.0.failed_writes.store(2, Ordering::Relaxed);
        feed.set(Phase::Ready, Some("refused".into()));
        assert_eq!(
            feed.to_json(),
            serde_json::json!({ "state": "ready", "failed_writes": 2, "error": "refused" })
        );
        feed.off("no database");
        assert_eq!(feed.to_json()["state"], "off");
    }

    #[test]
    fn readiness_follows_the_build() {
        let feed = Feed::new();
        assert_eq!(feed.readiness(), Readiness::Reading { records_done: 0 });
        feed.set(Phase::ReadingHistory, None);
        feed.0.history_done.store(7, Ordering::Relaxed);
        assert_eq!(feed.readiness(), Readiness::Reading { records_done: 7 });
        // A build that failed before any store was kept leaves nothing to read.
        feed.set(Phase::Behind, Some("refused".into()));
        assert_eq!(feed.readiness(), Readiness::Unavailable);
        feed.off("no database");
        assert_eq!(feed.readiness(), Readiness::Unavailable);
    }

    #[test]
    fn a_growing_run_is_queued_once_and_only_while_the_feed_drains() {
        let run = |until: &str, samples| Line {
            time: "2026-11-11T10:00:00Z".into(),
            until: until.into(),
            samples,
            reading: crate::screen::Reading::default(),
        };
        let feed = Feed::new();
        let observer = feed.screen_observer();
        // Nothing drains the queue yet: the build reads the files.
        observer(&run("2026-11-11T10:00:05Z", 2));
        feed.set(Phase::Ready, None);
        assert!(matches!(feed.next(), Next::Rebuild));
        observer(&run("2026-11-11T10:00:05Z", 2));
        observer(&run("2026-11-11T10:00:10Z", 3));
        assert!(matches!(feed.next(), Next::Run(line) if line.samples == 3));
        assert!(matches!(feed.next(), Next::Empty));
    }

    #[test]
    fn records_come_before_runs_and_too_many_runs_ask_for_a_build() {
        let run = |n: usize| Line {
            time: format!(
                "2026-11-11T{:02}:{:02}:{:02}Z",
                n / 3600,
                n / 60 % 60,
                n % 60
            ),
            until: String::new(),
            samples: 1,
            reading: crate::screen::Reading::default(),
        };
        let feed = Feed::new();
        feed.set(Phase::Ready, None);
        let _ = feed.next();
        feed.push_run(&run(0));
        feed.push(&Record::Mark(connectors::Mark {
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            folder: String::new(),
            branch: String::new(),
            tools: Vec::new(),
        }));
        assert!(matches!(feed.next(), Next::Record(_)));
        assert!(matches!(feed.next(), Next::Run(_)));
        // A run that is queued already is replaced, so it does not count against the limit.
        for n in 0..MAX_QUEUED_RUNS {
            feed.push_run(&run(n));
        }
        feed.push_run(&run(0));
        assert!(matches!(feed.next(), Next::Run(_)));
        // Past the limit the store may miss runs: the next step is a build.
        for n in 0..=MAX_QUEUED_RUNS {
            feed.push_run(&run(n));
        }
        assert!(matches!(feed.next(), Next::Rebuild));
        assert!(matches!(feed.next(), Next::Empty));
    }

    #[test]
    fn a_queue_heavy_with_text_asks_for_a_build_by_bytes() {
        let feed = Feed::new();
        feed.set(Phase::Ready, None);
        let _ = feed.next();
        let turn = |text: String| {
            Record::Turn(connectors::Turn {
                tools: Vec::new(),
                tool: "t".into(),
                session: "s".into(),
                time: "2026-11-11T10:00:00Z".into(),
                folder: String::new(),
                branch: String::new(),
                role: connectors::Role::User,
                author: connectors::Author::Person,
                text,
            })
        };
        feed.push(&turn("x".repeat(MAX_QUEUED_BYTES / 2)));
        feed.push(&turn("y".repeat(MAX_QUEUED_BYTES / 2)));
        assert_eq!(lock(&feed.0.queue).records.len(), 1);
        assert!(matches!(feed.next(), Next::Rebuild));
        assert_eq!(lock(&feed.0.queue).bytes, 0);
    }

    #[test]
    fn the_text_of_a_window_is_never_queued_for_the_store() {
        let feed = Feed::new();
        feed.set(Phase::Ready, None);
        let _ = feed.next();
        feed.push(&Record::ScreenText(connectors::ScreenText {
            bundle_id: String::new(),
            time: "2026-11-11T10:00:00Z".into(),
            application: "Terminal".into(),
            title: String::new(),
            address: None,
            private: false,
            text: "a window with a chat in it".into(),
        }));
        assert!(lock(&feed.0.queue).records.is_empty());
        assert_eq!(lock(&feed.0.queue).bytes, 0);
        assert!(matches!(feed.next(), Next::Empty));
    }

    #[tokio::test]
    async fn an_erasure_drops_what_is_queued_and_asks_for_a_build_from_the_files() {
        let feed = Feed::new();
        feed.set(Phase::Ready, None);
        assert!(matches!(feed.next(), Next::Rebuild));
        let record = Record::Mark(connectors::Mark {
            tools: Vec::new(),
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            folder: String::new(),
            branch: String::new(),
        });
        feed.push(&record);
        feed.push(&record);
        assert_eq!(lock(&feed.0.queue).records.len(), 2);

        feed.erase().await.unwrap();

        // Nothing queued before the erasure is applied after it; the store is built again from
        // the files, which are gone, so a record being applied meanwhile does not stay.
        assert!(lock(&feed.0.queue).records.is_empty());
        assert_eq!(lock(&feed.0.queue).bytes, 0);
        assert!(matches!(feed.next(), Next::Rebuild));
        assert!(matches!(feed.next(), Next::Empty));
    }

    #[test]
    fn the_rebuild_pause_doubles_up_to_the_cap_and_starts_again_after_a_build() {
        let mut pause = REBUILD_RETRY;
        let mut seen = vec![pause];
        for _ in 0..8 {
            pause = next_rebuild_pause(pause, false);
            seen.push(pause);
        }
        let secs: Vec<u64> = seen.iter().map(Duration::as_secs).collect();
        assert_eq!(secs, [30, 60, 120, 240, 480, 600, 600, 600, 600]);
        assert_eq!(next_rebuild_pause(pause, true), REBUILD_RETRY);
    }

    #[test]
    fn the_bytes_of_the_queue_go_back_to_nothing_as_records_are_taken() {
        let feed = Feed::new();
        feed.set(Phase::Ready, None);
        let _ = feed.next();
        let turn = Record::Turn(connectors::Turn {
            tools: Vec::new(),
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            folder: String::new(),
            branch: String::new(),
            role: connectors::Role::User,
            author: connectors::Author::Person,
            text: "hello".into(),
        });
        feed.push(&turn);
        feed.push(&turn);
        assert_eq!(lock(&feed.0.queue).bytes, 2 * (RECORD_OVERHEAD + 5));
        assert!(matches!(feed.next(), Next::Record(_)));
        assert!(matches!(feed.next(), Next::Record(_)));
        assert_eq!(lock(&feed.0.queue).bytes, 0);
    }

    #[test]
    fn a_build_that_failed_shows_as_behind() {
        let feed = Feed::new();
        feed.set(Phase::Behind, Some("refused".into()));
        assert_eq!(
            feed.to_json(),
            serde_json::json!({ "state": "behind", "error": "refused" })
        );
    }

    #[test]
    fn a_full_queue_drops_the_push_and_asks_for_a_build() {
        let feed = Feed::new();
        feed.set(Phase::Ready, None);
        assert!(matches!(feed.next(), Next::Rebuild));
        let record = Record::Mark(connectors::Mark {
            tools: Vec::new(),
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            folder: String::new(),
            branch: String::new(),
        });
        for _ in 0..=MAX_QUEUED {
            feed.push(&record);
        }
        assert_eq!(lock(&feed.0.queue).records.len(), MAX_QUEUED);
        assert_eq!(lock(&feed.0.queue).bytes, MAX_QUEUED * RECORD_OVERHEAD);
        assert!(matches!(feed.next(), Next::Rebuild));
        assert!(matches!(feed.next(), Next::Empty));
    }

    #[test]
    fn only_records_the_store_uses_are_queued_while_something_drains() {
        let feed = Feed::new();
        let mark = Record::Mark(connectors::Mark {
            tools: Vec::new(),
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            folder: String::new(),
            branch: String::new(),
        });
        let call = Record::ToolCall(connectors::ToolCall {
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            call_id: "c".into(),
            name: "n".into(),
            arguments: "{}".into(),
        });
        // Before the first build, and when the store is off, the files hold everything.
        feed.push(&mark);
        feed.off("no database");
        feed.push(&mark);
        assert!(lock(&feed.0.queue).records.is_empty());
        feed.set(Phase::ReadingHistory, None);
        feed.push(&call);
        feed.push(&Record::ToolResult(connectors::ToolResult {
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            call_id: "c".into(),
            text: "{}".into(),
        }));
        assert!(lock(&feed.0.queue).records.is_empty());
        feed.push(&mark);
        assert_eq!(lock(&feed.0.queue).records.len(), 1);
    }

    #[test]
    fn a_record_is_queued_only_while_its_recorder_counts() {
        let feed = Feed::new();
        feed.set(Phase::Ready, None);
        let counting = Arc::new(AtomicBool::new(false));
        let record = feed.recorder_while({
            let counting = Arc::clone(&counting);
            move || counting.load(Ordering::SeqCst)
        });
        let turn = |time: &str| {
            Record::Turn(connectors::Turn {
                tool: "chat".into(),
                session: "c".into(),
                time: time.into(),
                folder: String::new(),
                branch: String::new(),
                role: connectors::Role::User,
                author: connectors::Author::Unknown,
                text: "hello".into(),
                tools: Vec::new(),
            })
        };
        record(&turn("2026-11-11T10:00:00Z"));
        assert!(lock(&feed.0.queue).records.is_empty());
        counting.store(true, Ordering::SeqCst);
        record(&turn("2026-11-11T10:01:00Z"));
        assert_eq!(lock(&feed.0.queue).records.len(), 1);
    }
}
