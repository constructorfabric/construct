//! The command `sync-push-chat`, the one command of the sync that writes: a paired phone sends the
//! turns it wrote in a chat. This is the wire contract; what the agent stores, and when a chat
//! forks, is told in [`crate::chat::from_phone`].
//!
//! **Request.** `{"cmd": "sync-push-chat", "id": "<chat id>", "seen": "<time>" | null, "turns":
//! [{"role": "user" | "assistant", "time": "<time>", "text": "..."}]}`.
//!
//! * `id` is the phone's id of the chat: a lower case, hyphenated UUID.
//! * `seen` is the `time` of the last item of that chat that the phone has from the computer or has
//!   pushed before; `null` when it has seen nothing of it.
//! * A `time` is RFC 3339, in UTC, with the `T` and the `Z`. It is the phone's own: the agent keeps
//!   it and never uses it to order the turns, which stay in the order they were stored, so the
//!   phone's clock may be behind or ahead of the computer's. One limit: a time more than
//!   [`MAX_AHEAD`] after the computer's clock is refused. The computer stores its own later turns
//!   of a chat after the latest turn the chat holds, so a time days ahead would carry them with it;
//!   a time within the limit is kept, and does that for up to a day.
//! * `text` is not empty. A push has at least one turn and at most
//!   [`MAX_TURNS`](crate::chat::from_phone::MAX_TURNS), and no two of its turns have the same
//!   `time`, `role` and `text` (the store keeps one of them, so a resend could never be told from a
//!   push that has more).
//!
//! **Size.** A push is one line, and a line has a limit (see `phone_pairing::MAX_LINE`: the agent
//! does not answer a longer one). The phone measures the JSON it writes. A longer run of turns goes
//! in several pushes, in order, each with the `seen` of the one before (the `time` of its last
//! turn). A turn too long for a line of its own is split into turns of the same role, in order,
//! each a millisecond after the one before: nothing is cut or left out, and the computer's chat
//! holds the parts one after the other.
//!
//! **Answer.** `{"ok": true, "format": 5, "id", "forked", "added"}`: `id` is the chat the turns are
//! in (the phone's own, or the fork's), `forked` says it is a fork, and `added` is how many turns
//! were stored now.
//!
//! A push for a chat that was deleted (see [`chat_core::handoff::DELETED`]) is answered with
//! `"added": 0` and `"deleted": true` (`id` is the chat's, or the fork's when it was the fork that
//! was deleted), and the phone drops the chat. The answer for a chat that is not deleted has no
//! `deleted`.
//!
//! **Errors**, each `{"error": "<reason>"}`, and nothing stored for any:
//!
//! * `invalid sync request`: the request is not the shape above, or a rule above is broken.
//! * `time too far ahead`: the shape is right, but a `time` is more than [`MAX_AHEAD`] after the
//!   computer's clock: the phone's clock is wrong.
//! * `invalid chat`: `id` is not a lower case, hyphenated UUID.
//! * `unknown seen`: the chat holds no item with the time `seen` (the computer was erased, say).
//!   The phone sends the chat again from its start, with `seen` `null`.
//! * `erasing`: everything about the person is being erased on the computer; the phone asks again
//!   later, and then empties itself if the computer was reset.
//! * `chats unavailable`, `cannot read`, `cannot save`: the chat records cannot be used now.

use std::collections::HashSet;

use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use connectors::Role;
use serde_json::{Value, json};

use super::sync::{Data, FORMAT, begin_write, failure};
use crate::chat::from_phone::{self, PhoneTurn, Push, Taken};

/// How far after the computer's clock a turn of a phone may be, in seconds: a day, for a clock
/// that is wrong by hours. It guards the times of a chat (see the module) and orders nothing.
pub const MAX_AHEAD: i64 = 24 * 60 * 60;

const INVALID: &str = "invalid sync request";
const TOO_FAR_AHEAD: &str = "time too far ahead";

/// Answers a `sync-push-chat`: stores the turns through `data`, unless everything is being erased
/// (see [`begin_write`]).
pub(super) fn answer(
    data: &dyn Data,
    erasing: &dyn Fn() -> bool,
    erasures: &dyn Fn() -> u64,
    request: &Value,
) -> Value {
    let push = match read_push(request, Utc::now()) {
        Ok(push) => push,
        Err(reason) => return failure(reason),
    };
    let erased = match begin_write(erasing, erasures) {
        Ok(erased) => erased,
        Err(reason) => return failure(reason),
    };
    match data.take_chat(&push, &erased) {
        Ok(Taken {
            id,
            forked,
            added,
            deleted,
        }) => {
            let mut reply = json!({
                "ok": true,
                "format": FORMAT,
                "id": id,
                "forked": forked,
                "added": added,
            });
            // Only said when it is so: an answer for a chat that is not deleted is as before.
            if deleted {
                reply["deleted"] = Value::Bool(true);
            }
            reply
        }
        Err(reason) => failure(reason),
    }
}

/// A time as the phone writes it: RFC 3339, in UTC, with the `T` and the `Z`. One spelling only,
/// because the agent finds `seen` by comparing the text of the times (the parser also reads a
/// space, or a `t`, for the `T`).
pub(super) fn utc_time(text: &str) -> Option<DateTime<FixedOffset>> {
    if text.len() > 40 || !text.ends_with('Z') || text.as_bytes().get(10) != Some(&b'T') {
        return None;
    }
    DateTime::parse_from_rfc3339(text).ok()
}

/// What a `sync-push-chat` asks, read at the computer's time `now`: the reason it is refused when
/// it is not a push of the shape above, or has a time too far ahead.
pub(super) fn read_push(request: &Value, now: DateTime<Utc>) -> Result<Push, &'static str> {
    let (push, times) = read_shape(request).ok_or(INVALID)?;
    let latest = now + TimeDelta::seconds(MAX_AHEAD);
    if times.iter().any(|time| *time > latest) {
        return Err(TOO_FAR_AHEAD);
    }
    Ok(push)
}

/// The push, and the time of each of its turns, of a request of the right shape; `None` for any
/// other, or one that breaks a rule of the module that does not need the computer's clock.
fn read_shape(request: &Value) -> Option<(Push, Vec<DateTime<FixedOffset>>)> {
    let object = request.as_object()?;
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "cmd" | "id" | "seen" | "turns"))
    {
        return None;
    }
    let id = object.get("id")?.as_str()?.to_owned();
    let seen = match object.get("seen") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let text = v.as_str()?;
            utc_time(text)?;
            Some(text.to_owned())
        }
    };
    let turns = object.get("turns")?.as_array()?;
    if turns.is_empty() || turns.len() > from_phone::MAX_TURNS {
        return None;
    }
    let (turns, times): (Vec<PhoneTurn>, Vec<_>) = turns
        .iter()
        .map(|turn| {
            let turn = turn.as_object()?;
            if turn
                .keys()
                .any(|k| !matches!(k.as_str(), "role" | "time" | "text"))
            {
                return None;
            }
            let role = match turn.get("role")?.as_str()? {
                "user" => Role::User,
                "assistant" => Role::Assistant,
                _ => return None,
            };
            let text = turn.get("text")?.as_str().filter(|t| !t.is_empty())?;
            let time = turn.get("time")?.as_str()?;
            let at = utc_time(time)?;
            Some((
                PhoneTurn {
                    role,
                    time: time.to_owned(),
                    text: text.to_owned(),
                },
                at,
            ))
        })
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .unzip();
    let mut distinct = HashSet::new();
    turns
        .iter()
        .all(|t| distinct.insert((t.role == Role::User, t.time.as_str(), t.text.as_str())))
        .then_some((Push { id, seen, turns }, times))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-03T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn turn(role: &str, time: &str, text: &str) -> Value {
        json!({ "role": role, "time": time, "text": text })
    }

    fn push(turns: &[Value]) -> Value {
        json!({ "cmd": "sync-push-chat", "id": "x", "seen": null, "turns": turns })
    }

    #[test]
    fn a_push_is_read() {
        let request = json!({
            "cmd": "sync-push-chat",
            "id": "x",
            "seen": "2026-12-03T10:00:00Z",
            "turns": [turn("user", "2026-12-03T11:00:00Z", "hi")],
        });
        let read = read_push(&request, now()).unwrap();
        assert_eq!(read.id, "x");
        assert_eq!(read.seen.as_deref(), Some("2026-12-03T10:00:00Z"));
        assert_eq!(read.turns.len(), 1);
    }

    #[test]
    fn a_time_is_utc_with_the_z() {
        for time in ["2026-12-03T11:00:00+02:00", "2026-12-03 11:00:00Z", "soon"] {
            assert_eq!(
                read_push(&push(&[turn("user", time, "hi")]), now()).err(),
                Some(INVALID)
            );
        }
        let seen = json!({
            "cmd": "sync-push-chat",
            "id": "x",
            "seen": "2026-12-03T11:00:00+02:00",
            "turns": [turn("user", "2026-12-03T11:00:00Z", "hi")],
        });
        assert_eq!(read_push(&seen, now()).err(), Some(INVALID));
    }

    #[test]
    fn a_turn_far_after_the_computers_clock_is_refused_as_that_and_one_before_it_is_not() {
        let ahead = |time: &str| read_push(&push(&[turn("user", time, "hi")]), now());
        // A phone that is hours ahead, or years behind, is read: the times order nothing.
        assert!(ahead("2026-12-03T23:59:00Z").is_ok());
        assert!(ahead("2026-12-04T12:00:00Z").is_ok());
        assert!(ahead("2020-01-01T00:00:00Z").is_ok());
        // A clock that is wrong by more than a day would carry the whole chat with it, and the
        // phone is told it is the clock.
        assert_eq!(ahead("2026-12-04T12:00:01Z").err(), Some(TOO_FAR_AHEAD));
        assert_eq!(ahead("2099-01-01T00:00:00Z").err(), Some(TOO_FAR_AHEAD));
        // A push that is wrong in shape is that, whatever its times.
        let both = push(&[
            turn("user", "2099-01-01T00:00:00Z", "hi"),
            turn("nobody", "2026-12-03T11:00:00Z", "hi"),
        ]);
        assert_eq!(read_push(&both, now()).err(), Some(INVALID));
    }

    #[test]
    fn a_turn_sent_twice_in_one_push_is_refused() {
        let same = turn("user", "2026-12-03T11:00:00Z", "hi");
        assert_eq!(
            read_push(&push(&[same.clone(), same.clone()]), now()).err(),
            Some(INVALID)
        );
        // Another role, time or text is another turn.
        for other in [
            turn("assistant", "2026-12-03T11:00:00Z", "hi"),
            turn("user", "2026-12-03T11:00:01Z", "hi"),
            turn("user", "2026-12-03T11:00:00Z", "hi again"),
        ] {
            assert!(read_push(&push(&[same.clone(), other]), now()).is_ok());
        }
    }

    #[test]
    fn an_empty_text_an_unknown_key_and_too_many_turns_are_refused() {
        let ok = turn("user", "2026-12-03T11:00:00Z", "hi");
        assert!(read_push(&push(&[]), now()).is_err());
        assert!(read_push(&push(&[turn("user", "2026-12-03T11:00:00Z", "")]), now()).is_err());
        let mut extra = ok.clone();
        extra["tool"] = json!("x");
        assert!(read_push(&push(&[extra]), now()).is_err());
        let many: Vec<Value> = (0..=from_phone::MAX_TURNS)
            .map(|n| turn("user", "2026-12-03T11:00:00Z", &format!("turn {n}")))
            .collect();
        assert!(read_push(&push(&many), now()).is_err());
        assert!(read_push(&push(&many[..from_phone::MAX_TURNS]), now()).is_ok());
    }
}
