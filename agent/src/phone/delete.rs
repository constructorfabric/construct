//! The command `sync-delete-chat`: a paired phone says it deleted a chat. What a delete is, is told
//! in [`chat_core::handoff::DELETED`]; this is the wire contract.
//!
//! **Request.** `{"cmd": "sync-delete-chat", "id": "<chat id>", "time": "<time>"}`. `id` is the
//! chat's id, a lower case, hyphenated UUID, and `time` is when the phone deleted it: RFC 3339, in
//! UTC, with the `T` and the `Z`, the phone's own, as for the turns of a push (see [`super::push`]).
//!
//! **Answer.** `{"ok": true, "format": 5, "id", "deleted": true}`; `sync-chats` then gives the chat
//! as deleted, with `time`. The answer is the same when the chat was deleted already.
//!
//! **Errors**, each `{"error": "<reason>"}`, and nothing stored for any:
//!
//! * `invalid sync request`: the request is not the shape above.
//! * `invalid chat`: `id` is not a lower case, hyphenated UUID.
//! * `busy`: an answer of that chat is running on the computer; the phone sends the delete again.
//! * `erasing`: everything about the person is being erased on the computer; the phone asks again
//!   later, and then empties itself if the computer was reset.
//! * `chats unavailable`, `cannot delete`: the chat records cannot be used now.

use serde_json::{Value, json};

use super::push::utc_time;
use super::sync::{Data, FORMAT, begin_write, failure};

/// Answers a `sync-delete-chat`: marks the chat deleted through `data`, unless everything is being
/// erased (see [`begin_write`]).
pub(super) fn answer(
    data: &dyn Data,
    erasing: &dyn Fn() -> bool,
    erasures: &dyn Fn() -> u64,
    request: &Value,
) -> Value {
    let Some((id, time)) = read(request) else {
        return failure("invalid sync request");
    };
    let erased = match begin_write(erasing, erasures) {
        Ok(erased) => erased,
        Err(reason) => return failure(reason),
    };
    match data.delete_chat(&id, &time, &erased) {
        Ok(()) => json!({ "ok": true, "format": FORMAT, "id": id, "deleted": true }),
        Err(reason) => failure(reason),
    }
}

/// What a `sync-delete-chat` asks, read: the chat's id and the time of the delete; `None` for a
/// request of any other shape.
pub(super) fn read(request: &Value) -> Option<(String, String)> {
    let object = request.as_object()?;
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "cmd" | "id" | "time"))
    {
        return None;
    }
    let id = object.get("id")?.as_str()?.to_owned();
    let time = object.get("time")?.as_str()?;
    utc_time(time)?;
    Some((id, time.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0b9a4a52-5d0e-4cb0-9f6e-2d1c1c9f6a11";

    #[test]
    fn a_delete_is_read() {
        let request = json!({"cmd": "sync-delete-chat", "id": ID, "time": "2026-12-03T12:00:00Z"});
        assert_eq!(
            read(&request),
            Some((ID.to_owned(), "2026-12-03T12:00:00Z".to_owned()))
        );
    }

    #[test]
    fn a_delete_of_another_shape_is_not_read() {
        for request in [
            json!({"cmd": "sync-delete-chat", "id": ID}),
            json!({"cmd": "sync-delete-chat", "time": "2026-12-03T12:00:00Z"}),
            json!({"cmd": "sync-delete-chat", "id": 7, "time": "2026-12-03T12:00:00Z"}),
            json!({"cmd": "sync-delete-chat", "id": ID, "time": "2026-12-03T12:00:00Z", "x": 1}),
            // Not UTC with the `T` and the `Z`.
            json!({"cmd": "sync-delete-chat", "id": ID, "time": "2026-12-03T12:00:00+01:00"}),
            json!({"cmd": "sync-delete-chat", "id": ID, "time": "2026-12-03 12:00:00Z"}),
            json!({"cmd": "sync-delete-chat", "id": ID, "time": "yesterday"}),
            json!({"cmd": "sync-delete-chat", "id": ID, "time": null}),
        ] {
            assert_eq!(read(&request), None, "{request}");
        }
    }
}
