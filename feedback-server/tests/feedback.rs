//! Sends feedback to the real service and looks in Postgres. It needs a Postgres at
//! `FEEDBACK_TEST_DATABASE_URL` (the one of `docker-compose.yml` by default), so it is ignored by
//! default: `cargo test -p feedback-server -- --ignored`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use common::{Service, TempDir, agent, database_url};
use sea_orm::{ConnectionTrait, Database, DatabaseBackend, QueryResult, Statement};
use serde_json::{Value, json};

/// The stored row of a feedback.
struct Row {
    text: String,
    liked: Option<bool>,
    name: Option<String>,
    source: String,
    recent: bool,
}

fn query(sql: &str, value: &str) -> Option<QueryResult> {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let db = Database::connect(database_url()).await.unwrap();
        db.query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            sql,
            [value.into()],
        ))
        .await
        .unwrap()
    })
}

fn stored(id: &str) -> Option<Row> {
    let row = query(
        "SELECT text, liked, name, source, \
         created_at > now() - interval '5 minutes' AS recent \
         FROM feedback WHERE id = $1::uuid",
        id,
    )?;
    Some(Row {
        text: row.try_get("", "text").unwrap(),
        liked: row.try_get("", "liked").unwrap(),
        name: row.try_get("", "name").unwrap(),
        source: row.try_get("", "source").unwrap(),
        recent: row.try_get("", "recent").unwrap(),
    })
}

/// How many feedbacks have a text that starts with `marker`.
fn count_with_marker(marker: &str) -> i64 {
    query(
        "SELECT count(*) AS n FROM feedback WHERE text LIKE $1 || '%'",
        marker,
    )
    .unwrap()
    .try_get("", "n")
    .unwrap()
}

/// A text no other test sends, so that its rows can be told apart.
fn marker(name: &str) -> String {
    format!("{name}-{}-", std::process::id())
}

/// Posts `body` as it is, without any credentials; returns the status and the body.
fn post(service: &Service, content_type: &str, body: &str) -> (u16, Value) {
    let mut response = agent()
        .post(&format!("{}/feedback/v1/feedback", service.url()))
        .header("Content-Type", content_type)
        .send(body)
        .unwrap();
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn send(service: &Service, body: &Value) -> (u16, Value) {
    post(service, "application/json", &body.to_string())
}

#[test]
#[ignore = "needs Postgres"]
fn a_send_stores_every_field() {
    let home = TempDir::new("store");
    let service = Service::start(&home);

    let (status, body) = send(
        &service,
        &json!({"text": "Love the menu bar", "liked": true, "name": "Sam", "source": "phone"}),
    );
    assert_eq!(status, 201);
    let row = stored(body["id"].as_str().unwrap()).unwrap();
    assert_eq!(row.text, "Love the menu bar");
    assert_eq!(row.liked, Some(true));
    assert_eq!(row.name.as_deref(), Some("Sam"));
    assert_eq!(row.source, "phone");
    assert!(row.recent);

    // `liked` and `name` are optional.
    let (status, body) = send(&service, &json!({"text": "Too slow", "source": "computer"}));
    assert_eq!(status, 201);
    let row = stored(body["id"].as_str().unwrap()).unwrap();
    assert_eq!(row.liked, None);
    assert_eq!(row.name, None);
    assert_eq!(row.source, "computer");

    let (status, body) = send(
        &service,
        &json!({"text": "Not for me", "liked": false, "source": "computer"}),
    );
    assert_eq!(status, 201);
    assert_eq!(
        stored(body["id"].as_str().unwrap()).unwrap().liked,
        Some(false)
    );

    // A blank name is stored as no name; the others are trimmed.
    let (status, body) = send(
        &service,
        &json!({"text": "Blank", "name": "  ", "source": "phone"}),
    );
    assert_eq!(status, 201);
    assert_eq!(stored(body["id"].as_str().unwrap()).unwrap().name, None);
    let (status, body) = send(
        &service,
        &json!({"text": "Padded", "name": " Sam ", "source": "phone"}),
    );
    assert_eq!(status, 201);
    assert_eq!(
        stored(body["id"].as_str().unwrap())
            .unwrap()
            .name
            .as_deref(),
        Some("Sam")
    );

    // The longest text and name are kept.
    let (status, _) = send(
        &service,
        &json!({"text": "x".repeat(10_000), "name": "n".repeat(200), "source": "phone"}),
    );
    assert_eq!(status, 201);
}

#[test]
#[ignore = "needs Postgres"]
fn a_wrong_source_or_an_empty_text_gets_400_and_is_not_kept() {
    let home = TempDir::new("invalid");
    let service = Service::start(&home);
    let marker = marker("rejected");

    let text = |rest: &str| format!("{marker}{rest}");
    for body in [
        json!({"text": text("a"), "source": "tablet"}),
        json!({"text": text("b"), "source": ""}),
        json!({"text": text("c"), "source": "Phone"}),
        json!({"text": "", "source": "phone"}),
        json!({"text": "  \n", "source": "computer"}),
        // A text or a name Postgres cannot keep, or past its limit.
        json!({"text": text("nul\u{0}"), "source": "phone"}),
        json!({"text": text("d"), "name": "a\u{0}b", "source": "phone"}),
        json!({"text": format!("{marker}{}", "x".repeat(10_000)), "source": "phone"}),
        json!({"text": text("e"), "name": "n".repeat(201), "source": "phone"}),
        // Fields missing or of the wrong type.
        json!({"source": "phone"}),
        json!({"text": text("f")}),
        json!({"text": text("g"), "liked": "yes", "source": "phone"}),
        json!({"text": 7, "source": "phone"}),
    ] {
        let (status, _) = send(&service, &body);
        assert_eq!(status, 400, "{body}");
    }
    // Not JSON at all, and not declared as JSON.
    assert_eq!(post(&service, "application/json", "{").0, 400);
    let valid = json!({"text": text("h"), "source": "phone"}).to_string();
    assert_eq!(post(&service, "text/plain", &valid).0, 400);

    // A rejected feedback is not kept.
    assert_eq!(count_with_marker(&marker), 0);
}

#[test]
#[ignore = "needs Postgres"]
fn a_body_over_the_limit_is_refused_and_not_kept() {
    let home = TempDir::new("oversize");
    let service = Service::start(&home);
    let marker = marker("oversize");
    // Every field is valid; only the JSON whitespace after them makes the body over 128 KiB, so
    // without the limit this would be kept.
    let body = format!(
        "{}{}",
        json!({"text": marker, "source": "phone"}),
        " ".repeat(200_000)
    );

    // Declares its length: the gateway answers 413 before reading it.
    assert_eq!(post(&service, "application/json", &body).0, 413);

    // Chunked: read up to the limit, then refused as an invalid body.
    let mut reader = body.as_bytes();
    let status = agent()
        .post(&format!("{}/feedback/v1/feedback", service.url()))
        .header("Content-Type", "application/json")
        .send(ureq::SendBody::from_reader(&mut reader))
        .unwrap()
        .status()
        .as_u16();
    assert_eq!(status, 400);

    assert_eq!(count_with_marker(&marker), 0);
}

#[test]
#[ignore = "needs Postgres"]
fn the_largest_valid_feedback_is_within_the_limit() {
    let home = TempDir::new("largest");
    let service = Service::start(&home);
    // Every field at its longest: the text and the name at their limits, each character outside
    // the basic plane and escaped as a surrogate pair (12 bytes), `liked` as `false` and the
    // longer source. That is the largest body without padding, 122,455 bytes.
    let pair = "\\ud83d\\ude00";
    let request = format!(
        r#"{{"text":"{}","name":"{}","liked":false,"source":"computer"}}"#,
        pair.repeat(10_000),
        pair.repeat(200)
    );
    assert_eq!(request.len(), 122_455);

    let (status, body) = post(&service, "application/json", &request);
    assert_eq!(status, 201);
    let row = stored(body["id"].as_str().unwrap()).unwrap();
    assert_eq!(row.text.chars().count(), 10_000);
    assert_eq!(row.name.unwrap().chars().count(), 200);
}

#[test]
#[ignore = "needs Postgres"]
fn the_feedback_is_still_there_after_the_service_restarts() {
    let home = TempDir::new("restart");
    let service = Service::start(&home);
    let (status, body) = send(
        &service,
        &json!({"text": "Still here?", "liked": true, "name": "Sam", "source": "computer"}),
    );
    assert_eq!(status, 201);
    let id = body["id"].as_str().unwrap().to_owned();
    service.stop();

    let service = Service::start(&home);
    let row = stored(&id).unwrap();
    assert_eq!(row.text, "Still here?");
    assert_eq!(row.liked, Some(true));
    assert_eq!(row.name.as_deref(), Some("Sam"));
    assert_eq!(row.source, "computer");
    // And the restarted service keeps taking feedback.
    let (status, _) = send(&service, &json!({"text": "Again", "source": "phone"}));
    assert_eq!(status, 201);
}
