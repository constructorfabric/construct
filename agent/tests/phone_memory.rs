//! The Memory of the computer as objects of the phone sync: the things of the profile, the links between them and the
//! tools that taught it.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use construct_agent::dashboard::Source;
use construct_agent::dashboard_numbers::Data as Activity;
use construct_agent::phone::memory_types::{
    LEARNED_TYPE, LINK_TYPE, MemoryLearnedV1, MemoryLinkV1, MemoryThingV1, THING_TYPE,
};
use construct_agent::phone::sync::{
    ChatRead, Data, Engine, FactsRead, ProfileRead, Reason, local_calendar,
};
use gts::GtsSchema;
use serde_json::{Value, json};

#[path = "common/typed.rs"]
mod typed;
use typed::wrong_with;

const STORED: &str = "2026-11-02T10:00:00Z";

/// A computer that has a Memory and nothing else, and counts how often all of it is read.
#[derive(Default)]
struct Memory {
    held: Mutex<Option<FactsRead>>,
    reads: AtomicUsize,
}

impl Data for Memory {
    fn facts(&self) -> Result<FactsRead, Reason> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.held.lock().unwrap().clone().ok_or("facts unavailable")
    }
    fn facts_version(&self) -> Result<Option<u64>, Reason> {
        let held = self.held.lock().unwrap();
        held.as_ref()
            .map(|read| read.version)
            .ok_or("facts unavailable")
    }
    fn chats(&self) -> Result<Vec<ChatRead>, Reason> {
        Ok(Vec::new())
    }
    fn document(&self) -> Result<Option<Value>, Reason> {
        Ok(None)
    }
    fn activity(&self, _: Source) -> Result<Activity, Reason> {
        Err("the activity time could not be read")
    }
}

struct Rig {
    memory: Arc<Memory>,
    engine: Engine,
}

impl Rig {
    fn new(read: FactsRead) -> Self {
        let memory = Arc::new(Memory::default());
        *memory.held.lock().unwrap() = Some(read);
        let engine = Engine::new(memory.clone(), local_calendar());
        Self { memory, engine }
    }

    fn change(&self, change: impl FnOnce(&mut Option<FactsRead>)) {
        change(&mut self.memory.held.lock().unwrap());
    }

    fn check(&self) -> Value {
        self.engine.answer(&json!({ "cmd": "sync-check" }))
    }

    /// Every item of a request, page by page at one token, and the token.
    fn all(&self, mut request: Value) -> (Vec<Value>, Value) {
        let mut items = Vec::new();
        loop {
            let page = self.engine.answer(&request);
            assert_eq!(page["ok"], true, "{page}");
            items.extend(page["items"].as_array().unwrap().iter().cloned());
            request["token"] = page["token"].clone();
            let Some(next) = page["next"].as_u64() else {
                return (items, page["token"].clone());
            };
            request["after"] = json!(next);
        }
    }

    /// The objects of a type, each checked against the type, and their token.
    fn objects(&self, type_id: &str) -> (Vec<Value>, Value) {
        let schema = match type_id {
            THING_TYPE => MemoryThingV1::gts_schema_with_refs(),
            LINK_TYPE => MemoryLinkV1::gts_schema_with_refs(),
            _ => MemoryLearnedV1::gts_schema_with_refs(),
        };
        let (objects, token) = self.all(json!({ "cmd": "sync-objects", "type": type_id }));
        for object in &objects {
            assert_eq!(object["type"], type_id);
            assert_eq!(wrong_with(&schema, object), None, "{object}");
        }
        (objects, token)
    }
}

fn thing(id: &str, kind: &str, space: &str, owner: Option<&str>) -> Value {
    let mut node = json!({
        "fact_id": id, "entity_kind": kind, "property": kind,
        "value": { "name": format!("name of {id}"), "space": space }, "stored_at": STORED,
    });
    if let Some(owner) = owner {
        node["owner"] = json!(owner);
    }
    node
}

fn detail(links: &[(&str, &str, &str)], tools: &[(&str, u64)]) -> Value {
    json!({
        "neighbours": links.iter().map(|(link, direction, other)| json!({
            "link": link,
            "neighbours": [{
                "direction": direction, "fields": { "since": "2026" },
                "node": thing(other, "project", "work", None),
            }],
        })).collect::<Vec<_>>(),
        "learned_from": tools.iter().map(|(tool, count)| json!({ "tool": tool, "count": count })).collect::<Vec<_>>(),
    })
}

fn fact(id: &str) -> Value {
    json!({ "fact_id": id, "entity_kind": "Preference", "property": "drink", "value": "tea", "stored_at": STORED })
}

/// A person with an old fact and a profile of three things, a link and two tools.
fn linked() -> FactsRead {
    FactsRead {
        version: Some(5),
        facts: vec![fact("f1")],
        profile: ProfileRead {
            nodes: vec![
                thing("p1", "project", "work", None),
                thing("t1", "tool", "personal", None),
                thing("c1", "commitment", "work", Some("p1")),
            ],
            details: [
                (
                    "p1".to_owned(),
                    detail(
                        &[("uses", "out", "t1"), ("uses", "out", "gone")],
                        &[("claude", 3), ("codex", 1)],
                    ),
                ),
                ("t1".to_owned(), detail(&[("uses", "in", "p1")], &[])),
            ]
            .into(),
        },
    }
}

/// The items of `sync-facts` of one kind.
fn of_kind(items: &[Value], kind: &str) -> Vec<Value> {
    items
        .iter()
        .filter(|item| item["kind"] == kind)
        .cloned()
        .collect()
}

#[test]
fn the_types_of_the_memory_are_in_the_link_time_inventory() {
    let schemas = toolkit_gts::all_inventory_type_schemas().unwrap();
    for id in [THING_TYPE, LINK_TYPE, LEARNED_TYPE] {
        let id = format!("gts://{id}");
        assert!(schemas.iter().any(|s| s["$id"] == id.as_str()), "{id}");
    }
}

#[test]
fn the_memory_is_objects_that_say_what_the_items_of_an_older_phone_say() {
    let mut read = linked();
    // Things of many sizes: more than one page of them, and one that is cut.
    for n in 0..60 {
        let mut node = thing(&format!("n{n}"), "skill", "work", None);
        node["value"]["text"] = json!("a word and ".repeat(if n == 7 { 900 } else { 60 }));
        read.profile.nodes.push(node);
    }
    let rig = Rig::new(read);
    let (items, token) = rig.all(json!({ "cmd": "sync-facts" }));

    let (things, things_token) = rig.objects(THING_TYPE);
    let said: Vec<Value> = things
        .iter()
        .map(|object| {
            let mut item = object["body"].clone();
            item["kind"] = json!("thing");
            item["id"] = object["id"].clone();
            item
        })
        .collect();
    assert_eq!(said, of_kind(&items, "thing"));
    assert_eq!(said.len(), 63);
    assert_eq!(things[10]["body"]["cut"], true);

    let (links, links_token) = rig.objects(LINK_TYPE);
    assert_eq!(
        links,
        [json!({ "type": LINK_TYPE, "id": "p1/uses/t1",
            "body": { "from": "p1", "link": "uses", "to": "t1", "fields": { "since": "2026" } } })]
    );
    assert_eq!(of_kind(&items, "link").len(), 1);

    let (learned, learned_token) = rig.objects(LEARNED_TYPE);
    assert_eq!(
        learned,
        [("claude", 3), ("codex", 1)].map(
            |(tool, count)| json!({ "type": LEARNED_TYPE, "id": format!("p1/{tool}"),
            "body": { "thing": "p1", "tool": tool, "count": count } })
        )
    );

    // One token for all of it, and the check tells it once: a phone reads the rest with the things.
    let check = rig.check();
    for one in [
        things_token,
        links_token,
        learned_token,
        check["tokens"]["facts"].clone(),
    ] {
        assert_eq!(one, token);
    }
    assert_eq!(check["types"][THING_TYPE], token);
    assert!(check["types"].get(LINK_TYPE).is_none() && check["types"].get(LEARNED_TYPE).is_none());
}

#[test]
fn the_memory_is_read_once_for_all_its_types_and_not_for_a_check() {
    let rig = Rig::new(linked());
    rig.check();
    assert_eq!(rig.memory.reads.load(Ordering::SeqCst), 0);
    for type_id in [THING_TYPE, LINK_TYPE, LEARNED_TYPE] {
        rig.objects(type_id);
    }
    rig.all(json!({ "cmd": "sync-facts" }));
    assert_eq!(rig.memory.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn a_change_of_the_memory_between_two_reads_is_told_to_the_phone() {
    let rig = Rig::new(linked());
    let (_, token) = rig.objects(THING_TYPE);
    rig.change(|read| {
        let read = read.as_mut().unwrap();
        read.version = Some(6);
        read.profile.nodes.retain(|node| node["fact_id"] != "t1");
    });
    let later = rig
        .engine
        .answer(&json!({ "cmd": "sync-objects", "type": LINK_TYPE, "token": token }));
    assert_eq!(later["changed"], true);
    assert_eq!(rig.objects(THING_TYPE).0.len(), 2);
    assert!(rig.objects(LINK_TYPE).0.is_empty());
}

#[test]
fn a_memory_with_no_linked_profile_gives_its_facts_as_things() {
    let rig = Rig::new(FactsRead {
        profile: ProfileRead::default(),
        ..linked()
    });
    assert_eq!(
        rig.objects(THING_TYPE).0,
        [json!({ "type": THING_TYPE, "id": "f1",
            "body": { "entity_kind": "preference", "property": "drink", "value": "tea", "time": STORED } })]
    );
    assert!(rig.objects(LINK_TYPE).0.is_empty());
}

#[test]
fn a_memory_that_cannot_be_read_now_has_no_token_and_no_objects() {
    let rig = Rig::new(linked());
    rig.change(|read| *read = None);
    let check = rig.check();
    assert_eq!(check["ok"], true);
    assert_eq!(check["types"][THING_TYPE], Value::Null);
    for type_id in [THING_TYPE, LINK_TYPE, LEARNED_TYPE] {
        let asked = json!({ "cmd": "sync-objects", "type": type_id });
        assert_eq!(
            rig.engine.answer(&asked),
            json!({ "error": "facts unavailable" })
        );
    }
    let put = json!({ "cmd": "sync-put", "type": THING_TYPE, "id": "p1", "body": {} });
    assert_eq!(rig.engine.answer(&put), json!({ "error": "read only" }));
}
