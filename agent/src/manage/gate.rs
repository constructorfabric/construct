//! Whose turn it is to call the route. The route plans each message against the version of the
//! profile it read and writes only if the version is still that one; a write that lands meanwhile
//! makes the host plan the message again, and the host gives a message about 20 seconds in all
//! (27 with the write). So two calls that run side by side on the same profile make one of them
//! run out of time about as often as not.
//!
//! The queue of the prompts and the setup's outbox are background calls, which may overlap each
//! other as they always did. A request the person made and waits for (Add as my item) is not: it
//! takes the route when the background call in progress has ended, and no background call starts
//! while it waits or calls. No wait is unbounded: past its limit a call goes on anyway, as it did
//! before the gate, so a stuck call can never close the route.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::sync::lock;

#[derive(Default)]
struct State {
    /// Background calls in progress.
    background: usize,
    /// Requests of the person that wait for their turn or are calling.
    person: usize,
    /// Whether one of them is calling.
    person_calling: bool,
}

#[derive(Default)]
pub(super) struct Gate {
    state: Mutex<State>,
    changed: Condvar,
}

/// A turn at the route; it ends when this is dropped.
pub(super) struct Turn<'a> {
    gate: &'a Gate,
    person: bool,
}

impl Gate {
    /// The turn of a background call: waits, at most `limit`, while a request of the person waits
    /// or calls.
    pub(super) fn background(&self, limit: Duration) -> Turn<'_> {
        let state = lock(&self.state);
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, limit, |s| s.person > 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.background += 1;
        Turn {
            gate: self,
            person: false,
        }
    }

    /// The turn of a request of the person. It is counted at once, so no background call starts
    /// from here on; then it waits, at most `limit`, for the background calls in progress and for
    /// the requests of the person ahead of it.
    pub(super) fn person(&self, limit: Duration) -> Turn<'_> {
        let mut state = lock(&self.state);
        state.person += 1;
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, limit, |s| s.background > 0 || s.person_calling)
            .unwrap_or_else(PoisonError::into_inner);
        state.person_calling = true;
        Turn {
            gate: self,
            person: true,
        }
    }

    /// Whether a request of the person waits or calls.
    pub(super) fn person_waits(&self) -> bool {
        lock(&self.state).person > 0
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.gate.state);
        if self.person {
            state.person = state.person.saturating_sub(1);
            state.person_calling = false;
        } else {
            state.background = state.background.saturating_sub(1);
        }
        drop(state);
        self.gate.changed.notify_all();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // a failed `unwrap` in a test is a failed test
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn the_person_waits_for_the_background_call_in_progress_and_then_goes_alone() {
        let gate = Arc::new(Gate::default());
        let background = gate.background(LONG);
        let went = Arc::new(AtomicBool::new(false));
        let waiter = {
            let (gate, went) = (Arc::clone(&gate), Arc::clone(&went));
            std::thread::spawn(move || {
                let _turn = gate.person(LONG);
                went.store(true, Ordering::SeqCst);
            })
        };
        // It is counted at once, though it has not gone.
        let began = Instant::now();
        while !gate.person_waits() {
            assert!(began.elapsed() < LONG, "the request was never counted");
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            !went.load(Ordering::SeqCst),
            "it went beside a background call"
        );
        drop(background);
        waiter.join().unwrap();
        assert!(went.load(Ordering::SeqCst));
        assert!(!gate.person_waits());
    }

    #[test]
    fn no_background_call_starts_while_the_person_waits_or_calls() {
        let gate = Arc::new(Gate::default());
        let person = gate.person(LONG);
        let started = Arc::new(AtomicBool::new(false));
        let background = {
            let (gate, started) = (Arc::clone(&gate), Arc::clone(&started));
            std::thread::spawn(move || {
                let _turn = gate.background(LONG);
                started.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!started.load(Ordering::SeqCst), "a background call started");
        drop(person);
        background.join().unwrap();
        assert!(started.load(Ordering::SeqCst));
    }

    #[test]
    fn background_calls_overlap_each_other() {
        let gate = Gate::default();
        let _one = gate.background(LONG);
        let began = Instant::now();
        let _two = gate.background(LONG);
        assert!(began.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn requests_of_the_person_go_one_at_a_time() {
        let gate = Arc::new(Gate::default());
        let first = gate.person(LONG);
        let second_went = Arc::new(AtomicBool::new(false));
        let second = {
            let (gate, went) = (Arc::clone(&gate), Arc::clone(&second_went));
            std::thread::spawn(move || {
                let _turn = gate.person(LONG);
                went.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!second_went.load(Ordering::SeqCst));
        drop(first);
        second.join().unwrap();
        assert!(second_went.load(Ordering::SeqCst));
    }

    #[test]
    fn a_wait_that_runs_out_lets_the_call_go_on_and_the_count_ends_with_the_turns() {
        let gate = Gate::default();
        let _stuck = gate.background(LONG);
        let began = Instant::now();
        let person = gate.person(Duration::from_millis(30));
        assert!(began.elapsed() >= Duration::from_millis(30));
        assert!(gate.person_waits());
        drop(person);
        assert!(!gate.person_waits());
        // A background call waits behind a person no longer than its limit either.
        let person = gate.person(Duration::from_millis(30));
        let began = Instant::now();
        let _turn = gate.background(Duration::from_millis(30));
        assert!(began.elapsed() >= Duration::from_millis(30));
        drop(person);
    }
}
