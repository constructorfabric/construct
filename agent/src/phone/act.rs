//! The commands `sync-suggestion-settle`, `sync-suggestion-run`, `sync-suggestion-instruct` and
//! `sync-suggestion-reply` (the last two from format 5): what a paired phone does to a
//! suggestion of the computer's Suggestions page (see [`super::suggestions`] for the items it
//! reads). What each does is what the page's button does: closing and dismissing settle the
//! suggestion and stop its run, and running an option starts the person's coding agent on it.
//! `instruct` is the field "Tell Construct what to do" of a suggestion that offers nothing to run,
//! and `reply` goes to a run that ended, to go on with it. The phone does not send "Add as my
//! item".
//!
//! **Requests.** `{"cmd": "sync-suggestion-settle", "id": "<suggestion id>", "state": "closed"}`
//! (or `"dismissed"`), and `{"cmd": "sync-suggestion-run", "id": "<suggestion id>", "option":
//! "<option id>"}`, `{"cmd": "sync-suggestion-instruct", "id", "instruction": "<words>"}` and
//! `{"cmd": "sync-suggestion-reply", "id", "reply": "<words>"}`. `id` is the `id` of a `suggestion` item, and `option` the `id` of one of its
//! `choices`. Both are texts that are not empty, and the spaces around them are cut (the answer
//! has the `id` cut); any other key, or any other type, is an invalid request.
//!
//! **Answer.** `{"ok": true, "format": 5, "id", "suggestion"}`. `suggestion` is the suggestion as
//! the computer keeps it now, as the `suggestion` item `sync-suggestions` gives, so a phone shows
//! the result at once; it is `null` when the suggestion is in no list any more (it was dismissed,
//! or closed with nothing done), and the phone drops it. The next `sync-suggestions` has the same
//! state.
//!
//! A run, an instruction and a reply do not wait for the agent. The answer comes when the run is going, and its item has
//! `run` with the status `running`; the run ends on the computer, and the phone sees how in the
//! item at a later `sync-suggestions`: the status `done` with its message, or `failed` with the
//! reason. A run that is refused is an error, and nothing is changed. A run that began and failed
//! at once is not: it is the item, with the status `running` or already `failed`, as the
//! failure came before or after the computer looked. When the page or another phone changed the
//! suggestion while the run was being started, the answer is the suggestion as it is now.
//!
//! **Errors**, each `{"error": "<reason>"}`, and nothing changed for any:
//!
//! * `invalid sync request`: the request is not one of the shapes above, or `state` is none of
//!   the two.
//! * `erasing`: everything about the person is being erased on the computer; the phone asks again
//!   later.
//! * `suggestions unavailable`: the suggester is off on the computer, or it cannot run an agent.
//! * `no open suggestion`: there is none with this `id`, or it is not open any more (it was
//!   settled on the computer meanwhile). The phone reads the list again.
//! * `busy`: a run is going on it.
//! * `finished`: it has a finished run, which takes a reply and no second run.
//! * `no run`: the option is not one that runs the agent.
//! * `has option`: an instruction is for a suggestion that offers nothing to run.
//! * `no run to reply to`: the suggestion has no run that ended and can go on.
//! * `no folder`: the computer knows no folder to run in.
//! * `cannot write`: the suggestions cannot be stored now.
//! * `cannot act`: anything else; the text of a failure of the agent is not an error, for it may
//!   quote the person.

use serde_json::{Value, json};

use super::sync::{Data, FORMAT, begin_write, failure};

/// What a phone asks of a suggestion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act<'a> {
    /// Close it: done when a run finished, else out of sight.
    Close,
    /// Dismiss it: out of sight.
    Dismiss,
    /// Run the option with this id.
    Run(&'a str),
    /// Run the person's coding agent on these words: for a suggestion that offers nothing to run.
    Instruct(&'a str),
    /// Send these words to the run that ended, to go on with it.
    Reply(&'a str),
}

/// Answers a `sync-suggestion-settle` or a `sync-suggestion-run`: does it through `data`, unless
/// everything is being erased (see [`begin_write`]). An erasure that begins later empties the
/// suggestions, and then there is no open suggestion to act on, so nothing asks `data` whether one
/// began.
pub(super) fn answer(
    data: &dyn Data,
    erasing: &dyn Fn() -> bool,
    erasures: &dyn Fn() -> u64,
    request: &Value,
) -> Value {
    let Some((id, act)) = read(request) else {
        return failure("invalid sync request");
    };
    if let Err(reason) = begin_write(erasing, erasures) {
        return failure(reason);
    }
    match data.act_on_suggestion(id, act) {
        Ok(suggestion) => {
            json!({ "ok": true, "format": FORMAT, "id": id, "suggestion": suggestion })
        }
        Err(reason) => failure(reason),
    }
}

/// What a `sync-suggestion-settle` or a `sync-suggestion-run` asks, read: the suggestion's id and
/// what to do to it; `None` for a request of any other shape.
fn read(request: &Value) -> Option<(&str, Act<'_>)> {
    let object = request.as_object()?;
    let command = object.get("cmd")?.as_str()?;
    let key = match command {
        "sync-suggestion-settle" => "state",
        "sync-suggestion-run" => "option",
        "sync-suggestion-instruct" => "instruction",
        "sync-suggestion-reply" => "reply",
        _ => return None,
    };
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "cmd" | "id") && k.as_str() != key)
    {
        return None;
    }
    let id = text(object.get("id")?)?;
    let value = text(object.get(key)?)?;
    let act = match (command, value) {
        ("sync-suggestion-settle", "closed") => Act::Close,
        ("sync-suggestion-settle", "dismissed") => Act::Dismiss,
        ("sync-suggestion-settle", _) => return None,
        ("sync-suggestion-run", option) => Act::Run(option),
        ("sync-suggestion-instruct", words) => Act::Instruct(words),
        (_, words) => Act::Reply(words),
    };
    Some((id, act))
}

/// A text that has something in it, without the spaces around it.
fn text(value: &Value) -> Option<&str> {
    Some(value.as_str()?.trim()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settle_and_a_run_are_read() {
        let close = json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "closed"});
        assert_eq!(read(&close), Some(("s1", Act::Close)));
        let dismiss = json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "dismissed"});
        assert_eq!(read(&dismiss), Some(("s1", Act::Dismiss)));
        let run = json!({"cmd": "sync-suggestion-run", "id": "s1", "option": "do_it"});
        assert_eq!(read(&run), Some(("s1", Act::Run("do_it"))));
        let instruct =
            json!({"cmd": "sync-suggestion-instruct", "id": "s1", "instruction": "Fix it"});
        assert_eq!(read(&instruct), Some(("s1", Act::Instruct("Fix it"))));
        let reply = json!({"cmd": "sync-suggestion-reply", "id": "s1", "reply": "Yes"});
        assert_eq!(read(&reply), Some(("s1", Act::Reply("Yes"))));
    }

    #[test]
    fn the_spaces_around_the_texts_are_cut() {
        let run = json!({"cmd": "sync-suggestion-run", "id": " s1 ", "option": " do_it\n"});
        assert_eq!(read(&run), Some(("s1", Act::Run("do_it"))));
        let close = json!({"cmd": "sync-suggestion-settle", "id": "\ts1", "state": "closed "});
        assert_eq!(read(&close), Some(("s1", Act::Close)));
    }

    #[test]
    fn a_request_of_another_shape_is_not_read() {
        for request in [
            // Missing, empty or of another type.
            json!({"cmd": "sync-suggestion-settle", "state": "closed"}),
            json!({"cmd": "sync-suggestion-settle", "id": "s1"}),
            json!({"cmd": "sync-suggestion-settle", "id": "", "state": "closed"}),
            json!({"cmd": "sync-suggestion-settle", "id": " ", "state": "closed"}),
            json!({"cmd": "sync-suggestion-settle", "id": 7, "state": "closed"}),
            json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": null}),
            json!({"cmd": "sync-suggestion-run", "option": "do_it"}),
            json!({"cmd": "sync-suggestion-run", "id": "s1"}),
            json!({"cmd": "sync-suggestion-run", "id": "s1", "option": ""}),
            json!({"cmd": "sync-suggestion-run", "id": "s1", "option": ["do_it"]}),
            // A state that is none of the two, whichever way it is spelled.
            json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "open"}),
            json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "irrelevant"}),
            json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "Closed"}),
            // The key of the other command, and any other key.
            json!({"cmd": "sync-suggestion-settle", "id": "s1", "option": "do_it"}),
            json!({"cmd": "sync-suggestion-run", "id": "s1", "state": "closed"}),
            json!({"cmd": "sync-suggestion-run", "id": "s1", "option": "do_it", "x": 1}),
            json!({"cmd": "sync-suggestion-run", "id": "s1", "option": "instruct",
                "instruction": "Fix it"}),
            json!({"cmd": "sync-suggestion-reply", "id": "s1", "reply": " "}),
            json!({"cmd": "sync-suggestion-reply", "id": "s1", "instruction": "Yes"}),
            json!({"cmd": "sync-suggestion-instruct", "id": "s1", "instruction": 5}),
            json!({"cmd": "sync-suggestion-instruct", "id": "s1"}),
            json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "closed", "x": 1}),
            // Not a command of this module, or not an object.
            json!({"cmd": "sync-suggestions", "id": "s1", "state": "closed"}),
            json!({"id": "s1", "state": "closed"}),
            json!(["sync-suggestion-settle"]),
        ] {
            assert_eq!(read(&request), None, "{request}");
        }
    }
}
