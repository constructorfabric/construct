//! The dashboard and the Time tracker of the computer as objects of the phone sync: the numbers, the page they are on,
//! the periods of the Time tracker, the sessions behind them and their whole tasks.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use construct_agent::activity::rules::{SessionMinutes, minute_number};
use construct_agent::activity::tasks::Task;
use construct_agent::dashboard::Source;
use construct_agent::dashboard_numbers::Data as Activity;
use construct_agent::phone::dashboard_types::{
    DashboardNumbersV1, DashboardPageV1, NUMBERS_TYPE, PAGE_TYPE, PERIOD_TYPE, SESSIONS_TYPE,
    TASKS_TYPE, TrackerPeriodV1, TrackerSessionsV1, TrackerTasksV1,
};
use construct_agent::phone::sync::{ChatRead, Data, Engine, FactsRead, Reason, Zone};
use gts::GtsSchema;
use serde_json::{Value, json};

#[path = "common/typed.rs"]
mod typed;
use typed::wrong_with;

include!("common/classic.rs");

const TYPES: [&str; 5] = [
    NUMBERS_TYPE,
    PAGE_TYPE,
    PERIOD_TYPE,
    SESSIONS_TYPE,
    TASKS_TYPE,
];

/// The most bytes of a line of the channel.
const LINE: usize = 16 * 1024;

/// A computer that has a dashboard and nothing else.
struct Board(Mutex<Option<Vec<SessionMinutes>>>);

impl Data for Board {
    fn facts(&self) -> Result<FactsRead, Reason> {
        Ok(FactsRead::default())
    }
    fn chats(&self) -> Result<Vec<ChatRead>, Reason> {
        Ok(Vec::new())
    }
    fn document(&self) -> Result<Option<Value>, Reason> {
        Ok(Some(classic_activity()))
    }
    fn activity(&self, _: Source) -> Result<Activity, Reason> {
        let held = self.0.lock().unwrap().clone();
        let sessions = held.ok_or("the activity time could not be read")?;
        Ok(Activity {
            sessions,
            blocks: Arc::default(),
        })
    }
}

struct Rig {
    board: Arc<Board>,
    engine: Engine,
}

impl Rig {
    fn new(sessions: Vec<SessionMinutes>) -> Self {
        let board = Arc::new(Board(Mutex::new(Some(sessions))));
        let zone = Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".to_owned());
        let engine = Engine::new(board.clone(), Arc::new(zone));
        Self { board, engine }
    }

    fn change(&self, sessions: Option<Vec<SessionMinutes>>) {
        *self.board.0.lock().unwrap() = sessions;
    }

    fn token(&self) -> Value {
        let check = self.engine.answer(&json!({ "cmd": "sync-check" }));
        assert_eq!(check["types"][NUMBERS_TYPE], check["tokens"]["dashboard"]);
        // A phone reads the rest with the numbers, so the check tells the token once.
        assert!(TYPES[1..].iter().all(|id| check["types"].get(id).is_none()));
        check["types"][NUMBERS_TYPE].clone()
    }

    /// Every item of a request, page by page at one token, and the token.
    fn all(&self, mut request: Value) -> (Vec<Value>, Value) {
        let mut items = Vec::new();
        loop {
            let page = self.engine.answer(&request);
            assert_eq!(page["ok"], true, "{page}");
            assert!(page.to_string().len() < LINE);
            items.extend(page["items"].as_array().unwrap().iter().cloned());
            request["token"] = page["token"].clone();
            let Some(next) = page["next"].as_u64() else {
                return (items, page["token"].clone());
            };
            assert!(next > request["after"].as_u64().unwrap_or(0));
            request["after"] = json!(next);
        }
    }

    /// The objects of a type, each checked against the type, and their token.
    fn objects(&self, type_id: &str) -> (Vec<Value>, Value) {
        let schema = match type_id {
            NUMBERS_TYPE => DashboardNumbersV1::gts_schema_with_refs(),
            PAGE_TYPE => DashboardPageV1::gts_schema_with_refs(),
            PERIOD_TYPE => TrackerPeriodV1::gts_schema_with_refs(),
            SESSIONS_TYPE => TrackerSessionsV1::gts_schema_with_refs(),
            _ => TrackerTasksV1::gts_schema_with_refs(),
        };
        let (objects, token) = self.all(json!({ "cmd": "sync-objects", "type": type_id }));
        for object in &objects {
            assert_eq!(object["type"], type_id);
            assert_eq!(wrong_with(&schema, object), None, "{object}");
        }
        let mut ids: Vec<&str> = objects.iter().map(|o| o["id"].as_str().unwrap()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), objects.len(), "two objects have one id");
        (objects, token)
    }
}

fn session(name: &str, first: &str, minutes: i64, task: &str) -> SessionMinutes {
    let first = minute_number(first).unwrap();
    SessionMinutes {
        tasks: vec![Task {
            name: task.to_owned(),
            product: "A product".to_owned(),
            activity: "Roadmap planning".to_owned(),
            ..Default::default()
        }],
        tool: "claude".into(),
        session: name.into(),
        project: "/w/atlas".into(),
        ticket: String::new(),
        ticket_url: String::new(),
        unattended: false,
        area: String::new(),
        collection: String::new(),
        minutes: (first..first + minutes).collect(),
    }
}

/// Two days of two weeks; the first has more tasks than one item holds.
fn busy() -> Vec<SessionMinutes> {
    let mut sessions: Vec<SessionMinutes> = (0..200)
        .map(|n| {
            let task = format!("{n:03} {}", "n".repeat(100));
            session(&format!("s{n}"), "2026-11-02T08:00:00Z", 1 + n % 3, &task)
        })
        .collect();
    sessions.push(session("later", "2026-11-12T09:00:00Z", 5, "Write a plan"));
    sessions
}

/// What the objects say, as the items of the older command that say the same.
fn as_items(objects: &[Value], kind: &str) -> Vec<Value> {
    objects
        .iter()
        .map(|object| {
            let mut item = object["body"].clone();
            item["kind"] = json!(kind);
            item
        })
        .collect()
}

#[test]
fn the_types_of_the_dashboard_are_in_the_link_time_inventory() {
    let schemas = toolkit_gts::all_inventory_type_schemas().unwrap();
    for id in TYPES {
        let id = format!("gts://{id}");
        assert!(schemas.iter().any(|s| s["$id"] == id.as_str()), "{id}");
    }
}

#[test]
fn the_dashboard_is_objects_that_say_what_the_items_of_an_older_phone_say() {
    let rig = Rig::new(busy());
    let (items, token) = rig.all(json!({ "cmd": "sync-dashboard" }));
    assert_eq!(rig.token(), token);
    let mut said = 0;
    for (type_id, kind) in [
        (NUMBERS_TYPE, "numbers"),
        (PERIOD_TYPE, "tracker"),
        (SESSIONS_TYPE, "tracker-sessions"),
        (TASKS_TYPE, "tracker-tasks"),
    ] {
        let (objects, own) = rig.objects(type_id);
        assert_eq!(own, token);
        let of_kind: Vec<Value> = items
            .iter()
            .filter(|i| i["kind"] == kind)
            .cloned()
            .collect();
        assert!(!of_kind.is_empty(), "{kind}");
        assert_eq!(as_items(&objects, kind), of_kind);
        said += objects.len();
    }
    assert_eq!(said, items.len());

    let ids = |type_id| -> Vec<String> {
        let (objects, _) = rig.objects(type_id);
        objects
            .iter()
            .map(|o| o["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let periods = [
        "day/2026-11-12",
        "week/2026-11-09",
        "week/2026-11-02",
        "day/2026-11-02",
    ];
    assert_eq!(ids(PERIOD_TYPE), periods);
    assert_eq!(ids(SESSIONS_TYPE), periods);
    assert!(ids(TASKS_TYPE).contains(&"day/2026-11-02/1".to_owned()));
    assert!(ids(NUMBERS_TYPE).contains(&"total/week/2026-11-02".to_owned()));

    let answer = rig.engine.answer(&json!({ "cmd": "sync-document" }));
    let (page, own) = rig.objects(PAGE_TYPE);
    assert_eq!(own, token);
    let body = json!({ "document": answer["document"], "zone": "Europe/Berlin" });
    assert_eq!(
        page,
        [json!({ "type": PAGE_TYPE, "id": "dashboard", "body": body })]
    );
}

#[test]
fn the_types_count_nothing_twice_and_nothing_for_a_copy_that_is_out_of_date() {
    let rig = Rig::new(busy());
    let token = rig.token();
    assert_eq!(rig.engine.counted(), 0);
    for type_id in TYPES {
        rig.objects(type_id);
    }
    let counted = rig.engine.counted();
    rig.all(json!({ "cmd": "sync-dashboard" }));
    assert_eq!(rig.engine.counted(), counted);

    rig.change(Some(vec![session(
        "new",
        "2026-11-20T09:00:00Z",
        5,
        "Another",
    )]));
    for type_id in TYPES {
        let asked = json!({ "cmd": "sync-objects", "type": type_id, "token": token });
        assert_eq!(rig.engine.answer(&asked)["changed"], true, "{type_id}");
    }
    assert_eq!(rig.engine.counted(), counted);
}

/// A phone waits only so long for one answer: a page ends when its time is over, with what it has or with nothing, and
/// says where the next one starts.
#[test]
fn a_page_of_a_type_ends_when_its_time_is_over() {
    let rig = Rig::new(busy());
    let whole: Vec<Vec<Value>> = TYPES.iter().map(|id| rig.objects(id).0).collect();

    let slow = Rig::new(busy());
    let slow = Rig {
        engine: slow.engine.with_page_time(Duration::ZERO),
        board: slow.board,
    };
    for (type_id, whole) in TYPES.iter().zip(whole) {
        let asked = json!({ "cmd": "sync-objects", "type": type_id });
        let before = slow.engine.counted();
        let page = slow.engine.answer(&asked);
        assert_eq!(page["ok"], true, "{page}");
        assert!(slow.engine.counted() <= before + 1, "{type_id}");
        assert_eq!(slow.objects(type_id).0, whole);
    }
}

#[test]
fn a_computer_with_no_activity_has_a_page_and_no_numbers() {
    let rig = Rig::new(Vec::new());
    assert!(rig.token().is_string());
    assert_eq!(rig.objects(PAGE_TYPE).0.len(), 1);
    for type_id in [NUMBERS_TYPE, PERIOD_TYPE, SESSIONS_TYPE, TASKS_TYPE] {
        assert!(rig.objects(type_id).0.is_empty());
    }
}

#[test]
fn a_dashboard_that_cannot_be_read_now_has_no_token_and_no_objects() {
    let rig = Rig::new(Vec::new());
    rig.change(None);
    assert_eq!(rig.token(), Value::Null);
    for type_id in TYPES {
        let asked = json!({ "cmd": "sync-objects", "type": type_id });
        assert_eq!(
            rig.engine.answer(&asked),
            json!({ "error": "dashboard unavailable" })
        );
    }
    let put = json!({ "cmd": "sync-put", "type": PAGE_TYPE, "id": "dashboard", "body": {} });
    assert_eq!(rig.engine.answer(&put), json!({ "error": "read only" }));
}
