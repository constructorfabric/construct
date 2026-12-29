//! The objects of the sync: a type made up here goes both ways through the engine a phone talks to, with nothing of
//! it known to the core.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use construct_agent::dashboard::Source;
use construct_agent::dashboard_numbers::Data as Activity;
use construct_agent::phone::MAX_LINE;
use construct_agent::phone::objects::{Collection, Listed, Object, Taken};
use construct_agent::phone::sync::{
    ChatRead, Data, Engine, FactsRead, ITEM_MAX, Reason, local_calendar,
};
use serde_json::{Value, json};

const NOTE: &str = "gts.cf.construct.core.synced.v1~cf.construct.test.note.v1~";
const PAGE: &str = "gts.cf.construct.core.synced.v1~cf.construct.test.page.v1~";

/// A computer with nothing but what a test registers.
struct Nothing;

impl Data for Nothing {
    fn facts(&self) -> Result<FactsRead, Reason> {
        Err("facts unavailable")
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

/// Notes of a person: the made-up type.
#[derive(Default)]
struct Notes {
    held: Mutex<BTreeMap<String, Value>>,
    unreadable: AtomicBool,
}

impl Notes {
    fn with(notes: impl IntoIterator<Item = (String, Value)>) -> Arc<Self> {
        Arc::new(Self {
            held: Mutex::new(notes.into_iter().collect()),
            unreadable: AtomicBool::new(false),
        })
    }
}

impl Collection for Notes {
    fn type_id(&self) -> &'static str {
        NOTE
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        if self.unreadable.load(Ordering::SeqCst) {
            return Some(Err("notes unavailable"));
        }
        let held = self.held.lock().unwrap();
        let objects = held.iter().map(|(id, body)| Object {
            id: id.clone(),
            body: body.clone(),
        });
        Some(Ok(Listed {
            token: format!("{held:?}").len().to_string(),
            objects: objects.collect(),
        }))
    }

    fn take(&self, id: &str, body: &Value, erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        if erased() {
            return Err("erasing");
        }
        if !body["text"].is_string() {
            return Err("invalid sync request");
        }
        self.held
            .lock()
            .unwrap()
            .insert(id.to_owned(), body.clone());
        Ok(Taken {
            type_id: NOTE.to_owned(),
            id: id.to_owned(),
            object: Some(body.clone()),
        })
    }
}

/// A type the computer only gives.
struct Fixed;

impl Collection for Fixed {
    fn type_id(&self) -> &'static str {
        "gts.cf.construct.core.synced.v1~cf.construct.test.fixed.v1~"
    }
    fn list(&self) -> Option<Result<Listed, Reason>> {
        Some(Ok(Listed {
            token: "t".to_owned(),
            objects: Vec::new(),
        }))
    }
}

/// The pages of the notes: a type that is read one note at a time, and is in no check.
struct Pages;

impl Collection for Pages {
    fn type_id(&self) -> &'static str {
        PAGE
    }
    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }
    fn list_of(&self, owner: &str) -> Option<Result<Listed, Reason>> {
        if owner != "n1" {
            return Some(Err("no such note"));
        }
        Some(Ok(Listed {
            token: "t".to_owned(),
            objects: (0..40)
                .map(|n| Object {
                    id: format!("n1/{n}"),
                    body: note(&"x".repeat(900)),
                })
                .collect(),
        }))
    }
}

/// A type the computer only takes.
struct Told;

impl Collection for Told {
    fn type_id(&self) -> &'static str {
        "gts.cf.construct.core.synced.v1~cf.construct.test.told.v1~"
    }
    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }
}

/// A type that makes a lot of the little it is given.
struct Grows;

impl Collection for Grows {
    fn type_id(&self) -> &'static str {
        "gts.cf.construct.core.synced.v1~cf.construct.test.grows.v1~"
    }
    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }
    fn take(&self, id: &str, _: &Value, _: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        Ok(Taken {
            type_id: self.type_id().to_owned(),
            id: id.to_owned(),
            object: Some(note(&"x".repeat(MAX_LINE))),
        })
    }
}

fn engine(notes: &Arc<Notes>) -> Engine {
    Engine::new(Arc::new(Nothing), local_calendar())
        .with_type(Arc::clone(notes) as Arc<dyn Collection>)
        .with_type(Arc::new(Fixed))
        .with_type(Arc::new(Told))
        .with_type(Arc::new(Pages))
}

fn note(text: &str) -> Value {
    json!({ "text": text })
}

/// Every object of the type, read page by page as a phone does.
fn read_all(engine: &Engine) -> Vec<Value> {
    let mut items = Vec::new();
    let mut request = json!({"cmd": "sync-objects", "type": NOTE});
    loop {
        let page = engine.answer(&request);
        assert_eq!(page["ok"], true, "{page}");
        assert!(page.to_string().len() < MAX_LINE);
        items.extend(page["items"].as_array().unwrap().iter().cloned());
        let Some(next) = page["next"].as_u64() else {
            return items;
        };
        request["after"] = json!(next);
        request["token"] = page["token"].clone();
    }
}

#[test]
fn a_type_that_is_registered_goes_both_ways() {
    let notes = Notes::with([("n1".to_owned(), note("Buy milk"))]);
    let engine = engine(&notes);
    let before = engine.answer(&json!({"cmd": "sync-check"}))["types"][NOTE].clone();
    assert!(before.is_string());
    assert_eq!(
        read_all(&engine),
        [json!({"type": NOTE, "id": "n1", "body": {"text": "Buy milk"}})]
    );

    let put = json!({"cmd": "sync-put", "type": NOTE, "id": "n2", "body": note("Call Anna")});
    let taken = engine.answer(&put);
    assert_eq!(taken["ok"], true, "{taken}");
    assert_eq!(taken["object"], note("Call Anna"));
    assert_eq!((&taken["type"], &taken["id"]), (&json!(NOTE), &json!("n2")));

    let after = &engine.answer(&json!({"cmd": "sync-check"}))["types"][NOTE];
    assert_ne!(after, &before);
    assert_eq!(read_all(&engine).len(), 2);
}

#[test]
fn many_and_big_objects_come_in_pages_that_fit_a_line() {
    let big = "x".repeat(ITEM_MAX - 20);
    let notes = Notes::with((0..30).map(|n| {
        let text = if n % 10 == 0 {
            big.clone()
        } else {
            "y".repeat(900)
        };
        (format!("n{n:02}"), note(&text))
    }));
    let ids: Vec<Value> = read_all(&engine(&notes))
        .iter()
        .map(|item| item["id"].clone())
        .collect();
    let expected: Vec<Value> = (0..30).map(|n| json!(format!("n{n:02}"))).collect();
    assert_eq!(ids, expected);
}

#[test]
fn an_object_too_big_for_a_line_says_it_was_cut_and_the_others_come() {
    let notes = Notes::with([
        ("n1".to_owned(), note(&"x".repeat(MAX_LINE))),
        ("n2".to_owned(), note("small")),
    ]);
    let items = read_all(&engine(&notes));
    assert_eq!(items[0]["body"], json!({"cut": true}));
    assert_eq!(items[1]["body"], note("small"));
}

#[test]
fn an_answer_too_big_for_a_line_says_it_was_cut() {
    let engine = Engine::new(Arc::new(Nothing), local_calendar()).with_type(Arc::new(Grows));
    let put = json!({"cmd": "sync-put", "type": Grows.type_id(), "id": "n1", "body": note("a")});
    let taken = engine.answer(&put);
    assert_eq!(taken["ok"], true);
    assert_eq!(taken["object"], json!({"cut": true}));
}

#[test]
fn a_type_that_changed_between_pages_is_started_again() {
    let notes = Notes::with([("n1".to_owned(), note("one"))]);
    let reply = engine(&notes)
        .answer(&json!({"cmd": "sync-objects", "type": NOTE, "token": "another", "after": 1}));
    assert_eq!(reply["changed"], true, "{reply}");
    assert_eq!(reply["items"], json!([]));
}

#[test]
fn a_type_that_cannot_be_read_now_holds_back_no_other() {
    let notes = Notes::with([]);
    notes.unreadable.store(true, Ordering::SeqCst);
    let engine = engine(&notes);
    let check = engine.answer(&json!({"cmd": "sync-check"}));
    assert_eq!(check["ok"], true);
    assert_eq!(check["types"][NOTE], Value::Null);
    assert_eq!(check["types"][Fixed.type_id()], "t");
    // A type that only comes has no token and nothing to read.
    assert!(check["types"].get(Told.type_id()).is_none());
    let reply = engine.answer(&json!({"cmd": "sync-objects", "type": NOTE}));
    assert_eq!(reply, json!({"error": "notes unavailable"}));
}

#[test]
fn what_is_not_asked_right_is_refused() {
    let notes = Notes::with([]);
    let engine = engine(&notes);
    let invalid = json!({"error": "invalid sync request"});
    let unknown = "gts.cf.construct.core.synced.v1~cf.construct.test.none.v1~";
    for (request, answer) in [
        (json!({"cmd": "sync-objects"}), &invalid),
        (json!({"cmd": "sync-objects", "type": 7}), &invalid),
        (
            json!({"cmd": "sync-objects", "type": NOTE, "x": 1}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-objects", "type": NOTE, "after": "1"}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-objects", "type": unknown}),
            &json!({"error": "unknown type"}),
        ),
        (
            json!({"cmd": "sync-objects", "type": Told.type_id()}),
            &json!({"error": "not listed"}),
        ),
        (
            json!({"cmd": "sync-put", "type": NOTE, "id": "n1"}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-put", "type": NOTE, "id": " ", "body": note("a")}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-put", "type": NOTE, "id": "n".repeat(201), "body": note("a")}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-put", "type": NOTE, "id": "n1", "body": "a"}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-put", "type": NOTE, "id": "n1", "body": {"text": 1}}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-put", "type": NOTE, "id": "n1", "body": note("a"), "x": 1}),
            &invalid,
        ),
        (
            json!({"cmd": "sync-put", "type": unknown, "id": "n1", "body": note("a")}),
            &json!({"error": "unknown type"}),
        ),
        (
            json!({"cmd": "sync-put", "type": Fixed.type_id(), "id": "n1", "body": note("a")}),
            &json!({"error": "read only"}),
        ),
    ] {
        assert_eq!(&engine.answer(&request), answer, "{request}");
    }
    assert!(notes.held.lock().unwrap().is_empty());
}

#[test]
fn nothing_is_given_or_taken_while_everything_is_erased() {
    let notes = Notes::with([("n1".to_owned(), note("one"))]);
    let erasing = Arc::new(AtomicBool::new(true));
    let erasures = Arc::new(AtomicU64::new(0));
    let (busy, count) = (Arc::clone(&erasing), Arc::clone(&erasures));
    let engine = engine(&notes).with_erasing(
        Arc::new(move || busy.load(Ordering::SeqCst)),
        // An erasure begins between the start of a command and its write.
        Arc::new(move || count.fetch_add(1, Ordering::SeqCst)),
    );
    let refused = json!({"error": "erasing"});
    let put = json!({"cmd": "sync-put", "type": NOTE, "id": "n2", "body": note("two")});
    assert_eq!(
        engine.answer(&json!({"cmd": "sync-objects", "type": NOTE})),
        refused
    );
    assert_eq!(engine.answer(&put), refused);
    erasing.store(false, Ordering::SeqCst);
    assert_eq!(engine.answer(&put), refused);
    assert_eq!(notes.held.lock().unwrap().len(), 1);
}

#[test]
fn a_type_that_belongs_to_objects_of_another_is_read_for_one_of_them() {
    let engine = engine(&Notes::with([("n1".to_owned(), note("one"))]));
    // It is not in the check: a phone reads it when it reads what it belongs to.
    let check = engine.answer(&json!({"cmd": "sync-check"}));
    assert!(check["types"].get(PAGE).is_none());

    let mut request = json!({"cmd": "sync-objects", "type": PAGE, "of": "n1", "after": 30});
    let mut ids = Vec::new();
    loop {
        let page = engine.answer(&request);
        assert_eq!(page["ok"], true, "{page}");
        assert!(page.to_string().len() < MAX_LINE);
        ids.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["id"].clone()),
        );
        let Some(next) = page["next"].as_u64() else {
            break;
        };
        request["after"] = json!(next);
        request["token"] = page["token"].clone();
    }
    assert_eq!(ids, (30..40).map(|n| format!("n1/{n}")).collect::<Vec<_>>());
    request["token"] = json!("another");
    assert_eq!(engine.answer(&request)["changed"], true);

    for (request, reason) in [
        (json!({"type": PAGE, "of": "n2"}), "no such note"),
        (json!({"type": PAGE}), "not listed"),
        (json!({"type": NOTE, "of": "n1"}), "not listed"),
        (json!({"type": PAGE, "of": 1}), "invalid sync request"),
        (json!({"type": PAGE, "of": ""}), "invalid sync request"),
    ] {
        let mut request = request;
        request["cmd"] = json!("sync-objects");
        assert_eq!(
            engine.answer(&request),
            json!({ "error": reason }),
            "{request}"
        );
    }
}
