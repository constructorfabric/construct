//! The model gateway with the harness set to Claude Code, against a fake `claude`.
#![cfg(unix)]
// A failed `unwrap` in a test is a failed test.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use construct_agent::claude_model::ClaudeModel;
use construct_agent::model::{ModelGateway, ModelState};
use construct_agent::settings::{Settings, Update};
use http::{Method, Request, StatusCode};
use oagw_sdk::{Body, ServiceGatewayClientV1};
use serde_json::{Value, json};
use toolkit_security::SecurityContext;

const SECRET: &str = "the-persons-own-words-4711";

struct Rig {
    base: PathBuf,
    gateway: ModelGateway,
}

impl Rig {
    /// A gateway on Claude Code whose `claude` is the shell `script`, which runs after the
    /// prompt on stdin is kept in `prompt.txt`.
    fn new(script: &str, attempt: Duration) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join(format!(
            "cb-claude-model-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("bin")).unwrap();
        let program = base.join("bin/claude");
        let body = format!(
            "#!/bin/sh\nd=\"$(dirname \"$0\")\"\necho run >> \"$d/runs.txt\"\nprintf '%s\\n' \"$@\" > \"$d/args.txt\"\npwd > \"$d/cwd.txt\"\nenv > \"$d/env.txt\"\ncat > \"$d/prompt.txt\"\n{script}\n"
        );
        fs::write(&program, body).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let settings = Settings::open(&base.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"chat":{"harness":"claude-code"}}"#).unwrap())
            .unwrap();
        let claude = ClaudeModel::new(base.join("data/model-gateway")).with_program(program);
        let gateway = ModelGateway::with_attempt_timeout(settings, ModelState::default(), attempt)
            .unwrap()
            .with_claude(claude);
        Self { base, gateway }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.base.join("bin").join(name)).unwrap_or_default()
    }

    fn runs(&self) -> usize {
        self.read("runs.txt").lines().count()
    }

    async fn call(&self, body: Value) -> http::Response<Body> {
        self.gateway
            .proxy_request(SecurityContext::anonymous(), request(&body))
            .await
            .unwrap()
    }
}

fn request(body: &Value) -> Request<Body> {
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

fn plain() -> Value {
    json!({
        "model": "model",
        "messages": [
            { "role": "system", "content": "Learn the facts." },
            { "role": "user", "content": SECRET },
        ],
    })
}

fn result(text: &str) -> String {
    format!(
        "printf '%s' '{}'",
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": text })
    )
}

const SECOND: Duration = Duration::from_secs(1);

#[tokio::test]
async fn an_answer_comes_back_as_a_chat_completion_and_the_call_is_made_safely() {
    let rig = Rig::new(&result("a fact"), SECOND);
    let response = rig.call(plain()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["choices"][0]["message"]["role"], "assistant");
    assert_eq!(body["choices"][0]["message"]["content"], "a fact");
    assert_eq!(body["choices"][0]["finish_reason"], "stop");

    // The text is on stdin, never in the arguments.
    let prompt = rig.read("prompt.txt");
    assert!(prompt.contains(SECRET) && prompt.contains("Learn the facts."));
    let args = rig.read("args.txt");
    assert!(!args.contains(SECRET));
    // One turn, no tools, no session.
    let args: Vec<&str> = args.lines().collect();
    let at = args.iter().position(|a| *a == "--tools").unwrap();
    assert_eq!(args[at + 1], "");
    assert!(args.contains(&"--no-session-persistence"));
    assert!(!args.contains(&"--bare"));
    // In the folder the reader skips.
    let cwd = fs::canonicalize(rig.base.join("data/model-gateway")).unwrap();
    assert_eq!(rig.read("cwd.txt").trim(), cwd.to_string_lossy());
    assert_eq!(rig.runs(), 1);
}

#[tokio::test]
async fn a_refusal_comes_back_as_a_refusal() {
    let script = format!(
        "printf '%s' '{}'",
        json!({ "type": "result", "subtype": "success", "is_error": false,
                "stop_reason": "refusal", "result": "I cannot help with that." })
    );
    let rig = Rig::new(&script, SECOND);
    let response = rig.call(plain()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let message = &body_json(response).await["choices"][0]["message"];
    assert_eq!(message["refusal"], "I cannot help with that.");
    assert!(message["content"].is_null());
}

#[tokio::test]
async fn a_call_that_hangs_ends_as_an_unreachable_api_does() {
    let rig = Rig::new("sleep 30", Duration::from_millis(1500));
    let started = std::time::Instant::now();
    let err = rig
        .gateway
        .proxy_request(SecurityContext::anonymous(), request(&plain()))
        .await
        .unwrap_err();
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    // Three attempts, each cut off, and the pauses between them.
    assert_eq!(rig.runs(), 3);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn a_usage_limit_is_a_429_and_is_not_retried() {
    let script = format!(
        "printf '%s' '{}'",
        json!({ "type": "result", "subtype": "success", "is_error": true,
                "result": "Claude AI usage limit reached|1900000000" })
    );
    let rig = Rig::new(&script, SECOND);
    let response = rig.call(plain()).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let body = body_json(response).await;
    assert_eq!(body["error"]["type"], "rate_limit_error");
    assert!(!body.to_string().contains(SECRET));
    assert_eq!(rig.runs(), 1);
}

#[tokio::test]
async fn a_claude_that_is_signed_out_is_a_401() {
    let rig = Rig::new(
        "echo 'Not logged in · Please run /login' >&2\nexit 1",
        SECOND,
    );
    let response = rig.call(plain()).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        body_json(response).await["error"]["type"],
        "authentication_error"
    );
}

#[tokio::test]
async fn a_failure_that_may_pass_is_tried_again() {
    let rig = Rig::new(
        &format!(
            "if [ \"$(wc -l < \"$d/runs.txt\")\" -lt 2 ]; then exit 1; fi\n{}",
            result("late")
        ),
        SECOND,
    );
    let response = rig.call(plain()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(rig.runs(), 2);
}

#[tokio::test]
async fn what_claude_cannot_do_is_a_400_and_claude_is_not_started() {
    let rig = Rig::new(&result("x"), SECOND);
    let mut with_tools = plain();
    with_tools["tools"] = json!([{ "type": "function", "function": { "name": "f" } }]);
    let mut streaming = plain();
    streaming["stream"] = json!(true);
    let mut several = plain();
    several["n"] = json!(2);
    let mut image = plain();
    image["messages"][1]["content"] = json!([{ "type": "image_url", "image_url": { "url": "x" } }]);
    for body in [with_tools, streaming, several, image] {
        let response = rig.call(body).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = body_json(response).await;
        assert_eq!(body["error"]["type"], "invalid_request_error");
        assert!(!body.to_string().contains(SECRET));
    }
    assert_eq!(rig.runs(), 0);
}

#[tokio::test]
async fn a_json_answer_is_asked_for_and_checked() {
    let schema = json!({ "type": "object", "properties": { "facts": { "type": "array" } } });
    let mut body = plain();
    body["response_format"] = json!({
        "type": "json_schema",
        "json_schema": { "name": "facts", "strict": true, "schema": schema },
    });
    // A code fence is taken off.
    let rig = Rig::new(&result("```json\n{\"facts\":[]}\n```"), SECOND);
    let response = rig.call(body.clone()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_json(response).await["choices"][0]["message"]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!({ "facts": [] })
    );
    let prompt = rig.read("prompt.txt");
    assert!(prompt.contains("JSON") && prompt.contains("\"facts\""));

    // An answer that is not JSON is never passed on as one.
    let rig = Rig::new(&result("sorry, no"), Duration::from_secs(1));
    let err = rig
        .gateway
        .proxy_request(SecurityContext::anonymous(), request(&body))
        .await
        .unwrap_err();
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert_eq!(rig.runs(), 3);
}

#[tokio::test]
async fn claude_starts_without_a_key_or_a_parent_sessions_variables() {
    let rig = Rig::new(&result("a fact"), SECOND);
    rig.call(plain()).await;
    let env = rig.read("env.txt");
    assert!(!env.contains("ANTHROPIC_API_KEY"));
    assert!(!env.contains("CLAUDECODE="));
}
