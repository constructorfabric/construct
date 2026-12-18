//! A clock the test moves.
#![allow(clippy::unwrap_used, dead_code)]

use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use construct_agent::screen::Clock;

/// Tells the time it was set to, until the test moves it.
pub struct StepClock(pub Mutex<SystemTime>);

impl StepClock {
    pub fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for StepClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap()
    }
}
