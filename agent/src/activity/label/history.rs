//! A lock may interrupt a model call. Only short, local changes to the retry
//! history take this mutex. A pass from before an erasure cannot update it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::{Key, LIST_VERSION};
use crate::sync::lock;
use crate::vault::checkpoint::Slot;

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Session {
    pub unattended: bool,
    pub failures: u32,
    /// Includes answers the size limit on labels.json forced out.
    pub answered: bool,
    /// When setup named a single part, a later turn may split it into parts.
    pub setup_kept: Option<String>,
}

#[derive(Default)]
pub(super) struct History {
    generation: u64,
    pub profile_waits: u32,
    pub next_pass: Option<SystemTime>,
    pub sessions: BTreeMap<Key, Session>,
}

// The session keys are pairs, so store them as rows rather than JSON object keys.
#[derive(Deserialize, Serialize)]
struct Snapshot {
    list: u64,
    profile_waits: u32,
    next_pass: Option<SystemTime>,
    sessions: Vec<(Key, Session)>,
}

pub(super) struct Pass {
    history: Arc<Mutex<History>>,
    generation: u64,
}

impl Pass {
    pub fn open(slot: Slot) -> Self {
        let mut history = History::default();
        if let Some(saved) = slot.take::<Snapshot>().filter(|s| s.list == LIST_VERSION) {
            history.profile_waits = saved.profile_waits;
            history.next_pass = saved.next_pass;
            history.sessions = saved.sessions.into_iter().collect();
        }
        let history = Arc::new(Mutex::new(history));
        let erased = history.clone();
        slot.on_erase(move || {
            let mut state = lock(&erased);
            *state = History {
                generation: state.generation + 1,
                ..History::default()
            };
        });
        let saved = history.clone();
        slot.on_lock(move || {
            let state = lock(&saved);
            Some(Snapshot {
                list: LIST_VERSION,
                profile_waits: state.profile_waits,
                next_pass: state.next_pass,
                sessions: state
                    .sessions
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            })
        });
        Self {
            history,
            generation: 0,
        }
    }

    pub fn begin(&mut self) {
        self.generation = lock(&self.history).generation;
    }

    pub fn current(&self) -> Option<MutexGuard<'_, History>> {
        let state = lock(&self.history);
        (state.generation == self.generation).then_some(state)
    }

    pub fn update(&self, key: Key, change: impl FnOnce(&mut Session)) {
        if let Some(mut history) = self.current() {
            change(history.sessions.entry(key).or_default());
        }
    }

    pub fn keep(&self, key: Key, setup_time: Option<String>) {
        self.update(key, |session| {
            session.setup_kept = setup_time;
            session.answered = true;
        });
    }
}
