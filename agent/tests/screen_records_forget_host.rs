//! Window texts sent to the real Construct host, in this process, become facts through the
//! planner (a fake model), and switching the windows' application off makes the gear forget them.
//! The test starts PostgreSQL and the host, so it is ignored by default:
//! `cargo test -- --ignored`.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use connectors::ScreenText;
use construct_agent::chat::Link;
use construct_agent::host::{Connection, GRAPH_DBNAME, Host, Paths};
use construct_agent::model::ModelState;
use construct_agent::screen::SystemClock;
use construct_agent::screen_records::ScreenRecords;
use construct_agent::screen_text::ScreenTexts;
use construct_agent::sent_records::SentRecords;
use construct_agent::settings::{Settings, Update};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

mod common;

use common::pg_stand::PgStand;
use common::spy_intake::Spy;

fn notes_window(title: &str, text: &str) -> ScreenText {
    ScreenText {
        time: "2026-12-05T10:00:00Z".into(),
        application: "Notes".into(),
        bundle_id: "com.apple.Notes".into(),
        title: title.into(),
        address: None,
        private: false,
        text: text.into(),
    }
}

fn apply(settings: &Settings, json: &str) {
    settings.apply(Update::parse(json).unwrap()).unwrap();
}

fn call(id: &str, name: &str, arguments: &Value) -> Value {
    json!({
        "id": id,
        "type": "function",
        "function": { "name": name, "arguments": arguments.to_string() },
    })
}

/// A model server that answers the planner: a prompt that names a repository gets a product and a
/// project, any other gets "nothing changed". Returns its address.
fn fake_model() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            thread::spawn(move || {
                let (body, _) = common::read_request(&mut stream);
                let answered_tools = body.contains(r#""role":"tool""#);
                let message = if body.contains("gears-rust") && !answered_tools {
                    json!({
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [
                            call("call_1", "add", &json!({
                                "kind": "product",
                                "value": { "name": "Rust" },
                                "confidence": 0.9,
                            })),
                            call("call_2", "add", &json!({
                                "kind": "project",
                                "value": { "name": "gears-rust" },
                                "confidence": 0.9,
                            })),
                        ],
                    })
                } else {
                    json!({ "role": "assistant", "content": "Nothing changed." })
                };
                let reason = if message["content"].is_null() {
                    "tool_calls"
                } else {
                    "stop"
                };
                let answer = json!({
                    "id": "chatcmpl-test",
                    "object": "chat.completion",
                    "choices": [{ "index": 0, "message": message, "finish_reason": reason }],
                    "usage": { "prompt_tokens": 100, "completion_tokens": 10, "total_tokens": 110 },
                })
                .to_string();
                common::status(&mut stream, 200, &answer);
            });
        }
    });
    url
}

/// The values of the facts of the profile of the static identity, as the app reads it.
fn facts(connection: &Connection) -> Vec<Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .get(&connection.profile_url())
        .header("Authorization", format!("Bearer {}", connection.token))
        .call()
        .unwrap();
    assert_eq!(response.status().as_u16(), 200);
    let profile: Value =
        serde_json::from_str(&response.body_mut().read_to_string().unwrap()).unwrap();
    profile["categories"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|category| category["facts"].as_array().unwrap().iter())
        .map(|fact| fact["value"].clone())
        .collect()
}

/// Waits until the facts of the profile are as `done` wants, two minutes at most.
async fn wait_for_facts(connection: &Connection, what: &str, done: impl Fn(&[Value]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let reading = connection.clone();
        let found = tokio::task::spawn_blocking(move || facts(&reading))
            .await
            .unwrap();
        if done(&found) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {found:?}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts PostgreSQL and the Construct host; run with --ignored"]
async fn switching_an_application_off_makes_the_gear_forget_what_it_learned_from_its_windows() {
    let stand = PgStand::new("records-forget-host").await;
    stand.database.ensure_database(GRAPH_DBNAME).await.unwrap();
    let settings = Settings::open(&stand.root.join("config")).unwrap();
    apply(&settings, r#"{"answered":true}"#);
    apply(&settings, r#"{"collection":{"screen":true}}"#);
    let model = json!({ "model": { "base_url": fake_model(), "model": "m", "api_key": "k" } });
    apply(&settings, &model.to_string());
    let paths = Paths {
        home_dir: stand.root.join("host"),
        runtime_dir: stand.root.join("run-host"),
    };
    let state = ModelState::default();
    let host = Host::start(
        &paths,
        stand.database.paths(),
        Some((&settings, &state)),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let connection = host.connection().clone();
    let link = Link::default();
    link.set(connection.clone());
    let spy = Spy::new();
    let records = ScreenRecords::with_parts(
        settings.clone(),
        ScreenTexts::new(&stand.root.join("data")),
        SentRecords::new(&stand.root.join("data")),
        link,
        spy.clone(),
        Arc::new(SystemClock),
    );

    // The person reads two notes about a repository, then goes to another window. The gear holds
    // what one screen text says until a second one says it too. The calls block, so they leave
    // the runtime the host runs on.
    let gathering = records.clone();
    tokio::task::spawn_blocking(move || {
        gathering.accept(&notes_window(
            "Plan",
            "I write Rust and my code lives in the gears-rust repository",
        ));
        gathering.accept(&notes_window(
            "Review",
            "Review the Rust changes in the gears-rust repository",
        ));
        gathering.accept(&notes_window("Shopping", ""));
        gathering.deliver();
    })
    .await
    .unwrap();
    assert_eq!(*spy.statuses.lock().unwrap(), [202, 202]);

    // The planner makes facts of the records.
    wait_for_facts(&connection, "the facts of the records", |facts| {
        facts.contains(&json!({ "name": "gears-rust" }))
            && facts.contains(&json!({ "name": "Rust" }))
    })
    .await;

    // The person switches Notes off: the gear forgets the records, and the facts leave the profile.
    apply(
        &settings,
        r#"{"reads":{"apps":[{"bundle_id":"com.apple.Notes","name":"Notes","on":false}]}}"#,
    );
    tokio::task::spawn_blocking(move || {
        records.forget_unallowed_places();
        records.deliver();
    })
    .await
    .unwrap();
    assert_eq!(*spy.forgets.lock().unwrap(), [200]);
    wait_for_facts(&connection, "the facts to go", |facts| {
        !facts.contains(&json!({ "name": "gears-rust" }))
            && !facts.contains(&json!({ "name": "Rust" }))
    })
    .await;

    host.stop().await.unwrap();
    stand.finish().await;
}
