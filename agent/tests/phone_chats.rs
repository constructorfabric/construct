//! The chats a paired phone sends, over the sync commands of the channel: a real chat over real
//! files, the engine the phone talks to, and a test phone that is a list of JSON requests.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use connectors::Record;
use construct_agent::chat::from_phone::{PhoneTurn, Push};
use construct_agent::chat::{Chat, Deadlines, Link};
use construct_agent::erase::OwnStore;
use construct_agent::phone::chat_types::{
    CHAT_TYPE, ChatDeleteV1, ChatHeadV1, ChatLineV1, ChatTurnsV1, DELETE_TYPE, LINE_TYPE,
    TURNS_TYPE,
};
use construct_agent::phone::live::Live;
use construct_agent::phone::sync::{Data, Engine, Zone};
use construct_agent::settings::{Settings, Update};
use gts::GtsSchema;
use serde_json::{Value, json};

mod common;
#[path = "common/typed.rs"]
mod typed;

use common::scripted::{Turn, provider};
use typed::wrong_with;

const PHONE_CHAT: &str = "7b1f3c52-0d0e-4f3e-9a52-3e0c6f4a1b10";

const T1: &str = "2026-11-30T08:00:00Z";
const T2: &str = "2026-11-30T08:00:07Z";
const T3: &str = "2026-11-30T08:01:30Z";
const T4: &str = "2026-11-30T08:02:00Z";
/// The time of a delete: the phone's own, not the computer's.
const NOON: &str = "2026-12-03T12:00:00Z";

struct Rig {
    base: PathBuf,
    chat: Chat,
    engine: Engine,
    live: Arc<Live>,
    /// The bodies of the requests the computer's chat sent to its model.
    bodies: Arc<Mutex<Vec<String>>>,
    _rt: tokio::runtime::Runtime,
}

/// The computer's time, moved by `seconds` (a phone whose clock is behind has a negative one).
fn from_now(seconds: i64) -> String {
    (chrono::Utc::now() + chrono::TimeDelta::seconds(seconds))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl Rig {
    /// A computer whose model says "ok" to every message.
    fn new() -> Self {
        Self::with_model((0..16).map(|_| Turn::Text("ok")).collect())
    }

    /// A computer whose model gives `turns`, one for each request.
    fn with_model(turns: Vec<Turn>) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join(format!(
            "cb-phone-chats-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let settings = Settings::open(&base.join("config")).unwrap();
        let (addr, bodies) = provider(turns);
        settings
            .apply(
                Update::parse(
                    &json!({ "model": { "base_url": format!("http://{addr}/v1"), "model": "m",
                        "api_key": "k" } })
                    .to_string(),
                )
                .unwrap(),
            )
            .unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let chat = Chat::new(settings, &data, rt.handle().clone(), Deadlines::default()).unwrap();
        let live = Arc::new(Live {
            chat: chat.clone(),
            link: Link::default(),
            dashboard: None,
            numbers: None,
            suggest: None,
        });
        let engine = Engine::new(
            Arc::clone(&live) as Arc<dyn Data>,
            Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".into())),
        );
        Self {
            base,
            chat,
            engine,
            live,
            bodies,
            _rt: rt,
        }
    }

    /// The engine of the phone while `erasing` says an erasure runs, and `erasures` counts the
    /// erasures begun.
    fn engine_erasing(
        &self,
        erasing: Arc<dyn Fn() -> bool + Send + Sync>,
        erasures: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> Engine {
        Engine::new(
            Arc::clone(&self.live) as Arc<dyn Data>,
            Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".into())),
        )
        .with_erasing(erasing, erasures)
    }

    /// The person types `message` in the computer's chat `conversation` (a new one for ""); the
    /// conversation's id.
    fn type_on_the_computer(&self, conversation: &str, message: &str) -> String {
        let lines = Mutex::new(Vec::<Value>::new());
        self.chat.send(
            &json!({ "conversation": conversation, "message": message }).to_string(),
            &mut |l| {
                lines.lock().unwrap().push(serde_json::from_str(l).unwrap());
                true
            },
        );
        let lines = lines.into_inner().unwrap();
        assert!(lines.iter().any(|l| l["event"] == "done"), "{lines:?}");
        lines.iter().find(|l| l["event"] == "start").unwrap()["conversation"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The time of the last item the phone would have if it copied `id` now.
    fn last_time(&self, id: &str) -> String {
        self.items(id).last().unwrap()["time"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn ask(&self, request: &Value) -> Value {
        self.engine.answer(request)
    }

    /// What the phone sends for one conversation.
    fn push(&self, id: &str, seen: Option<&str>, turns: &[(&str, &str, &str)]) -> Value {
        self.ask(&request(id, seen, turns))
    }

    /// The chats of `sync-chats`, by id.
    fn listed(&self) -> Vec<Value> {
        let page = self.ask(&json!({ "cmd": "sync-chats" }));
        assert_eq!(page["ok"], true, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// The items of one chat of `sync-chat`.
    fn items(&self, id: &str) -> Vec<Value> {
        let page = self.ask(&json!({ "cmd": "sync-chat", "id": id }));
        assert_eq!(page["ok"], true, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// The records of a conversation as the desktop's `chat-get` gives them.
    fn get(&self, id: &str) -> Vec<Value> {
        self.chat
            .get(id)
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The ids of `chat-list`, the newest first.
    fn list(&self) -> Vec<String> {
        let list: Value = serde_json::from_str(&self.chat.list()).unwrap();
        list["conversations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["conversation"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The stored records of a conversation.
    fn stored(&self, id: &str) -> Vec<Record> {
        self.live
            .chat
            .conversations()
            .unwrap()
            .into_iter()
            .find(|(c, _)| c == id)
            .map(|(_, records)| records)
            .unwrap_or_default()
    }
}

/// The request of a push.
fn request(id: &str, seen: Option<&str>, turns: &[(&str, &str, &str)]) -> Value {
    let turns: Vec<Value> = turns
        .iter()
        .map(|(role, time, text)| json!({ "role": role, "time": time, "text": text }))
        .collect();
    let mut request = json!({ "cmd": "sync-push-chat", "id": id, "turns": turns });
    if let Some(seen) = seen {
        request["seen"] = json!(seen);
    }
    request
}

impl Rig {
    /// How many files under the agent's data directory hold `needle`: a name of a file, or a text
    /// in one.
    fn files_with(&self, needle: &str) -> usize {
        common::files_with(&self.base.join("data"), needle).len()
    }

    /// The `sync-chats` item of `id`.
    fn listed_chat(&self, id: &str) -> Value {
        self.listed()
            .into_iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("{id} is not in sync-chats"))
    }

    /// What the phone sends when it deleted `id` at `time`.
    fn delete_from_the_phone(&self, id: &str, time: &str) -> Value {
        self.ask(&json!({ "cmd": "sync-delete-chat", "id": id, "time": time }))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// The turns of a conversation as `chat-get` shows them: role, time and text, nothing hidden.
fn shown(records: &[Value]) -> Vec<(String, String, String)> {
    records
        .iter()
        .filter(|r| r["kind"] == "turn")
        .map(|r| {
            (
                r["role"].as_str().unwrap().to_owned(),
                r["time"].as_str().unwrap().to_owned(),
                r["text"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn triple(role: &str, time: &str, text: &str) -> (String, String, String) {
    (role.into(), time.into(), text.into())
}

const FIRST: [(&str, &str, &str); 3] = [
    ("user", T1, "Where did I put the blue folder?"),
    ("assistant", T2, "On the shelf above the desk."),
    ("user", T3, "Thanks, found it."),
];

#[test]
fn a_chat_the_phone_started_is_in_the_list_and_in_the_chat_with_the_phones_id_and_times() {
    let rig = Rig::new();
    let answer = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        answer,
        json!({ "ok": true, "format": 8, "id": PHONE_CHAT, "forked": false, "added": 3 })
    );
    // `chat-list` and `chat-get` of the desktop.
    assert_eq!(rig.list(), [PHONE_CHAT]);
    let list: Value = serde_json::from_str(&rig.chat.list()).unwrap();
    assert_eq!(
        list["conversations"][0]["title"],
        "Where did I put the blue folder?"
    );
    assert_eq!(list["conversations"][0]["time"], T3);
    assert_eq!(
        shown(&rig.get(PHONE_CHAT)),
        [
            triple("user", T1, "Where did I put the blue folder?"),
            triple("assistant", T2, "On the shelf above the desk."),
            triple("user", T3, "Thanks, found it."),
        ]
    );
    // What says where it started is a hidden call: the window does not show it, and a person's
    // text is not changed.
    let hidden: Vec<_> = rig
        .get(PHONE_CHAT)
        .into_iter()
        .filter(|r| r["kind"] != "turn")
        .collect();
    assert!(hidden.iter().all(|r| r["hidden"] == true), "{hidden:?}");
    // `sync-chats` says where it was started; the items of the chat are the turns, with the
    // phone's times.
    let chats = rig.listed();
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0]["id"], PHONE_CHAT);
    assert_eq!(chats[0]["origin"], "phone");
    assert_eq!(chats[0]["started"], T1);
    assert_eq!(chats[0]["count"], 3);
    let items = rig.items(PHONE_CHAT);
    assert_eq!(items.len(), 3);
    assert_eq!(
        items[1],
        json!({ "kind": "message", "role": "assistant", "time": T2,
            "text": "On the shelf above the desk." })
    );
}

#[test]
fn the_same_turns_sent_twice_add_nothing() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let before = rig.stored(PHONE_CHAT);
    let again = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        again,
        json!({ "ok": true, "format": 8, "id": PHONE_CHAT, "forked": false, "added": 0 })
    );
    assert_eq!(rig.stored(PHONE_CHAT), before);
    assert_eq!(rig.list(), [PHONE_CHAT]);
    // Sent in two parts, the second from the last turn of the first, and then sent again.
    let rig = Rig::new();
    let (head, tail) = FIRST.split_at(2);
    assert_eq!(rig.push(PHONE_CHAT, None, head)["added"], 2);
    assert_eq!(rig.push(PHONE_CHAT, Some(T2), tail)["added"], 1);
    assert_eq!(rig.push(PHONE_CHAT, None, &FIRST)["added"], 0);
    assert_eq!(rig.push(PHONE_CHAT, Some(T2), tail)["added"], 0);
    assert_eq!(shown(&rig.get(PHONE_CHAT)).len(), 3);
    // A resend whose turns are only some of the stored ones adds nothing either.
    assert_eq!(rig.push(PHONE_CHAT, None, &FIRST[..2])["added"], 0);
}

#[test]
fn a_phone_that_has_seen_the_computers_turns_goes_on_in_the_same_chat() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST[..2]);
    let id = rig.type_on_the_computer(PHONE_CHAT, "Which shelf was that?");
    assert_eq!(id, PHONE_CHAT);
    // The phone copies the chat, and writes after the computer's answer.
    let seen = rig.last_time(PHONE_CHAT);
    // The phone's clock is behind the computer's: its turn is still the last of the chat.
    let slow = from_now(-300);
    let answer = rig.push(
        PHONE_CHAT,
        Some(&seen),
        &[("user", &slow, "The second one.")],
    );
    assert_eq!(answer["forked"], false);
    assert_eq!(answer["id"], PHONE_CHAT);
    assert_eq!(answer["added"], 1);
    let texts: Vec<String> = shown(&rig.get(PHONE_CHAT))
        .into_iter()
        .map(|t| t.2)
        .collect();
    assert_eq!(
        texts,
        [
            "Where did I put the blue folder?",
            "On the shelf above the desk.",
            "Which shelf was that?",
            "ok",
            "The second one.",
        ]
    );
    assert_eq!(rig.list(), [PHONE_CHAT]);
}

#[test]
fn a_chat_of_the_phone_the_computer_went_on_in_gives_the_phone_the_new_lines() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST[..2]);
    let before = rig.ask(&json!({ "cmd": "sync-check" }))["tokens"]["chats"].clone();

    rig.type_on_the_computer(PHONE_CHAT, "Which shelf was that?");

    // The chat is still the phone's by origin, and counts the computer's lines too: the phone holds
    // two and reads from there.
    let listed = rig.listed_chat(PHONE_CHAT);
    assert_eq!(listed["origin"], "phone");
    assert_eq!(listed["count"], 4);
    let after = rig.ask(&json!({ "cmd": "sync-chat", "id": PHONE_CHAT, "after": 2 }));
    assert_eq!(after["ok"], true, "{after}");
    let items = after["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["role"], "user");
    assert_eq!(items[0]["text"], "Which shelf was that?");
    assert_eq!(items[1]["role"], "assistant");
    assert_eq!(items[1]["text"], "ok");
    // The phone finds the place its next turn follows by the time of the last line it was given.
    assert_eq!(items[1]["time"], rig.last_time(PHONE_CHAT));
    // The change is told: the token of the chats moved, so a phone that is open copies them again.
    let now = rig.ask(&json!({ "cmd": "sync-check" }))["tokens"]["chats"].clone();
    assert_ne!(before, now);
}

#[test]
fn both_sides_adding_turns_makes_a_fork_and_the_computers_chat_is_unchanged() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    // The phone copies the chat as it is.
    let seen = rig.last_time(&id);
    let copied = rig.items(&id);
    assert_eq!(copied.len(), 2);
    // The computer goes on in the chat; the phone has not seen that.
    rig.type_on_the_computer(&id, "Move the demo to Tuesday.");
    let before = rig.stored(&id);
    let before_shown = rig.get(&id);

    // The phone, meanwhile, wrote two turns of its own after what it had copied.
    let (first, second, third) = (from_now(-1800), from_now(-1790), from_now(-1700));
    let phone_turns = [
        ("user", first.as_str(), "Is the review in room four?"),
        ("assistant", second.as_str(), "Room four, yes."),
    ];
    let answer = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["forked"], true);
    assert_eq!(answer["added"], 2);
    let fork = answer["id"].as_str().unwrap().to_owned();
    assert_ne!(fork, id);
    // The computer's chat is as it was, record for record and as the window shows it.
    assert_eq!(rig.stored(&id), before);
    assert_eq!(rig.get(&id), before_shown);
    // The fork: the earlier part (what the phone had copied), then the phone's turns with their
    // times; none of what the computer added.
    let forked = shown(&rig.get(&fork));
    let earlier: Vec<_> = shown(&rig.get(&id)).into_iter().take(2).collect();
    assert_eq!(forked[..2], earlier[..]);
    assert_eq!(
        forked[2..],
        [
            triple("user", &first, "Is the review in room four?"),
            triple("assistant", &second, "Room four, yes."),
        ]
    );
    assert_eq!(rig.list().len(), 2);
    // `sync-chats` says which one was continued on the phone.
    let chats = rig.listed();
    let origin_of = |chat: &str| {
        chats
            .iter()
            .find(|c| c["id"] == chat)
            .map(|c| c["origin"].clone())
            .unwrap()
    };
    assert_eq!(origin_of(&id), "computer");
    assert_eq!(origin_of(&fork), "continued");

    // Sent again, the same push gives the same fork and adds nothing.
    let again = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(again["forked"], true);
    assert_eq!(again["id"], fork.as_str());
    assert_eq!(again["added"], 0);
    assert_eq!(rig.list().len(), 2);
    assert_eq!(rig.stored(&id), before);
    // The phone goes on in the fork, whose id it now has: no second fork.
    let more = rig.push(&fork, Some(&second), &[("user", &third, "Thanks.")]);
    assert_eq!(more["forked"], false);
    assert_eq!(more["id"], fork.as_str());
    assert_eq!(shown(&rig.get(&fork)).len(), 5);
}

#[test]
fn a_fork_holds_nothing_hidden_but_where_it_started() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let seen = rig.last_time(&id);
    rig.type_on_the_computer(&id, "Anything else?");
    let answer = rig.push(
        &id,
        Some(&seen),
        &[("user", &from_now(-60), "And the day after?")],
    );
    assert_eq!(answer["forked"], true);
    let fork = answer["id"].as_str().unwrap();
    // The facts of the moment and the markers of a harness's session are not carried over: they
    // are the computer's, and the fork has not been through them.
    let others: Vec<_> = rig
        .get(fork)
        .into_iter()
        .filter(|r| r["kind"] == "toolcall")
        .collect();
    assert_eq!(others.len(), 1, "{others:?}");
    assert_eq!(others[0]["name"], "chat_origin");
    assert_eq!(others[0]["hidden"], true);
}

#[test]
fn a_push_that_is_not_what_the_channel_takes_is_refused_and_stores_nothing() {
    let rig = Rig::new();
    let good = json!({ "role": "user", "time": T1, "text": "hello" });
    let cases = [
        // No turns, a turn with no text, a role that is none, a time that is not UTC.
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": [] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "user", "time": T1, "text": "" }] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "tool", "time": T1, "text": "x" }] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "user", "time": "2026-11-30T09:00:00+01:00", "text": "x" }] }),
        // Something the format does not have.
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": [good], "after": 1 }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "user", "time": T1, "text": "x", "author": "me" }] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": [good], "seen": "later" }),
        json!({ "cmd": "sync-push-chat", "turns": [good] }),
    ];
    for case in cases {
        let answer = rig.ask(&case);
        assert_eq!(answer, json!({ "error": "invalid sync request" }), "{case}");
    }
    // An id that is not a conversation id, in any other form than the lower case one, is the
    // chat's to refuse.
    for id in [
        "not-an-id".to_owned(),
        PHONE_CHAT.to_uppercase(),
        String::new(),
    ] {
        let answer = rig.ask(&json!({ "cmd": "sync-push-chat", "id": id, "turns": [good] }));
        assert_eq!(answer, json!({ "error": "invalid chat" }), "{id}");
    }
    let too_many: Vec<Value> = (0..201)
        .map(|n| json!({ "role": "user", "time": T1, "text": format!("turn {n}") }))
        .collect();
    let answer = rig.ask(&json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": too_many }));
    assert_eq!(answer, json!({ "error": "invalid sync request" }));
    // The same turn twice in one push: the store would keep one of them, and a resend could then
    // never be told from a push of more turns.
    let answer = rig.ask(&json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
        "turns": [good, good] }));
    assert_eq!(answer, json!({ "error": "invalid sync request" }));
    assert!(rig.list().is_empty());
    assert!(rig.listed().is_empty());
}

#[test]
fn two_turns_of_the_same_text_at_different_times_are_two_turns_and_a_resend_of_both_adds_none() {
    let rig = Rig::new();
    // Two turns of the same text a moment apart are two turns; the same one twice is one.
    let twice = [
        ("user", T1, "ok"),
        ("assistant", T2, "Noted."),
        ("user", T3, "ok"),
    ];
    assert_eq!(rig.push(PHONE_CHAT, None, &twice)["added"], 3);
    assert_eq!(rig.push(PHONE_CHAT, None, &twice)["added"], 0);
    assert_eq!(shown(&rig.get(PHONE_CHAT)).len(), 3);
}

#[test]
fn the_order_of_a_chat_is_the_order_the_turns_arrived_whatever_the_phones_clock() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let seen = rig.last_time(&id);
    // A phone whose clock is three hours behind, then one that is a day short of too far ahead:
    // each turn is stored after the ones before it, with the time the phone gave it.
    let behind = from_now(-3 * 3600);
    let ahead = from_now(23 * 3600);
    let first = rig.push(
        &id,
        Some(&seen),
        &[("user", &behind, "From the slow phone.")],
    );
    assert_eq!(
        (&first["forked"], &first["added"]),
        (&json!(false), &json!(1))
    );
    let second = rig.push(
        &id,
        Some(&behind),
        &[("assistant", &ahead, "From the fast phone.")],
    );
    assert_eq!(
        (&second["forked"], &second["added"]),
        (&json!(false), &json!(1))
    );
    rig.type_on_the_computer(&id, "Back on the computer.");
    let shown = shown(&rig.get(&id));
    let texts: Vec<&str> = shown.iter().map(|t| t.2.as_str()).collect();
    assert_eq!(
        texts,
        [
            "What is the plan for Monday?",
            "ok",
            "From the slow phone.",
            "From the fast phone.",
            "Back on the computer.",
            "ok",
        ]
    );
    assert_eq!(shown[2].1, behind);
    assert_eq!(shown[3].1, ahead);
    // What a time a day ahead does: the computer's later turn of the chat is stored after it, so
    // that turn is a day ahead too.
    let time = |text: &str| {
        let at = shown.iter().find(|t| t.2 == text).unwrap();
        chrono::DateTime::parse_from_rfc3339(&at.1).unwrap()
    };
    assert!(time("Back on the computer.") > time("From the fast phone."));
}

#[test]
fn a_turn_too_long_for_a_line_goes_in_parts_that_are_stored_in_order_and_resent_for_nothing() {
    let rig = Rig::new();
    // The phone split one answer into three turns of one role, a millisecond apart, and sent the
    // first two in one push and the last in the next, with the `seen` of the first.
    let parts = [
        (
            "assistant",
            "2026-11-30T09:00:00.000Z",
            "The long answer, part one.",
        ),
        ("assistant", "2026-11-30T09:00:00.001Z", "Part two."),
        ("assistant", "2026-11-30T09:00:00.002Z", "Part three."),
    ];
    assert_eq!(rig.push(PHONE_CHAT, None, &parts[..2])["added"], 2);
    assert_eq!(
        rig.push(PHONE_CHAT, Some(parts[1].1), &parts[2..])["added"],
        1
    );
    // The same pushes again add nothing and fork nothing.
    for answer in [
        rig.push(PHONE_CHAT, None, &parts[..2]),
        rig.push(PHONE_CHAT, Some(parts[1].1), &parts[2..]),
    ] {
        assert_eq!(
            (&answer["added"], &answer["forked"]),
            (&json!(0), &json!(false))
        );
    }
    let expected: Vec<_> = parts.iter().map(|(r, t, x)| triple(r, t, x)).collect();
    assert_eq!(shown(&rig.get(PHONE_CHAT)), expected);
}

#[test]
fn a_turn_of_a_clock_far_ahead_of_the_computers_is_refused_and_stores_nothing() {
    let rig = Rig::new();
    for far in [from_now(2 * 86_400), "2999-01-01T00:00:00Z".to_owned()] {
        let answer = rig.push(PHONE_CHAT, None, &[("user", &far, "From another year.")]);
        assert_eq!(answer, json!({ "error": "time too far ahead" }), "{far}");
    }
    assert!(rig.list().is_empty());
    // A phone that is years behind is not refused: only what would carry the chat's times away is.
    let answer = rig.push(
        PHONE_CHAT,
        None,
        &[("user", "2001-01-01T00:00:00Z", "From the past.")],
    );
    assert_eq!(answer["added"], 1, "{answer}");
}

#[test]
fn a_resend_that_overlaps_the_stored_turns_adds_only_the_new_ones() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST[..2]);
    // The same run again, from the start, with one more turn.
    let more = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        (&more["forked"], &more["added"]),
        (&json!(false), &json!(1))
    );
    // A run that starts right after `seen` and holds some turns that are stored already.
    let tail = [FIRST[1], FIRST[2], ("assistant", T4, "You are welcome.")];
    let more = rig.push(PHONE_CHAT, Some(T1), &tail);
    assert_eq!(
        (&more["forked"], &more["added"]),
        (&json!(false), &json!(1))
    );
    assert_eq!(shown(&rig.get(PHONE_CHAT)).len(), 4);
    // A run that does not start at `seen` is not read as one that goes on: the chat holds records
    // the run does not start with, so both sides wrote.
    let lost = rig.push(PHONE_CHAT, None, &tail);
    assert_eq!(lost["forked"], true, "{lost}");
    assert_ne!(lost["id"], PHONE_CHAT);
    assert_eq!(shown(&rig.get(PHONE_CHAT)).len(), 4);
}

#[test]
fn a_seen_the_chat_has_no_item_for_is_refused_and_the_chat_sent_again_from_its_start_is_stored() {
    let rig = Rig::new();
    let unknown = json!({ "error": "unknown seen" });
    // The chat is not there at all (deleted on the computer, say).
    assert_eq!(rig.push(PHONE_CHAT, Some(T2), &FIRST[2..]), unknown);
    assert!(rig.list().is_empty());
    // It is there, but holds no item of that time.
    rig.push(PHONE_CHAT, None, &FIRST[..2]);
    let before = rig.stored(PHONE_CHAT);
    assert_eq!(rig.push(PHONE_CHAT, Some(T4), &FIRST[2..]), unknown);
    assert_eq!(rig.stored(PHONE_CHAT), before);
    // The phone sends the chat from its start, with no `seen`: what is stored is not stored twice.
    let again = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        (&again["forked"], &again["added"]),
        (&json!(false), &json!(1))
    );
    // After "Delete everything" the chat is not there at all, and the whole chat goes in again,
    // as the phone's. (A chat deleted on its own is kept with a mark and takes nothing more.)
    rig.chat.erase().unwrap();
    assert_eq!(
        rig.push(PHONE_CHAT, Some(T3), &[("user", T4, "Again.")]),
        unknown
    );
    let whole = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        (&whole["forked"], &whole["added"]),
        (&json!(false), &json!(3))
    );
    assert_eq!(rig.listed()[0]["origin"], "phone");
}

#[test]
fn two_turns_of_one_time_do_not_make_the_next_push_a_fork() {
    let rig = Rig::new();
    // The phone's last item has the time of the one before it.
    let quick = [("user", T1, "Hello"), ("assistant", T1, "Hi there.")];
    assert_eq!(rig.push(PHONE_CHAT, None, &quick)["added"], 2);
    let next = rig.push(PHONE_CHAT, Some(T1), &[("user", T2, "How are you?")]);
    assert_eq!(
        (&next["forked"], &next["added"]),
        (&json!(false), &json!(1))
    );
    assert_eq!(rig.list(), [PHONE_CHAT]);
}

#[test]
fn a_fork_keeps_the_calls_of_the_tools_in_the_earlier_part_with_their_results() {
    // The model asks for a tool the chat has not got: the call and its result are in the chat.
    let rig = Rig::with_model(vec![
        Turn::Calls(vec![("lookup", json!({ "q": "the plan" }))]),
        Turn::Text("Found it."),
        Turn::Text("ok"),
    ]);
    let id = rig.type_on_the_computer("", "Look up the plan.");
    let seen = rig.last_time(&id);
    rig.type_on_the_computer(&id, "Thanks.");
    let before = rig.stored(&id);
    let answer = rig.push(
        &id,
        Some(&seen),
        &[("user", &from_now(-60), "And the date?")],
    );
    assert_eq!(answer["forked"], true, "{answer}");
    let fork = answer["id"].as_str().unwrap();
    let stored = rig.stored(fork);
    let call = stored
        .iter()
        .find_map(|r| match r {
            Record::ToolCall(c) if c.name == "lookup" => Some(c),
            _ => None,
        })
        .unwrap();
    assert_eq!(call.session, fork);
    assert!(
        stored.iter().any(
            |r| matches!(r, Record::ToolResult(t) if t.call_id == call.call_id && t.session == fork)
        ),
        "{stored:?}"
    );
    // Of the hidden calls only the origin is there, with its result: the facts of the moment are
    // the computer's. Every result in the fork belongs to a call that is.
    let calls: Vec<&str> = stored
        .iter()
        .filter_map(|r| match r {
            Record::ToolCall(c) => Some(c.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls.contains(&"lookup") && calls.contains(&"chat_origin"));
    for result in stored.iter().filter_map(|r| match r {
        Record::ToolResult(t) => Some(t),
        _ => None,
    }) {
        assert!(
            stored
                .iter()
                .any(|r| matches!(r, Record::ToolCall(c) if c.call_id == result.call_id)),
            "{result:?}"
        );
    }
    // The computer's chat did not change.
    assert_eq!(rig.stored(&id), before);
}

#[test]
fn the_model_is_never_told_where_a_chat_was_started() {
    let rig = Rig::new();
    // A chat the phone started, one that was continued on the phone, and the computer typing in each.
    rig.push(PHONE_CHAT, None, &FIRST[..2]);
    rig.type_on_the_computer(PHONE_CHAT, "Which shelf was that?");
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let seen = rig.last_time(&id);
    rig.type_on_the_computer(&id, "Anything else?");
    let fork = rig.push(
        &id,
        Some(&seen),
        &[("user", &from_now(-60), "And the day after?")],
    );
    let fork = fork["id"].as_str().unwrap().to_owned();
    rig.type_on_the_computer(&fork, "And the day after that?");
    // The origin is in the records, so the check below means something.
    for chat in [PHONE_CHAT, fork.as_str()] {
        assert!(
            rig.stored(chat)
                .iter()
                .any(|r| matches!(r, Record::ToolCall(c) if c.name == "chat_origin")),
            "{chat}"
        );
    }
    let bodies = rig.bodies.lock().unwrap().clone();
    assert!(bodies.len() >= 4, "{}", bodies.len());
    assert!(
        bodies
            .iter()
            .any(|b| b.contains("On the shelf above the desk.")),
        "the phone's turn is part of what the model sees"
    );
    for body in bodies {
        assert!(!body.contains("chat_origin"), "{body}");
    }
}

#[test]
fn nothing_is_stored_while_everything_is_being_erased() {
    let rig = Rig::new();
    let push = request(PHONE_CHAT, None, &FIRST);
    // An erasure that runs as the command starts.
    let erasing = rig.engine_erasing(Arc::new(|| true), Arc::new(|| 0));
    assert_eq!(erasing.answer(&push), json!({ "error": "erasing" }));
    assert!(rig.list().is_empty());
    // An erasure that begins after the command did, and may be over by the time the records are
    // held: the count of erasures is read as the command starts and again at the write, and the
    // check that may wait for the host is asked once.
    let host_reads = Arc::new(AtomicU32::new(0));
    let count_reads = Arc::new(AtomicU64::new(0));
    let (to_host, to_count) = (Arc::clone(&host_reads), Arc::clone(&count_reads));
    let late = rig.engine_erasing(
        Arc::new(move || {
            to_host.fetch_add(1, Ordering::SeqCst);
            false
        }),
        // The first reading is the count as the command starts, the next one is the write's.
        Arc::new(move || to_count.fetch_add(1, Ordering::SeqCst)),
    );
    assert_eq!(late.answer(&push), json!({ "error": "erasing" }));
    assert_eq!(host_reads.load(Ordering::SeqCst), 1);
    assert_eq!(count_reads.load(Ordering::SeqCst), 2);
    assert!(rig.list().is_empty());
    assert!(rig.stored(PHONE_CHAT).is_empty());
    // The chat itself refuses too, for any caller.
    let turns = FIRST
        .iter()
        .map(|(role, time, text)| PhoneTurn {
            role: if *role == "user" {
                connectors::Role::User
            } else {
                connectors::Role::Assistant
            },
            time: (*time).into(),
            text: (*text).into(),
        })
        .collect();
    let direct = Push {
        id: PHONE_CHAT.into(),
        seen: None,
        turns,
    };
    assert_eq!(rig.chat.take_from_phone(&direct, &|| true), Err("erasing"));
    assert!(rig.stored(PHONE_CHAT).is_empty());
    // When it is over the same push is taken.
    assert_eq!(
        rig.chat.take_from_phone(&direct, &|| false).unwrap().added,
        3
    );
}

const OTHER_CHAT: &str = "0b9c1f0e-1111-4222-8333-444455556666";

#[test]
fn a_chat_deleted_on_the_computer_is_gone_from_the_list_and_given_to_the_phone_as_deleted() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let kept = rig.type_on_the_computer("", "Where is the review?");
    assert_eq!(rig.chat.delete(&id), r#"{"deleted":1}"#);

    // `chat-list` and `chat-get` of the desktop no longer have it.
    assert_eq!(rig.list(), [kept.as_str()]);
    assert_eq!(rig.get(&id), [json!({ "error": "unknown conversation" })]);
    // `sync-chats` still has it, marked deleted, with no title and no items.
    let gone = rig.listed_chat(&id);
    assert_eq!(gone["deleted"], true);
    assert_eq!(gone["title"], "");
    assert_eq!(gone["count"], 0);
    let deleted_at = gone["deleted_at"].as_str().unwrap();
    assert!(deleted_at.ends_with('Z'), "{deleted_at}");
    assert!(rig.items(&id).is_empty());
    // A chat that is not deleted says nothing of it, as before.
    let live = rig.listed_chat(&kept);
    assert!(live.get("deleted").is_none() && live.get("deleted_at").is_none());
    assert_eq!(live["count"], 2);
    // No text of it stays, only its mark, and the delete is no item of any chat.
    let stored = rig.stored(&id);
    assert!(stored.iter().all(|r| !matches!(r, Record::Turn(_))));
    assert_eq!(rig.files_with("What is the plan for Monday?"), 0);
    assert_eq!(
        chat_core::handoff::deleted_at(&stored).as_deref(),
        Some(deleted_at)
    );
    assert!(rig.items(&kept).iter().all(|i| i["kind"] != "tool"));
}

#[test]
fn a_chat_deleted_on_the_phone_does_the_same_and_the_first_time_stays() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let computers = rig.type_on_the_computer("", "Where is the review?");
    assert_eq!(rig.list().len(), 2);

    let answer = rig.delete_from_the_phone(PHONE_CHAT, NOON);
    assert_eq!(
        answer,
        json!({ "ok": true, "format": 8, "id": PHONE_CHAT, "deleted": true })
    );
    assert_eq!(rig.list(), [computers.as_str()]);
    assert_eq!(
        rig.get(PHONE_CHAT),
        [json!({ "error": "unknown conversation" })]
    );
    let gone = rig.listed_chat(PHONE_CHAT);
    assert_eq!(gone["deleted"], true);
    assert_eq!(gone["deleted_at"], NOON);
    assert_eq!(gone["count"], 0);
    assert_eq!(gone["origin"], "phone");
    // The turns the phone had pushed are gone; the origin stays.
    assert!(
        rig.stored(PHONE_CHAT)
            .iter()
            .all(|r| !matches!(r, Record::Turn(_)))
    );
    assert_eq!(rig.files_with("the blue folder"), 0);
    // The delete of a chat of the computer works the same way.
    assert_eq!(
        rig.delete_from_the_phone(&computers, "2026-12-03T12:30:00Z")["ok"],
        true
    );
    assert!(rig.list().is_empty());
    // Sent again with another time, it changes nothing: the first time stays.
    let before = rig.stored(PHONE_CHAT);
    assert_eq!(
        rig.delete_from_the_phone(PHONE_CHAT, "2026-12-09T09:00:00Z")["ok"],
        true
    );
    assert_eq!(rig.listed_chat(PHONE_CHAT)["deleted_at"], NOON);
    assert_eq!(rig.stored(PHONE_CHAT), before);
}

#[test]
fn a_delete_changes_the_token_of_the_chats_so_the_phone_copies_them_again() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let check = |rig: &Rig| rig.ask(&json!({ "cmd": "sync-check" }))["tokens"]["chats"].clone();
    let before = check(&rig);
    let page = rig.ask(&json!({ "cmd": "sync-chats" }));
    rig.delete_from_the_phone(PHONE_CHAT, NOON);
    assert_ne!(check(&rig), before);
    // A page that was asked for with the old token is told that the part changed.
    let again = rig.ask(&json!({ "cmd": "sync-chats", "token": page["token"] }));
    assert_eq!(again["changed"], true, "{again}");
}

#[test]
fn turns_sent_again_for_a_deleted_chat_do_not_bring_it_back() {
    for deleted_on_the_phone in [false, true] {
        let rig = Rig::new();
        rig.push(PHONE_CHAT, None, &FIRST);
        if deleted_on_the_phone {
            rig.delete_from_the_phone(PHONE_CHAT, NOON);
        } else {
            assert_eq!(rig.chat.delete(PHONE_CHAT), r#"{"deleted":1}"#);
        }
        let before = rig.stored(PHONE_CHAT);
        let marked = rig.listed_chat(PHONE_CHAT);

        // The same push, a push that goes on after what the phone had, and one that starts from
        // nothing: none stores a turn, and each says the chat was deleted.
        let more = [("user", "2026-12-03T13:00:00Z", "One more thing.")];
        for (seen, turns) in [(None, &FIRST[..]), (Some(T3), &more[..]), (None, &more[..])] {
            let answer = rig.push(PHONE_CHAT, seen, turns);
            assert_eq!(
                answer,
                json!({ "ok": true, "format": 8, "id": PHONE_CHAT, "forked": false,
                    "added": 0, "deleted": true }),
                "{deleted_on_the_phone}"
            );
        }
        assert_eq!(rig.stored(PHONE_CHAT), before);
        assert!(rig.list().is_empty());
        assert_eq!(rig.listed().len(), 1);
        assert_eq!(rig.listed_chat(PHONE_CHAT), marked);
        assert!(rig.items(PHONE_CHAT).is_empty());
    }
}

#[test]
fn a_push_whose_chat_or_fork_was_deleted_makes_no_fork() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let seen = rig.last_time(&id);
    rig.type_on_the_computer(&id, "Move the demo to Tuesday.");
    let phone_turns = [(
        "user",
        "2026-12-03T12:15:00Z",
        "Is the review in room four?",
    )];
    let fork = rig.push(&id, Some(&seen), &phone_turns)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(fork, id);

    // The fork is deleted on the computer, and the same push is sent again: it is not made again.
    assert_eq!(rig.chat.delete(&fork), r#"{"deleted":1}"#);
    let again = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(again["forked"], true);
    assert_eq!(again["id"], fork.as_str());
    assert_eq!(again["added"], 0);
    assert_eq!(again["deleted"], true);
    assert_eq!(rig.list(), [id.as_str()]);

    // The chat itself is deleted: the push for it makes no fork, and no new chat comes of it.
    assert_eq!(rig.chat.delete(&id), r#"{"deleted":1}"#);
    let after = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(after["id"], id.as_str());
    assert_eq!(after["forked"], false);
    assert_eq!(after["added"], 0);
    assert_eq!(after["deleted"], true);
    assert!(rig.list().is_empty());
    assert_eq!(rig.listed().len(), 2);
    assert!(rig.listed().iter().all(|c| c["deleted"] == true));
}

#[test]
fn a_chat_the_computer_does_not_have_is_marked_so_what_the_phone_sends_of_it_is_refused() {
    let rig = Rig::new();
    assert_eq!(rig.delete_from_the_phone(OTHER_CHAT, NOON)["ok"], true);
    assert!(rig.list().is_empty());
    let chat = rig.listed_chat(OTHER_CHAT);
    assert_eq!(chat["deleted"], true);
    assert_eq!(chat["deleted_at"], NOON);
    // Nothing of it is stored but the mark.
    let answer = rig.push(OTHER_CHAT, None, &FIRST);
    assert_eq!(answer["added"], 0);
    assert_eq!(answer["deleted"], true);
    assert!(
        rig.stored(OTHER_CHAT)
            .iter()
            .all(|r| !matches!(r, Record::Turn(_)))
    );
    assert!(rig.list().is_empty());
}

#[test]
fn a_delete_that_is_not_what_the_channel_takes_is_refused_and_marks_nothing() {
    let rig = Rig::new();
    let cases = [
        json!({ "cmd": "sync-delete-chat" }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT }),
        json!({ "cmd": "sync-delete-chat", "time": NOON }),
        json!({ "cmd": "sync-delete-chat", "id": 7, "time": NOON }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": "yesterday" }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": "2026-12-03T13:00:00+01:00" }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": NOON, "after": 1 }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": NOON, "reason": "x" }),
    ];
    for case in cases {
        assert_eq!(
            rig.ask(&case),
            json!({ "error": "invalid sync request" }),
            "{case}"
        );
    }
    // An id that is not a conversation id, in any other form than the lower case one.
    for id in [
        "not-an-id".to_owned(),
        PHONE_CHAT.to_uppercase(),
        String::new(),
    ] {
        assert_eq!(
            rig.delete_from_the_phone(&id, NOON),
            json!({ "error": "invalid chat" }),
            "{id}"
        );
    }
    assert!(rig.listed().is_empty());
    // While everything is being erased, no delete is taken: an erasure that runs as the command
    // starts, and one that begins after it did (the count of erasures is read as the command
    // starts and again once the chat is held).
    let delete = json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": NOON });
    let erasing = rig.engine_erasing(Arc::new(|| true), Arc::new(|| 0));
    assert_eq!(erasing.answer(&delete), json!({ "error": "erasing" }));
    let reads = Arc::new(AtomicU64::new(0));
    let to_count = Arc::clone(&reads);
    let late = rig.engine_erasing(
        Arc::new(|| false),
        Arc::new(move || to_count.fetch_add(1, Ordering::SeqCst)),
    );
    assert_eq!(late.answer(&delete), json!({ "error": "erasing" }));
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    // The chat itself refuses too, for any caller, and marks nothing; when it is over, the same
    // delete is taken.
    assert_eq!(
        rig.chat.delete_from_phone(PHONE_CHAT, NOON, &|| true),
        Err("erasing")
    );
    assert!(rig.listed().is_empty());
    assert_eq!(rig.files_with("chat_deleted"), 0);
    assert_eq!(
        rig.chat.delete_from_phone(PHONE_CHAT, NOON, &|| false),
        Ok(true)
    );
}

#[test]
fn delete_everything_leaves_no_chat_no_flag_and_no_record() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let computers = rig.type_on_the_computer("", "Where is the review?");
    let alive = rig.type_on_the_computer("", "Keep this one");
    rig.delete_from_the_phone(PHONE_CHAT, NOON);
    assert_eq!(rig.chat.delete(&computers), r#"{"deleted":1}"#);
    rig.delete_from_the_phone(OTHER_CHAT, NOON);
    assert_eq!(rig.listed().len(), 4);
    assert!(rig.files_with("chat_deleted") > 0);
    assert!(rig.files_with(PHONE_CHAT) > 0);

    rig.chat.erase().unwrap();

    // No chat, no flag, no record: not in the lists, not in the store, not on the disk.
    assert!(rig.list().is_empty());
    assert!(rig.listed().is_empty());
    assert!(rig.chat.conversations().unwrap().is_empty());
    for id in [PHONE_CHAT, OTHER_CHAT, computers.as_str(), alive.as_str()] {
        assert!(rig.stored(id).is_empty(), "{id}");
        assert_eq!(rig.files_with(id), 0, "{id}");
    }
    assert_eq!(rig.files_with("chat_deleted"), 0);
    assert_eq!(rig.files_with("Where is the review?"), 0);
    assert_eq!(rig.files_with("Where did I put the blue folder?"), 0);
    // Nothing remembers the flag: the chat the phone deleted can be pushed again as a new one.
    let answer = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        answer,
        json!({ "ok": true, "format": 8, "id": PHONE_CHAT, "forked": false, "added": 3 })
    );
    assert_eq!(rig.list(), [PHONE_CHAT]);
    assert!(rig.listed_chat(PHONE_CHAT).get("deleted").is_none());
}

impl Rig {
    /// Every object of a type, or every one that belongs to `of`, page by page and each of its type.
    fn objects(&self, type_id: &str, of: Option<&str>, schema: &Value) -> Vec<Value> {
        let mut request = json!({ "cmd": "sync-objects", "type": type_id });
        if let Some(of) = of {
            request["of"] = json!(of);
        }
        let mut objects = Vec::new();
        loop {
            let page = self.ask(&request);
            assert_eq!(page["ok"], true, "{page}");
            objects.extend(page["items"].as_array().unwrap().iter().cloned());
            let Some(next) = page["next"].as_u64() else {
                break;
            };
            request["after"] = json!(next);
            request["token"] = page["token"].clone();
        }
        for object in &objects {
            assert_eq!(object["type"], type_id);
            assert_eq!(wrong_with(schema, object), None, "{object}");
        }
        objects
    }

    fn heads(&self) -> Vec<Value> {
        self.objects(CHAT_TYPE, None, &ChatHeadV1::gts_schema_with_refs())
    }

    fn lines(&self, id: &str) -> Vec<Value> {
        self.objects(LINE_TYPE, Some(id), &ChatLineV1::gts_schema_with_refs())
    }

    /// Sends an object, which must be of its type.
    fn put(&self, type_id: &str, id: &str, body: &Value) -> Value {
        let schema = if type_id == TURNS_TYPE {
            ChatTurnsV1::gts_schema_with_refs()
        } else {
            ChatDeleteV1::gts_schema_with_refs()
        };
        let mut request = json!({ "type": type_id, "id": id, "body": body });
        assert_eq!(wrong_with(&schema, &request), None, "{request}");
        request["cmd"] = json!("sync-put");
        self.ask(&request)
    }

    /// The turns of a push as an object.
    fn put_turns(&self, id: &str, seen: Option<&str>, turns: &[(&str, &str, &str)]) -> Value {
        let turns = request(id, None, turns)["turns"].take();
        self.put(TURNS_TYPE, id, &json!({ "seen": seen, "turns": turns }))
    }
}

/// The item of an older phone that says what the object says.
fn as_item(object: &Value, kind: Option<&str>) -> Value {
    let mut item = object["body"].clone();
    if let Some(kind) = kind {
        item["kind"] = json!(kind);
        item["id"] = object["id"].clone();
    }
    item
}

#[test]
fn the_types_of_a_chat_are_in_the_link_time_inventory() {
    let schemas = toolkit_gts::all_inventory_type_schemas().unwrap();
    for id in [CHAT_TYPE, LINE_TYPE, TURNS_TYPE, DELETE_TYPE] {
        let id = format!("gts://{id}");
        assert!(schemas.iter().any(|s| s["$id"] == id.as_str()), "{id}");
    }
}

#[test]
fn the_chats_and_their_lines_are_objects_that_say_what_the_items_of_an_older_phone_say() {
    let rig = Rig::new();
    let computers = rig.type_on_the_computer("", "What is the plan for Monday?");
    // Lines of many sizes: one that is cut, and more than one page of them.
    let long = "a word and ".repeat(900);
    let turns: Vec<(String, String)> = (0..40)
        .map(|n| {
            let text = if n == 3 {
                long.clone()
            } else {
                format!("line {n} {}", "x".repeat(500))
            };
            (from_now(n - 100), text)
        })
        .collect();
    for part in turns.chunks(10) {
        let seen = rig.items_or_none(PHONE_CHAT);
        let part: Vec<_> = part
            .iter()
            .map(|(time, text)| ("user", time.as_str(), text.as_str()))
            .collect();
        assert_eq!(rig.push(PHONE_CHAT, seen.as_deref(), &part)["ok"], true);
    }
    rig.push(OTHER_CHAT, None, &FIRST);
    rig.delete_from_the_phone(OTHER_CHAT, NOON);

    let heads = rig.heads();
    let items: Vec<_> = heads.iter().map(|h| as_item(h, Some("chat"))).collect();
    assert_eq!(items, rig.listed());
    assert_eq!(heads.len(), 3);
    for id in [computers.as_str(), PHONE_CHAT, OTHER_CHAT] {
        let lines = rig.lines(id);
        let said: Vec<_> = lines.iter().map(|l| as_item(l, None)).collect();
        assert_eq!(said, rig.all_items(id), "{id}");
        for (n, line) in lines.iter().enumerate() {
            assert_eq!(line["id"], format!("{id}/{n}"));
        }
    }
    assert_eq!(rig.lines(PHONE_CHAT)[3]["body"]["cut"], true);

    // The two ways to ask have one token, the lines have it too, and only the chats are in the check.
    let check = rig.ask(&json!({ "cmd": "sync-check" }));
    let token = &check["tokens"]["chats"];
    assert_eq!(&check["types"][CHAT_TYPE], token);
    let page = rig.ask(&json!({ "cmd": "sync-objects", "type": LINE_TYPE, "of": PHONE_CHAT }));
    assert_eq!(&page["token"], token);
    for only_asked in [LINE_TYPE, TURNS_TYPE, DELETE_TYPE] {
        assert!(check["types"].get(only_asked).is_none(), "{only_asked}");
    }
    let unknown = json!({ "cmd": "sync-objects", "type": LINE_TYPE, "of": "none" });
    assert_eq!(rig.ask(&unknown), json!({ "error": "no such chat" }));
}

#[test]
fn the_turns_of_a_phone_are_taken_as_an_object_and_answered_with_the_chat_they_are_in() {
    let rig = Rig::new();
    let began = rig.put_turns(PHONE_CHAT, None, &FIRST);
    assert_eq!(began["ok"], true, "{began}");
    assert_eq!(
        (&began["type"], &began["id"]),
        (&json!(CHAT_TYPE), &json!(PHONE_CHAT))
    );
    // The answer is the object the phone reads in the list.
    assert_eq!(began["object"], rig.heads()[0]["body"]);
    assert_eq!(began["object"]["count"], 3);
    assert_eq!(began["object"]["origin"], "phone");
    let stored = rig.stored(PHONE_CHAT);
    // Sent again, it adds nothing and has the same answer.
    assert_eq!(rig.put_turns(PHONE_CHAT, None, &FIRST), began);
    assert_eq!(rig.stored(PHONE_CHAT), stored);

    // Both sides wrote: the answer is the fork.
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let seen = rig.last_time(&id);
    rig.type_on_the_computer(&id, "Move the demo to Tuesday.");
    let later = from_now(-60);
    let turn = [("user", later.as_str(), "Is the review in room four?")];
    let forked = rig.put_turns(&id, Some(&seen), &turn);
    let fork = forked["id"].as_str().unwrap();
    assert_ne!(fork, id);
    assert_eq!(forked["object"]["origin"], "continued");
    assert_eq!(rig.put_turns(&id, Some(&seen), &turn)["id"], fork);
    assert_eq!(rig.list().len(), 3);
}

#[test]
fn the_answer_to_a_phone_reads_only_the_chat_it_is_about() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = Rig::new();
    rig.push(OTHER_CHAT, None, &FIRST);
    let other = rig
        .base
        .join(format!("data/records/chat/{OTHER_CHAT}.jsonl"));
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o000)).unwrap();
    let all = rig.ask(&json!({ "cmd": "sync-objects", "type": CHAT_TYPE }));
    assert_eq!(all, json!({ "error": "chats unavailable" }));

    let began = rig.put_turns(PHONE_CHAT, None, &FIRST);
    assert_eq!(began["object"]["count"], 3, "{began}");
    let gone = rig.put(DELETE_TYPE, PHONE_CHAT, &json!({ "time": NOON }));
    assert_eq!(gone["object"]["deleted_at"], NOON, "{gone}");
}

#[test]
fn a_delete_of_a_phone_is_taken_as_an_object_and_turns_for_a_deleted_chat_store_nothing() {
    let rig = Rig::new();
    rig.put_turns(PHONE_CHAT, None, &FIRST);
    let gone = rig.put(DELETE_TYPE, PHONE_CHAT, &json!({ "time": NOON }));
    assert_eq!(
        (&gone["type"], &gone["id"]),
        (&json!(CHAT_TYPE), &json!(PHONE_CHAT))
    );
    assert_eq!(gone["object"]["deleted"], true);
    assert_eq!(gone["object"]["deleted_at"], NOON);
    assert!(rig.list().is_empty());
    // Sent again with another time, the first one stays.
    let again = rig.put(
        DELETE_TYPE,
        PHONE_CHAT,
        &json!({ "time": "2026-12-09T09:00:00Z" }),
    );
    assert_eq!(again, gone);
    assert_eq!(rig.put_turns(PHONE_CHAT, None, &FIRST), gone);
    assert!(rig.list().is_empty());
}

#[test]
fn an_object_of_a_chat_that_is_not_of_its_type_is_refused_with_the_reason_of_the_older_command() {
    let rig = Rig::new();
    let turns = request(PHONE_CHAT, None, &FIRST)["turns"].take();
    let ahead = from_now(3 * 24 * 60 * 60);
    let time = |time: &str| json!([{ "role": "user", "time": time, "text": "hi" }]);
    for (type_id, id, body, reason) in [
        (TURNS_TYPE, PHONE_CHAT, json!({}), "invalid sync request"),
        (
            TURNS_TYPE,
            PHONE_CHAT,
            json!({ "turns": [] }),
            "invalid sync request",
        ),
        (
            TURNS_TYPE,
            PHONE_CHAT,
            json!({ "turns": turns, "id": PHONE_CHAT }),
            "invalid sync request",
        ),
        (
            TURNS_TYPE,
            PHONE_CHAT,
            json!({ "turns": turns, "cmd": "x" }),
            "invalid sync request",
        ),
        (
            TURNS_TYPE,
            PHONE_CHAT,
            json!({ "turns": turns, "more": 1 }),
            "invalid sync request",
        ),
        (
            TURNS_TYPE,
            PHONE_CHAT,
            json!({ "turns": time(&ahead) }),
            "time too far ahead",
        ),
        (
            TURNS_TYPE,
            "NOT-AN-ID",
            json!({ "turns": turns }),
            "invalid chat",
        ),
        (
            DELETE_TYPE,
            PHONE_CHAT,
            json!({ "time": "yesterday" }),
            "invalid sync request",
        ),
        (
            DELETE_TYPE,
            PHONE_CHAT,
            json!({ "time": NOON, "id": "x" }),
            "invalid sync request",
        ),
        (
            DELETE_TYPE,
            "NOT-AN-ID",
            json!({ "time": NOON }),
            "invalid chat",
        ),
        (CHAT_TYPE, PHONE_CHAT, json!({ "title": "x" }), "read only"),
        (LINE_TYPE, PHONE_CHAT, json!({ "text": "x" }), "read only"),
    ] {
        let put = json!({ "cmd": "sync-put", "type": type_id, "id": id, "body": body });
        assert_eq!(rig.ask(&put), json!({ "error": reason }), "{put}");
    }
    assert!(rig.heads().is_empty());
    rig.put_turns(PHONE_CHAT, None, &FIRST);
    let lost = rig.put_turns(PHONE_CHAT, Some(NOON), &[("user", T4, "And the red one?")]);
    assert_eq!(lost, json!({ "error": "unknown seen" }));

    // An erasure that begins after the command did.
    let count = AtomicU64::new(0);
    let late = rig.engine_erasing(
        Arc::new(|| false),
        Arc::new(move || count.fetch_add(1, Ordering::SeqCst)),
    );
    for (type_id, body) in [
        (TURNS_TYPE, json!({ "turns": turns })),
        (DELETE_TYPE, json!({ "time": NOON })),
    ] {
        let put = json!({ "cmd": "sync-put", "type": type_id, "id": OTHER_CHAT, "body": body });
        assert_eq!(late.answer(&put), json!({ "error": "erasing" }));
    }
    assert_eq!(rig.heads().len(), 1);
}

impl Rig {
    /// Every item of a chat of `sync-chat`, page by page.
    fn all_items(&self, id: &str) -> Vec<Value> {
        let mut items = Vec::new();
        let mut request = json!({ "cmd": "sync-chat", "id": id });
        loop {
            let page = self.ask(&request);
            items.extend(page["items"].as_array().unwrap().iter().cloned());
            let Some(next) = page["next"].as_u64() else {
                return items;
            };
            request["after"] = json!(next);
        }
    }

    /// The time of the last item of `id`, when the computer has it.
    fn items_or_none(&self, id: &str) -> Option<String> {
        let known = self.listed().iter().any(|c| c["id"] == id);
        known.then(|| {
            self.all_items(id).last().unwrap()["time"]
                .as_str()
                .unwrap()
                .to_owned()
        })
    }
}
