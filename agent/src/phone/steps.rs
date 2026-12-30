//! The command `sync-suggestion-steps` (from format 7): what the run of a suggestion has done so far,
//! for the card a person has open on the phone. It is what the computer's own page shows live (see
//! [`crate::suggest::progress`]): the texts of the coding agent and one short line per tool call.
//!
//! **Request.** `{"cmd": "sync-suggestion-steps", "id": "<suggestion id>", "after": n}`: the entries
//! numbered above `n`, 0 for all that are kept. Any other key or type is an invalid request.
//!
//! **Answer.** `{"ok": true, "format": 9, "id", "running", "session", "last", "more", "entries"}`.
//! `running` says whether the run is going now, so the phone knows when to ask for the suggestion
//! itself. `session` is the one the entries are of: a new run has a new one, and the phone starts
//! over. Each entry is `{"seq", "kind", "text"}` with the kind `text`, `tool` or `reply` (where the
//! person's reply went to the session; it has no text), and a phone leaves out a kind it does not
//! know. `last` is the number to ask after next, and `more` says that there are entries after it
//! already: an answer is one line, so many entries come in several. A run whose steps are not kept
//! (the computer started again since) has none, and that is no error.
//!
//! The steps are in no store and no log on the computer, and the phone keeps them only while the
//! card is open. They are in no token of a check: a phone that has no card open never asks.
//!
//! **Errors**: `invalid sync request`, `erasing`, `suggestions unavailable`, and `no open
//! suggestion` for one that is in no list of the page.

use serde_json::{Value, json};

use super::MAX_LINE;
use super::sync::{Data, FORMAT, Reason, failure};
use crate::suggest::progress::Page;

/// What the rest of an answer may take of the line: the keys, the numbers, the id and the session.
const ROOM: usize = 1024;

/// The steps of a run and whether it is going.
pub struct Steps {
    pub running: bool,
    pub page: Page,
}

/// Answers a `sync-suggestion-steps`.
pub(super) fn answer(data: &dyn Data, erasing: bool, request: &Value) -> Value {
    let Some((id, after)) = read(request) else {
        return failure("invalid sync request");
    };
    if erasing {
        return failure("erasing");
    }
    match data.suggestion_steps(id, after) {
        Ok(steps) => page(id, steps),
        Err(reason) => failure(reason),
    }
}

/// The id and the number to begin after; `None` for a request of any other shape.
fn read(request: &Value) -> Option<(&str, u64)> {
    let object = request.as_object()?;
    if object.len() != 3 {
        return None;
    }
    let id = object.get("id")?.as_str()?.trim();
    let after = object.get("after")?.as_u64()?;
    (!id.is_empty()).then_some((id, after))
}

/// The entries that fit one line, from the first; at least one, for an entry is always shorter.
fn page(id: &str, steps: Steps) -> Value {
    let Steps { running, page } = steps;
    let mut last = page.last;
    let mut more = false;
    let mut size = ROOM + id.len() + page.session.len();
    let mut entries = Vec::new();
    for entry in page.entries {
        let item = json!(entry);
        size += item.to_string().len() + 1;
        if size > MAX_LINE && !entries.is_empty() {
            more = true;
            break;
        }
        last = entry.seq;
        entries.push(item);
    }
    json!({
        "ok": true, "format": FORMAT, "id": id, "running": running, "session": page.session,
        "last": last, "more": more, "entries": entries,
    })
}

/// The reason for a suggestion that is in no list.
pub(super) const GONE: Reason = "no open suggestion";
