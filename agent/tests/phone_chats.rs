//! The chats a paired phone sends, over the sync commands of the channel: a real chat over real
//! files, the engine the phone talks to, and a test phone that is a list of JSON requests.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use connectors::Record;
use construct_agent::chat::{Chat, Deadlines, Link};
use construct_agent::phone::live::Live;
use construct_agent::phone::sync::{Data, Engine, Zone};
use construct_agent::settings::{Settings, Update};
use serde_json::{Value, json};

mod common;

use common::scripted::{Turn, provider};

const PHONE_CHAT: &str = "7b1f3c52-0d0e-4f3e-9a52-3e0c6f4a1b10";

const T1: &str = "2026-11-30T08:00:00Z";
const T2: &str = "2026-11-30T08:00:07Z";
const T3: &str = "2026-11-30T08:01:30Z";

struct Rig {
    base: PathBuf,
    chat: Chat,
    engine: Engine,
    live: Arc<Live>,
    _rt: tokio::runtime::Runtime,
}

/// A time that is not the computer's: the phone's turns are told apart by theirs.
const NOON: &str = "2026-12-03T12:00:00Z";

impl Rig {
    fn new() -> Self {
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
        // The computer's own answers come from a model that says "ok".
        let (addr, _) = provider((0..16).map(|_| Turn::Text("ok")).collect());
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
            _rt: rt,
        }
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
        let turns: Vec<Value> = turns
            .iter()
            .map(|(role, time, text)| json!({ "role": role, "time": time, "text": text }))
            .collect();
        let mut request = json!({ "cmd": "sync-push-chat", "id": id, "turns": turns });
        if let Some(seen) = seen {
            request["seen"] = json!(seen);
        }
        self.ask(&request)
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
        json!({ "ok": true, "format": 2, "id": PHONE_CHAT, "forked": false, "added": 3 })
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
        json!({ "ok": true, "format": 2, "id": PHONE_CHAT, "forked": false, "added": 0 })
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
    let answer = rig.push(
        PHONE_CHAT,
        Some(&seen),
        &[("user", NOON, "The second one.")],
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
    let phone_turns = [
        (
            "user",
            "2026-12-03T12:15:00Z",
            "Is the review in room four?",
        ),
        ("assistant", "2026-12-03T12:15:06Z", "Room four, yes."),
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
            triple(
                "user",
                "2026-12-03T12:15:00Z",
                "Is the review in room four?"
            ),
            triple("assistant", "2026-12-03T12:15:06Z", "Room four, yes."),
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
    let more = rig.push(
        &fork,
        Some("2026-12-03T12:15:06Z"),
        &[("user", "2026-12-03T12:16:00Z", "Thanks.")],
    );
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
    let answer = rig.push(&id, Some(&seen), &[("user", NOON, "And the day after?")]);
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
    let too_many: Vec<Value> = (0..201).map(|_| good.clone()).collect();
    let answer = rig.ask(&json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": too_many }));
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
