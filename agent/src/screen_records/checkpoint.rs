//! Only queued work belongs in the encrypted profile. The ledger already
//! persists forget requests. Worker-local wipe counters restart at zero.

use super::{Batch, CHECK_EVERY, MAX_TRIES, Remembered, ScreenRecords, Settings, Slot, State};
use crate::sync::lock;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::time::SystemTime;

#[derive(Serialize, Deserialize)]
struct Pending {
    locked_at: SystemTime,
    batches: Vec<Batch>,
    remembered: VecDeque<Remembered>,
    current: Option<String>,
}

impl State {
    pub(super) fn retain_allowed(&mut self, settings: &Settings) {
        let allowed = |batch: &Batch| !batch.place.private && settings.permits_text(&batch.place);
        self.batches.retain(allowed);
        self.due.retain(allowed);
        self.retries.retain(allowed);
        if self.posting.as_ref().is_some_and(|batch| !allowed(batch)) {
            self.posting = None;
        }
        self.remembered
            .retain(|known| !known.place.private && settings.permits_text(&known.place));
    }
}

impl ScreenRecords {
    pub(super) fn checkpoint(&self, slot: Slot) {
        let inner = &self.0;
        if let Some(saved) = slot.take::<Pending>()
            && inner.collecting()
        {
            let mut state = lock(&inner.state);
            state.batches = saved.batches;
            state.current = saved.current;
            state.remembered = saved.remembered;
            state.retain_allowed(&inner.settings);
            let locked = inner
                .clock
                .now()
                .duration_since(saved.locked_at)
                .unwrap_or_default();
            for batch in &mut state.batches {
                // Being locked is not a failed attempt to reach the host.
                // Absolute retry deadlines still expire while locked.
                batch.held_up = batch.held_up.saturating_add(locked);
                if !batch.sealed {
                    batch.have.extend(batch.lines.iter().cloned());
                }
            }
        }
        let records = self.clone();
        slot.on_erase(move || {
            let mut state = lock(&records.0.state);
            state.clear();
            lock(&records.0.reads).clear();
        });
        let records = self.clone();
        slot.on_lock(move || records.snapshot());
    }

    fn snapshot(&self) -> Option<Pending> {
        let inner = &self.0;
        let mut state = lock(&inner.state);
        let reads = std::mem::take(&mut *lock(&inner.reads));
        for (wipes, read) in reads {
            if wipes == inner.texts.wipes() {
                self.gather(&mut state, &read);
            }
        }
        let collecting = inner.sync(&mut state);
        state.stopped = true;
        if !collecting {
            return None;
        }
        state.retain_allowed(&inner.settings);
        let locked_at = inner.clock.now();
        let mut batches = std::mem::take(&mut state.retries);
        if let Some(mut batch) = state.posting.take() {
            // Equivalent to a lost reply. Preserve the exact payload, identity
            // and ledger entry so intake can recognize a repeat.
            batch.tries += 1;
            if batch.tries < MAX_TRIES {
                batch.not_before = Some(locked_at + CHECK_EVERY);
                batches.push(batch);
            }
        }
        batches.extend(state.due.drain(..));
        batches.append(&mut state.batches);
        if batches.is_empty() {
            return None;
        }
        // Keep deduplication context only for windows still awaiting delivery.
        let windows: HashSet<_> = batches.iter().map(|batch| &batch.window).collect();
        let mut remembered = std::mem::take(&mut state.remembered);
        remembered.retain(|known| windows.contains(&known.window));
        let current = state
            .current
            .take()
            .filter(|window| windows.contains(window));
        Some(Pending {
            locked_at,
            batches,
            remembered,
            current,
        })
    }
}
