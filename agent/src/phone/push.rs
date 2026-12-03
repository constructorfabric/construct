//! The command `sync-push-chat`, the one command of the sync that writes: a paired phone sends the
//! turns it wrote to the computer's chat records. The rest of the sync (see [`super::sync`]) only
//! reads.
//!
//! **Request.** One JSON line, like any other: `{"cmd": "sync-push-chat", "id": "<chat id>",
//! "seen": "<time>" | null, "turns": [{"role": "user" | "assistant", "time": "<time>", "text":
//! "..."}]}`.
//!
//! * `id` is the phone's id of the chat: a lower case, hyphenated UUID.
//! * `seen` is the `time` of the last item of that chat that the phone has from the computer or has
//!   pushed before; `null` when it has seen nothing of it.
//! * A `time` is RFC 3339, in UTC, with the `T` and the `Z`. It is the phone's own: the agent
//!   keeps it and never orders the turns by it, so the clock of the phone may be behind or ahead
//!   of the computer's. Only a turn more than [`MAX_AHEAD`] after the computer's clock is refused:
//!   a wrong clock would otherwise push every later turn of the chat that far into the future.
//! * `text` is not empty. A push has at least one turn and at most
//!   [`MAX_TURNS`](crate::chat::from_phone::MAX_TURNS), and no two of its turns have the same
//!   `time`, `role` and `text` (the store keeps one of them, so a resend could never be told
//!   from a push that has more).
//!
//! **The line limit.** A line of more than `phone_pairing::MAX_LINE` bytes (16 KiB) is not read: the
//! agent closes the channel without an answer, as for any line it does not expect. So the phone
//! sizes a push to fit, and a longer run of turns goes in several pushes, in order, each with the
//! `seen` of the one before (the `time` of its last turn). A turn that does not fit in a line of
//! its own is not sent. The most turns of a push is only a bound, the line is the limit.
//!
//! **Answer.** `{"ok": true, "format": 2, "id", "forked", "added"}`: `id` is the chat the turns are
//! in (the phone's own, or the fork's), `forked` says it is a fork, and `added` is how many turns
//! were stored now. A push sent again adds nothing and forks nothing. What the agent stores, and
//! when it makes a fork, is told once, in [`crate::chat::from_phone`].
//!
//! **Errors**, each `{"error": "<reason>"}`, and nothing stored for any:
//!
//! * `invalid sync request`: the request is not the shape above, or a rule above is broken.
//! * `invalid chat`: `id` is not a lower case, hyphenated UUID.
//! * `unknown seen`: the chat holds no item with the time `seen` (it was deleted on the
//!   computer, say). The phone sends the chat again from its start, with `seen` `null`.
//! * `erasing`: everything about the person is being erased on the computer; the phone asks again
//!   later, and then empties itself if the computer was reset.
//! * `chats unavailable`, `cannot read`, `cannot save`: the chat records cannot be used now.

use std::collections::HashSet;

use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use connectors::Role;
use serde_json::{Value, json};

use super::sync::{Data, FORMAT, failure};
use crate::chat::from_phone::{self, PhoneTurn, Push, Taken};

/// How far after the computer's clock a turn of a phone may be, in seconds: a day, for a clock
/// that is wrong by hours or by a zone. It is a guard for the times of a chat and is not a way to
/// order the turns.
pub const MAX_AHEAD: i64 = 24 * 60 * 60;

/// Answers a `sync-push-chat`: stores the turns through `data`, unless `erasing` says, as the
/// command starts or as the records are written, that everything is being erased.
pub(super) fn answer(data: &dyn Data, erasing: &dyn Fn() -> bool, request: &Value) -> Value {
    let Some(push) = read_push(request, Utc::now()) else {
        return failure("invalid sync request");
    };
    if erasing() {
        return failure("erasing");
    }
    match data.take_chat(&push, erasing) {
        Ok(Taken { id, forked, added }) => json!({
            "ok": true,
            "format": FORMAT,
            "id": id,
            "forked": forked,
            "added": added,
        }),
        Err(reason) => failure(reason),
    }
}

/// A time as the phone writes it: RFC 3339, in UTC, with the `T` and the `Z`. One spelling only,
/// because the agent finds `seen` by comparing the text of the times (the parser also reads a
/// space, or a `t`, for the `T`).
fn utc_time(text: &str) -> Option<DateTime<FixedOffset>> {
    if text.len() > 40 || !text.ends_with('Z') || text.as_bytes().get(10) != Some(&b'T') {
        return None;
    }
    DateTime::parse_from_rfc3339(text).ok()
}

/// What a `sync-push-chat` asks, read at the computer's time `now`; `None` for a request of any
/// other shape, or one that breaks a rule of the module.
fn read_push(request: &Value, now: DateTime<Utc>) -> Option<Push> {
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
    let latest = now + TimeDelta::seconds(MAX_AHEAD);
    let turns = turns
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
            (utc_time(time)? <= latest).then(|| PhoneTurn {
                role,
                time: time.to_owned(),
                text: text.to_owned(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let mut distinct = HashSet::new();
    turns
        .iter()
        .all(|t| distinct.insert((t.role == Role::User, t.time.as_str(), t.text.as_str())))
        .then_some(Push { id, seen, turns })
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
            assert!(read_push(&push(&[turn("user", time, "hi")]), now()).is_none());
        }
        let seen = json!({
            "cmd": "sync-push-chat",
            "id": "x",
            "seen": "2026-12-03T11:00:00+02:00",
            "turns": [turn("user", "2026-12-03T11:00:00Z", "hi")],
        });
        assert!(read_push(&seen, now()).is_none());
    }

    #[test]
    fn a_turn_far_after_the_computers_clock_is_refused_and_one_before_it_is_not() {
        let ahead = |time: &str| read_push(&push(&[turn("user", time, "hi")]), now());
        // A phone that is hours ahead, or years behind, is read: the times are never ordered.
        assert!(ahead("2026-12-03T23:59:00Z").is_some());
        assert!(ahead("2026-12-04T12:00:00Z").is_some());
        assert!(ahead("2020-01-01T00:00:00Z").is_some());
        // A clock that is wrong by more than a day would carry the whole chat with it.
        assert!(ahead("2026-12-04T12:00:01Z").is_none());
        assert!(ahead("2099-01-01T00:00:00Z").is_none());
    }

    #[test]
    fn a_turn_sent_twice_in_one_push_is_refused() {
        let same = turn("user", "2026-12-03T11:00:00Z", "hi");
        assert!(read_push(&push(&[same.clone(), same.clone()]), now()).is_none());
        // Another role, time or text is another turn.
        for other in [
            turn("assistant", "2026-12-03T11:00:00Z", "hi"),
            turn("user", "2026-12-03T11:00:01Z", "hi"),
            turn("user", "2026-12-03T11:00:00Z", "hi again"),
        ] {
            assert!(read_push(&push(&[same.clone(), other]), now()).is_some());
        }
    }

    #[test]
    fn an_empty_text_an_unknown_key_and_too_many_turns_are_refused() {
        let ok = turn("user", "2026-12-03T11:00:00Z", "hi");
        assert!(read_push(&push(&[]), now()).is_none());
        assert!(read_push(&push(&[turn("user", "2026-12-03T11:00:00Z", "")]), now()).is_none());
        let mut extra = ok.clone();
        extra["tool"] = json!("x");
        assert!(read_push(&push(&[extra]), now()).is_none());
        let many: Vec<Value> = (0..=from_phone::MAX_TURNS)
            .map(|n| turn("user", "2026-12-03T11:00:00Z", &format!("turn {n}")))
            .collect();
        assert!(read_push(&push(&many), now()).is_none());
        assert!(read_push(&push(&many[..from_phone::MAX_TURNS]), now()).is_some());
    }
}
