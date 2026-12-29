//! What the agent's calls on Claude Code cost in the last hour, and the cap the person puts on it.
//!
//! Every attempt `claude_model` gets a result for adds its cost here, whatever its flow. The spend
//! is the sum of the last [`WINDOW`], kept in memory only: an agent that starts again starts from
//! zero. Locking replaces the Mac worker, but the supervisor retains the rolling hour.
//! A cap of 0 is no cap. Over the cap, the background work (the suggestions, the labels, the
//! screen text records, the chat prompts sent to Construct) skips its pass until enough of the
//! oldest costs have left the window; the planner and the calls a person waits on are never held,
//! and their costs count all the same.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::diagnostics::Event;
use crate::follow::rfc3339;
use crate::screen::{Clock, SystemClock};
use crate::sync::lock;

/// How far back the spend counts.
pub const WINDOW: Duration = Duration::from_hours(1);

/// The cost of every call of the last [`WINDOW`]. Clones are the same record.
#[derive(Clone)]
pub struct Spend(Arc<Inner>);

struct Inner {
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    // Only the active worker mirrors changes. Standalone agents keep their own record.
    mirror: Option<fn(Change)>,
}

/// What some calls used (the planner's, or a dashboard setup's), counted the way the memory check counts: the calls, the tokens
/// in (cache reads and writes included), the tokens out, and the price at API rates. Numbers only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Used {
    pub calls: u64,
    pub prompt: u64,
    pub answer: u64,
    /// Dollars at API rates, as Claude Code reports them.
    pub usd: f64,
    /// Calls that report tokens and no price (an API model), so `usd` is short by their cost.
    pub unpriced: u64,
}

impl Used {
    /// What came after `earlier`, a snapshot of the same counter.
    #[must_use]
    pub fn since(self, earlier: Self) -> Self {
        Self {
            calls: self.calls.saturating_sub(earlier.calls),
            prompt: self.prompt.saturating_sub(earlier.prompt),
            answer: self.answer.saturating_sub(earlier.answer),
            usd: (self.usd - earlier.usd).max(0.0),
            unpriced: self.unpriced.saturating_sub(earlier.unpriced),
        }
    }

    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            calls: self.calls + other.calls,
            prompt: self.prompt + other.prompt,
            answer: self.answer + other.answer,
            usd: self.usd + other.usd,
            unpriced: self.unpriced + other.unpriced,
        }
    }
}

#[derive(Default)]
struct State {
    /// Everything the planner's calls used since the agent started.
    planner: Used,
    /// Everything the calls of the dashboard setup used since the agent started.
    setup: Used,
    /// The cost of each call with the time it ended, oldest first.
    costs: VecDeque<(SystemTime, f64)>,
    /// The last check found the spend at the cap, and the log said so.
    reached: bool,
}

/// Private worker protocol. Keep the exact cost, including fractions below log precision.
/// Never send a model, request, credential or account identifier with the amount.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) enum Change {
    Charge(SystemTime, u64),
    Reached(bool),
}

impl State {
    fn expire(&mut self, now: SystemTime) {
        while self
            .costs
            .front()
            .is_some_and(|(at, _)| *at + WINDOW <= now)
        {
            self.costs.pop_front();
        }
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Charge(at, bits) => self.costs.push_back((at, f64::from_bits(bits))),
            Change::Reached(reached) => self.reached = reached,
        }
    }
}

impl Default for Spend {
    fn default() -> Self {
        Self::with_clock(Arc::new(SystemClock))
    }
}

impl fmt::Debug for Spend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spend").finish_non_exhaustive()
    }
}

/// The spend against a cap, at the moment of a check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cap {
    /// Dollars per hour; 0 is no cap.
    pub cap: f64,
    /// Dollars spent in the last [`WINDOW`].
    pub spent: f64,
    /// When the spend falls under the cap, while it is at or over it.
    pub frees_at: Option<SystemTime>,
}

/// Where the spend stands against the cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapState {
    /// No cap is set.
    Off,
    /// A cap is set and the spend is under it.
    Under,
    /// A cap is set and the spend is at or over it.
    Reached,
}

impl CapState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Under => "under",
            Self::Reached => "reached",
        }
    }
}

impl Cap {
    /// Whether the spend is at or over a cap that is set.
    #[must_use]
    pub fn reached(&self) -> bool {
        self.frees_at.is_some()
    }

    #[must_use]
    pub fn state(&self) -> CapState {
        if self.cap <= 0.0 {
            CapState::Off
        } else if self.reached() {
            CapState::Reached
        } else {
            CapState::Under
        }
    }

    pub(crate) fn line(self) -> String {
        let Self { spent, cap, .. } = self;
        if self.reached() {
            format!(
                "model: the hourly spend cap is reached: {spent:.2} of {cap:.2} USD in the last hour; background work waits"
            )
        } else {
            format!(
                "model: the spend is under the hourly cap again: {spent:.2} of {cap:.2} USD in the last hour; background work goes on"
            )
        }
    }

    /// The `spend_cap` part of the agent's `status`: `state` is `off`, `under` or `reached`, the
    /// amounts are in dollars, and `frees_at` (RFC 3339, UTC) is there while the cap is reached.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut row = json!({
            "state": self.state().as_str(),
            "cap_usd_per_hour": self.cap,
            "spent_usd": (self.spent * 10_000.0).round() / 10_000.0,
        });
        if let Some(at) = self.frees_at.and_then(rfc3339) {
            row["frees_at"] = at.into();
        }
        row
    }
}

impl Spend {
    /// A record that tells the time by `clock`; for the tests.
    #[must_use]
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self(Arc::new(Inner {
            clock,
            state: Mutex::new(State::default()),
            mirror: None,
        }))
    }

    pub(crate) fn snapshot(&self) -> Vec<Change> {
        let mut state = lock(&self.0.state);
        state.expire(self.0.clock.now());
        state
            .costs
            .iter()
            .map(|(at, cost)| Change::Charge(*at, cost.to_bits()))
            .chain(std::iter::once(Change::Reached(state.reached)))
            .collect()
    }

    pub(crate) fn restore(changes: Vec<Change>, mirror: fn(Change)) -> Self {
        let mut state = State::default();
        for change in changes {
            state.apply(change);
        }
        Self(Arc::new(Inner {
            clock: Arc::new(SystemClock),
            state: Mutex::new(state),
            mirror: Some(mirror),
        }))
    }

    pub(crate) fn record(&self, change: Change) {
        let mut state = lock(&self.0.state);
        state.expire(self.0.clock.now());
        state.apply(change);
    }

    /// Adds the cost of a call that ended now. A call that cost nothing is not kept.
    pub fn add(&self, cost: f64) {
        if cost.is_finite() && cost > 0.0 {
            let mut state = lock(&self.0.state);
            let now = self.0.clock.now();
            state.expire(now);
            state.costs.push_back((now, cost));
            if let Some(mirror) = self.0.mirror {
                mirror(Change::Charge(now, cost.to_bits()));
            }
        }
    }

    /// Adds the usage of a call of the planner. It is kept for as long as the agent runs, apart
    /// from the hour's spend, which `add` keeps.
    pub fn add_planner(&self, used: Used) {
        let mut state = lock(&self.0.state);
        state.planner = state.planner.plus(used);
    }

    /// Adds the usage of a call that reads the sessions or writes the profile for the setup, as
    /// [`Self::add_planner`] does for the planner.
    pub fn add_setup(&self, used: Used) {
        let mut state = lock(&self.0.state);
        state.setup = state.setup.plus(used);
    }

    /// What the calls of the dashboard setup used since the agent started.
    #[must_use]
    pub fn setup(&self) -> Used {
        lock(&self.0.state).setup
    }

    /// Adds `used` to the count its flow has, if it has one.
    pub(crate) fn add_used(&self, flow: crate::model::Flow, used: Used) {
        match flow {
            crate::model::Flow::Planner => self.add_planner(used),
            crate::model::Flow::SessionNotes | crate::model::Flow::Profile => {
                self.add_setup(used);
            }
            _ => {}
        }
    }

    /// What the planner's calls used since the agent started.
    #[must_use]
    pub fn planner(&self) -> Used {
        lock(&self.0.state).planner
    }

    /// The spend of the last [`WINDOW`] against `cap`. The first check that finds the cap reached,
    /// and the first after that finds it is not, each write one line, with the amounts only.
    #[must_use]
    pub fn check(&self, cap: f64) -> Cap {
        let now = self.0.clock.now();
        let mut state = lock(&self.0.state);
        state.expire(now);
        let spent = state.costs.iter().fold(0.0, |sum, (_, cost)| sum + cost);
        let frees_at = if cap > 0.0 && spent >= cap {
            frees_at(&state.costs, cap)
        } else {
            None
        };
        let checked = Cap {
            cap,
            spent,
            frees_at,
        };
        if checked.reached() != state.reached {
            state.reached = checked.reached();
            if let Some(mirror) = self.0.mirror {
                mirror(Change::Reached(state.reached));
            }
            Event::SpendCap(checked).emit();
        }
        checked
    }
}

/// When the oldest costs have left the window enough that the rest is under `cap`.
fn frees_at(costs: &VecDeque<(SystemTime, f64)>, cap: f64) -> Option<SystemTime> {
    let mut left: f64 = costs.iter().map(|(_, cost)| cost).sum();
    costs.iter().find_map(|(at, cost)| {
        left -= cost;
        (left < cap).then(|| *at + WINDOW)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: SystemTime = SystemTime::UNIX_EPOCH;

    fn minutes(n: u64) -> SystemTime {
        START + Duration::from_mins(n)
    }

    #[test]
    fn only_unexpired_charges_survive_a_lock_and_their_deadline_does_not_move() {
        struct Time(Mutex<SystemTime>);
        impl Clock for Time {
            fn now(&self) -> SystemTime {
                *lock(&self.0)
            }
        }
        let clock = Arc::new(Time(Mutex::new(minutes(0))));
        let supervisor = Spend::with_clock(clock.clone());
        supervisor.add(0.5);
        *lock(&clock.0) = minutes(12);
        supervisor.add(0.000_012_34);
        assert!(supervisor.check(0.4).reached());
        // The first charge aged out while locked. Preserve the second even though
        // it would round to zero in the diagnostic log.
        *lock(&clock.0) = minutes(60);
        let snapshot = supervisor.snapshot();
        assert!(matches!(snapshot.as_slice(), [
            Change::Charge(at, bits), Change::Reached(true)
        ] if *at == minutes(12) && *bits == 0.000_012_34_f64.to_bits()));
        assert_eq!(supervisor.check(0.000_01).frees_at, Some(minutes(72)));
        *lock(&clock.0) = minutes(72);
        assert!(!supervisor.check(0.000_01).reached());
        assert!(matches!(
            supervisor.snapshot().as_slice(),
            [Change::Reached(false)]
        ));
    }

    #[test]
    fn the_cap_frees_when_enough_of_the_oldest_costs_have_left_the_hour() {
        let costs = VecDeque::from([(minutes(0), 0.5), (minutes(10), 0.5), (minutes(20), 0.5)]);
        assert_eq!(frees_at(&costs, 1.2), Some(minutes(60)));
        assert_eq!(frees_at(&costs, 1.0), Some(minutes(70)));
    }
}
