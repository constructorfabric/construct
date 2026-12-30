//! The model gateway against a fake OpenAI-compatible server on the loopback address.
#![cfg(unix)]
// A failed `unwrap` in a test is a failed test.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use construct_agent::model::{ANSWER_LIMIT, Flow, ModelGateway, ModelHealth, ModelState};
use construct_agent::settings::{Settings, Update};
use http::{Method, Request, StatusCode};
use oagw_sdk::{Body, ServiceGatewayClientV1};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use toolkit_security::SecurityContext;

const KEY: &str = "sk-test-secret-key-0123456789";

/// What the fake server saw of one request.
#[derive(Clone, Debug)]
struct Seen {
    request_line: String,
    authorization: Option<String>,
    /// The value of the header `x-model-accesskey`, when the request has it.
    access_key: Option<String>,
    body: Value,
}

type Answer = Box<dyn Fn(&Seen, usize) -> (u16, String) + Send + Sync>;

/// A server that records each request and answers with `answer(request, index)`.
async fn fake_server(answer: Answer) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let (head_end, length) = loop {
                let mut chunk = [0u8; 4096];
                let n = stream.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (pos + 4, length);
                }
                assert!(n > 0, "the client closed before the request ended");
            };
            while buf.len() < head_end + length {
                let mut chunk = [0u8; 4096];
                let n = stream.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
            let request = Seen {
                request_line: head.lines().next().unwrap().to_string(),
                authorization: head.lines().find_map(|l| {
                    l.to_lowercase()
                        .starts_with("authorization:")
                        .then(|| l.split_once(':').unwrap().1.trim().to_string())
                }),
                access_key: head.lines().find_map(|l| {
                    l.to_lowercase()
                        .starts_with("x-model-accesskey:")
                        .then(|| l.split_once(':').unwrap().1.trim().to_string())
                }),
                body: serde_json::from_slice(&buf[head_end..head_end + length]).unwrap(),
            };
            let index = {
                let mut log = log.lock().unwrap();
                log.push(request.clone());
                log.len() - 1
            };
            let (status, body) = answer(&request, index);
            let location = if (301..=308).contains(&status) {
                "Location: /v1/elsewhere\r\n"
            } else {
                ""
            };
            let response = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    (url, seen)
}

static SCRATCH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Settings in a directory of their own, with a model saved in them.
fn settings_with(base_url: &str, key: &str) -> Settings {
    let n = SCRATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("cb-gateway-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let settings = Settings::open(&dir).unwrap();
    save(&settings, base_url, "gpt-4.1", key);
    settings
}

fn save(settings: &Settings, base_url: &str, model: &str, key: &str) {
    let body = json!({ "model": { "base_url": base_url, "model": model, "api_key": key } });
    settings
        .apply(Update::parse(&body.to_string()).unwrap())
        .unwrap();
}

fn gateway(base_url: &str, key: &str) -> ModelGateway {
    gateway_with(settings_with(base_url, key), ModelState::default())
}

fn gateway_with(settings: Settings, state: ModelState) -> ModelGateway {
    ModelGateway::new(settings, state).unwrap()
}

fn context() -> SecurityContext {
    SecurityContext::anonymous()
}

/// The planner's request: a chat-completions body with a tool and a strict `json_schema`
/// answer, posted to `/{upstream_alias}`; not streaming.
fn planner_request() -> Request<Body> {
    let body = json!({
        "model": "gpt-4.1",
        "messages": [
            { "role": "system", "content": "Plan the facts." },
            { "role": "user", "content": "I work as a nurse in Lyon." },
        ],
        "tools": [{
            "type": "function",
            "function": {
                "name": "read_profile",
                "description": "Read the profile",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false },
            },
        }],
        "response_format": {
            "type": "json_schema",
            "json_schema": {
                "name": "plan",
                "strict": true,
                "schema": { "type": "object", "properties": { "steps": { "type": "array" } } },
            },
        },
    });
    Request::builder()
        .method(Method::POST)
        .uri("/model")
        .header("content-type", "application/json")
        .body(Body::Bytes(body.to_string().into()))
        .unwrap()
}

async fn body_json(response: http::Response<Body>) -> Value {
    serde_json::from_slice(&response.into_body().into_bytes().await.unwrap()).unwrap()
}

#[tokio::test]
async fn the_planner_request_reaches_the_server_with_the_key_and_the_answer_comes_back() {
    let answer =
        json!({ "choices": [{ "message": { "role": "assistant", "content": "{\"steps\":[]}" } }] });
    let reply = answer.to_string();
    let (url, seen) = fake_server(Box::new(move |_, _| (200, reply.clone()))).await;

    let response = gateway(&url, KEY)
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await, answer);

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].request_line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(
        seen[0].authorization.as_deref(),
        Some(&*format!("Bearer {KEY}"))
    );
    // The body is the planner's, unchanged.
    assert_eq!(seen[0].body["model"], "gpt-4.1");
    assert_eq!(seen[0].body["tools"][0]["function"]["name"], "read_profile");
    assert_eq!(seen[0].body["response_format"]["type"], "json_schema");
    assert_eq!(
        seen[0].body["response_format"]["json_schema"]["strict"],
        true
    );
    assert!(seen[0].body.get("stream").is_none());
}

#[tokio::test]
async fn a_named_header_carries_the_key_and_no_authorization_goes_out() {
    let (url, seen) = fake_server(Box::new(|_, _| (200, "{}".to_string()))).await;
    let settings = settings_with(&url, KEY);
    let body = json!({ "model": { "key_header": "X-Model-AccessKey" } });
    settings
        .apply(Update::parse(&body.to_string()).unwrap())
        .unwrap();

    let response = gateway_with(settings, ModelState::default())
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].access_key.as_deref(), Some(KEY));
    assert_eq!(seen[0].authorization, None);
}

#[tokio::test]
async fn a_new_header_name_clears_a_refusal_of_the_old_one() {
    let (url, seen) = fake_server(Box::new(|request, _| {
        if request.access_key.is_some() {
            (200, "{}".to_string())
        } else {
            (401, json!({ "error": { "message": "no" } }).to_string())
        }
    }))
    .await;
    let state = ModelState::default();
    let settings = settings_with(&url, KEY);
    let gateway = gateway_with(settings.clone(), state.clone());
    // Bearer is refused by this server, so the state says so.
    let first = gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(state.health(&settings.model()), ModelHealth::KeyRejected);

    // The same key under the header this server wants is not the refused request any more.
    let body = json!({ "model": { "key_header": "x-model-accesskey" } });
    settings
        .apply(Update::parse(&body.to_string()).unwrap())
        .unwrap();
    assert_eq!(state.health(&settings.model()), ModelHealth::Configured);
    let second = gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn an_empty_header_name_sends_the_bearer_key() {
    let (url, seen) = fake_server(Box::new(|_, _| (200, "{}".to_string()))).await;
    let settings = settings_with(&url, KEY);
    // A header set once, then emptied: back to Authorization.
    for name in ["X-Model-AccessKey", ""] {
        let body = json!({ "model": { "key_header": name } });
        settings
            .apply(Update::parse(&body.to_string()).unwrap())
            .unwrap();
    }

    gateway_with(settings, ModelState::default())
        .proxy_request(context(), planner_request())
        .await
        .unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(
        seen[0].authorization.as_deref(),
        Some(&*format!("Bearer {KEY}"))
    );
    assert_eq!(seen[0].access_key, None);
}

#[tokio::test]
async fn a_rejected_key_is_shown_once_and_not_retried_and_the_state_recovers() {
    // The API rejects the first call and accepts the second: the key was changed upstream.
    let (url, seen) = fake_server(Box::new(|_, index| {
        if index == 0 {
            // A real API quotes a part of the key it was given.
            (
                401,
                json!({ "error": { "message": "Incorrect API key provided: sk-wrong" } })
                    .to_string(),
            )
        } else {
            (200, "{}".to_string())
        }
    }))
    .await;

    let state = ModelState::default();
    let settings = settings_with(&url, "sk-wrong");
    let gateway = gateway_with(settings.clone(), state.clone());
    let response = gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    // The user is told: `status` shows the key is rejected. Construct reads a 401 as a refusal.
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(state.health(&settings.model()), ModelHealth::KeyRejected);
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "a refused key is not sent again"
    );

    // A new key clears the state at once, and the next call with it is accepted.
    save(&settings, &url, "gpt-4.1", "sk-right");
    assert_eq!(state.health(&settings.model()), ModelHealth::Configured);
    let again = gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    assert_eq!(state.health(&settings.model()), ModelHealth::Configured);
    assert_eq!(
        seen.lock().unwrap()[1].authorization.as_deref(),
        Some("Bearer sk-right")
    );
}

#[tokio::test]
async fn a_server_error_is_retried_and_the_later_answer_is_used() {
    let (url, seen) = fake_server(Box::new(|_, index| {
        if index < 2 {
            (503, "{}".to_string())
        } else {
            (200, json!({ "ok": true }).to_string())
        }
    }))
    .await;

    let response = gateway(&url, KEY)
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await, json!({ "ok": true }));
    assert_eq!(seen.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_server_that_keeps_failing_ends_in_the_status_after_three_attempts() {
    let (url, seen) = fake_server(Box::new(|_, _| (429, "{}".to_string()))).await;
    let response = gateway(&url, KEY)
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(seen.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_server_that_is_not_there_is_unavailable() {
    // A port nothing listens on: bind, note the port, drop.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let err = gateway(&format!("http://127.0.0.1:{port}/v1"), KEY)
        .proxy_request(context(), planner_request())
        .await
        .unwrap_err();
    assert!(!format!("{err:?}").contains(KEY));
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
}

#[tokio::test]
async fn only_post_model_is_served_and_the_other_calls_are_not_implemented() {
    let (url, seen) = fake_server(Box::new(|_, _| (200, "{}".to_string()))).await;
    let gateway = gateway(&url, KEY);
    let other = Request::builder()
        .method(Method::POST)
        .uri("/elsewhere")
        .body(Body::Empty)
        .unwrap();
    assert!(gateway.proxy_request(context(), other).await.is_err());
    assert!(
        gateway
            .get_upstream(context(), uuid::Uuid::nil())
            .await
            .is_err()
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_server_that_never_answers_is_tried_three_times_and_is_unavailable() {
    // Accepts every connection, reads nothing back and never answers.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let accepted = Arc::new(Mutex::new(0usize));
    let count = accepted.clone();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            *count.lock().unwrap() += 1;
            held.push(stream);
        }
    });

    let state = ModelState::default();
    let settings = settings_with(&url, KEY);
    let gateway = ModelGateway::with_attempt_timeout(
        settings.clone(),
        state.clone(),
        std::time::Duration::from_secs(1),
    )
    .unwrap();
    let started = std::time::Instant::now();
    let err = gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap_err();
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert_eq!(*accepted.lock().unwrap(), 3);
    // Three calls of one second each, and the pauses between them: bounded, not hung.
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    // A hung API is not a rejected key.
    assert_eq!(state.health(&settings.model()), ModelHealth::Configured);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_read_of_the_sessions_has_longer_for_an_answer_than_the_other_calls() {
    for (flow, answers, asked) in [(Flow::SessionNotes, true, 1), (Flow::Labeller, false, 3)] {
        let (url, seen) = fake_server(Box::new(|_, _| {
            std::thread::sleep(std::time::Duration::from_secs(2));
            (200, "{}".into())
        }))
        .await;
        let gateway = ModelGateway::with_attempt_timeout(
            settings_with(&url, KEY),
            ModelState::default(),
            std::time::Duration::from_secs(1),
        )
        .unwrap()
        .with_flow(flow);
        let reply = gateway.proxy_request(context(), planner_request()).await;
        assert_eq!(reply.is_ok(), answers, "{flow:?}");
        assert!(seen.lock().unwrap().len() <= asked, "{flow:?}");
    }
}

#[tokio::test]
async fn an_answer_over_the_limit_is_cut_and_never_read_whole() {
    let big = "x".repeat(2 * ANSWER_LIMIT);
    let (url, _) = fake_server(Box::new(move |_, _| (200, big.clone()))).await;
    let response = gateway(&url, KEY)
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    let body = response.into_body().into_bytes().await.unwrap();
    // One byte over the limit: enough for the caller to see that the answer is too large.
    assert_eq!(body.len(), ANSWER_LIMIT + 1);
}

#[tokio::test]
async fn a_redirect_is_returned_as_it_is_and_the_key_is_not_sent_again() {
    let (url, seen) = fake_server(Box::new(|_, _| (302, String::new()))).await;
    let response = gateway(&url, KEY)
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FOUND);
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "the redirect is not followed"
    );
}

#[tokio::test]
async fn a_change_in_the_settings_reaches_the_next_call_without_a_restart() {
    let (url, seen) = fake_server(Box::new(|_, _| (200, "{}".to_string()))).await;
    let settings = settings_with(&url, "sk-first");
    let gateway = gateway_with(settings.clone(), ModelState::default());
    gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();

    save(&settings, &url, "gpt-next", "sk-second");
    gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].authorization.as_deref(), Some("Bearer sk-first"));
    assert_eq!(seen[1].authorization.as_deref(), Some("Bearer sk-second"));
    // The planner's request names the model it was started with; the saved name is sent.
    assert_eq!(seen[0].body["model"], "gpt-4.1");
    assert_eq!(seen[1].body["model"], "gpt-next");
    assert_eq!(seen[1].body["tools"][0]["function"]["name"], "read_profile");
}

#[tokio::test]
async fn without_a_complete_model_no_request_is_made() {
    let (url, seen) = fake_server(Box::new(|_, _| (200, "{}".to_string()))).await;
    let settings = settings_with(&url, KEY);
    let state = ModelState::default();
    let gateway = gateway_with(settings.clone(), state.clone());
    settings
        .apply(Update::parse(r#"{"model":{"remove_key":true}}"#).unwrap())
        .unwrap();
    let err = gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap_err();
    assert!(!format!("{err:?}").contains(KEY));
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(state.health(&settings.model()), ModelHealth::NotConfigured);
}

#[tokio::test]
async fn status_shows_key_rejected_after_a_refusal_and_configured_after_a_new_key() {
    use construct_agent::ipc::Server;

    let (url, _) = fake_server(Box::new(|_, index| {
        if index == 0 {
            (401, "{}".to_string())
        } else {
            (200, "{}".to_string())
        }
    }))
    .await;
    let settings = settings_with(&url, "sk-wrong");
    let state = ModelState::default();
    let gateway = gateway_with(settings.clone(), state.clone());
    let path = std::env::temp_dir()
        .join(format!("cb-gateway-status-{}", std::process::id()))
        .join("construct")
        .join("agent.sock");
    let server = Server::bind(&path)
        .unwrap()
        .with_settings(settings.clone())
        .with_model(state);
    std::thread::spawn(move || server.serve());
    let status = |path: std::path::PathBuf| async move {
        let reply =
            tokio::task::spawn_blocking(move || construct_agent::ipc::query_status(&path).unwrap())
                .await
                .unwrap();
        serde_json::from_str::<Value>(&reply).unwrap()
    };

    assert_eq!(status(path.clone()).await["model_state"], "configured");
    gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    let refused = status(path.clone()).await;
    assert_eq!(refused["model_state"], "key_rejected");
    // `model` stays the name.
    assert_eq!(refused["model"], "gpt-4.1");
    assert!(!refused.to_string().contains("sk-wrong"));

    save(&settings, &url, "gpt-4.1", "sk-right");
    assert_eq!(status(path.clone()).await["model_state"], "configured");
    gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(status(path.clone()).await["model_state"], "configured");
    let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
}

#[tokio::test]
async fn the_same_key_refused_and_then_accepted_is_configured_again() {
    let (url, _) = fake_server(Box::new(|_, index| {
        if index == 0 {
            (401, "{}".to_string())
        } else {
            (200, "{}".to_string())
        }
    }))
    .await;
    let settings = settings_with(&url, KEY);
    let state = ModelState::default();
    let gateway = gateway_with(settings.clone(), state.clone());
    gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(state.health(&settings.model()), ModelHealth::KeyRejected);
    // Nothing is saved in between: the API accepts the same key now.
    gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(state.health(&settings.model()), ModelHealth::Configured);
}

#[tokio::test]
async fn an_address_in_a_hand_edited_file_that_would_send_the_key_in_the_clear_is_not_used() {
    let n = SCRATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("cb-gateway-edited-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({
        "version": 1,
        "model": { "base_url": "http://example.com/v1", "model": "m", "api_key": KEY },
    });
    std::fs::write(dir.join("settings.json"), file.to_string()).unwrap();
    let settings = Settings::open(&dir).unwrap();
    let state = ModelState::default();
    let gateway = gateway_with(settings.clone(), state.clone());
    let err = gateway
        .proxy_request(context(), planner_request())
        .await
        .unwrap_err();
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert_eq!(state.health(&settings.model()), ModelHealth::NotConfigured);
}

/// What the API answers to function tools next to a reasoning effort on `/chat/completions`.
const TOOLS_WITH_REASONING: &str = r#"{"error":{"message":"Function tools with reasoning_effort are not supported for gpt-6-sol in /v1/chat/completions. To use function tools, use /v1/responses or set reasoning_effort to 'none'.","type":"invalid_request_error","param":"reasoning_effort","code":null}}"#;

/// A server that refuses tools unless the request says `reasoning_effort: "none"`.
async fn server_that_refuses_tools_with_reasoning() -> (String, Arc<Mutex<Vec<Seen>>>) {
    fake_server(Box::new(|request, _| {
        if request.body["reasoning_effort"] == "none" {
            (200, json!({ "ok": true }).to_string())
        } else {
            (400, TOOLS_WITH_REASONING.to_string())
        }
    }))
    .await
}

#[tokio::test]
async fn a_refusal_of_tools_with_reasoning_is_answered_with_none_and_remembered() {
    let (url, seen) = server_that_refuses_tools_with_reasoning().await;
    let gateway = gateway(&url, KEY);

    for _ in 0..2 {
        let response = gateway
            .proxy_request(context(), planner_request())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_json(response).await, json!({ "ok": true }));
    }

    // The first call is refused and sent again; the second goes out with `none` at once.
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[0].body.get("reasoning_effort").is_none());
    assert_eq!(seen[1].body["reasoning_effort"], "none");
    assert_eq!(seen[2].body["reasoning_effort"], "none");
    // The request is otherwise the planner's.
    assert_eq!(seen[1].body["tools"][0]["function"]["name"], "read_profile");
    assert_eq!(seen[1].body["response_format"]["type"], "json_schema");
}

#[tokio::test]
async fn a_refusal_that_none_does_not_cure_is_passed_on_after_one_more_request() {
    let (url, seen) = fake_server(Box::new(|_, _| (400, TOOLS_WITH_REASONING.to_string()))).await;

    let response = gateway(&url, KEY)
        .proxy_request(context(), planner_request())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_request_without_tools_is_not_sent_again_after_that_refusal() {
    let (url, seen) = server_that_refuses_tools_with_reasoning().await;
    let body = json!({ "model": "gpt-4.1", "messages": [{ "role": "user", "content": "hi" }] });
    let request = Request::builder()
        .method(Method::POST)
        .uri("/model")
        .body(Body::Bytes(body.to_string().into()))
        .unwrap();

    let response = gateway(&url, KEY)
        .proxy_request(context(), request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_label_is_asked_as_a_plain_completion_and_its_text_is_read_back() {
    use construct_agent::activity::label::{Answer, Ask};

    let answer = json!({ "choices": [{ "message": { "role": "assistant", "content": "[]" } }] });
    let reply = answer.to_string();
    let (url, seen) = fake_server(Box::new(move |_, _| (200, reply.clone()))).await;

    let text = gateway(&url, KEY).ask("Label it.", "A session.").await;
    assert_eq!(text, Answer::Text("[]".to_owned()));

    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].request_line, "POST /v1/chat/completions HTTP/1.1");
        assert_eq!(seen[0].body["model"], "gpt-4.1");
        assert!(seen[0].body.get("temperature").is_none());
        assert_eq!(seen[0].body.as_object().unwrap().len(), 2);
        assert!(seen[0].body.get("tools").is_none());
        assert_eq!(seen[0].body["messages"][0]["content"], "Label it.");
        assert_eq!(seen[0].body["messages"][1]["content"], "A session.");
    }

    // A request the model will not take is a refusal of this session; a rejected key is no
    // answer for any; a reply with no text is a refusal.
    let (url, _) = fake_server(Box::new(|_, _| (400, "{}".to_owned()))).await;
    assert_eq!(gateway(&url, KEY).ask("s", "u").await, Answer::Refused);
    for (status, answer) in [
        (401, Answer::Unavailable),
        (403, Answer::Unavailable),
        (404, Answer::Unavailable),
        (408, Answer::Unavailable),
        (413, Answer::Refused),
        (422, Answer::Refused),
        // Tried three times and still failing: the server, not this session.
        (500, Answer::Unavailable),
    ] {
        let (url, _) = fake_server(Box::new(move |_, _| (status, "{}".to_owned()))).await;
        assert_eq!(gateway(&url, KEY).ask("s", "u").await, answer, "{status}");
    }
    // A reply that is not JSON is not a model's: the address is wrong.
    let (url, _) = fake_server(Box::new(|_, _| (200, "<html>".to_owned()))).await;
    assert_eq!(gateway(&url, KEY).ask("s", "u").await, Answer::Unavailable);
    let empty = json!({ "choices": [{ "message": { "role": "assistant", "content": null } }] });
    let (url, _) = fake_server(Box::new(move |_, _| (200, empty.to_string()))).await;
    assert_eq!(gateway(&url, KEY).ask("s", "u").await, Answer::Refused);
}

#[tokio::test]
async fn a_parameter_the_model_does_not_support_is_dropped_on_one_more_request_and_is_no_refusal() {
    use construct_agent::activity::label::{Answer, ask_with_body, request_body};

    let refusal = json!({ "error": {
        "message": "Unsupported value: 'temperature' does not support 0 with this model.",
        "type": "invalid_request_error",
        "param": "temperature",
        "code": "unsupported_value",
    } })
    .to_string();
    let reply =
        json!({ "choices": [{ "message": { "role": "assistant", "content": "[]" } }] }).to_string();
    let (url, seen) = fake_server(Box::new(move |request, _| {
        if request.body.get("temperature").is_some() {
            (400, refusal.clone())
        } else {
            (200, reply.clone())
        }
    }))
    .await;

    let mut body = request_body("gpt-5", "s", "u");
    body["temperature"] = json!(0);
    assert_eq!(
        ask_with_body(&gateway(&url, KEY), body).await,
        Answer::Text("[]".to_owned())
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].body.get("temperature").is_none());
    assert_eq!(seen[1].body["messages"][1]["content"], "u");
}

#[tokio::test]
async fn the_retry_without_a_parameter_happens_once_and_any_other_400_is_a_refusal() {
    use construct_agent::activity::label::{Answer, ask_with_body, request_body};

    // Two parameters refused one after the other: the second refusal stands.
    let (url, seen) = fake_server(Box::new(|request, _| {
        let param = if request.body.get("temperature").is_some() {
            "temperature"
        } else {
            "top_p"
        };
        (
            400,
            json!({ "error": { "code": "unsupported_parameter", "param": param,
                "message": "Unsupported parameter" } })
            .to_string(),
        )
    }))
    .await;
    let mut body = request_body("m", "s", "u");
    body["temperature"] = json!(0);
    body["top_p"] = json!(1);
    assert_eq!(
        ask_with_body(&gateway(&url, KEY), body).await,
        Answer::Refused
    );
    assert_eq!(seen.lock().unwrap().len(), 2);

    // A request that is too long is a refusal of the session, and is sent once.
    let (url, seen) = fake_server(Box::new(|_, _| {
        (
            400,
            json!({ "error": { "code": "context_length_exceeded", "param": "messages",
                "message": "This model's maximum context length is exceeded." } })
            .to_string(),
        )
    }))
    .await;
    let mut body = request_body("m", "s", "u");
    body["temperature"] = json!(0);
    assert_eq!(
        ask_with_body(&gateway(&url, KEY), body).await,
        Answer::Refused
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_message_that_names_the_parameter_retries_once_and_a_400_that_is_not_json_is_a_refusal() {
    use construct_agent::activity::label::{Answer, ask_with_body, request_body};

    let reply =
        json!({ "choices": [{ "message": { "role": "assistant", "content": "[]" } }] }).to_string();
    let (url, seen) = fake_server(Box::new(move |request, _| {
        if request.body.get("temperature").is_some() {
            (
                400,
                json!({ "error": { "message": "Unsupported parameter: 'temperature'" } })
                    .to_string(),
            )
        } else {
            (200, reply.clone())
        }
    }))
    .await;
    let mut body = request_body("m", "s", "u");
    body["temperature"] = json!(0);
    assert_eq!(
        ask_with_body(&gateway(&url, KEY), body).await,
        Answer::Text("[]".to_owned())
    );
    assert_eq!(seen.lock().unwrap().len(), 2);

    let (url, seen) = fake_server(Box::new(|_, _| (400, "<html>bad</html>".to_owned()))).await;
    let mut body = request_body("m", "s", "u");
    body["temperature"] = json!(0);
    assert_eq!(
        ask_with_body(&gateway(&url, KEY), body).await,
        Answer::Refused
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
}
