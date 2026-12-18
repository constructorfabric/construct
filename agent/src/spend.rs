//! What the agent's calls on Claude Code cost in the last hour, and the cap the person puts on it.
//!
//! Every attempt `claude_model` gets a result for adds its cost here, whatever its flow. The spend
//! is the sum of the last [`WINDOW`], kept in memory only: an agent that starts again starts from
//! zero. A cap of 0 is no cap. Over the cap, the background work (the suggestions, the labels, the
//! screen text records, the chat prompts sent to Construct) skips its pass until enough of the
//! oldest costs have left the window; the planner and the calls a person waits on are never held,
//! and their costs count all the same.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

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
}

#[derive(Default)]
struct State {
    /// The cost of each call with the time it ended, oldest first.
    costs: VecDeque<(SystemTime, f64)>,
    /// The last check found the spend at the cap, and the log said so.
    reached: bool,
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
        }))
    }

    /// Adds the cost of a call that ended now. A call that cost nothing is not kept.
    pub fn add(&self, cost: f64) {
        if cost.is_finite() && cost > 0.0 {
            let now = self.0.clock.now();
            lock(&self.0.state).costs.push_back((now, cost));
        }
    }

    /// The spend of the last [`WINDOW`] against `cap`. The first check that finds the cap reached,
    /// and the first after that finds it is not, each write one line, with the amounts only.
    #[must_use]
    pub fn check(&self, cap: f64) -> Cap {
        let now = self.0.clock.now();
        let mut state = lock(&self.0.state);
        while state
            .costs
            .front()
            .is_some_and(|(at, _)| *at + WINDOW <= now)
        {
            state.costs.pop_front();
        }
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
            if state.reached {
                eprintln!(
                    "model: the hourly spend cap is reached: {spent:.2} of {cap:.2} USD in the last hour; background work waits"
                );
            } else {
                eprintln!(
                    "model: the spend is under the hourly cap again: {spent:.2} of {cap:.2} USD in the last hour; background work goes on"
                );
            }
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
    fn the_cap_frees_when_enough_of_the_oldest_costs_have_left_the_hour() {
        let costs = VecDeque::from([(minutes(0), 0.5), (minutes(10), 0.5), (minutes(20), 0.5)]);
        assert_eq!(frees_at(&costs, 1.2), Some(minutes(60)));
        assert_eq!(frees_at(&costs, 1.0), Some(minutes(70)));
    }
}
