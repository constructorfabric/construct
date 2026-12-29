//! The Memory as types of the sync (see [`super::objects`] and [`super::types`]).
//!
//! * [`THING_TYPE`]: a thing of the linked profile. Its body is the `thing` item of `sync-facts` without `kind` and `id`.
//!   A computer whose Memory has no linked profile gives its facts as things.
//! * [`LINK_TYPE`]: a link from one thing to another, `fields` and all. Both ends are among the things.
//! * [`LEARNED_TYPE`]: a tool that taught the profile a thing, and how often.
//!
//! The three are read together and have one token. The check tells it for the things; a phone that reads them reads the
//! links and what was learned at the same token.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use toolkit_gts::{gts_id, gts_type_schema};

use super::memory::{Memory, fact_item, profile_items, token_of};
use super::objects::{Collection, Listed, Object};
use super::sync::{FactsRead, Reason, limited};
use super::types::{SyncedV1, object_of};

/// A thing of the linked profile.
pub const THING_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.memory.thing.v1~");
/// A link between two things.
pub const LINK_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.memory.link.v1~");
/// A tool that taught the profile a thing.
pub const LEARNED_TYPE: &str =
    gts_id!("cf.construct.core.synced.v1~cf.construct.memory.learned.v1~");

/// Which side of the person's life a thing belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ThingSpace {
    Work,
    Personal,
}

/// The body of a thing.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.memory.thing.v1~"),
    description = "A thing of the person's linked profile, such as a project, a tool or a commitment: its kind, the property it is kept under, its value and when it was stored. owner is the id of the thing it belongs to. A value that was too long is its JSON text, cut, and the thing has cut set.",
    properties = "entity_kind,property,value,time,space,owner,cut"
)]
pub struct MemoryThingV1 {
    pub entity_kind: Option<String>,
    pub property: Option<String>,
    pub value: Option<Value>,
    pub time: Option<String>,
    pub space: Option<ThingSpace>,
    pub owner: Option<String>,
    pub cut: Option<bool>,
}

/// The body of a link.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.memory.link.v1~"),
    description = "A link between two things of the person's linked profile: the id of the thing it starts at, its kind, the id of the thing it goes to and its fields. Fields that were too long are their JSON text, cut, and the link has cut set.",
    properties = "from,link,to,fields,cut"
)]
pub struct MemoryLinkV1 {
    pub from: Option<String>,
    pub link: Option<String>,
    pub to: Option<String>,
    pub fields: Option<Value>,
    pub cut: Option<bool>,
}

/// The body of what a tool taught.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.memory.learned.v1~"),
    description = "A tool that taught the person's profile a thing: the id of the thing, the tool, and how many times it was learned there.",
    properties = "thing,tool,count"
)]
pub struct MemoryLearnedV1 {
    pub thing: String,
    pub tool: String,
    pub count: u64,
}

/// The things of the profile.
pub(super) struct Things(pub(super) Arc<Memory>);

impl Collection for Things {
    fn type_id(&self) -> &str {
        THING_TYPE
    }

    fn token(&self) -> Option<Result<String, Reason>> {
        Some(self.0.token().map_err(|_| UNAVAILABLE))
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        Some(listed(&self.0, |read| {
            let things: Vec<Object> = items_of(read, "thing")
                .filter_map(|item| object_of(limited(item)))
                .collect();
            if things.is_empty() {
                facts_as_things(read)
            } else {
                things
            }
        }))
    }
}

/// The links between the things.
pub(super) struct Links(pub(super) Arc<Memory>);

impl Collection for Links {
    fn type_id(&self) -> &str {
        LINK_TYPE
    }

    fn token(&self) -> Option<Result<String, Reason>> {
        None
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        Some(listed(&self.0, |read| {
            let link = |item: Value| {
                let end = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
                let id = format!("{}/{}/{}", end("from"), end("link"), end("to"));
                body_of(id, limited(item))
            };
            items_of(read, "link").filter_map(link).collect()
        }))
    }
}

/// What each tool taught the profile.
pub(super) struct Learned(pub(super) Arc<Memory>);

impl Collection for Learned {
    fn type_id(&self) -> &str {
        LEARNED_TYPE
    }

    fn token(&self) -> Option<Result<String, Reason>> {
        None
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        Some(listed(&self.0, |read| {
            let learned = |item: Value| {
                let (thing, tool) = (item["id"].as_str()?, item["tool"].as_str()?);
                Some(Object {
                    id: format!("{thing}/{tool}"),
                    body: json!({ "thing": thing, "tool": tool, "count": item["count"] }),
                })
            };
            items_of(read, "learned").filter_map(learned).collect()
        }))
    }
}

const UNAVAILABLE: Reason = "facts unavailable";

fn listed(memory: &Memory, objects: impl Fn(&FactsRead) -> Vec<Object>) -> Result<Listed, Reason> {
    let read = memory.read().map_err(|_| UNAVAILABLE)?;
    Ok(Listed {
        token: token_of(&read),
        objects: objects(&read),
    })
}

/// The items of the profile of this kind.
fn items_of(read: &FactsRead, kind: &'static str) -> impl Iterator<Item = Value> {
    profile_items(&read.profile)
        .into_iter()
        .filter(move |item| item["kind"] == kind)
}

/// The object of an item that has no id of its own.
fn body_of(id: String, mut item: Value) -> Option<Object> {
    item.as_object_mut()?.remove("kind");
    Some(Object { id, body: item })
}

/// The facts of a Memory that has no linked profile: they are then all that is known of the person.
fn facts_as_things(read: &FactsRead) -> Vec<Object> {
    read.facts
        .iter()
        .filter_map(fact_item)
        .filter_map(|mut item| {
            item["entity_kind"] = json!(item["entity_kind"].as_str()?.to_lowercase());
            let mut object = object_of(limited(item))?;
            object.body.as_object_mut()?.remove("tool");
            Some(object)
        })
        .collect()
}
