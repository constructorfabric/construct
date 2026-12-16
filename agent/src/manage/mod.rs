//! Sends what the user said to the Construct host, so the profile is built from it: every user
//! prompt a record store takes in, from the log readers or from the chat, goes to the host's `manage-facts` route over its loopback port,
//! with the turns before it as context. The route plans with the model inside the request, so
//! prompts go one at a time from a queue on a thread of their own, and the readers never wait.
//!
//! A prompt typed after the agent's first start, and after the person agreed to collection, is
//! *live* and goes out by itself. An older one is history and goes out only when the user runs
//! `backfill`, because every prompt costs a model call. A live prompt goes before the rest of a backfill. It waits for the call in progress, and
//! after a failed or refused prompt for the pause that follows (`Timing`).
//!
//! The journal (see [`journal`]) keeps what was sent, so a restart, a crash or a second
//! `backfill` never sends a prompt twice. A prompt the host may have processed counts as sent
//! (`status` counts it as `unsure`). Prompt text is never logged, journaled or put in `status`.
//!
//! [`input`] shapes a call, [`call`] makes it and reads the answer, and [`journal`] keeps what was
//! sent. This module holds what they share: the queue, the thread, `backfill` and the counters.
//!
//! A request the person makes and waits for (see [`Manager::remember_now`]) does not stand in that
//! queue. The queue's calls and the person's take turns at the route (see [`gate`]): the person's
//! goes as soon as the call in progress has ended, no call of the queue starts while it waits, and
//! it is tried again once within the time the person is willing to wait, not three times.
//!
//! Every prompt is checked against [`Settings::collects`] before it is queued and again before it
//! is sent, so with collection off nothing is sent. A prompt typed while collection is off is
//! never sent: it is marked as refused in the journal, and `status` counts it as `refused`. A
//! prompt that collection refuses later, one queued when it went off or one from history, is not
//! marked: a live one is queued again at the next start, a history one goes out in a backfill, and
//! a backfill that is running stops. The exception is the person's erasure (`memory-erase`): it
//! marks every live prompt stored so far as refused, so none of them goes out later.

mod call;
mod gate;
mod input;
mod journal;
mod person;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use connectors::{Registry, Role, Turn, compare_times};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::chat::Link;
use crate::erase::{OwnStore, OwnStores};
use crate::host::Connection;
use crate::ipc::{create_private_dir, error_response};
use crate::model::Target;
use crate::records::{FileSink, Sink, fnv};
use crate::settings::{Harness, Settings, Update};
use crate::sync::lock;
use call::{Answer, Reply, call};
use gate::Gate;
use input::input;
use journal::{Journal, days_ago, first_start};

pub const CONTEXT_TURNS: usize = 10;
/// Days of history `backfill` looks at when none is given.
const DEFAULT_DAYS: u32 = 30;
/// Calls on one prompt before it is given up for now.
const ATTEMPTS: usize = 3;
/// Calls on one message of a request the person waits for: the second is for a call whose model
/// failed or ran out of time, which is most of what goes wrong, and the person has pressed a
/// button, so a third would be a minute and a half of looking at it.
const PERSON_ATTEMPTS: usize = 2;
/// Rounds of failed calls on a live prompt before it is left to the next start.
const MAX_STRIKES: u32 = 3;
/// How long [`Manager::wipe_profile`] waits for the host's background erasure.
const ERASURE_WAIT: Duration = Duration::from_secs(600);
/// How often it asks the host whether the erasure is done.
const ERASURE_POLL: Duration = Duration::from_millis(200);
/// Prompts of a backfill that fail one after the other before the run stops.
const MAX_FAILED_IN_A_ROW: u32 = 3;
/// The longest message of the facts a setup run sends, in characters (about three statements). The
/// route answers within 27 seconds, planner rounds included, and a round of Claude Code takes about
/// 25 seconds for a message of [`input::MESSAGE_LIMIT`] characters and 7 to 10 seconds for three
/// statements, so a longer one does not fit.
const FACTS_MESSAGE_LIMIT: usize = 500;

/// How long the thread waits and pauses; the tests make it short.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Pauses between the calls on one prompt.
    pub retry: [Duration; ATTEMPTS - 1],
    /// How often the thread looks for a host or a model while it has none.
    pub idle: Duration,
    /// The pause after a prompt failed, for every prompt that follows. A new prompt does not
    /// cut it short.
    pub failed: Duration,
    /// The pause after the host refused the agent.
    pub refused: Duration,
    /// How long one call may take; the route's own limit is shorter.
    pub call: Duration,
    /// How long a request the person waits for may take in all, from its first call. A second call
    /// is made only when [`Timing::route`] still fits in what is left.
    pub person: Duration,
    /// The longest the route takes to answer: the host gives a message 27 seconds, planner rounds
    /// and the write included.
    pub route: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            retry: [Duration::from_secs(2), Duration::from_secs(10)],
            idle: Duration::from_secs(2),
            failed: Duration::from_secs(60),
            refused: Duration::from_secs(300),
            call: Duration::from_secs(45),
            person: Duration::from_secs(60),
            route: Duration::from_secs(30),
        }
    }
}

/// `lines` joined into messages, each of at most [`FACTS_MESSAGE_LIMIT`] characters when a line is
/// short enough, and none empty. Each message comes with how many of `lines`, counted from the
/// first, it and the messages before it hold: an empty line that was dropped counts with the
/// message before it.
fn pack(lines: &[String]) -> Vec<(String, usize)> {
    let mut messages: Vec<(String, usize)> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            if let Some((_, upto)) = messages.last_mut() {
                *upto = at + 1;
            }
            continue;
        }
        match messages.last_mut() {
            Some((last, upto))
                if last.chars().count() + 1 + line.chars().count() <= FACTS_MESSAGE_LIMIT =>
            {
                last.push('\n');
                last.push_str(line);
                *upto = at + 1;
            }
            _ => messages.push((line.clone(), at + 1)),
        }
    }
    messages
}

/// What the host refused for itself: the count of lines or changes of each refused message with
/// its reason, as one [`Refused`] with the first reason; none when nothing was refused.
fn refusal(refused: impl Iterator<Item = (usize, String)>) -> Option<Refused> {
    refused.fold(None, |sum, (count, reason)| match sum {
        None => Some(Refused { count, reason }),
        Some(sum) => Some(Refused {
            count: sum.count + count,
            ..sum
        }),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Prompt {
    tool: String,
    session: String,
    time: String,
    text: String,
}

impl Prompt {
    fn of(turn: &Turn) -> Self {
        Self {
            tool: turn.tool.clone(),
            session: turn.session.clone(),
            time: turn.time.clone(),
            text: turn.text.clone(),
        }
    }

    fn key(&self) -> u64 {
        fnv(&[&self.tool, &self.session, &self.time, &self.text])
    }
}

/// Which queue a prompt comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Live,
    Backfill,
}

#[derive(Default)]
struct Queue {
    live: VecDeque<Prompt>,
    /// Keys of the live prompts in `live`, so a prompt is never queued twice.
    queued: HashSet<u64>,
    /// The prompts of the backfill that runs, oldest first.
    backfill: Option<VecDeque<Prompt>>,
}

#[derive(Default)]
struct Counts {
    live_sent: u64,
    live_stored: u64,
    live_failed: u64,
    /// Prompts the host may have processed and the agent does not know.
    unsure: u64,
    added: u64,
    error: Option<String>,
    backfill: BackfillCounts,
}

#[derive(Default)]
struct BackfillCounts {
    /// `idle` until a run started, then `running`, `done` or `stopped`.
    state: &'static str,
    total: u64,
    sent: u64,
    stored: u64,
    failed: u64,
    error: Option<String>,
}

/// The arguments of `backfill`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct BackfillRequest {
    days: u32,
    limit: Option<usize>,
    dry_run: bool,
}

impl Default for BackfillRequest {
    fn default() -> Self {
        Self {
            days: DEFAULT_DAYS,
            limit: None,
            dry_run: false,
        }
    }
}

struct Inner {
    data_dir: PathBuf,
    /// The agent's first start; see `since` for where history ends.
    first_start: String,
    tools: Vec<&'static str>,
    settings: Settings,
    link: Link,
    timing: Timing,
    journal: Arc<Mutex<Journal>>,
    queue: Mutex<Queue>,
    wake: Condvar,
    /// Whose turn it is at the route: the queue's, or a request of the person's.
    gate: Gate,
    counts: Mutex<Counts>,
    /// Held while the agent reads or changes the person's settings in the host, so an erasure
    /// and a switch-on never overlap.
    person: Mutex<()>,
    /// Keys of the live prompts that were stored at any erasure of the person: one that was being
    /// sent at that moment and then fails is not given back for a later start.
    erased: Mutex<HashSet<u64>>,
    /// How many times `erase` got as far as deleting the agent's own stores (see `erasures`).
    erasures: AtomicU64,
    /// Moved on when an erasure of the person begins, before it switches collection off, and
    /// again when it ends (see `Erasing`): odd while one runs. A timed pause reads it before and
    /// as it is saved (see `pause_for_a_while`).
    erasure_phase: AtomicU64,
    /// The agent's own stores, erased with the person (see `erase`); set once at start.
    own: OnceLock<OwnStores>,
    /// Tells the paired phones that everything was erased; set once at start (see `erase`).
    phones: OnceLock<PhoneReset>,
    /// Erases the gear's own stores of the person at once; set once at start (see `erase`).
    gear: OnceLock<GearReset>,
}

/// What `memory-erase` calls to tell the paired phones. An error is a fixed plain reason.
pub type PhoneReset = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// What `memory-erase` calls to erase the gear's stores of the person: it stops the host,
/// removes the stores and starts the host again with an empty profile. It returns when the new
/// host is up. An error is a fixed plain reason.
pub type GearReset = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// Marks an erasure of the person as running from its creation to its drop: it moves
/// `Inner::erasure_phase` on at both ends. Made while `person` is held, before collection is
/// switched off.
struct Erasing<'a>(&'a AtomicU64);

impl<'a> Erasing<'a> {
    fn begin(phase: &'a AtomicU64) -> Self {
        phase.fetch_add(1, Ordering::SeqCst);
        Self(phase)
    }
}

impl Drop for Erasing<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// Why a timed pause is refused while everything is being deleted: when the pause ran out, it
/// would switch collection back on after the person deleted everything.
const PAUSE_DURING_ERASURE: &str = "a timed pause cannot start while everything is being deleted";

/// The journal of the sent prompts as a store the person can have erased.
struct JournalStore(Arc<Mutex<Journal>>);

impl OwnStore for JournalStore {
    fn name(&self) -> &'static str {
        "the journal of the sent prompts"
    }

    fn erase(&self) -> Result<(), String> {
        lock(&self.0)
            .erase()
            .map_err(|_| "the journal could not be emptied".to_owned())
    }
}

/// The prompts the user typed, sent to the host. Cheap to clone.
#[derive(Clone)]
pub struct Manager {
    inner: Arc<Inner>,
}

impl Manager {
    /// The manager over the files in `data_dir`. The first start is noted here, if it is the first.
    ///
    /// # Errors
    /// Fails when the directory or its files cannot be created or read.
    pub fn open(data_dir: &Path, settings: Settings, link: Link) -> io::Result<Self> {
        Self::open_with(data_dir, settings, link, Timing::default())
    }

    /// Like [`Manager::open`], with these pauses; for the tests.
    ///
    /// # Errors
    /// Fails when the directory or its files cannot be created or read.
    pub fn open_with(
        data_dir: &Path,
        settings: Settings,
        link: Link,
        timing: Timing,
    ) -> io::Result<Self> {
        create_private_dir(data_dir)?;
        let mut tools = crate::follow::source_names(&Registry::builtin());
        tools.push(crate::chat::SOURCE);
        Ok(Self {
            inner: Arc::new(Inner {
                data_dir: data_dir.to_owned(),
                first_start: first_start(data_dir)?,
                tools,
                settings,
                link,
                timing,
                journal: Arc::new(Mutex::new(Journal::open(data_dir)?)),
                queue: Mutex::new(Queue::default()),
                wake: Condvar::new(),
                gate: Gate::default(),
                counts: Mutex::new(Counts::default()),
                person: Mutex::new(()),
                erased: Mutex::new(HashSet::new()),
                erasures: AtomicU64::new(0),
                erasure_phase: AtomicU64::new(0),
                own: OnceLock::new(),
                phones: OnceLock::new(),
                gear: OnceLock::new(),
            }),
        })
    }

    /// The journal of the sent prompts, for the list of the agent's own stores.
    #[must_use]
    pub fn journal_store(&self) -> Arc<dyn OwnStore> {
        Arc::new(JournalStore(Arc::clone(&self.inner.journal)))
    }

    /// The stores `memory-erase` clears besides the host's copy. Set once; a second call is
    /// ignored.
    pub fn set_own_stores(&self, stores: OwnStores) {
        let _ = self.inner.own.set(stores);
    }

    /// How `memory-erase` tells the paired phones. Set once; a second call is ignored.
    pub fn set_phone_reset(&self, reset: PhoneReset) {
        let _ = self.inner.phones.set(reset);
    }

    /// How `memory-erase` erases the gear's own stores. Set once; a second call is ignored.
    /// Without it, the host is asked to erase and does it in the background.
    pub fn set_gear_reset(&self, reset: GearReset) {
        let _ = self.inner.gear.set(reset);
    }

    /// Erases the gear's stores with `reset`, then leaves personalization off in the new host,
    /// where an erasure always leaves it until the person turns collection on again. The host
    /// is a new one, so its connection is read again.
    fn reset_gear(&self, reset: &GearReset) -> Result<(), String> {
        reset()?;
        let connection = self
            .inner
            .link
            .get()
            .ok_or_else(person::unreachable_reason)?;
        person::turn_personalization_off(&connection)
    }

    /// Finishes an erasure that an older start left marked in the host, the way `memory-erase`
    /// does now: the gear's stores go at once. Collection is off after such an erasure, so
    /// nothing writes. Returns whether a leftover mark was found. Does nothing without a host
    /// that answers or without the gear reset.
    pub fn heal_leftover_erasure(&self) -> bool {
        let _held = lock(&self.inner.person);
        let Some(connection) = self.inner.link.get() else {
            return false;
        };
        let Some(reset) = self.inner.gear.get() else {
            return false;
        };
        match person::read(&connection) {
            Ok(gear) if gear.erasure_in_progress => {
                let erasing = Erasing::begin(&self.inner.erasure_phase);
                // The agent's own copies go with it, as they would have with the press.
                if self.switch_off_for(&erasing).is_err() {
                    return false;
                }
                self.inner.erasures.fetch_add(1, Ordering::SeqCst);
                let _ = self.inner.own.get().map(OwnStores::erase);
                match self.reset_gear(reset) {
                    Ok(()) => true,
                    Err(reason) => {
                        eprintln!("construct: a leftover erasure could not be finished: {reason}");
                        false
                    }
                }
            }
            _ => false,
        }
    }

    /// Whether everything about the person is being erased now: `memory-erase` is running, or
    /// the host is still erasing. Nothing is read from the agent's own stores meanwhile. When
    /// the host cannot be asked (not linked yet, a failed or slow read), it is not known to be erasing:
    /// the facts come from the same host and are unavailable then, and the chats were emptied
    /// before the host was asked.
    #[must_use]
    pub fn erasing(&self) -> bool {
        let _held = match self.inner.person.try_lock() {
            Err(std::sync::TryLockError::WouldBlock) => return true,
            Ok(held) => held,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        };
        self.inner
            .link
            .get()
            .and_then(|connection| person::read(&connection).ok())
            .is_some_and(|gear| gear.erasure_in_progress)
    }

    /// How many times `memory-erase` has started deleting the agent's own stores. This is the one
    /// place that tells how a command that writes (a phone's push of turns, a phone's delete of a
    /// chat) is kept from writing into an erasure.
    ///
    /// The command reads this count just before it asks [`Manager::erasing`], which may wait for
    /// the host. Once it holds the records it writes, it reads the count again and writes nothing,
    /// answering `erasing`, when it has changed: an erasure began in between, running or already
    /// over. The count asks nothing outside the process, so it is safe to read under a lock of the
    /// chat, which `erasing` is not.
    #[must_use]
    pub fn erasures(&self) -> u64 {
        self.inner.erasures.load(Ordering::SeqCst)
    }

    /// What a record store calls with every new user turn (the log readers' and the chat's): a
    /// prompt from after the first start is queued. It never blocks.
    #[must_use]
    pub fn observer(&self) -> crate::follow::Observer {
        let inner = Arc::clone(&self.inner);
        // The stores call it for user turns only.
        Arc::new(move |turn: &Turn| inner.offer(Prompt::of(turn)))
    }

    /// Starts the thread that sends the queued prompts.
    pub fn spawn(&self) {
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || inner.run());
    }

    /// The `backfill` command: `argument` is a JSON object with `days`, `limit` and `dry_run`.
    /// The answer is one JSON line.
    #[must_use]
    pub fn backfill(&self, argument: &str) -> String {
        let request = if argument.trim().is_empty() {
            Ok(BackfillRequest::default())
        } else {
            serde_json::from_str::<BackfillRequest>(argument)
        };
        let Ok(request) = request else {
            return error_response("the arguments of backfill are not valid");
        };
        if request.days == 0 || request.limit == Some(0) {
            return error_response("days and limit must be positive");
        }
        match self.inner.backfill(&request) {
            Ok(reply) => reply.to_string(),
            Err(message) => error_response(&message),
        }
    }

    /// The `memory-erase` command: collection goes off, then the gear's stores of the person
    /// are erased (see [`Manager::set_gear_reset`]; without it the host is asked to erase and
    /// does it in the background). While an erasure runs, the request changes nothing. The
    /// answer is one JSON line.
    #[must_use]
    pub fn erase(&self) -> String {
        let _held = lock(&self.inner.person);
        let Some(connection) = self.inner.link.get() else {
            return error_response("the Construct host is not ready yet");
        };
        match person::read(&connection) {
            Err(reason) => return error_response(&reason),
            Ok(gear) if gear.erasure_in_progress => {
                return json!({ "erasure": "running", "collection_enabled": self.collection_on() })
                    .to_string();
            }
            Ok(_) => {}
        }
        // From here to the answer, a timed pause is refused (see `pause_since`).
        let erasing = Erasing::begin(&self.inner.erasure_phase);
        // Off first: from here on nothing new is sent to the host, whatever happens next.
        if self.switch_off_for(&erasing).is_err() {
            return error_response("the settings file could not be written, so nothing was erased");
        }
        // The phones are told from here, before anything is deleted: whatever happens next, each
        // of them empties itself. Their checks are refused while the erasure runs (see `erasing`).
        if let Some(reset) = self.inner.phones.get()
            && reset().is_err()
        {
            return error_response(
                "collection is off, but the paired phones could not be told, so nothing was erased",
            );
        }
        // What was typed before and not yet sent must not come back after a switch-on.
        self.inner.forget_unsent();
        // Counted before anything of the agent's own is deleted, so a command that checked before
        // this line and writes after it sees the count change (see `erasures`).
        self.inner.erasures.fetch_add(1, Ordering::SeqCst);
        // The agent's own copies go too, also when the host's erasure does not start.
        let left = self
            .inner
            .own
            .get()
            .map(OwnStores::erase)
            .unwrap_or_default();
        // The gear's own stores go at once when the agent can do it: collection is off and the
        // writers are stopped, so the gear's wait for writes of other instances protects nothing.
        let host = match self.inner.gear.get() {
            Some(reset) => self.reset_gear(reset),
            None => person::request_erasure(&connection),
        };
        match (host, left.as_slice()) {
            (Ok(()), []) => {
                json!({ "erasure": "started", "collection_enabled": false }).to_string()
            }
            (Ok(()), left) => error_response(&format!(
                "collection is off and the erasure started, but the agent could not erase: {}; \
                 run it again when the erasure has ended",
                left.join(", ")
            )),
            (Err(reason), []) => error_response(&format!(
                "collection is off, but the erasure did not start: {reason}"
            )),
            (Err(reason), left) => error_response(&format!(
                "collection is off, but the erasure did not start: {reason}; the agent could not erase: {}",
                left.join(", ")
            )),
        }
    }

    /// Change the settings. Switching all collection from off to on first turns personalization
    /// on in the host, because an erasure leaves it off, and only then lets the readers collect.
    /// It is refused while an erasure runs, and when the host cannot be asked: collection then
    /// stays off. The error is a fixed plain reason.
    ///
    /// The guard is on the switch as saved, not on whether collection is on: an erasure always
    /// switches it off first (see `erase`), so a switch that is on has seen no erasure since the
    /// last guarded switch-on. The answer to the first-start question on a new install, whose
    /// switch is on, is therefore saved at once, host or not; after a "Delete everything" it waits
    /// for the host like any switch-on.
    ///
    /// A timed pause is refused while an erasure runs (see `pause_for_a_while`).
    ///
    /// # Errors
    /// The reason the change was refused.
    pub fn apply_settings(&self, update: Update) -> Result<(), String> {
        if update.times_a_pause() {
            return self.pause_for_a_while(update);
        }
        if !update.turns_collection_on() {
            return self.apply(update);
        }
        // Every update that switches collection on is decided and saved under the lock, which an
        // erasure holds while it switches collection off: none writes it back on behind one.
        let _held = lock(&self.inner.person);
        if self.inner.settings.collection().enabled {
            return self.apply(update);
        }
        // A resume of a timed pause that an erasure or another change ended while it waited for the
        // lock changes nothing: the host is not asked, so personalization stays as the erasure left
        // it. The settings decide again when it is applied, for a pause that lands after this.
        if !self.inner.settings.resume_holds(&update) {
            return Ok(());
        }
        let Some(connection) = self.inner.link.get() else {
            return Err("collection stays off: the Construct host is not ready yet".into());
        };
        let gear = person::read(&connection)
            .map_err(|reason| format!("collection stays off: {reason}"))?;
        if gear.erasure_in_progress {
            return Err("collection stays off: an erasure is still running".into());
        }
        if gear.personalization_enabled {
            return self.apply(update);
        }
        // A call that failed may still have been taken, as after a timeout: personalization goes
        // back off, which the host takes as often as it is asked.
        if let Err(reason) = person::turn_personalization_on(&connection) {
            Self::personalization_back_off(&connection);
            return Err(format!("collection stays off: {reason}"));
        }
        // A pause, plain or timed, does not wait for this lock, so it can be saved while the host
        // is asked, and the resume then changes nothing (see `Update::resume`). Personalization
        // goes back off, as it was: only a switch-on that is saved turns it on. So too after a
        // save that failed, which leaves collection off. It is not turned on after the save
        // instead: the readers would collect before the host has it on.
        let saved = self.inner.settings.apply_while(update, || true);
        if !matches!(saved, Ok(true)) {
            Self::personalization_back_off(&connection);
        }
        saved.map(|_held| ()).map_err(|e| e.as_str().into())
    }

    /// Turns personalization off again after a switch-on that turned it on and then did not
    /// switch collection on. A failure is only logged: the next guarded switch-on reads the host
    /// again.
    fn personalization_back_off(connection: &Connection) {
        if let Err(reason) = person::turn_personalization_off(connection) {
            eprintln!("construct: collection stays off, but personalization stays on: {reason}");
        }
    }

    /// Saves a pause with a resume time, unless everything is being deleted: an erasure of the
    /// person runs (`erase`, or `heal_leftover_erasure`). Its switch-on would come after the
    /// erasure, though the person asked for the pause while it ran, from a menu that did not know
    /// yet. A resume time that could not be kept anyway is refused first, for its own reason.
    ///
    /// No lock of the manager is taken, so the pause never waits for a wipe of the profile (see
    /// `wipe_profile`), which holds `person` for minutes and deletes nothing of the person's
    /// choosing. Instead the phase of the erasures is read here, and again under the lock of the
    /// settings just before the save (see `pause_since`).
    fn pause_for_a_while(&self, update: Update) -> Result<(), String> {
        self.inner
            .settings
            .check_resume_time(&update)
            .map_err(|e| e.as_str().to_owned())?;
        let phase = self.inner.erasure_phase.load(Ordering::SeqCst);
        self.pause_since(phase, update)
    }

    /// The rest of `pause_for_a_while`, with the phase of the erasures it read first. An erasure
    /// moves the phase on before its switch-off (see `switch_off_for`), which takes the lock of the
    /// settings too. So either the pause is saved before that switch-off, which clears its resume
    /// time as it always did, or the pause sees the phase moved: an erasure ran or runs, and
    /// nothing is saved. That also refuses a pause beside an erase attempt that ended before it
    /// deleted anything, even one whose switch-off failed and left collection on; the person can
    /// pause again.
    ///
    /// Only where the gear's reset is not set (`main` always sets it) does the host go on erasing
    /// after `erase` returns. There the host is asked too, as a best effort: a host that cannot be
    /// asked counts as not erasing, as in `erasing`; the read can hold the answer up to the
    /// timeout of a call; and a wipe of the profile, which marks the host the same way, refuses
    /// the pause too. With the reset, an erasure is over when `erase` returns.
    fn pause_since(&self, phase: u64, update: Update) -> Result<(), String> {
        if phase % 2 == 1 {
            return Err(PAUSE_DURING_ERASURE.into());
        }
        let host_erasing = self.inner.gear.get().is_none()
            && self
                .inner
                .link
                .get()
                .and_then(|connection| person::read(&connection).ok())
                .is_some_and(|gear| gear.erasure_in_progress);
        if host_erasing {
            return Err(PAUSE_DURING_ERASURE.into());
        }
        let saved = self
            .inner
            .settings
            .apply_while(update, || {
                self.inner.erasure_phase.load(Ordering::SeqCst) == phase
            })
            .map_err(|e| e.as_str().to_owned())?;
        if saved {
            Ok(())
        } else {
            Err(PAUSE_DURING_ERASURE.into())
        }
    }

    fn apply(&self, update: Update) -> Result<(), String> {
        self.inner
            .settings
            .apply(update)
            .map_err(|e| e.as_str().into())
    }

    fn collection_on(&self) -> bool {
        self.inner.settings.collection_on()
    }

    /// Switches all collection off for the erasure that `_erasing` marks: the manager switches it
    /// off nowhere else. Asking for the mark makes the order sure: the phase has moved on before
    /// the switch-off, so a timed pause saved after it sees the erasure (see `pause_since`).
    fn switch_off_for(&self, _erasing: &Erasing<'_>) -> Result<(), crate::settings::Error> {
        let update = json!({ "collection": { "enabled": false } }).to_string();
        Update::parse(&update).and_then(|update| self.inner.settings.apply(update))
    }

    /// What `status` shows as `facts`: counts and states, never a prompt.
    #[must_use]
    pub fn status(&self) -> Value {
        self.inner.status()
    }

    /// Sends what the user's own setup found out (one statement to a line) through the same route
    /// as a prompt, so it is kept as facts: the lines are packed into messages of at most
    /// [`FACTS_MESSAGE_LIMIT`] characters, and each is sent at once, not queued. `go` is asked
    /// before each message, and the sending ends when it answers `false`. The route compares what
    /// it is sent with the facts it holds, so a statement sent again is not stored twice. A
    /// message the host refuses for itself is left out and counted in `refused`, and the sending
    /// goes on with the next.
    #[must_use]
    pub fn remember(&self, lines: &[String], go: &dyn Fn() -> bool) -> Remembered {
        self.inner.remember(lines, go, Wait::Background)
    }

    /// Whether a request the person made and waits for is waiting for its turn or calling now.
    /// What can wait for a later round (the suggester's calls to the model) leaves the machine to
    /// it meanwhile.
    #[must_use]
    pub fn person_waits(&self) -> bool {
        self.inner.gate.person_waits()
    }

    /// Like [`Manager::remember`], for a request the person made and is waiting for (Add as my
    /// item). It goes at once: when the queue or the setup is calling the route it waits for that
    /// call to end, and nothing of theirs starts until it is done, so no write of theirs lands
    /// between its read of the profile and its own write and makes the host plan it again within
    /// the same short time. A message that did not get through is sent once more if the person's
    /// time ([`Timing::person`]) allows, and a call is not repeated while its answer is only
    /// that the host's model failed in all its tries.
    #[must_use]
    pub fn remember_now(&self, lines: &[String], go: &dyn Fn() -> bool) -> Remembered {
        // Held to the end: the messages of one request follow each other.
        let _turn = self.inner.gate.person(self.inner.timing.call);
        self.inner.remember(lines, go, Wait::Person)
    }

    /// Tells the route that facts it holds are not as they were: each change is one message of
    /// its own, said as the person would say it, so the model of the route replaces or removes the
    /// fact and does not add a second one. `go` is asked before each message, and the sending ends
    /// when it answers `false`. The route decides what it changes: a fact it does not hold stays
    /// unchanged, and `stored` counts what it adds, which a change seldom does. The new text of a
    /// replace that changed nothing is in `unmatched`, for the caller to say as a statement of its
    /// own: the fact it was to replace is not in the profile (the person deleted it, or the route
    /// did not find it), and the new text would be lost. A change the host refuses for itself is
    /// left out and counted in `refused`, and the sending goes on with the next.
    #[must_use]
    pub fn correct(&self, changes: &[Correction], go: &dyn Fn() -> bool) -> Remembered {
        self.inner.correct(changes, go, Wait::Background)
    }

    /// Wipes the person's profile in the host: every fact, what the person deleted by hand
    /// included, and the kinds go back to the default structure. Only the profile goes: the
    /// agent's own stores, the switches and the paired phones stay as they are.
    ///
    /// The host answers the erasure at once and erases in the background, so this waits until the
    /// host says it is done, and nothing is written before. An erasure leaves personalization off
    /// in the host: when it was on before, it is turned on again. `go` is asked while waiting, and
    /// the wait ends when it answers `false`.
    ///
    /// # Errors
    /// A plain reason; the profile may be half erased then, and the host finishes the erasure.
    pub fn wipe_profile(&self, go: &dyn Fn() -> bool) -> Result<(), String> {
        let _held = lock(&self.inner.person);
        let connection = self
            .inner
            .link
            .get()
            .ok_or_else(|| "the Construct host is not ready yet".to_string())?;
        let before = person::read(&connection)?;
        if !before.erasure_in_progress {
            person::request_erasure(&connection)?;
        }
        let end = std::time::Instant::now() + ERASURE_WAIT;
        let after = loop {
            let gear = person::read(&connection)?;
            if !gear.erasure_in_progress {
                break gear;
            }
            if !go() {
                return Err("the wait for the erasure was stopped".into());
            }
            if std::time::Instant::now() >= end {
                return Err("the erasure of the profile did not end in time".into());
            }
            std::thread::sleep(ERASURE_POLL);
        };
        if before.personalization_enabled && !after.personalization_enabled {
            person::turn_personalization_on(&connection)?;
        }
        Ok(())
    }

    /// The names of the node kinds of the person's profile now.
    ///
    /// # Errors
    /// A plain reason.
    pub fn profile_kinds(&self) -> Result<Vec<String>, String> {
        let connection = self
            .inner
            .link
            .get()
            .ok_or_else(|| "the Construct host is not ready yet".to_string())?;
        person::read_kinds(&connection)
    }

    /// Changes the person's profile schema through the gear (`PATCH .../schema`): all the changes
    /// hold or none is made. The gear caps the kinds and names one person may make and does not
    /// refund a removed name, so callers add what is needed once.
    ///
    /// # Errors
    /// A plain reason.
    pub fn change_profile_schema(&self, changes: &[Value]) -> Result<(), String> {
        let _held = lock(&self.inner.person);
        let connection = self
            .inner
            .link
            .get()
            .ok_or_else(|| "the Construct host is not ready yet".to_string())?;
        person::patch_schema(&connection, changes)
    }
}

/// A change to a fact the profile holds, for [`Manager::correct`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Correction {
    /// The fact `old` is now `new`.
    Replace { old: String, new: String },
    /// The fact `old` is not true any more.
    Remove { old: String },
}

impl Correction {
    /// What the person would say to the route: "a correction is a replace" and "not anymore is a
    /// remove", as the route's own rules put it.
    fn message(&self) -> String {
        match self {
            Self::Replace { old, new } => {
                format!("Correction. I said: \"{old}\" That is not how it is any more. Now: {new}")
            }
            Self::Remove { old } => format!("Not anymore: {old}"),
        }
    }
}

/// What [`Manager::remember`] did: how many facts the host stored, and why the sending ended
/// before the last message, when it did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Remembered {
    pub stored: u64,
    pub error: Option<String>,
    /// How many of the lines or changes it was given, from the first, the route dealt with: it
    /// stored them, changed nothing, or the host refused them for themselves (see `refused`).
    /// Without an `error` that is all of them; with one, the rest were not sent, or the route may
    /// not have taken them, and are for the caller to send again.
    pub done: usize,
    /// The new texts of the replaces of [`Manager::correct`] that changed nothing.
    pub unmatched: Vec<String>,
    /// What the host refused for itself, and the sending went on past: it would refuse the same
    /// again, so it is not for the caller to send again, and it is in `done`.
    pub refused: Option<Refused>,
}

/// The lines or changes the host refused for themselves (a body or a field it does not take, see
/// `PROMPT_REFUSES`), not the whole call of the agent.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    /// How many lines or changes.
    pub count: usize,
    /// What the host said about the first.
    pub reason: String,
}

/// What the route did with one message of [`Manager::remember`] or [`Manager::correct`].
enum Said {
    /// It stored or changed facts; `added` of them are new.
    Stored(u64),
    /// It changed nothing.
    Nothing,
    /// The host refused this message for itself, with this reason.
    Refused(String),
}

/// What [`Manager`]'s `send_each` did, by the place of each message.
struct Round {
    done: Remembered,
    /// The messages after which the route changed nothing.
    unchanged: Vec<usize>,
    /// The messages the host refused for themselves, with its reason for each.
    refused: Vec<(usize, String)>,
}

/// Who a call is for: what the queue sends, which can wait for a later round, or what the person
/// asked for and waits on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    Background,
    Person,
}

/// Why a prompt did not go out.
enum Failure {
    /// The calls did not get an answer worth keeping; a later call may.
    Unavailable(String),
    /// The host refuses every call of the agent.
    Refused(String),
    /// The host refuses this prompt, and would refuse it again.
    Rejected(String),
}

#[derive(Clone, Copy)]
enum Done {
    Stored {
        added: u64,
    },
    Nothing,
    /// The host may have processed the prompt: it is not sent again.
    Unsure,
    /// Not sent: it was sent before, or holds no text.
    Skipped,
}

impl Inner {
    /// A prompt that was just stored; see the module doc for what is refused.
    fn offer(&self, prompt: Prompt) {
        if !self.is_live(&prompt) {
            return;
        }
        if !self.settings.collects(&prompt.tool) {
            if let Err(e) = lock(&self.journal).refuse(prompt.key()) {
                self.note_error(&format!("cannot write the journal: {e}"));
            }
            return;
        }
        self.enqueue(prompt);
    }

    /// Where history ends: the agent's first start, or the moment the person answered the
    /// first-start question when that came later. The settings note that moment wherever the
    /// answer is saved, so a prompt typed before the person agreed is never live.
    fn since(&self) -> String {
        match self.settings.answered_at() {
            Some(answered) if compare_times(&answered, &self.first_start).is_gt() => answered,
            _ => self.first_start.clone(),
        }
    }

    /// Whether the prompt was typed after history ended (see `since`).
    fn is_live(&self, prompt: &Prompt) -> bool {
        compare_times(&prompt.time, &self.since()).is_ge()
    }

    /// Queues a live prompt.
    fn enqueue(&self, prompt: Prompt) {
        let key = prompt.key();
        if lock(&self.journal).is_done(key) {
            return;
        }
        let mut queue = lock(&self.queue);
        if queue.queued.insert(key) {
            queue.live.push_back(prompt);
            drop(queue);
            self.wake.notify_all();
        }
    }

    /// The user prompts of every tool that are kept, oldest first: all of a session a person typed
    /// in, none of one nobody typed in (see `FileSink::user_turns`). It reads every record file.
    fn prompts(&self) -> io::Result<Vec<Prompt>> {
        self.prompts_of(false)
    }

    /// Like `prompts`, with the prompts of the sessions nobody has typed in as well, when `every`
    /// is set: a person who types in such a session later brings them to be sent.
    fn prompts_of(&self, every: bool) -> io::Result<Vec<Prompt>> {
        let sink = FileSink::new(&self.data_dir);
        let mut all = Vec::new();
        for tool in &self.tools {
            let turns = if every {
                sink.all_user_turns(tool)?
            } else {
                sink.user_turns(tool)?
            };
            all.extend(turns.iter().map(Prompt::of));
        }
        all.sort_by(|a, b| compare_times(&a.time, &b.time));
        Ok(all)
    }

    /// Drops the queued live prompts and marks every live prompt that was stored and not sent as
    /// refused, so that no later start or switch-on sends what the person asked to erase.
    fn forget_unsent(&self) {
        {
            let mut queue = lock(&self.queue);
            queue.live.clear();
            queue.queued.clear();
        }
        // Every prompt stored, also the scripts' prompts of a session nobody has typed in yet: a
        // person who types in it after the erasure brings them to be sent, and they were erased.
        match self.prompts_of(true) {
            Ok(all) => {
                let mut journal = lock(&self.journal);
                let mut erased = lock(&self.erased);
                for prompt in all.iter().filter(|p| self.is_live(p)) {
                    erased.insert(prompt.key());
                    if let Err(e) = journal.refuse(prompt.key()) {
                        self.note_error(&format!("cannot write the journal: {e}"));
                    }
                }
            }
            Err(e) => self.note_error(&format!("cannot read the records: {e}")),
        }
    }

    /// Queues the live prompts that were stored but not sent before the agent stopped.
    fn recover(&self) {
        match self.prompts() {
            Ok(all) => all
                .into_iter()
                .filter(|p| self.is_live(p) && self.settings.collects(&p.tool))
                .for_each(|p| self.enqueue(p)),
            Err(e) => self.note_error(&format!("cannot read the records: {e}")),
        }
    }

    /// Whether the host's model calls get an answer: Claude Code is chosen, which the model
    /// gateway answers them on, or My model is set.
    fn model_answers(&self) -> bool {
        self.settings.harness() == Harness::ClaudeCode
            || Target::from_settings(&self.settings.model()).is_some()
    }

    fn backfill(&self, request: &BackfillRequest) -> Result<Value, String> {
        let since = days_ago(request.days).map_err(|e| e.to_string())?;
        // The files are read before the journal is locked: the readers and `status` use it.
        let all = self
            .prompts()
            .map_err(|e| format!("cannot read the records: {e}"))?;
        let first_start = self.since();
        let candidates: Vec<Prompt> = {
            let journal = lock(&self.journal);
            all.into_iter()
                .filter(|p| {
                    self.settings.collects(&p.tool)
                        && compare_times(&p.time, &since).is_ge()
                        && compare_times(&p.time, &first_start).is_lt()
                        && !journal.is_done(p.key())
                })
                .collect()
        };
        let mut per_tool: BTreeMap<&str, usize> =
            self.tools.iter().map(|tool| (*tool, 0)).collect();
        for p in &candidates {
            if let Some(n) = per_tool.get_mut(p.tool.as_str()) {
                *n += 1;
            }
        }
        let total = candidates.len();
        let chosen = request.limit.map_or(total, |limit| limit.min(total));
        if request.dry_run {
            return Ok(json!({
                "dry_run": true,
                "days": request.days,
                "prompts": per_tool,
                "total": total,
                "would_send": chosen,
            }));
        }
        if self.link.get().is_none() {
            return Err("Construct is not running yet".into());
        }
        if !self.model_answers() {
            return Err(
                "no model is set: choose Claude Code, or save the address, name and key of your model in the settings"
                    .into(),
            );
        }
        let mut queue = lock(&self.queue);
        if queue.backfill.as_ref().is_some_and(|left| !left.is_empty()) {
            return Err("a backfill is running; see `status`".into());
        }
        queue.backfill = Some(candidates.into_iter().take(chosen).collect());
        drop(queue);
        lock(&self.counts).backfill = BackfillCounts {
            state: if chosen == 0 { "done" } else { "running" },
            total: chosen as u64,
            ..BackfillCounts::default()
        };
        self.wake.notify_all();
        Ok(json!({
            "started": chosen > 0,
            "days": request.days,
            "prompts": per_tool,
            "queued": chosen,
        }))
    }

    fn status(&self) -> Value {
        let (queued, backfill_left) = {
            let queue = lock(&self.queue);
            (
                queue.live.len(),
                queue.backfill.as_ref().map_or(0, VecDeque::len),
            )
        };
        let (sent, refused) = {
            let journal = lock(&self.journal);
            (journal.sent.len(), journal.refused.len())
        };
        let counts = lock(&self.counts);
        let b = &counts.backfill;
        let mut backfill = json!({
            "state": if b.state.is_empty() { "idle" } else { b.state },
            "total": b.total,
            "sent": b.sent,
            "stored": b.stored,
            "failed": b.failed,
            "left": backfill_left,
        });
        if let Some(error) = &b.error {
            backfill["error"] = error.clone().into();
        }
        let mut facts = json!({
            "since": self.since(),
            "sent": sent,
            "added": counts.added,
            "unsure": counts.unsure,
            "refused": refused,
            "live": {
                "queued": queued,
                "sent": counts.live_sent,
                "stored": counts.live_stored,
                "failed": counts.live_failed,
            },
            "backfill": backfill,
        });
        if let Some(error) = &counts.error {
            facts["error"] = error.clone().into();
        }
        facts
    }

    fn note_error(&self, message: &str) {
        lock(&self.counts).error = Some(message.to_owned());
    }

    /// Waits for a new prompt or a backfill, at most `idle`.
    fn wait_for_work(&self) {
        let queue = lock(&self.queue);
        let _ = self.wake.wait_timeout(queue, self.timing.idle);
    }

    /// The prompt to send next, live ones first. It stays in its queue until it is settled.
    fn next(&self) -> Option<(Source, Prompt)> {
        let queue = lock(&self.queue);
        if let Some(p) = queue.live.front() {
            return Some((Source::Live, p.clone()));
        }
        queue
            .backfill
            .as_ref()
            .and_then(VecDeque::front)
            .map(|p| (Source::Backfill, p.clone()))
    }

    fn remove(&self, source: Source, key: u64) {
        let mut queue = lock(&self.queue);
        match source {
            Source::Live => {
                queue.live.pop_front();
                queue.queued.remove(&key);
            }
            Source::Backfill => {
                if let Some(left) = queue.backfill.as_mut() {
                    left.pop_front();
                }
            }
        }
    }

    fn run(&self) {
        self.recover();
        // Failed rounds of each live prompt in the queue.
        let mut strikes: HashMap<u64, u32> = HashMap::new();
        let mut failed_in_a_row = 0_u32;
        loop {
            let Some(connection) = self.link.get() else {
                self.wait_for_work();
                continue;
            };
            if !self.model_answers() {
                self.wait_for_work();
                continue;
            }
            let Some((source, prompt)) = self.next() else {
                self.wait_for_work();
                continue;
            };
            let key = prompt.key();
            if !self.settings.collects(&prompt.tool) {
                // Collection went off while it waited; see the module doc.
                self.remove(source, key);
                if source == Source::Backfill {
                    self.stop_backfill("collection is off");
                }
                continue;
            }
            match self.send(&connection, &prompt) {
                Ok(done) => {
                    strikes.remove(&key);
                    failed_in_a_row = 0;
                    self.remove(source, key);
                    self.settled(source, done);
                }
                Err(Failure::Unavailable(reason)) => {
                    self.note_error(&reason);
                    match source {
                        Source::Live => {
                            let strike = strikes.entry(key).or_default();
                            *strike += 1;
                            if *strike >= MAX_STRIKES {
                                // Left for the next start, which queues it again.
                                strikes.remove(&key);
                                self.remove(source, key);
                                lock(&self.counts).live_failed += 1;
                            }
                        }
                        Source::Backfill => {
                            // The rest of a backfill would fail the same way: stop it after a few.
                            self.remove(source, key);
                            failed_in_a_row += 1;
                            lock(&self.counts).backfill.failed += 1;
                            if failed_in_a_row >= MAX_FAILED_IN_A_ROW {
                                self.stop_backfill(&reason);
                                failed_in_a_row = 0;
                            }
                        }
                    }
                    // A pause after a failure is for the host to recover: nothing cuts it short.
                    std::thread::sleep(self.timing.failed);
                }
                Err(Failure::Refused(reason)) => {
                    self.note_error(&reason);
                    if source == Source::Backfill {
                        self.stop_backfill(&reason);
                    }
                    std::thread::sleep(self.timing.refused);
                }
                Err(Failure::Rejected(reason)) => {
                    // The mark stays: the host refused this prompt as such. A host that refuses
                    // every prompt (a changed schema) is stopped after a few, not drained.
                    self.note_error(&reason);
                    self.remove(source, key);
                    failed_in_a_row += 1;
                    {
                        let mut counts = lock(&self.counts);
                        match source {
                            Source::Live => counts.live_failed += 1,
                            Source::Backfill => counts.backfill.failed += 1,
                        }
                        self.finish_backfill(source, &mut counts);
                    }
                    if failed_in_a_row >= MAX_FAILED_IN_A_ROW {
                        if source == Source::Backfill {
                            self.stop_backfill(&reason);
                        }
                        failed_in_a_row = 0;
                        std::thread::sleep(self.timing.failed);
                    }
                }
            }
        }
    }

    fn stop_backfill(&self, reason: &str) {
        lock(&self.queue).backfill = None;
        let mut counts = lock(&self.counts);
        counts.backfill.state = "stopped";
        counts.backfill.error = Some(reason.to_owned());
    }

    fn settled(&self, source: Source, done: Done) {
        let mut counts = lock(&self.counts);
        let (stored, added) = match done {
            Done::Stored { added } => (true, added),
            Done::Nothing => (false, 0),
            Done::Unsure => {
                counts.unsure += 1;
                (false, 0)
            }
            Done::Skipped => {
                self.finish_backfill(source, &mut counts);
                return;
            }
        };
        counts.added += added;
        match source {
            Source::Live => {
                counts.live_sent += 1;
                counts.live_stored += u64::from(stored);
            }
            Source::Backfill => {
                counts.backfill.sent += 1;
                counts.backfill.stored += u64::from(stored);
            }
        }
        self.finish_backfill(source, &mut counts);
        counts.error = None;
    }

    /// Marks a backfill done when its last prompt is out of the queue.
    fn finish_backfill(&self, source: Source, counts: &mut Counts) {
        if source != Source::Backfill {
            return;
        }
        let finished = lock(&self.queue)
            .backfill
            .as_ref()
            .is_none_or(VecDeque::is_empty);
        if finished && counts.backfill.state == "running" {
            counts.backfill.state = "done";
        }
    }

    /// The context without what was typed while collection was off: those prompts and the answers
    /// to them stay on the machine, like the prompts themselves.
    fn without_refused(&self, turns: Vec<Turn>) -> Vec<Turn> {
        let journal = lock(&self.journal);
        let mut skipping = false;
        turns
            .into_iter()
            .filter(|t| {
                if t.role == Role::User {
                    skipping = journal.refused.contains(&Prompt::of(t).key());
                }
                !skipping
            })
            .collect()
    }

    /// One prompt: its context is read, it is marked in the journal, and then up to [`ATTEMPTS`]
    /// calls are made.
    fn send(&self, connection: &Connection, prompt: &Prompt) -> Result<Done, Failure> {
        if prompt.text.trim().is_empty() {
            return Ok(Done::Skipped);
        }
        // A chat conversation that was deleted while its message waited: nothing to send.
        if prompt.tool == crate::chat::SOURCE
            && FileSink::new(&self.data_dir)
                .read_session(&prompt.tool, &prompt.session)
                .map_err(|e| Failure::Unavailable(format!("cannot read the records: {e}")))?
                .is_empty()
        {
            return Ok(Done::Skipped);
        }
        // Before the mark: a prompt whose context cannot be read is not sent without it.
        // The whole session is read and cleaned before the last turns are taken, so a window never
        // opens in the middle of an answer to a prompt that was refused.
        let mut before = FileSink::new(&self.data_dir)
            .turns_before(&prompt.tool, &prompt.session, &prompt.time, usize::MAX)
            .map_err(|e| Failure::Unavailable(format!("cannot read the records: {e}")))?;
        before = self.without_refused(before);
        before.drain(..before.len().saturating_sub(CONTEXT_TURNS));
        let key = prompt.key();
        match lock(&self.journal).begin(key) {
            Ok(true) => {}
            // Sent already, by the other queue or before a restart.
            Ok(false) => return Ok(Done::Skipped),
            Err(e) => {
                return Err(Failure::Unavailable(format!(
                    "cannot write the journal: {e}"
                )));
            }
        }
        let (message, conversation) = input(&prompt.text, &before);
        let body = json!({ "message": message, "conversation": conversation }).to_string();
        match self.call_again(connection, &body, Wait::Background) {
            Reply::Answered(Answer::Stored { added }) => Ok(Done::Stored { added }),
            Reply::Answered(Answer::Nothing) => Ok(Done::Nothing),
            // A call that may have run is not sent again.
            Reply::MaybeProcessed => Ok(Done::Unsure),
            Reply::HostRefused(reason) => {
                self.take_back(key);
                Err(Failure::Refused(reason))
            }
            Reply::PromptRefused(reason) => Err(Failure::Rejected(reason)),
            Reply::Answered(Answer::Failed(reason) | Answer::GaveUp(reason))
            | Reply::NotDelivered(reason) => {
                self.take_back(key);
                Err(Failure::Unavailable(reason))
            }
        }
    }

    /// One call, made again while the host does not take it: an answer that is final (stored,
    /// nothing to store, a refusal, a result that is unknown) ends it, and the last reason is the
    /// answer of calls that all failed, as `NotDelivered`.
    ///
    /// What the queue sends is tried up to [`ATTEMPTS`] times with the pauses of [`Timing`], each
    /// call at its turn at the route, so a request of the person goes between them. An answer that
    /// says the host's model failed in all its own tries is not followed by another call at once:
    /// that would start the same tries again, and the queue's round after its pause is for that.
    /// What the person waits for is tried up to [`PERSON_ATTEMPTS`] times, and only while
    /// [`Timing::route`] fits in [`Timing::person`]; its turn is held by the caller.
    fn call_again(&self, connection: &Connection, body: &str, wait: Wait) -> Reply {
        let (attempts, began) = match wait {
            Wait::Background => (ATTEMPTS, None),
            Wait::Person => (PERSON_ATTEMPTS, Some(std::time::Instant::now())),
        };
        let mut last = String::new();
        for attempt in 0..attempts {
            if let Some(began) = began
                && attempt > 0
                && self.timing.person.saturating_sub(began.elapsed()) < self.timing.route
            {
                break;
            }
            let reply = match wait {
                Wait::Background => {
                    // Held for this call only, not for the pause: a request of the person that
                    // came meanwhile goes first, and this one waits behind it.
                    let _turn = self
                        .gate
                        .background(self.timing.person.saturating_add(self.timing.call));
                    call(connection, body, self.timing.call)
                }
                Wait::Person => call(connection, body, self.timing.call),
            };
            match reply {
                Reply::Answered(Answer::GaveUp(reason)) if wait == Wait::Background => {
                    return Reply::NotDelivered(reason);
                }
                Reply::Answered(Answer::Failed(reason) | Answer::GaveUp(reason))
                | Reply::NotDelivered(reason) => {
                    last = reason;
                }
                done => return done,
            }
            if attempt + 1 < attempts
                && let Some(pause) = self.timing.retry.get(attempt)
            {
                std::thread::sleep(*pause);
            }
        }
        Reply::NotDelivered(last)
    }

    fn remember(&self, lines: &[String], go: &dyn Fn() -> bool, wait: Wait) -> Remembered {
        let packed = pack(lines);
        let messages: Vec<String> = packed.iter().map(|(message, _)| message.clone()).collect();
        let round = self.send_each(&messages, go, wait);
        let mut done = round.done;
        // From the messages the route dealt with to the lines they hold.
        done.done = match (&done.error, done.done) {
            (None, _) => lines.len(),
            (Some(_), 0) => 0,
            (Some(_), dealt) => packed[dealt - 1].1,
        };
        let held =
            |at: usize| packed[at].1 - at.checked_sub(1).map_or(0, |before| packed[before].1);
        done.refused = refusal(round.refused.into_iter().map(|(at, why)| (held(at), why)));
        done
    }

    fn correct(&self, changes: &[Correction], go: &dyn Fn() -> bool, wait: Wait) -> Remembered {
        let messages: Vec<String> = changes.iter().map(Correction::message).collect();
        let round = self.send_each(&messages, go, wait);
        let mut done = round.done;
        done.unmatched = round
            .unchanged
            .into_iter()
            .filter_map(|at| match &changes[at] {
                Correction::Replace { new, .. } => Some(new.clone()),
                // A fact that is not there is gone, as the person said.
                Correction::Remove { .. } => None,
            })
            .collect();
        // A refused change is dropped as it is: its new text is not said as a statement, because
        // the fact it was to replace would stay beside it.
        done.refused = refusal(round.refused.into_iter().map(|(_, why)| (1, why)));
        done
    }

    /// Each of `messages` to the route, in order, until one fails or `go` answers `false`. A
    /// message the host refuses for itself is left out and the sending goes on: it would be
    /// refused again, and the messages behind it are not at fault.
    fn send_each(&self, messages: &[String], go: &dyn Fn() -> bool, wait: Wait) -> Round {
        let mut round = Round {
            done: Remembered::default(),
            unchanged: Vec::new(),
            refused: Vec::new(),
        };
        if !self.settings.collects(crate::chat::SOURCE) {
            round.done.error = Some("collection is off".into());
            return round;
        }
        let Some(connection) = self.link.get() else {
            round.done.error = Some("Construct is not running yet".into());
            return round;
        };
        for (at, message) in messages.iter().enumerate() {
            if !go() {
                round.done.error = Some("the sending was stopped".into());
                break;
            }
            match self.say(&connection, message, wait) {
                Ok(Said::Stored(added)) => round.done.stored += added,
                Ok(Said::Nothing) => round.unchanged.push(at),
                Ok(Said::Refused(reason)) => round.refused.push((at, reason)),
                Err(reason) => {
                    round.done.error = Some(reason);
                    break;
                }
            }
            round.done.done = at + 1;
        }
        round
    }

    /// One message to the route, tried again when the host did not take it (see `call_again`).
    ///
    /// A message the host may have run without saying so (`MaybeProcessed`) ends the sending as
    /// not taken, although the call layer does not send a prompt again by itself: the caller
    /// sends it again with the rest, and the route compares what it is sent with the facts it
    /// holds, so a statement it did store is not stored twice.
    fn say(&self, connection: &Connection, message: &str, wait: Wait) -> Result<Said, String> {
        let (message, conversation) = input(message, &[]);
        let body = json!({ "message": message, "conversation": conversation }).to_string();
        match self.call_again(connection, &body, wait) {
            Reply::Answered(Answer::Stored { added }) => Ok(Said::Stored(added)),
            Reply::Answered(Answer::Nothing) => Ok(Said::Nothing),
            Reply::PromptRefused(reason) => Ok(Said::Refused(reason)),
            Reply::MaybeProcessed => Err("the host did not say whether it stored the facts".into()),
            Reply::HostRefused(reason)
            | Reply::Answered(Answer::Failed(reason) | Answer::GaveUp(reason))
            | Reply::NotDelivered(reason) => Err(reason),
        }
    }

    fn take_back(&self, key: u64) {
        let mut journal = lock(&self.journal);
        // Read under the journal lock, which `forget_unsent` also holds while it records the keys:
        // an erase either comes before this read, or finds the prompt marked as sent and not given
        // back yet, and then this call sees its key.
        let erased = lock(&self.erased).contains(&key);
        // A prompt that was being sent when the person erased is not given back: it would be
        // queued again at the next start.
        let result = journal
            .undo(key)
            .and_then(|()| if erased { journal.refuse(key) } else { Ok(()) });
        if let Err(e) = result {
            drop(journal);
            self.note_error(&format!("cannot write the journal: {e}"));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // a failed `unwrap` in a test is a failed test
mod tests {
    use super::*;

    fn manager(name: &str) -> Manager {
        let dir = std::env::temp_dir().join(format!("cb-manage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = Settings::open(&dir.join("config")).unwrap();
        Manager::open_with(
            &dir.join("data"),
            settings,
            Link::default(),
            Timing::default(),
        )
        .unwrap()
    }

    fn prompt() -> Prompt {
        Prompt {
            tool: "claude-code".into(),
            session: "s".into(),
            time: "2099-01-01T00:00:00Z".into(),
            text: "t".into(),
        }
    }

    /// A host that answers every call as one that is not erasing: `202` to the erasure route,
    /// `200` to the rest, each with the settings of the person.
    fn idle_host() -> Connection {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let status = if first.starts_with("POST") {
                    "202 Accepted"
                } else {
                    "200 OK"
                };
                let answer = r#"{"subject_id":"s","personalization_enabled":true,"erasure_in_progress":false}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        Connection {
            port,
            token: "t".into(),
        }
    }

    #[test]
    fn a_timed_pause_that_read_the_phase_before_an_erasure_ran_is_refused() {
        let m = manager("pause-stale-phase");
        m.inner
            .settings
            .apply(Update::parse(r#"{"answered":true}"#).unwrap())
            .unwrap();
        m.inner.link.set(idle_host());
        m.set_gear_reset(Arc::new(|| Ok(())));
        // The pause read the phase, and then a whole erasure ran before its save.
        let phase = m.inner.erasure_phase.load(Ordering::SeqCst);
        let erased: Value = serde_json::from_str(&m.erase()).unwrap();
        assert_eq!(erased["erasure"], "started", "{erased}");
        let at = (time::OffsetDateTime::now_utc() + time::Duration::hours(1))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let pause = format!(r#"{{"collection":{{"enabled":false,"resume_at":"{at}"}}}}"#);

        assert_eq!(
            m.pause_since(phase, Update::parse(&pause).unwrap()),
            Err(PAUSE_DURING_ERASURE.to_owned())
        );
        assert_eq!(m.inner.settings.collection().resume_at, None);
        // Read after the erasure, the same pause is a fresh choice.
        m.apply_settings(Update::parse(&pause).unwrap()).unwrap();
        assert!(m.inner.settings.collection().resume_at.is_some());
    }

    #[test]
    fn an_erasure_during_a_send_makes_a_failing_prompt_refused_not_given_back() {
        let manager = manager("forget-in-flight");
        let inner = &manager.inner;
        let mut stored = prompt();
        stored.time = "2099-01-01T00:00:00Z".into();
        let turn = Turn {
            tool: stored.tool.clone(),
            session: stored.session.clone(),
            time: stored.time.clone(),
            folder: String::new(),
            branch: String::new(),
            role: Role::User,
            author: connectors::Author::Unknown,
            text: stored.text.clone(),
            tools: Vec::new(),
        };
        let mut sink = FileSink::new(&inner.data_dir);
        sink.append(&connectors::Record::Turn(turn)).unwrap();
        sink.save_progress(&crate::records::Progress::default())
            .unwrap();

        // The prompt is being sent when the person erases, and its calls then fail.
        let key = stored.key();
        assert!(lock(&inner.journal).begin(key).unwrap());
        inner.forget_unsent();
        inner.take_back(key);
        let journal = lock(&inner.journal);
        assert!(journal.is_done(key));
        assert!(!journal.sent.contains(&key));
    }

    #[test]
    fn a_prompt_whose_calls_fail_is_given_back_unless_the_person_erased_meanwhile() {
        let manager = manager("take-back");
        let inner = &manager.inner;
        let key = prompt().key();

        // Sent, then given back: it can be queued again at the next start.
        assert!(lock(&inner.journal).begin(key).unwrap());
        inner.take_back(key);
        assert!(!lock(&inner.journal).is_done(key));

        // The same prompt in flight when the person erased: it ends refused, never given back.
        assert!(lock(&inner.journal).begin(key).unwrap());
        lock(&inner.erased).insert(key);
        inner.take_back(key);
        let journal = lock(&inner.journal);
        assert!(journal.is_done(key));
        assert!(!journal.sent.contains(&key));
    }

    #[test]
    fn lines_are_packed_into_messages_within_the_limit_and_empty_ones_are_dropped() {
        let line = "x".repeat(FACTS_MESSAGE_LIMIT / 2 - 1);
        let lines = vec![
            line.clone(),
            String::new(),
            line.clone(),
            "last".to_owned(),
            "  ".to_owned(),
        ];
        let messages = pack(&lines);
        assert_eq!(messages.len(), 2);
        assert!(messages[0].0.chars().count() <= FACTS_MESSAGE_LIMIT);
        assert_eq!(messages[0].0, format!("{line}\n{line}"));
        assert_eq!(messages[1].0, "last");
        assert!(pack(&[]).is_empty());
    }

    #[test]
    fn each_packed_message_says_how_many_lines_it_and_the_ones_before_it_hold() {
        let line = "x".repeat(FACTS_MESSAGE_LIMIT / 2 - 1);
        let lines = vec![
            line.clone(),
            String::new(),
            line.clone(),
            "last".to_owned(),
            "  ".to_owned(),
        ];
        let upto: Vec<usize> = pack(&lines).into_iter().map(|(_, upto)| upto).collect();
        // A dropped empty line counts with the message before it.
        assert_eq!(upto, [3, 5]);
    }
}
