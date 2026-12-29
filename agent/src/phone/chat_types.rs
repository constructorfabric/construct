//! The chats as types of the sync (see [`super::objects`] and [`super::types`]).
//!
//! * [`CHAT_TYPE`]: a chat, without its lines. Its body is the `chat` item of `sync-chats` without `kind` and `id`. A chat
//!   that was deleted stays in the list, with `deleted`.
//! * [`LINE_TYPE`]: a line of a chat, a message or the call of a tool, asked with the id of the chat in `of`. Its body is
//!   the item of `sync-chat`, and its id is the id of the chat and the place of the line in it, from 0. The lines have the
//!   token of the chats.
//! * [`TURNS_TYPE`]: turns the person wrote in a chat on a phone. Its id is the id of the chat, and the store tells turns
//!   that are sent again by what they are. The rules and the reasons are those of `sync-push-chat` (see [`super::push`]).
//! * [`DELETE_TYPE`]: the person deleted the chat with this id on a phone, as `sync-delete-chat` says (see
//!   [`super::delete`]).
//!
//! The computer answers turns and a delete with the chat as it is now. Turns that meet turns of the computer go into a new
//! chat, a fork, and the answer is then the fork: another id than the one that was sent. Turns for a chat that was
//! deleted are not stored, and the answer is a chat with `deleted`.

use std::sync::Arc;

use chrono::Utc;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use toolkit_gts::{gts_id, gts_type_schema};

use super::objects::{Collection, Listed, Object, Taken};
use super::sync::{Data, Engine, Reason, chat_item, limited};
use super::types::{SyncedV1, object_of};
use super::{delete, push};

/// A chat of the computer.
pub const CHAT_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.head.v1~");
/// A line of a chat.
pub const LINE_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.line.v1~");
/// Turns a phone wrote.
pub const TURNS_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.turns.v1~");
/// A chat a phone deleted.
pub const DELETE_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.delete.v1~");

/// Where a chat was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ChatOrigin {
    Computer,
    Phone,
    Continued,
}

/// The body of a chat. Every field may be missing: the answer to turns has only `deleted` when the chat cannot be read
/// just then.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.head.v1~"),
    description = "A chat of the computer without its lines: its title, when and where it was started, and how many lines it has. A chat that was deleted stays in the list with deleted and the time of it, and has no title and no lines.",
    properties = "title,started,origin,count,deleted,deleted_at,cut"
)]
pub struct ChatHeadV1 {
    pub title: Option<String>,
    pub started: Option<String>,
    pub origin: Option<ChatOrigin>,
    pub count: Option<u32>,
    pub deleted: Option<bool>,
    pub deleted_at: Option<String>,
    pub cut: Option<bool>,
}

/// What a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum LineKind {
    Message,
    Tool,
}

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ChatRole {
    User,
    Assistant,
}

/// The body of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.line.v1~"),
    description = "A line of a chat: a message with its role and text, or the call of a tool as the chat shows it, in line. The id of the object is the id of the chat and the place of the line in it. A line that was too long has cut set.",
    properties = "kind,role,time,text,line,cut"
)]
pub struct ChatLineV1 {
    pub kind: Option<LineKind>,
    pub role: Option<ChatRole>,
    pub time: Option<String>,
    pub text: Option<String>,
    pub line: Option<String>,
    pub cut: Option<bool>,
}

/// One turn of a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChatTurn {
    pub role: ChatRole,
    pub time: String,
    pub text: String,
}

/// The body of turns.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.turns.v1~"),
    description = "Turns the person wrote in a chat on a paired phone, in order. The id of the object is the id of the chat. seen is the time of the last line of the chat the phone knows the computer has, and is null or missing when it knows none.",
    properties = "seen,turns"
)]
pub struct ChatTurnsV1 {
    pub seen: Option<String>,
    pub turns: Vec<ChatTurn>,
}

/// The body of a delete.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.chat.delete.v1~"),
    description = "The person deleted a chat on a paired phone. The id of the object is the id of the chat, and time is when it was deleted.",
    properties = "time"
)]
pub struct ChatDeleteV1 {
    pub time: String,
}

/// The chats of the computer.
pub(super) struct Chats(pub(super) Arc<dyn Data>);

impl Collection for Chats {
    fn type_id(&self) -> &str {
        CHAT_TYPE
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        Some(self.0.chats().map(|chats| {
            Listed {
                token: Engine::chats_token(&chats),
                objects: chats
                    .iter()
                    .filter_map(|chat| object_of(limited(chat_item(chat))))
                    .collect(),
            }
        }))
    }
}

/// The lines of a chat.
pub(super) struct Lines(pub(super) Arc<dyn Data>);

impl Collection for Lines {
    fn type_id(&self) -> &str {
        LINE_TYPE
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }

    fn list_of(&self, owner: &str) -> Option<Result<Listed, Reason>> {
        Some(self.0.chats().and_then(|chats| {
            let token = Engine::chats_token(&chats);
            let chat = chats
                .into_iter()
                .find(|chat| chat.id == owner)
                .ok_or("no such chat")?;
            let objects = chat.items.into_iter().enumerate().map(|(n, line)| Object {
                id: format!("{owner}/{n}"),
                body: limited(line),
            });
            Ok(Listed {
                token,
                objects: objects.collect(),
            })
        }))
    }
}

/// The turns of a phone.
pub(super) struct Turns(pub(super) Arc<dyn Data>);

impl Collection for Turns {
    fn type_id(&self) -> &str {
        TURNS_TYPE
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }

    fn take(&self, id: &str, body: &Value, erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        let asked = with_id(id, body).ok_or("invalid sync request")?;
        let push = push::read_push(&asked, Utc::now())?;
        let taken = self.0.take_chat(&push, erased)?;
        Ok(chat_now(self.0.as_ref(), taken.id, taken.deleted))
    }
}

/// The deletes of a phone.
pub(super) struct Deletes(pub(super) Arc<dyn Data>);

impl Collection for Deletes {
    fn type_id(&self) -> &str {
        DELETE_TYPE
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }

    fn take(&self, id: &str, body: &Value, erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        let (id, time) = with_id(id, body)
            .as_ref()
            .and_then(delete::read)
            .ok_or("invalid sync request")?;
        self.0.delete_chat(&id, &time, erased)?;
        Ok(chat_now(self.0.as_ref(), id, true))
    }
}

/// The request of the older command that says what the object `id` with this `body` says; `None` when the body has a key
/// of the command itself.
fn with_id(id: &str, body: &Value) -> Option<Value> {
    let mut asked = body.as_object()?.clone();
    if asked.contains_key("cmd") || asked.insert("id".to_owned(), json!(id)).is_some() {
        return None;
    }
    Some(asked.into())
}

/// The chat `id` as it is after a write that was done. The write is not undone because the chat cannot be read now: the
/// answer then only says whether the chat is `deleted`.
fn chat_now(data: &dyn Data, id: String, deleted: bool) -> Taken {
    let object = data
        .chat(&id)
        .ok()
        .flatten()
        .and_then(|chat| object_of(limited(chat_item(&chat))))
        .map_or_else(|| json!({ "deleted": deleted }), |object| object.body);
    Taken {
        type_id: CHAT_TYPE.to_owned(),
        id,
        object: Some(object),
    }
}
