//! The types of the sync (see [`super::objects`]): what goes between the computer and a phone, each a GTS type with a
//! version, derived from the one base [`SyncedV1`].
//!
//! `#[gts_type_schema]` submits each schema to the link-time inventory, as the dashboard types do. A type that is out does
//! not change its shape: what an older phone could not read is a new version beside it.
//!
//! * [`CARD_TYPE`]: a suggestion of the computer's Suggestions page. Its body is the item of `sync-suggestions` (see
//!   [`super::suggestions`]) without `kind` and `id`.
//! * [`ACTION_TYPE`]: what the person pressed on a suggestion. A phone sends it and never reads it. Its id is the id of the
//!   press, so one that is sent again starts nothing twice (see [`super::act`]). The computer answers with the card.
//!
//! The types of a chat are in [`super::chat_types`], and those of the Memory in [`super::memory_types`].

// The structs give the schemas. The bodies are written and read as JSON, and the tests check them against the types.

use std::sync::Arc;

use gts::{GtsSchema, GtsTypeId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use toolkit_gts::{gts_id, gts_type_schema};

use super::act;
use super::objects::{Collection, Listed, Object, Taken};
use super::sync::{Data, Engine, Reason};

/// The base type of every object of the sync.
pub const BASE_TYPE: &str = gts_id!("cf.construct.core.synced.v1~");
/// A suggestion of the computer.
pub const CARD_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.suggestion.card.v1~");
/// What the person pressed on a suggestion.
pub const ACTION_TYPE: &str =
    gts_id!("cf.construct.core.synced.v1~cf.construct.suggestion.action.v1~");

/// An object of the sync. `P` is the body a derived type defines.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = true,
    gts_abstract = true,
    type_id = gts_id!("cf.construct.core.synced.v1~"),
    description = "Abstract base of an object that goes between the computer and a paired phone: the type it is an instance of, its id among the objects of the type, and the body a derived type defines. The top level is frozen: a derived type refines only the body.",
    properties = "gts_type,id,body"
)]
pub struct SyncedV1<P: GtsSchema> {
    /// The derived type this object is an instance of.
    #[serde(rename = "type")]
    #[schemars(extend(
        "x-gts-type-ref" = gts_id!("cf.construct.core.synced.v1~"),
        "maxLength" = 1024,
        "pattern" = r"^gts\.[a-z_][a-z0-9_]*(\.[a-z_][a-z0-9_]*){3}\.v[0-9]+(\.[0-9]+)?~([a-z_][a-z0-9_]*(\.[a-z_][a-z0-9_]*){3}\.v[0-9]+(\.[0-9]+)?~)+$"
    ))]
    pub gts_type: GtsTypeId,
    /// The id of the object among the ones of its type.
    #[schemars(length(min = 1, max = 200))]
    pub id: String,
    /// The content a derived type defines.
    pub body: P,
}

/// What a suggestion is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum CardAsk {
    Request,
    Idea,
}

/// Whether a suggestion is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum CardState {
    Open,
    Closed,
}

/// One thing the computer can do about a suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardChoice {
    pub id: String,
    pub label: String,
    pub does: String,
}

/// A thing of the profile a suggestion is linked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardLink {
    pub id: String,
    pub name: String,
}

/// Something the computer knows about the work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardFact {
    pub kind: String,
    pub name: String,
    pub link: String,
}

/// The task of the tracker a suggestion is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardTask {
    pub id: String,
    pub link: String,
}

/// How a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum CardRunStatus {
    Running,
    Done,
    Failed,
}

/// The run of a suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardRun {
    pub status: CardRunStatus,
    pub option: String,
    pub message: String,
    pub skills: Vec<String>,
    /// Whether a session of the agent began, so that a reply can go on with it.
    pub began: bool,
    /// Why the last reply failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_failed: Option<String>,
}

/// Time a press would add to the tracker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct CardPending {
    pub ticket: String,
    pub day: String,
    pub minutes: u32,
}

/// The body of a card. Only `state` is always there: a card that fits no line in full is cut down to it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.suggestion.card.v1~"),
    description = "A suggestion of the computer's Suggestions page as a paired phone shows it: what it is about and who asked, what the computer can do, how its run stands, and the time it would log. It has nothing of the computer's own bookkeeping. A card that was too big has cut set.",
    properties = "state,ask,from,what,line,source,time,quote,choices,links,facts,task,run,logged,pending,unsure,cut"
)]
pub struct SuggestionCardV1 {
    pub state: CardState,
    pub ask: Option<CardAsk>,
    pub from: Option<String>,
    pub what: Option<String>,
    pub line: Option<String>,
    pub source: Option<String>,
    pub time: Option<String>,
    pub quote: Option<String>,
    pub choices: Option<Vec<CardChoice>>,
    pub links: Option<Vec<CardLink>>,
    pub facts: Option<Vec<CardFact>>,
    pub task: Option<CardTask>,
    pub run: Option<CardRun>,
    pub logged: Option<String>,
    pub pending: Option<Vec<CardPending>>,
    pub unsure: Option<bool>,
    pub cut: Option<bool>,
}

/// What a press on a suggestion does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ActionKind {
    Close,
    Dismiss,
    Run,
    Instruct,
    Reply,
}

/// The body of an action.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.suggestion.action.v1~"),
    description = "What the person pressed on a suggestion on a paired phone. The id of the object is the id of the press, so one that is sent again starts nothing twice. A run names its option; an instruction and a reply have the person's words.",
    properties = "suggestion,act,option,words"
)]
pub struct SuggestionActionV1 {
    /// The id of the suggestion.
    pub suggestion: String,
    pub act: ActionKind,
    /// The option to run.
    pub option: Option<String>,
    /// What the person wrote.
    pub words: Option<String>,
}

/// The suggestions of the computer.
pub(super) struct Cards(pub(super) Arc<dyn Data>);

impl Collection for Cards {
    fn type_id(&self) -> &str {
        CARD_TYPE
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        Some(self.0.suggestions().map(|items| Listed {
            token: Engine::suggestions_token(&items),
            objects: items.into_iter().filter_map(object_of).collect(),
        }))
    }
}

/// The presses on them.
pub(super) struct Actions(pub(super) Arc<dyn Data>);

impl Collection for Actions {
    fn type_id(&self) -> &str {
        ACTION_TYPE
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }

    // An erasure that begins later empties the suggestions, so `erased` has nothing to ask (see `act::answer`).
    fn take(&self, id: &str, body: &Value, _erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        let asked = act::read_action(id, body).ok_or("invalid sync request")?;
        let card = self.0.act_on_suggestion(&asked)?;
        Ok(Taken {
            type_id: CARD_TYPE.to_owned(),
            id: asked.id.to_owned(),
            object: card.and_then(object_of).map(|object| object.body),
        })
    }
}

/// The object of an item of the older commands: its `id`, and the rest without `kind`.
pub(super) fn object_of(mut item: Value) -> Option<Object> {
    let body = item.as_object_mut()?;
    body.remove("kind");
    let Some(Value::String(id)) = body.remove("id") else {
        return None;
    };
    Some(Object { id, body: item })
}
