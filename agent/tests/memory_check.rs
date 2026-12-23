//! The memory check run by the agent, with sessions and a judge that are scripted, and the socket
//! command on a model that is not set up.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::thread;

use construct_agent::ipc::Server;
use construct_agent::memory_check::judge::{self, Held};
use construct_agent::memory_check::{Case, Fact, Judging, Session, Sessions, Tokens, cases, run};
use construct_agent::settings::Settings;
use serde_json::{Value, json};

/// A session that says what its case's memory is, as the memory would be.
struct Fixed {
    held: Vec<Held>,
    fail: bool,
}

impl Session for Fixed {
    fn say(&mut self, _: &str, _: &[String]) -> Result<(), String> {
        Ok(())
    }

    fn memory(&mut self) -> Result<Vec<Held>, String> {
        if self.fail {
            return Err("the memory of the scratch agent could not be read".into());
        }
        Ok(self.held.clone())
    }

    fn planner_tokens(&mut self) -> Tokens {
        Tokens {
            calls: 1,
            prompt: 100,
            answer: 10,
        }
    }
}

/// What the memory holds after each case, by the case's name.
struct Memories {
    held: Vec<(&'static str, Vec<(&'static str, &'static str)>)>,
    fail: bool,
}

impl Sessions for Memories {
    fn open(&mut self, case: &Case) -> Result<Box<dyn Session>, String> {
        let held = self
            .held
            .iter()
            .find(|(name, _)| *name == case.name)
            .map(|(_, held)| held.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|(kind, value)| Held {
                kind: kind.into(),
                value: value.into(),
                text: json!({ "name": value }).to_string(),
                owner: String::new(),
            })
            .collect();
        Ok(Box::new(Fixed {
            held,
            fail: self.fail,
        }))
    }
}

/// Answers every pairing as the same entity, at 5 tokens in and 2 out.
#[derive(Default)]
struct Judging5 {
    asked: usize,
}

impl judge::Model for Judging5 {
    fn ask(&mut self, _: &str, _: &str) -> Option<String> {
        self.asked += 1;
        Some(
            json!({ "pairs": [{ "expected": 1, "memory": 1, "same": true, "reason": "the same" }] })
                .to_string(),
        )
    }
}

impl Judging for Judging5 {
    fn used(&self) -> Tokens {
        Tokens {
            calls: self.asked as u64,
            prompt: 5 * self.asked as u64,
            answer: 2 * self.asked as u64,
        }
    }
}

fn two_cases() -> Vec<Case> {
    serde_json::from_value(json!([
        {
            "name": "a",
            "folder": "/w/a",
            "steps": [{ "messages": ["one"] }],
            "expect": [{ "type": "project", "value": "Atlas" }],
            "forbid": [{ "type": "product", "value": "Zed" }]
        },
        {
            "name": "b",
            "folder": "/w/b",
            "steps": [{ "messages": ["two"] }],
            "expect": [{ "type": "project", "value": "Borealis" }]
        }
    ]))
    .unwrap()
}

fn lines_of(
    cases: &[Case],
    memories: &mut Memories,
    judging: &mut Judging5,
) -> (Option<bool>, Vec<Value>) {
    let mut lines = Vec::new();
    let verdict = run(memories, judging, cases, &mut |l| {
        lines.push(l);
        true
    });
    (verdict, lines)
}

#[test]
fn the_run_streams_a_line_for_each_type_then_the_verdict_and_the_token_sum() {
    let mut memories = Memories {
        // The first name needs the judge to pair it, the second is the same value.
        held: vec![
            ("a", vec![("project", "Atlas Platform")]),
            ("b", vec![("project", "borealis")]),
        ],
        fail: false,
    };
    let mut judging = Judging5::default();
    let (verdict, lines) = lines_of(&two_cases(), &mut memories, &mut judging);
    assert_eq!(verdict, Some(true));
    assert_eq!(lines[0], json!({ "checks": ["product", "project"] }));
    assert_eq!(
        lines[1],
        json!({ "case": { "name": "a", "done": 1, "of": 2 } })
    );
    assert_eq!(
        lines[2],
        json!({ "case": { "name": "b", "done": 2, "of": 2 } })
    );
    let check = &lines[3]["check"];
    assert_eq!(check["name"], "project");
    assert_eq!(check["result"], "works");
    assert_eq!(check["precision"], 1.0);
    assert_eq!(check["recall"], 1.0);
    assert_eq!(check["right"], 2);
    let last = lines.last().unwrap();
    assert_eq!(lines.len(), 5);
    assert_eq!(last["result"], "good enough");
    assert_eq!(last["no_verdict"], 0);
    // Two planner sessions (100 in, 10 out each) and one judge call (5 in, 2 out).
    assert_eq!(
        last["tokens"]["planner"],
        json!({ "calls": 2, "in": 200, "out": 20 })
    );
    assert_eq!(
        last["tokens"]["judge"],
        json!({ "calls": 1, "in": 5, "out": 2 })
    );
    assert_eq!(last["tokens"]["in"], 205);
    assert_eq!(last["tokens"]["out"], 22);
    assert!(last["text"].as_str().unwrap().contains("205 tokens in"));
}

#[test]
fn a_type_under_the_level_makes_the_verdict_not_good_enough() {
    let mut memories = Memories {
        held: vec![("a", vec![("project", "Atlas")])],
        fail: false,
    };
    let mut judging = Judging5::default();
    let (verdict, lines) = lines_of(&two_cases(), &mut memories, &mut judging);
    assert_eq!(verdict, Some(false));
    let check = &lines[3]["check"];
    assert_eq!(check["result"], "under the level");
    assert_eq!(check["recall"], 0.5);
    assert_eq!(lines.last().unwrap()["result"], "not good enough");
}

#[test]
fn a_forbidden_entity_in_the_memory_counts_against_the_precision() {
    let mut memories = Memories {
        held: vec![
            ("a", vec![("project", "Atlas"), ("product", "Zed")]),
            ("b", vec![("project", "Borealis")]),
        ],
        fail: false,
    };
    let mut judging = Judging5::default();
    let (verdict, lines) = lines_of(&two_cases(), &mut memories, &mut judging);
    assert_eq!(verdict, Some(false));
    let product = lines
        .iter()
        .find(|l| l["check"]["name"] == "product")
        .unwrap();
    assert_eq!(product["check"]["precision"], 0.0);
}

#[test]
fn a_session_that_fails_ends_the_run_with_one_error_line() {
    let mut memories = Memories {
        held: Vec::new(),
        fail: true,
    };
    let mut judging = Judging5::default();
    let (verdict, lines) = lines_of(&two_cases(), &mut memories, &mut judging);
    assert_eq!(verdict, None);
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[1],
        json!({ "error": "the memory of the scratch agent could not be read" })
    );
}

#[test]
fn a_reader_that_is_gone_stops_the_run() {
    let mut memories = Memories {
        held: Vec::new(),
        fail: false,
    };
    let mut judging = Judging5::default();
    let mut count = 0;
    let verdict = run(&mut memories, &mut judging, &two_cases(), &mut |_| {
        count += 1;
        false
    });
    assert_eq!(verdict, None);
    assert_eq!(count, 1);
}

#[test]
fn the_tokens_come_from_the_usage_lines_of_either_route() {
    let mut tokens = Tokens::default();
    tokens.add_host_log(
        "model: usage flow=planner in=10 cache_write=100 cache_read=1000 out=5 cost=0.0100 ms=3\n\
         model: tokens in=7 out=3\nmodel: the API answered 500\n",
    );
    assert_eq!(
        tokens,
        Tokens {
            calls: 2,
            prompt: 1117,
            answer: 8
        }
    );
    let mut reply = Tokens::default();
    reply.add_reply(r#"{"usage":{"prompt_tokens":4,"completion_tokens":2}}"#);
    reply.add_reply("not json");
    assert_eq!(
        reply,
        Tokens {
            calls: 2,
            prompt: 4,
            answer: 2
        }
    );
}

#[test]
fn the_cases_are_inside_the_binary_and_cover_the_first_set() {
    let cases = cases().unwrap();
    assert!(cases.len() >= 7);
    assert!(cases.iter().any(|c| c.name == "project-found"));
}

#[test]
fn the_socket_command_refuses_a_model_that_is_not_set_up_and_spends_nothing() {
    let dir = std::env::temp_dir().join(format!(
        "construct-agent-memory-check-{}",
        std::process::id()
    ));
    let settings = Settings::open(&dir.join("config")).unwrap();
    let socket = dir.join("run").join("agent.sock");
    let server = Server::bind(&socket).unwrap().with_settings(settings);
    thread::spawn(move || server.serve());
    let mut s = UnixStream::connect(&socket).unwrap();
    s.write_all(b"memory-check\n").unwrap();
    let mut reply = String::new();
    s.read_to_string(&mut reply).unwrap();
    assert_eq!(reply.lines().count(), 1, "{reply}");
    let line: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(line["error"], "the model is not set up: connect one first");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A judge whose answers can never be read.
#[derive(Default)]
struct Unreadable;

impl judge::Model for Unreadable {
    fn ask(&mut self, _: &str, _: &str) -> Option<String> {
        None
    }
}

impl Judging for Unreadable {
    fn used(&self) -> Tokens {
        Tokens::default()
    }
}

#[test]
fn a_judge_with_no_verdict_on_a_step_never_passes_the_check() {
    let cases: Vec<Case> = serde_json::from_value(json!([{
        "name": "early",
        "folder": "/w/e",
        "steps": [
            { "messages": ["one"], "absent": [{ "type": "project", "value": "Ghost" }] }
        ],
        "expect": [{ "type": "project", "value": "Atlas" }]
    }]))
    .unwrap();
    let mut memories = Memories {
        held: vec![("early", vec![("project", "Atlas")])],
        fail: false,
    };
    let mut lines = Vec::new();
    let verdict = run(&mut memories, &mut Unreadable, &cases, &mut |l| {
        lines.push(l);
        true
    });
    assert_eq!(verdict, Some(false), "{lines:?}");
    let last = lines.last().unwrap();
    assert_eq!(last["result"], "not good enough");
    assert!(last["no_verdict"].as_u64().unwrap() >= 1, "{last}");
    assert!(last["text"].as_str().unwrap().contains("could not be read"));
}

#[test]
fn a_type_named_only_in_kinds_is_scored_so_a_held_one_counts_against_the_case() {
    let cases: Vec<Case> = serde_json::from_value(json!([{
        "name": "none",
        "folder": "/w/n",
        "kinds": ["project"],
        "steps": [{ "messages": ["hi"] }],
        "expect": []
    }]))
    .unwrap();
    assert_eq!(
        cases[0].covers().into_iter().collect::<Vec<_>>(),
        ["project"]
    );
    let mut memories = Memories {
        held: vec![("none", vec![("project", "Atlas")])],
        fail: false,
    };
    let mut judging = Judging5::default();
    let (verdict, lines) = lines_of(&cases, &mut memories, &mut judging);
    assert_eq!(lines[0]["checks"], json!(["project"]));
    assert_eq!(verdict, Some(false), "{lines:?}");
}

/// A session that writes down what is done to it, in order.
struct Recorder {
    events: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Session for Recorder {
    fn seed(&mut self, facts: &[Fact]) -> Result<(), String> {
        let mut events = self.events.lock().unwrap();
        events.extend(
            facts
                .iter()
                .map(|f| format!("seed {} {}", f.property, f.value["name"].as_str().unwrap())),
        );
        Ok(())
    }

    fn say(&mut self, _: &str, messages: &[String]) -> Result<(), String> {
        self.events
            .lock()
            .unwrap()
            .push(format!("say {}", messages.join(" ")));
        Ok(())
    }

    fn memory(&mut self) -> Result<Vec<Held>, String> {
        self.events.lock().unwrap().push("memory".into());
        Ok(Vec::new())
    }

    fn planner_tokens(&mut self) -> Tokens {
        Tokens::default()
    }
}

struct Recording {
    events: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Sessions for Recording {
    fn open(&mut self, _: &Case) -> Result<Box<dyn Session>, String> {
        Ok(Box::new(Recorder {
            events: self.events.clone(),
        }))
    }
}

fn events_of(cases: &[Case]) -> Vec<String> {
    let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut sessions = Recording {
        events: events.clone(),
    };
    run(&mut sessions, &mut Judging5::default(), cases, &mut |_| {
        true
    });
    let seen = events.lock().unwrap();
    seen.clone()
}

#[test]
fn the_starting_profile_of_a_case_is_in_the_memory_before_its_first_message() {
    let cases: Vec<Case> = serde_json::from_value(json!([{
        "name": "a",
        "folder": "/w/a",
        "profile": [
            { "property": "product", "value": { "name": "Atlas", "summary": "Its issues are in the tracker project ABC." } },
            { "property": "project", "value": { "name": "Borealis" } }
        ],
        "steps": [{ "messages": ["one"] }, { "messages": ["two"] }],
        "expect": [{ "type": "product", "value": "Atlas" }]
    }]))
    .unwrap();
    assert_eq!(
        events_of(&cases),
        [
            "seed product Atlas",
            "seed project Borealis",
            "say one",
            "say two",
            "memory"
        ]
    );
}

#[test]
fn a_case_without_a_profile_seeds_nothing_and_the_committed_cases_have_none() {
    assert_eq!(
        events_of(&two_cases()),
        ["say one", "memory", "say two", "memory"]
    );
    assert!(cases().unwrap().iter().all(|c| c.profile.is_empty()));
}
