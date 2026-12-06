//! The facts a setup run found and the host did not take, kept in the data directory until a later
//! run sends them.
//!
//! A read leaves its state ([`crate::pattern_calls::FILE`]), and the next read tells the profile
//! what changed against it. A state kept after the host refused or timed out would hide the facts
//! it did not take from that comparison, so what the host did not take is kept here, in the order
//! it was found: the corrections first, then the statements. The next run sends them before it
//! looks at anything else, and a run that reads no new session sends only them.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::facts;
use crate::host::write_private;
use crate::manage::{Correction, Manager, Refused, Remembered};

/// The file of the outbox, in the data directory.
pub(super) const FILE: &str = "setup-facts-waiting.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Outbox {
    /// Changes to facts the profile holds, as [`Manager::correct`] takes them.
    corrections: Vec<Correction>,
    /// Statements, as [`Manager::remember`] takes them.
    lines: Vec<String>,
}

impl Outbox {
    /// What waits in the data directory: none when there is no file, `Err` when there is one that
    /// cannot be read.
    pub(super) fn load(data_dir: &Path) -> Result<Self, ()> {
        match fs::read_to_string(data_dir.join(FILE)) {
            Ok(text) => serde_json::from_str(&text).map_err(|_| ()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(()),
        }
    }

    /// Keeps what waits in the data directory, for the user only; the file is removed when nothing
    /// waits.
    pub(super) fn keep(&self, data_dir: &Path) -> std::io::Result<()> {
        let file = data_dir.join(FILE);
        if self.is_empty() {
            return match fs::remove_file(file) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_string(self).map_err(std::io::Error::other)?;
        write_private(&file, text.as_bytes())
    }

    /// Drops what waits in the data directory.
    pub(super) fn clear(data_dir: &Path) -> std::io::Result<()> {
        Self::default().keep(data_dir)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// How many facts wait: a correction and a statement each count one.
    pub(super) fn count(&self) -> u64 {
        let lines = self.lines.iter().filter(|l| !l.trim().is_empty()).count();
        (self.corrections.len() + lines) as u64
    }

    /// Adds what a run found after what already waits. A change to a statement that waits is made
    /// to that statement, because the host never held it; a change to the text an earlier change
    /// that waits gives is joined with that change; what is there already is not added again.
    pub(super) fn add(&mut self, corrections: Vec<Correction>, lines: Vec<String>) {
        for change in corrections {
            self.add_correction(change);
        }
        for line in lines {
            if !line.trim().is_empty() && !self.lines.contains(&line) {
                self.lines.push(line);
            }
        }
    }

    fn add_correction(&mut self, change: Correction) {
        let old = match &change {
            Correction::Replace { old, .. } | Correction::Remove { old } => old.clone(),
        };
        if let Some(at) = self.lines.iter().position(|line| says(line, &old)) {
            match change {
                Correction::Replace { new, .. } => {
                    // The kind the read gave the pattern stays with it.
                    let kind = self.lines[at][old.len()..].to_owned();
                    self.lines[at] = format!("{new}{kind}");
                }
                Correction::Remove { .. } => {
                    self.lines.remove(at);
                }
            }
            return;
        }
        let queued = self
            .corrections
            .iter()
            .position(|queued| matches!(queued, Correction::Replace { new, .. } if *new == old));
        if let Some(at) = queued {
            let first = match &self.corrections[at] {
                Correction::Replace { old, .. } | Correction::Remove { old } => old.clone(),
            };
            self.corrections[at] = match change {
                Correction::Replace { new, .. } => Correction::Replace { old: first, new },
                Correction::Remove { .. } => Correction::Remove { old: first },
            };
            return;
        }
        if !self.corrections.contains(&change) {
            self.corrections.push(change);
        }
    }

    /// Sends what waits through `manager`, the corrections first, and drops what the route took.
    /// What the route did not take, or may not have, waits on. What the host refused for itself
    /// is dropped too, and not retried, since it would be refused again; the sending goes on past
    /// it, and `refused` of the answer says how many. The new text of a replace that changed
    /// nothing becomes a statement of its own, which is what the route would otherwise lose.
    /// `stored` of the answer counts what the route added; its `error` is why the sending ended
    /// before all was dealt with.
    pub(super) fn send(&mut self, manager: &Manager, go: &dyn Fn() -> bool) -> Remembered {
        let mut sent = manager.correct(&self.corrections, go);
        drop_first(&mut self.corrections, sent.done);
        self.add(Vec::new(), std::mem::take(&mut sent.unmatched));
        if sent.error.is_none() {
            let said = manager.remember(&self.lines, go);
            drop_first(&mut self.lines, said.done);
            sent.stored += said.stored;
            sent.error = said.error;
            sent.refused = match (sent.refused.take(), said.refused) {
                (Some(first), Some(then)) => Some(Refused {
                    count: first.count + then.count,
                    ..first
                }),
                (first, then) => first.or(then),
            };
        }
        sent
    }
}

/// Whether `line` is the statement of the pattern whose text is `text`, with its kind or without.
fn says(line: &str, text: &str) -> bool {
    line.strip_prefix(text)
        .is_some_and(|rest| rest.is_empty() || facts::is_kind(rest))
}

fn drop_first<T>(items: &mut Vec<T>, count: usize) {
    items.drain(..count.min(items.len()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replace(old: &str, new: &str) -> Correction {
        Correction::Replace {
            old: old.into(),
            new: new.into(),
        }
    }

    fn remove(old: &str) -> Correction {
        Correction::Remove { old: old.into() }
    }

    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn outbox(corrections: Vec<Correction>, items: &[&str]) -> Outbox {
        let mut outbox = Outbox::default();
        outbox.add(corrections, lines(items));
        outbox
    }

    #[test]
    fn what_waits_is_counted_and_a_statement_is_not_kept_twice() {
        let mut waiting = outbox(vec![remove("a")], &["I run tests.", "", "I walk."]);
        assert_eq!(waiting.count(), 3);
        waiting.add(vec![remove("a")], lines(&["I walk.", "I read."]));
        assert_eq!(waiting.count(), 4);
        assert!(!waiting.is_empty());
        assert!(Outbox::default().is_empty());
    }

    #[test]
    fn a_change_to_a_statement_that_waits_is_made_to_the_statement() {
        let mut waiting = outbox(
            vec![],
            &["I run tests. [kind: habit]", "I walk.", "I read."],
        );
        waiting.add(
            vec![
                replace("I run tests.", "I run the tests."),
                remove("I walk."),
            ],
            vec![],
        );
        assert!(waiting.corrections.is_empty());
        // The kind stays with the pattern; the removed statement is gone.
        assert_eq!(waiting.lines, ["I run the tests. [kind: habit]", "I read."]);
    }

    #[test]
    fn a_change_to_a_text_a_waiting_replace_gives_is_joined_with_it() {
        let mut waiting = outbox(vec![replace("one", "two")], &[]);
        waiting.add(vec![replace("two", "three")], vec![]);
        assert_eq!(waiting.corrections, [replace("one", "three")]);
        waiting.add(vec![remove("three")], vec![]);
        assert_eq!(waiting.corrections, [remove("one")]);
    }

    #[test]
    fn the_changes_of_other_facts_wait_in_order_and_not_twice() {
        let mut waiting = outbox(vec![replace("one", "two")], &[]);
        waiting.add(vec![remove("four"), replace("one", "two")], vec![]);
        assert_eq!(waiting.corrections, [replace("one", "two"), remove("four")]);
    }

    #[test]
    fn a_statement_that_only_starts_like_the_text_of_a_change_is_not_changed() {
        let mut waiting = outbox(vec![], &["I run tests every day.", "I run tests [kind"]);
        waiting.add(vec![remove("I run tests")], vec![]);
        assert_eq!(waiting.lines.len(), 2);
        assert_eq!(waiting.corrections, [remove("I run tests")]);
    }

    #[test]
    fn what_waits_is_kept_in_a_file_and_the_file_goes_with_it() {
        let dir = std::env::temp_dir().join(format!("cb-outbox-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(Outbox::load(&dir), Ok(Outbox::default()));
        let waiting = outbox(vec![replace("one", "two"), remove("three")], &["I walk."]);
        waiting.keep(&dir).unwrap();
        assert_eq!(Outbox::load(&dir), Ok(waiting));
        // Nothing waits any more: the file is gone, and removing it again is no error.
        Outbox::clear(&dir).unwrap();
        assert!(!dir.join(FILE).exists());
        Outbox::clear(&dir).unwrap();
        fs::write(dir.join(FILE), "not json").unwrap();
        assert_eq!(Outbox::load(&dir), Err(()));
        let _ = fs::remove_dir_all(&dir);
    }
}
