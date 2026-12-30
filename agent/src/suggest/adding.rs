//! Add as my item, pressed on a paired phone. The host plans the commitment with the person's
//! model, which takes up to about a minute, and a phone does not wait that long for one answer:
//! the work goes on here, and the phone sends the same press again until it hears the end.
//!
//! A suggestion is added once at a time, whoever pressed. A press that comes while one goes on
//! waits for the same end, so it asks the model nothing. A press that was kept is with the
//! suggestion, in the file. One that failed is remembered in memory only, so that it is told the
//! same when its answer was lost: it is not tried again until the person presses again. After the
//! agent starts anew such a press is tried once more, which adds nothing twice, for a commitment
//! the profile holds already is linked as it is.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::store::{ADD_ITEM, State, Suggestion};
use super::{BEGIN_POLL, Suggester, lock};

/// A phone hears the end at once when it comes within this time.
const QUICK: Duration = Duration::from_secs(2);
/// The most failed presses remembered of one suggestion; the oldest go first.
const MAX_FAILED: usize = 16;

/// Why there is no suggestion to add yet, or any more.
pub const IS_ADDED_NOW: &str = "this suggestion is being added now";
/// Why a press ended with nothing kept. The host's own words may quote the person, so they stay
/// out of it.
pub const NOT_KEPT: &str = "the item was not kept in Memory";
const NOT_OPEN: &str = "no open suggestion has this id";

/// What is known of the adding of each suggestion, by its id.
pub(super) type Adds = HashMap<String, Add>;

#[derive(Default)]
pub(super) struct Add {
    /// Whether it is being added now.
    going: bool,
    /// The presses of phones that wait for the end.
    waiting: Vec<String>,
    /// The ones that ended with nothing kept.
    failed: Vec<String>,
}

/// A suggestion that is being added; it ends with this, also when the work panics.
pub(super) struct Adding {
    suggester: Suggester,
    id: String,
}

impl Adding {
    /// `None` when the suggestion is being added already.
    pub(super) fn new(suggester: &Suggester, id: &str) -> Option<Self> {
        Self::begin(&mut lock(&suggester.inner.adds), suggester, id)
    }

    fn begin(adds: &mut Adds, suggester: &Suggester, id: &str) -> Option<Self> {
        let add = adds.entry(id.to_owned()).or_default();
        if add.going {
            return None;
        }
        add.going = true;
        Some(Self {
            suggester: suggester.clone(),
            id: id.to_owned(),
        })
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    /// The presses that wait for the end now.
    pub(super) fn presses(&self) -> Vec<String> {
        lock(&self.suggester.inner.adds)
            .get(&self.id)
            .map(|add| add.waiting.clone())
            .unwrap_or_default()
    }
}

impl Drop for Adding {
    fn drop(&mut self) {
        let mut adds = lock(&self.suggester.inner.adds);
        let Some(add) = adds.get_mut(&self.id) else {
            return;
        };
        add.going = false;
        add.failed.append(&mut add.waiting);
        let extra = add.failed.len().saturating_sub(MAX_FAILED);
        add.failed.drain(..extra);
        // Of a suggestion that was kept, dismissed or erased there is nothing to remember.
        let store = &self.suggester.inner.store;
        adds.retain(|id, add| {
            add.going || (!add.failed.is_empty() && store.get(id).is_some_and(|s| is_open(&s)))
        });
    }
}

fn is_open(suggestion: &Suggestion) -> bool {
    suggestion.state == State::Open
}

impl Suggester {
    /// Adds the open suggestion `id` as [`Suggester::add_item`] does, for the press `press` of a
    /// phone, but does not wait for the end: it comes back with the closed suggestion when the
    /// host is quick, and else with [`IS_ADDED_NOW`] while the work goes on. The phone then sends
    /// the same press again, which starts nothing, until it hears the end.
    ///
    /// # Errors
    /// One line of why there is no closed suggestion: it is being added, it is not open any more
    /// or a run is going on it, it does not offer this, or [`NOT_KEPT`].
    pub fn begin_add_item(&self, id: &str, press: &str) -> Result<Suggestion, String> {
        let id = id.trim();
        let adding = {
            // Held over the look at the suggestion: what is kept is closed before its adding ends.
            let mut adds = lock(&self.inner.adds);
            if let Some(end) = self.add_ended(&adds, id, press) {
                return end;
            }
            let adding = Adding::begin(&mut adds, self, id);
            if let Some(add) = adds.get_mut(id)
                && !add.waiting.iter().any(|p| p == press)
            {
                add.waiting.push(press.to_owned());
            }
            adding.ok_or(IS_ADDED_NOW)?
        };
        let me = self.clone();
        // A thread that cannot start drops the work, and with it the press has failed.
        drop(
            std::thread::Builder::new()
                .name("add-item".into())
                .spawn(move || me.keep_as_item(&adding).ok()),
        );
        let from = Instant::now();
        while from.elapsed() < QUICK {
            if let Some(end) = self.add_ended(&lock(&self.inner.adds), id, press) {
                return end;
            }
            std::thread::sleep(BEGIN_POLL);
        }
        Err(IS_ADDED_NOW.into())
    }

    /// What `press` is told of the suggestion `id`; `None` while it is being added, and when
    /// nothing keeps the press from starting it.
    fn add_ended(&self, adds: &Adds, id: &str, press: &str) -> Option<Result<Suggestion, String>> {
        let Some(suggestion) = self.inner.store.get(id) else {
            return Some(Err(NOT_OPEN.into()));
        };
        if suggestion.took(press) {
            return Some(Ok(suggestion));
        }
        let add = adds.get(id);
        let why = if !is_open(&suggestion) {
            NOT_OPEN
        } else if add.is_some_and(|add| add.failed.iter().any(|p| p == press)) {
            NOT_KEPT
        } else if add.is_some_and(|add| add.going) {
            return None;
        } else if suggestion.choices.iter().all(|c| c.id != ADD_ITEM) {
            "this option does not run the agent"
        } else if suggestion.is_running() {
            "a run is going on this suggestion"
        } else {
            return None;
        };
        Some(Err(why.into()))
    }
}
