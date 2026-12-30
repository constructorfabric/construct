//! The commands `sync-suggestion-settle`, `sync-suggestion-run`, `sync-suggestion-instruct` and
//! `sync-suggestion-reply` (the last two from format 5): what a paired phone does to a
//! suggestion of the computer's Suggestions page (see [`super::suggestions`] for the items it
//! reads). What each does is what the page's button does: closing and dismissing settle the
//! suggestion and stop its run, and running an option starts the person's coding agent on it.
//! `instruct` is the field "Tell Construct what to do" of a suggestion that offers nothing to run,
//! and `reply` goes to a run that ended, to go on with it. From format 9 a phone also runs the
//! option `add_item`, "Add as my item": it keeps the suggestion in Memory as the person's
//! commitment and runs no agent.
//!
//! **Requests.** `{"cmd": "sync-suggestion-settle", "id": "<suggestion id>", "state": "closed"}`
//! (or `"dismissed"`), and `{"cmd": "sync-suggestion-run", "id": "<suggestion id>", "option":
//! "<option id>"}`, `{"cmd": "sync-suggestion-instruct", "id", "instruction": "<words>"}` and
//! `{"cmd": "sync-suggestion-reply", "id", "reply": "<words>"}`. `id` is the `id` of a
//! `suggestion` item, and `option` the `id` of one of its `choices`. Each value is a text that is not
//! empty, and the spaces around them are cut (the answer has the `id` cut); any other key, or any
//! other type, is an invalid request.
//!
//! From format 6 the last three also take `press`: an id of up to [`PRESS_MAX`] characters the phone
//! makes for each press and sends again with it. The computer keeps the last ones it did with the
//! suggestion, and a press it did already (the phone lost the answer) starts nothing: the answer is
//! the suggestion as it is now. Without it the phone cannot tell a run that ended from one that
//! never began, and the agent would run twice.
//!
//! **Answer.** `{"ok": true, "format": 9, "id", "suggestion"}`. `suggestion` is the suggestion as
//! the computer keeps it now, as the `suggestion` item `sync-suggestions` gives, so a phone shows
//! the result at once; it is `null` when the suggestion is in no list any more (it was dismissed,
//! or closed with nothing done), and the phone drops it. The next `sync-suggestions` has the same
//! state.
//!
//! A run, an instruction and a reply do not wait for the agent. The answer comes when the run is
//! going, and its item has `run` with the status `running`; the run ends on the computer, and the
//! phone sees how in the item at a later `sync-suggestions`: the status `done` with its message, or `failed` with the
//! reason. A run that is refused is an error, and nothing is changed. A run that began and failed
//! at once is not: it is the item, with the status `running` or already `failed`, as the
//! failure came before or after the computer looked. When the page or another phone changed the
//! suggestion while the run was being started, the answer is the suggestion as it is now.
//!
//! Adding an item takes up to about a minute, for the person's model plans it. The answer is the
//! closed suggestion when it is quick, and else the error `adding` while the work goes on: the
//! phone keeps the press and sends it again, which starts nothing, until it is told the closed
//! suggestion or `not kept`. A press that ended with `not kept` is told the same when it comes
//! again; a new press tries again.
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
//! * `no run`: the option is not one that runs the agent, or the suggestion does not offer to be
//!   added as an item (`add_item` without a `press` too).
//! * `adding`: the item is being added to Memory; the phone sends the press again.
//! * `not kept`: Memory did not keep the item, and the suggestion stays open.
//! * `has option`: an instruction is for a suggestion that offers nothing to run.
//! * `no run to reply to`: the suggestion has no run that ended and can go on.
//! * `reply elsewhere`: a reply about logged time, while another suggestion covers the same time.
//! * `no folder`: the computer knows no folder to run in.
//! * `cannot write`: the suggestions cannot be stored now.
//! * `cannot act`: anything else, also when the same `press` is being started now; the text of a
//!   failure of the agent is not an error, for it may quote the person.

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

/// The most characters of the id of a press.
pub const PRESS_MAX: usize = 64;

/// A request of a phone, read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked<'a> {
    /// The suggestion's id.
    pub id: &'a str,
    /// The id of the press, when the phone gave one.
    pub press: Option<&'a str>,
    pub act: Act<'a>,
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
    let Some(asked) = read(request) else {
        return failure("invalid sync request");
    };
    if let Err(reason) = begin_write(erasing, erasures) {
        return failure(reason);
    }
    match data.act_on_suggestion(&asked) {
        Ok(suggestion) => {
            json!({ "ok": true, "format": FORMAT, "id": asked.id, "suggestion": suggestion })
        }
        Err(reason) => failure(reason),
    }
}

/// What a request asks; `None` for one of any other shape.
fn read(request: &Value) -> Option<Asked<'_>> {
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
        .any(|k| !matches!(k.as_str(), "cmd" | "id" | "press") && k.as_str() != key)
    {
        return None;
    }
    let press = match object.get("press") {
        // Closing and dismissing twice is as doing it once, so they take none.
        Some(_) if key == "state" => return None,
        Some(press) => Some(text(press).filter(|p| p.chars().count() <= PRESS_MAX)?),
        None => None,
    };
    let id = text(object.get("id")?)?;
    let value = text(object.get(key)?)?;
    let act = match (command, value) {
        ("sync-suggestion-settle", "closed") => Act::Close,
        ("sync-suggestion-settle", "dismissed") => Act::Dismiss,
        ("sync-suggestion-run", option) => Act::Run(option),
        ("sync-suggestion-instruct", words) => Act::Instruct(words),
        ("sync-suggestion-reply", words) => Act::Reply(words),
        _ => return None,
    };
    Some(Asked { id, press, act })
}

/// What an action of the type [`ACTION_TYPE`](super::types::ACTION_TYPE) asks; `None` for a body of any other shape. The id of
/// the action is the id of its press.
pub(super) fn read_action<'a>(id: &'a str, body: &'a Value) -> Option<Asked<'a>> {
    let object = body.as_object()?;
    let act = object.get("act")?.as_str()?;
    let key = match act {
        "close" | "dismiss" => None,
        "run" => Some("option"),
        "instruct" | "reply" => Some("words"),
        _ => return None,
    };
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "suggestion" | "act") && Some(k.as_str()) != key)
    {
        return None;
    }
    let value = match key {
        Some(key) => text(object.get(key)?)?,
        None => "",
    };
    let press = Some(id.trim()).filter(|p| !p.is_empty() && p.chars().count() <= PRESS_MAX)?;
    let act = match act {
        "close" => Act::Close,
        "dismiss" => Act::Dismiss,
        "run" => Act::Run(value),
        "instruct" => Act::Instruct(value),
        _ => Act::Reply(value),
    };
    Some(Asked {
        id: text(object.get("suggestion")?)?,
        // Closing and dismissing twice is as doing it once.
        press: key.map(|_| press),
        act,
    })
}

/// A text that has something in it, without the spaces around it.
fn text(value: &Value) -> Option<&str> {
    Some(value.as_str()?.trim()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request with no id of the press, as a phone of format 5 sends it.
    fn asked<'a>(id: &'a str, act: Act<'a>) -> Asked<'a> {
        Asked {
            id,
            press: None,
            act,
        }
    }

    #[test]
    fn a_settle_and_a_run_are_read() {
        let close = json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "closed"});
        assert_eq!(read(&close), Some(asked("s1", Act::Close)));
        let dismiss = json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "dismissed"});
        assert_eq!(read(&dismiss), Some(asked("s1", Act::Dismiss)));
        let run = json!({"cmd": "sync-suggestion-run", "id": "s1", "option": "do_it"});
        assert_eq!(read(&run), Some(asked("s1", Act::Run("do_it"))));
        let instruct =
            json!({"cmd": "sync-suggestion-instruct", "id": "s1", "instruction": "Fix it"});
        assert_eq!(read(&instruct), Some(asked("s1", Act::Instruct("Fix it"))));
        let reply = json!({"cmd": "sync-suggestion-reply", "id": "s1", "reply": "Yes"});
        assert_eq!(read(&reply), Some(asked("s1", Act::Reply("Yes"))));
    }

    #[test]
    fn a_press_has_an_id_where_it_starts_the_agent() {
        for (command, key) in [
            ("sync-suggestion-run", "option"),
            ("sync-suggestion-instruct", "instruction"),
            ("sync-suggestion-reply", "reply"),
        ] {
            let mut request = json!({"cmd": command, "id": "s1", "press": "p1"});
            request[key] = json!("words");
            assert_eq!(read(&request).unwrap().press, Some("p1"), "{request}");
            for wrong in [
                json!(""),
                json!(" "),
                json!(7),
                json!(null),
                json!("p".repeat(65)),
            ] {
                request["press"] = wrong;
                assert_eq!(read(&request), None, "{request}");
            }
        }
        // Closing and dismissing twice is as doing it once.
        let close =
            json!({"cmd": "sync-suggestion-settle", "id": "s1", "state": "closed", "press": "p1"});
        assert_eq!(read(&close), None);
    }

    #[test]
    fn the_spaces_around_the_texts_are_cut() {
        let run = json!({"cmd": "sync-suggestion-run", "id": " s1 ", "option": " do_it\n"});
        assert_eq!(read(&run), Some(asked("s1", Act::Run("do_it"))));
        let close = json!({"cmd": "sync-suggestion-settle", "id": "\ts1", "state": "closed "});
        assert_eq!(read(&close), Some(asked("s1", Act::Close)));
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
