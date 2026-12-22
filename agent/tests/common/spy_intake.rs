//! The real intake of the screen text records, which keeps the status of every answer.
#![allow(clippy::unwrap_used, dead_code)]

use std::sync::{Arc, Mutex};

use construct_agent::host::Connection;
use construct_agent::screen_records::{Answer, HostIntake, Intake};

pub struct Spy {
    /// The status of every answer to a record.
    pub statuses: Mutex<Vec<u16>>,
    /// The status of every answer to a call to forget records.
    pub forgets: Mutex<Vec<u16>>,
}

impl Spy {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            statuses: Mutex::new(Vec::new()),
            forgets: Mutex::new(Vec::new()),
        })
    }
}

impl Intake for Spy {
    fn post(&self, connection: &Connection, body: &str) -> Answer {
        let answer = HostIntake.post(connection, body);
        if let Answer::Status { code, .. } = &answer {
            self.statuses.lock().unwrap().push(*code);
        }
        answer
    }

    fn forget(&self, connection: &Connection, body: &str) -> Answer {
        let answer = HostIntake.forget(connection, body);
        if let Answer::Status { code, .. } = &answer {
            self.forgets.lock().unwrap().push(*code);
        }
        answer
    }
}
