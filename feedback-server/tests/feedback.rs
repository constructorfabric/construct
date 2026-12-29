//! Sends feedback to the real service and looks in Postgres. It needs a Postgres at
//! `FEEDBACK_TEST_DATABASE_URL` (the one of `docker-compose.yml` by default), so it is ignored by
//! default: `cargo test -p feedback-server -- --ignored`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine as _;
use common::{Service, TOKEN, TempDir, agent, database_url};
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
fn a_like_or_a_dislike_alone_is_kept_with_an_empty_text() {
    let home = TempDir::new("rating-only");
    let service = Service::start(&home);
    let name = marker("rating-only");

    for (body, liked) in [
        (
            json!({"liked": true, "name": name, "source": "phone"}),
            true,
        ),
        (
            json!({"text": "", "liked": false, "name": name, "source": "computer"}),
            false,
        ),
        (
            json!({"text": "  \n", "liked": true, "name": name, "source": "computer"}),
            true,
        ),
    ] {
        let (status, reply) = send(&service, &body);
        assert_eq!(status, 201, "{body}");
        let row = stored(reply["id"].as_str().unwrap()).unwrap();
        assert_eq!(row.text, "", "{body}");
        assert_eq!(row.liked, Some(liked), "{body}");
    }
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
        // No text without a like or a dislike.
        json!({"text": "", "source": "phone"}),
        json!({"text": "  \n", "source": "computer"}),
        json!({"text": "", "liked": null, "source": "phone"}),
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
    // A small limit, so that the body refused can be small: the service closes the connection
    // after a 413, and a client still sending megabytes sees that as an error, not as a status.
    let service = Service::start_with(
        &home,
        &[(
            "APP__GEARS__API_GATEWAY__CONFIG__DEFAULTS__BODY_LIMIT_BYTES",
            "131072",
        )],
    );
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
    // longer source. That body is 122,455 bytes.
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

/// A PNG: the signature, then `extra` bytes standing for the image.
fn png(extra: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend((0..extra).map(|i| u8::try_from(i % 251).unwrap()));
    bytes
}

fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The screenshot column of a feedback; `None` when it is NULL.
fn stored_screenshot(id: &str) -> Option<Vec<u8>> {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let db = Database::connect(database_url()).await.unwrap();
        db.query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT screenshot FROM feedback WHERE id = $1::uuid",
            [id.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "screenshot")
        .unwrap()
    })
}

/// Gets the screenshot of a feedback, with the admin token unless `token` is `None`;
/// returns the status, the content type and the body.
fn get_screenshot(service: &Service, id: &str, token: Option<&str>) -> (u16, String, Vec<u8>) {
    let mut request = agent().get(&format!(
        "{}/feedback/v1/feedback/{id}/screenshot",
        service.url()
    ));
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = request.call().unwrap();
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let body = response.body_mut().read_to_vec().unwrap();
    (status, content_type, body)
}

#[test]
#[ignore = "needs Postgres"]
fn a_screenshot_is_stored_and_given_back() {
    let dir = TempDir::new("screenshot");
    let service = Service::start(&dir);

    let image = png(5000);
    let (status, body) = send(
        &service,
        &json!({"text": "Look", "source": "computer", "screenshot": encode(&image)}),
    );
    assert_eq!(status, 201);
    let id = body["id"].as_str().unwrap();
    assert_eq!(stored_screenshot(id), Some(image.clone()));

    let (status, content_type, bytes) = get_screenshot(&service, id, Some(TOKEN));
    assert_eq!(status, 200);
    assert_eq!(content_type, "image/png");
    assert_eq!(bytes, image);

    // The route is not public.
    let (status, _, _) = get_screenshot(&service, id, None);
    assert_eq!(status, 401);
    let (status, _, _) = get_screenshot(&service, id, Some("another-token"));
    assert_eq!(status, 401);
}

#[test]
#[ignore = "needs Postgres"]
fn a_send_without_a_screenshot_stores_none() {
    let dir = TempDir::new("no-screenshot");
    let service = Service::start(&dir);

    for body in [
        json!({"text": "Plain", "source": "phone"}),
        json!({"text": "Plain", "source": "phone", "screenshot": null}),
        json!({"text": "Plain", "source": "phone", "screenshot": " \n"}),
    ] {
        let (status, body) = send(&service, &body);
        assert_eq!(status, 201);
        let id = body["id"].as_str().unwrap();
        assert_eq!(stored_screenshot(id), None);
        let (status, _, _) = get_screenshot(&service, id, Some(TOKEN));
        assert_eq!(status, 404);
    }

    // No such feedback either.
    let (status, _, _) = get_screenshot(
        &service,
        "00000000-0000-4000-8000-000000000000",
        Some(TOKEN),
    );
    assert_eq!(status, 404);
}

#[test]
#[ignore = "needs Postgres"]
fn a_screenshot_that_is_too_big_or_not_a_png_gets_400() {
    let dir = TempDir::new("bad-screenshot");
    let service = Service::start(&dir);

    let limit = 10 * 1024 * 1024;
    // The largest PNG the service keeps.
    let largest = png(limit - 8);
    let (status, body) = send(
        &service,
        // A trailing newline does not count against the limit.
        &json!({"text": "Big", "source": "computer", "screenshot": encode(&largest) + "\n"}),
    );
    assert_eq!(status, 201);
    assert_eq!(
        stored_screenshot(body["id"].as_str().unwrap()).map(|b| b.len()),
        Some(limit)
    );

    for (what, screenshot) in [
        ("one byte over", encode(&png(limit - 7))),
        ("far over", encode(&png(limit + limit / 10))),
        ("a JPEG", encode(b"\xff\xd8\xff\xe0 not a png")),
        ("text", encode(b"hello")),
        ("not base64", "%%% not base64 %%%".to_owned()),
    ] {
        let (status, _) = send(
            &service,
            &json!({"text": "Bad", "source": "computer", "screenshot": screenshot}),
        );
        assert_eq!(status, 400, "{what}");
    }
}

/// Lists the feedback with the given query string (`$filter=...&limit=...`), with the admin token
/// unless `token` is `None`; returns the status and the body.
fn list(service: &Service, query: &str, token: Option<&str>) -> (u16, Value) {
    let mut request = agent().get(&format!("{}/feedback/v1/feedback?{query}", service.url()));
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = request.call().unwrap();
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// The texts of the items of a page, in order.
fn texts(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["text"].as_str().unwrap())
        .collect()
}

/// Percent-encodes a `$filter` value.
fn encode_query(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The query string of a `$filter` on `expression`.
fn filter(expression: &str) -> String {
    format!("%24filter={}", encode_query(expression))
}

#[test]
#[ignore = "needs Postgres"]
fn the_list_filters_by_each_field() {
    let dir = TempDir::new("list-filters");
    let service = Service::start(&dir);
    // The database outlives a run: every feedback of this test has a name no other has.
    let tag = format!("filters-{}-{}", std::process::id(), rand_suffix());
    let first = format!("{tag}-first");
    let second = format!("{tag}-second");

    let (status, _) = send(
        &service,
        &json!({"text": "one", "liked": true, "name": first, "source": "computer"}),
    );
    assert_eq!(status, 201);
    let (status, _) = send(
        &service,
        &json!({"text": "two", "liked": false, "name": second, "source": "phone"}),
    );
    assert_eq!(status, 201);
    let (status, _) = send(
        &service,
        &json!({"text": "three", "name": second, "source": "computer"}),
    );
    assert_eq!(status, 201);

    let ours = format!("(name eq '{first}' or name eq '{second}')");
    let query = |extra: &str| filter(&format!("{ours} and {extra}"));
    let ask = |extra: &str| {
        let (status, page) = list(&service, &query(extra), Some(TOKEN));
        assert_eq!(status, 200, "{extra}: {page}");
        page
    };

    // By name: newest first.
    let page = ask(&format!("name eq '{second}'"));
    assert_eq!(texts(&page), ["three", "two"]);
    let page = ask(&format!("name eq '{first}'"));
    assert_eq!(texts(&page), ["one"]);

    // By liked.
    assert_eq!(texts(&ask("liked eq true")), ["one"]);
    assert_eq!(texts(&ask("liked eq false")), ["two"]);

    // By source.
    assert_eq!(texts(&ask("source eq 'phone'")), ["two"]);
    assert_eq!(texts(&ask("source eq 'computer'")), ["three", "one"]);

    // By time: the creation time of the middle one splits the list.
    let all = ask("source ne 'none'");
    assert_eq!(texts(&all), ["three", "two", "one"]);
    let middle = all["items"][1]["created_at"].as_str().unwrap().to_owned();
    assert_eq!(texts(&ask(&format!("created_at gt {middle}"))), ["three"]);
    assert_eq!(
        texts(&ask(&format!("created_at ge {middle}"))),
        ["three", "two"]
    );
    assert_eq!(texts(&ask(&format!("created_at lt {middle}"))), ["one"]);

    // Every field comes back, and the screenshot does not.
    let item = &all["items"][2];
    assert_eq!(item["text"], "one");
    assert_eq!(item["liked"], true);
    assert_eq!(item["name"], first);
    assert_eq!(item["source"], "computer");
    assert!(item["id"].as_str().is_some());
    assert!(item.get("screenshot").is_none());

    // A filter on a field that does not exist is a bad request.
    let (status, _) = list(&service, &filter("text eq 'one'"), Some(TOKEN));
    assert_eq!(status, 400);

    // `name` and `liked` can be NULL, so they can be filtered by but not ordered by; `source` can.
    for field in ["name", "liked"] {
        let (status, _) = list(&service, &format!("%24orderby={field}"), Some(TOKEN));
        assert_eq!(status, 400, "$orderby={field}");
    }
    let (status, page) = list(
        &service,
        &format!("{}&%24orderby=source", filter(&ours)),
        Some(TOKEN),
    );
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 3);

    // A cursor that is not one is a bad request too.
    let (status, _) = list(&service, "cursor=not-a-cursor", Some(TOKEN));
    assert_eq!(status, 400);
}

#[test]
#[ignore = "needs Postgres"]
fn the_list_comes_in_pages_newest_first() {
    let dir = TempDir::new("list-pages");
    let service = Service::start(&dir);
    let name = format!("pages-{}-{}", std::process::id(), rand_suffix());
    for text in ["a", "b", "c", "d", "e"] {
        let (status, _) = send(
            &service,
            &json!({"text": text, "name": name, "source": "phone"}),
        );
        assert_eq!(status, 201);
    }

    let base = filter(&format!("name eq '{name}'"));
    let (status, page) = list(&service, &format!("{base}&limit=2"), Some(TOKEN));
    assert_eq!(status, 200);
    assert_eq!(texts(&page), ["e", "d"]);
    let mut cursor = page["page_info"]["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();

    let mut seen: Vec<String> = ["e", "d"].map(str::to_owned).to_vec();
    loop {
        let (status, page) = list(
            &service,
            &format!("{base}&limit=2&cursor={}", encode_query(&cursor)),
            Some(TOKEN),
        );
        assert_eq!(status, 200, "{page}");
        seen.extend(texts(&page).into_iter().map(str::to_owned));
        match page["page_info"]["next_cursor"].as_str() {
            Some(next) => next.clone_into(&mut cursor),
            None => break,
        }
    }
    assert_eq!(seen, ["e", "d", "c", "b", "a"]);
}

#[test]
#[ignore = "needs Postgres"]
fn the_list_and_the_screenshot_refuse_anyone_but_an_admin() {
    let dir = TempDir::new("list-auth");
    let service = Service::start(&dir);
    let (status, body) = send(
        &service,
        &json!({"text": "Secret", "source": "computer", "screenshot": encode(&png(100))}),
    );
    assert_eq!(status, 201);
    let id = body["id"].as_str().unwrap();

    let (status, _) = list(&service, "", None);
    assert_eq!(status, 401, "list without a token");
    let (status, _) = list(&service, "", Some("a-random-token"));
    assert_eq!(status, 401, "list with a random token");
    let (status, _, _) = get_screenshot(&service, id, None);
    assert_eq!(status, 401, "screenshot without a token");
    let (status, _, _) = get_screenshot(&service, id, Some("a-random-token"));
    assert_eq!(status, 401, "screenshot with a random token");

    // The admin token opens both.
    let (status, _) = list(&service, "", Some(TOKEN));
    assert_eq!(status, 200);
    let (status, _, _) = get_screenshot(&service, id, Some(TOKEN));
    assert_eq!(status, 200);
}

/// Something different on every call, for a name no other run uses.
fn rand_suffix() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_owned()
}

#[test]
#[ignore = "needs Postgres"]
fn the_contact_and_the_context_are_kept_and_listed() {
    let dir = TempDir::new("context");
    let service = Service::start(&dir);
    let tag = format!("context-{}-{}", std::process::id(), rand_suffix());

    let (status, _) = send(
        &service,
        &json!({
            "text": "with context",
            "name": tag,
            "source": "computer",
            "email": " ada@example.com ",
            "app_version": "Construct 0.1.1 (261217.1)",
            "system": "macOS 15.2",
            "page": "Settings",
        }),
    );
    assert_eq!(status, 201);
    let (status, page) = list(&service, &filter(&format!("name eq '{tag}'")), Some(TOKEN));
    assert_eq!(status, 200, "{page}");
    let item = &page["items"][0];
    assert_eq!(item["email"], "ada@example.com");
    assert_eq!(item["app_version"], "Construct 0.1.1 (261217.1)");
    assert_eq!(item["system"], "macOS 15.2");
    assert_eq!(item["page"], "Settings");

    // Absent, null or blank is none.
    let bare = format!("{tag}-bare");
    let (status, _) = send(
        &service,
        &json!({"text": "bare", "name": bare, "source": "phone", "email": null, "page": "  "}),
    );
    assert_eq!(status, 201);
    let (_, page) = list(&service, &filter(&format!("name eq '{bare}'")), Some(TOKEN));
    let item = &page["items"][0];
    for field in ["email", "app_version", "system", "page"] {
        assert_eq!(item[field], Value::Null, "{field}");
    }
}

#[test]
#[ignore = "needs Postgres"]
fn a_bad_email_or_a_context_past_its_limit_gets_400_and_is_not_kept() {
    let dir = TempDir::new("context-invalid");
    let service = Service::start(&dir);
    let marker = marker("context-rejected");

    let text = |rest: &str| format!("{marker}{rest}");
    for body in [
        json!({"text": text("a"), "source": "phone", "email": "ada"}),
        json!({"text": text("b"), "source": "phone", "email": "ada@example"}),
        json!({"text": text("c"), "source": "phone", "email": "a da@example.com"}),
        json!({"text": text("d"), "source": "phone", "email": "ada@@example.com"}),
        json!({"text": text("e"), "source": "phone", "email": "@example.com"}),
        json!({"text": text("f"), "source": "phone", "email": format!("{}@example.com", "a".repeat(250))}),
        json!({"text": text("g"), "source": "phone", "app_version": "v".repeat(65)}),
        json!({"text": text("h"), "source": "phone", "system": "s".repeat(65)}),
        json!({"text": text("i"), "source": "phone", "page": "p".repeat(65)}),
        json!({"text": text("j"), "source": "phone", "page": "a\u{0}b"}),
    ] {
        let (status, _) = send(&service, &body);
        assert_eq!(status, 400, "{body}");
    }
    assert_eq!(count_with_marker(&marker), 0);
}

/// Makes the feedback look as if it was sent `days` ago.
fn send_back(id: &str, days: u32) {
    query(
        &format!(
            "UPDATE feedback SET created_at = now() - interval '{days} days' \
             WHERE id = $1::uuid RETURNING id"
        ),
        id,
    )
    .unwrap();
}

/// Which parts of a feedback are still kept: the text, the name, the email and the screenshot;
/// `None` when the feedback is gone.
fn kept(id: &str) -> Option<[bool; 4]> {
    let row = query(
        "SELECT text <> '' AS text, name IS NOT NULL AS name, email IS NOT NULL AS email, \
         screenshot IS NOT NULL AS screenshot FROM feedback WHERE id = $1::uuid",
        id,
    )?;
    Some(["text", "name", "email", "screenshot"].map(|column| row.try_get("", column).unwrap()))
}

/// Waits until the parts kept of a feedback are `expected`; the cleanup runs beside the requests.
fn wait_until_kept(id: &str, expected: Option<[bool; 4]>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while kept(id) != expected {
        assert!(
            std::time::Instant::now() < deadline,
            "kept {:?}, expected {expected:?}",
            kept(id)
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Sends a feedback with every part a cleanup may remove; returns its id.
fn send_full(service: &Service, marker: &str) -> String {
    let (status, body) = send(
        service,
        &json!({
            "text": format!("{marker}full"),
            "name": "Ada",
            "email": "ada@example.com",
            "source": "computer",
            "screenshot": encode(&png(100)),
        }),
    );
    assert_eq!(status, 201);
    body["id"].as_str().unwrap().to_owned()
}

#[test]
#[ignore = "needs Postgres"]
fn the_screenshot_and_the_contact_are_removed_when_they_are_old() {
    let home = TempDir::new("retention");
    let marker = marker("retention");
    let service = Service::start(&home);
    let [new, before_90, after_90, before_365, after_365] =
        [0, 89, 91, 364, 366].map(|days| (send_full(&service, &marker), days));
    for (id, days) in [&new, &before_90, &after_90, &before_365, &after_365] {
        send_back(id, *days);
    }
    service.stop();

    // The first cleanup runs when the service starts, with the periods it is shipped with.
    let service = Service::start(&home);
    wait_until_kept(&after_90.0, Some([true, true, true, false]));
    wait_until_kept(&before_365.0, Some([true, true, true, false]));
    wait_until_kept(&after_365.0, Some([true, false, false, false]));
    assert_eq!(kept(&new.0), Some([true; 4]));
    assert_eq!(kept(&before_90.0), Some([true; 4]));

    // An admin still reads the feedback, without the parts that are gone.
    let (status, _, _) = get_screenshot(&service, &after_90.0, Some(TOKEN));
    assert_eq!(status, 404);
    let (status, _, _) = get_screenshot(&service, &before_90.0, Some(TOKEN));
    assert_eq!(status, 200);
}

#[test]
#[ignore = "needs Postgres"]
fn the_cleanup_repeats_and_deletes_the_whole_feedback_only_when_asked() {
    let home = TempDir::new("retention-repeats");
    let marker = marker("retention-repeats");
    let service = Service::start_with(
        &home,
        &[
            ("APP__GEARS__FEEDBACK__CONFIG__FEEDBACK_DAYS", "5000"),
            ("APP__GEARS__FEEDBACK__CONFIG__SCREENSHOT_DAYS", "0"),
            ("APP__GEARS__FEEDBACK__CONFIG__CONTACT_DAYS", "4000"),
            ("APP__GEARS__FEEDBACK__CONFIG__CLEANUP_INTERVAL_SECS", "1"),
        ],
    );
    let [kept_whole, without_contact, deleted] =
        [3999, 4001, 5001].map(|days| (send_full(&service, &marker), days));
    for (id, days) in [&kept_whole, &without_contact, &deleted] {
        send_back(id, *days);
    }

    // They became old after the start, so a later cleanup found them.
    wait_until_kept(&deleted.0, None);
    wait_until_kept(&without_contact.0, Some([true, false, false, true]));
    assert_eq!(kept(&kept_whole.0), Some([true; 4]));
}
