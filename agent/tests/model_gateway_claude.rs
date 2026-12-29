//! The model gateway with the harness set to Claude Code, against a fake `claude`.
#![cfg(unix)]
// A failed `unwrap` in a test is a failed test.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use connectors::{Author, Role, Turn};
use construct_agent::claude_code::Search;
use construct_agent::claude_model::ClaudeModel;
use construct_agent::model::{Flow, ModelGateway, ModelState};
use construct_agent::settings::{Settings, Update};
use construct_agent::spend::{Spend, WINDOW};
use construct_agent::suggest::store::Suggestions;
use construct_agent::suggest::{Config, Suggester};
use http::{Method, Request, StatusCode};
use oagw_sdk::{Body, ServiceGatewayClientV1};
use serde_json::{Value, json};
use toolkit_security::SecurityContext;

mod common;

use common::step_clock::StepClock;

const SECRET: &str = "the-persons-own-words-4711";
const PROFILE: &str = "the-persons-profile-2093";

struct Rig {
    base: PathBuf,
    gateway: ModelGateway,
    settings: Settings,
    /// What the calls cost, on `clock`.
    state: ModelState,
    clock: Arc<StepClock>,
    claude: ClaudeModel,
}

impl Rig {
    /// A gateway on Claude Code whose `claude` is the shell `script`, which runs after the
    /// prompt on stdin is kept in `prompt.txt` and the system prompt file in `system.txt`.
    fn new(script: &str, attempt: Duration) -> Self {
        Self::build(script, attempt, "claude-code", None)
    }

    /// As [`Rig::new`], with the harness `harness` and `claude` looked for as `search` says (its
    /// environment is what `claude` starts with, less the scrubbed variables).
    fn build(script: &str, attempt: Duration, harness: &str, search: Option<Search>) -> Self {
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
            "#!/bin/sh\nd=\"$(dirname \"$0\")\"\necho run >> \"$d/runs.txt\"\nprintf '%s\\n' \"$@\" > \"$d/args.txt\"\npwd > \"$d/cwd.txt\"\nenv > \"$d/env.txt\"\ncat > \"$d/prompt.txt\"\nrm -f \"$d/system.txt\"\nprev=\nfor a in \"$@\"; do [ \"$prev\" = --system-prompt-file ] && cp \"$a\" \"$d/system.txt\" && ls -l \"$a\" > \"$d/system-mode.txt\"; prev=\"$a\"; done\n{script}\n"
        );
        fs::write(&program, body).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let settings = Settings::open(&base.join("config")).unwrap();
        let update = json!({ "chat": { "harness": harness } });
        settings
            .apply(Update::parse(&update.to_string()).unwrap())
            .unwrap();
        let mut claude = ClaudeModel::new(base.join("data/model-gateway")).with_program(program);
        if let Some(search) = search {
            claude = claude.with_search(search);
        }
        let clock = Arc::new(StepClock(Mutex::new(
            SystemTime::UNIX_EPOCH + Duration::from_hours(500_000),
        )));
        let state = ModelState::default().with_spend(Spend::with_clock(clock.clone()));
        let gateway = ModelGateway::with_attempt_timeout(settings.clone(), state.clone(), attempt)
            .unwrap()
            .with_claude(claude.clone());
        Self {
            base,
            gateway,
            settings,
            state,
            clock,
            claude,
        }
    }

    /// Another gateway of the rig, for `flow`: it shares the settings, `claude` and the spend.
    fn gateway_for(&self, flow: Flow) -> ModelGateway {
        ModelGateway::with_attempt_timeout(self.settings.clone(), self.state.clone(), SECOND)
            .unwrap()
            .with_flow(flow)
            .with_claude(self.claude.clone())
    }

    /// The most that background work may spend in an hour, in dollars, as Settings holds it.
    fn cap(&self, dollars: f64) {
        let update = json!({ "chat": { "spend_cap_usd_per_hour": dollars } });
        self.settings
            .apply(Update::parse(&update.to_string()).unwrap())
            .unwrap();
    }

    /// The rig with its calls made as `flow`.
    fn with_flow(self, flow: Flow) -> Self {
        Self {
            gateway: self.gateway.with_flow(flow),
            ..self
        }
    }

    /// Chooses `models` in Settings, as `{"<flow>": "<model>"}`.
    fn choose(&self, models: &Value) {
        let update = json!({ "chat": { "models": models } });
        self.settings
            .apply(Update::parse(&update.to_string()).unwrap())
            .unwrap();
    }

    /// The value `claude` was given for `flag` in the last run.
    fn arg(&self, flag: &str) -> Option<String> {
        let args = self.read("args.txt");
        let mut args = args.lines();
        args.find(|a| *a == flag)?;
        args.next().map(str::to_owned)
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

/// `body` with one function tool, as Construct's planner sends its tools.
fn with_tools(mut body: Value) -> Value {
    body["tools"] = json!([{
        "type": "function",
        "function": {
            "name": "add_fact",
            "description": "Add a fact about the person.",
            "parameters": {
                "type": "object",
                "properties": { "text": { "type": "string" } },
                "required": ["text"],
            },
        },
    }]);
    body["max_completion_tokens"] = json!(4000);
    body
}

/// A call with tools as Construct's planner makes it: the person's words in the record, then the
/// profile, in the first turn.
fn planned() -> Value {
    let mut body = with_tools(plain());
    body["messages"][1]["content"] = json!(format!(
        "<record>\n{SECRET}\n</record>\n\n<profile>\n{PROFILE}\n</profile>"
    ));
    body
}

/// The second round of a call with tools: the first round's call of `add_fact` and its result.
fn after_a_call() -> Value {
    let mut body = planned();
    let messages = body["messages"].as_array_mut().unwrap();
    messages.push(json!({
        "role": "assistant",
        "content": null,
        "tool_calls": [{
            "id": "call_first",
            "type": "function",
            "function": { "name": "add_fact", "arguments": "{\"text\":\"drinks tea\"}" },
        }],
    }));
    messages.push(json!({ "role": "tool", "tool_call_id": "call_first", "content": "stored" }));
    body
}

#[tokio::test]
async fn a_call_with_tools_comes_back_as_tool_calls_and_its_result_leads_to_the_final_text() {
    let calls =
        json!({ "tool_calls": [{ "name": "add_fact", "arguments": { "text": "drinks tea" } }] });
    let rig = Rig::new(&result(&calls.to_string()), SECOND);
    let response = rig.call(planned()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let choice = &body["choices"][0];
    assert_eq!(choice["finish_reason"], "tool_calls");
    assert!(choice["message"]["content"].is_null());
    let call = &choice["message"]["tool_calls"][0];
    assert_eq!(call["type"], "function");
    assert_eq!(call["function"]["name"], "add_fact");
    assert!(call["id"].as_str().unwrap().starts_with("call_"));
    // The arguments are a JSON text, as an OpenAI-compatible API gives them.
    let arguments: Value =
        serde_json::from_str(call["function"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(arguments, json!({ "text": "drinks tea" }));
    // Construct's planner counts the tokens of every round.
    assert!(body["usage"]["prompt_tokens"].is_u64());
    // Claude Code is told the function, the two forms of the answer and the profile in the system
    // prompt, which only this user can read, and the record on stdin.
    let first_system = rig.read("system.txt");
    for part in [
        "<functions>",
        "add_fact",
        "Add a fact about the person.",
        "\"final\"",
        "Learn the facts.",
        PROFILE,
    ] {
        assert!(first_system.contains(part), "{part}");
    }
    assert!(!first_system.contains(SECRET));
    assert!(rig.read("system-mode.txt").starts_with("-rw-------"));
    let prompt = rig.read("prompt.txt");
    assert!(prompt.contains(SECRET) && !prompt.contains(PROFILE));
    let args = rig.read("args.txt");
    assert!(!args.contains(SECRET) && !args.contains(PROFILE));

    let rig = Rig::new(&result("{\"final\":\"done\"}"), SECOND);
    let response = rig.call(after_a_call()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let choice = &body_json(response).await["choices"][0];
    assert_eq!(choice["finish_reason"], "stop");
    assert_eq!(choice["message"]["content"], "done");
    assert!(choice["message"].get("tool_calls").is_none());
    // The next round has the same system prompt, so Claude Code reads it from the cache; the
    // record, the earlier call and its result go on stdin.
    assert_eq!(rig.read("system.txt"), first_system);
    let prompt = rig.read("prompt.txt");
    for part in [SECRET, "call_first", "drinks tea", "Tool result", "stored"] {
        assert!(prompt.contains(part), "{part}");
    }
    assert!(!prompt.contains(PROFILE) && !prompt.contains("<functions>"));
    // The system prompt file is removed after the run.
    let left: Vec<_> = fs::read_dir(rig.base.join("data/model-gateway"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn a_system_prompt_left_by_an_agent_that_stopped_during_a_run_is_removed_by_the_next_run() {
    let rig = Rig::new(&result("{\"final\":\"done\"}"), SECOND);
    let folder = rig.base.join("data/model-gateway");
    fs::create_dir_all(&folder).unwrap();
    // Process 1 is never this agent.
    fs::write(folder.join(".system-1-0.txt"), SECRET).unwrap();
    fs::write(folder.join("other.txt"), "kept").unwrap();
    // The gateway runs in this process: a file of its own may belong to a run that goes on.
    let running = format!(".system-{}-999999.txt", std::process::id());
    fs::write(folder.join(&running), "running").unwrap();
    let response = rig.call(after_a_call()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let mut left: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [running, "other.txt".to_owned()]);
}

#[tokio::test]
async fn a_system_prompt_that_cannot_be_written_fails_the_call_and_claude_does_not_run() {
    let rig = Rig::new(&result("{\"final\":\"done\"}"), SECOND);
    let folder = rig.base.join("data/model-gateway");
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    let err = rig
        .gateway
        .proxy_request(SecurityContext::anonymous(), request(&after_a_call()))
        .await
        .unwrap_err();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert_eq!(rig.runs(), 0);
}

#[tokio::test]
async fn a_call_that_does_not_fit_the_offered_functions_is_tried_again_and_never_passed_on() {
    let mut required = with_tools(plain());
    required["tool_choice"] = json!("required");
    for (answer, body) in [
        // A function that was not offered, with arguments that would fit the one that was.
        (
            json!({ "tool_calls": [{ "name": "drop_table", "arguments": { "text": "x" } }] }),
            with_tools(plain()),
        ),
        // Arguments that do not fit the parameters.
        (
            json!({ "tool_calls": [{ "name": "add_fact", "arguments": { "text": 5 } }] }),
            with_tools(plain()),
        ),
        // Neither form.
        (json!({ "answer": "x" }), with_tools(plain())),
        // The final text while a call is required.
        (json!({ "final": "done" }), required.clone()),
    ] {
        let rig = Rig::new(&result(&answer.to_string()), SECOND);
        let err = rig
            .gateway
            .proxy_request(SecurityContext::anonymous(), request(&body))
            .await
            .unwrap_err();
        assert!(
            matches!(
                oagw_sdk::ServiceGatewayError::from(err),
                oagw_sdk::ServiceGatewayError::Unavailable { .. }
            ),
            "{answer}"
        );
        assert_eq!(rig.runs(), 3, "{answer}");
    }
}

#[tokio::test]
async fn with_tool_choice_none_the_tools_are_not_offered() {
    let mut body = with_tools(plain());
    body["tool_choice"] = json!("none");
    let rig = Rig::new(&result("a plain answer"), SECOND);
    let response = rig.call(body).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body_json(response).await["choices"][0]["message"]["content"],
        "a plain answer"
    );
    assert!(!rig.read("prompt.txt").contains("<functions>"));
}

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
    // With no functions, there is no system prompt file.
    assert!(!args.contains("--system-prompt-file"));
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
async fn each_flow_runs_on_its_model_and_a_model_chosen_in_settings_is_used_from_the_next_call() {
    // The planner is the gateway's own flow; the others are set by their callers.
    let planner = Rig::new(&result("a fact"), SECOND);
    planner.call(plain()).await;
    assert_eq!(planner.arg("--model").as_deref(), Some("sonnet"));
    for (flow, model) in [
        (Flow::Suggestions, "sonnet"),
        (Flow::Labeller, "haiku"),
        (Flow::Recommendations, "opus"),
        (Flow::SessionNotes, "sonnet"),
        (Flow::Profile, "opus"),
        (Flow::MemoryMatch, "opus"),
    ] {
        let rig = Rig::new(&result("a fact"), SECOND).with_flow(flow);
        rig.call(plain()).await;
        assert_eq!(rig.arg("--model").as_deref(), Some(model), "{flow:?}");
    }

    let rig = Rig::new(&result("a fact"), SECOND).with_flow(Flow::Labeller);
    rig.choose(&json!({ "labeller": "opus" }));
    rig.call(plain()).await;
    assert_eq!(rig.arg("--model").as_deref(), Some("opus"));
    // Another flow's choice is not this one's.
    rig.choose(&json!({ "suggestions": "haiku" }));
    rig.call(plain()).await;
    assert_eq!(rig.arg("--model").as_deref(), Some("opus"));
    rig.choose(&json!({ "labeller": "sonnet" }));
    rig.call(plain()).await;
    assert_eq!(rig.arg("--model").as_deref(), Some("sonnet"));
    assert_eq!(rig.runs(), 3);
}

#[tokio::test]
async fn a_model_the_account_cannot_use_falls_back_to_the_accounts_default_and_is_not_asked_again()
{
    // This `claude` refuses Opus, as it does for an account that may not use it.
    let refused = json!({
        "type": "result", "subtype": "success", "is_error": true,
        "api_error_status": 404, "api_error_type": "not_found_error",
        "result": "There is an issue with the selected model (opus). It may not exist or you may not have access to it.",
    });
    let script = format!(
        "if grep -qx opus \"$d/args.txt\"; then printf '%s' '{refused}'; else {}; fi",
        result("a label")
    );
    let rig = Rig::new(&script, SECOND).with_flow(Flow::Labeller);
    rig.choose(&json!({ "labeller": "opus" }));

    let body = body_json(rig.call(plain()).await).await;
    assert_eq!(body["choices"][0]["message"]["content"], "a label");
    // Asked for Opus once, then at once on the account's default model.
    assert_eq!(rig.runs(), 2);
    assert_eq!(rig.arg("--model"), None);

    // The next call does not ask for Opus again.
    let body = body_json(rig.call(plain()).await).await;
    assert_eq!(body["choices"][0]["message"]["content"], "a label");
    assert_eq!(rig.runs(), 3);
    assert_eq!(rig.arg("--model"), None);

    // Another model is still asked for.
    rig.choose(&json!({ "labeller": "sonnet" }));
    rig.call(plain()).await;
    assert_eq!(rig.runs(), 4);
    assert_eq!(rig.arg("--model").as_deref(), Some("sonnet"));
}

#[tokio::test]
async fn a_model_is_remembered_as_refused_only_once_the_accounts_default_has_answered() {
    // This `claude` refuses every model, the default too, until the file `fixed` appears.
    let refused = json!({
        "type": "result", "subtype": "success", "is_error": true,
        "api_error_status": 404, "api_error_type": "not_found_error",
        "result": "There is an issue with the selected model.",
    });
    let script = format!(
        "if [ -e \"$d/fixed\" ]; then {}; else printf '%s' '{refused}'; fi",
        result("a label")
    );
    let rig = Rig::new(&script, SECOND).with_flow(Flow::Labeller);
    rig.choose(&json!({ "labeller": "opus" }));
    // Each attempt asks for Opus, then for the default, and neither answers.
    let failed = rig
        .gateway
        .proxy_request(SecurityContext::anonymous(), request(&plain()))
        .await;
    assert!(failed.is_err());
    assert_eq!(rig.runs(), 6);
    fs::write(rig.base.join("bin/fixed"), "").unwrap();
    let body = body_json(rig.call(plain()).await).await;
    assert_eq!(body["choices"][0]["message"]["content"], "a label");
    // Nothing was remembered: the chosen model is still asked for.
    assert_eq!(rig.arg("--model").as_deref(), Some("opus"));
}

/// A result of `claude` with the fields of `run` and the usage `usage`.
fn spending(run: &Value, usage: &Value) -> String {
    let mut result = json!({ "type": "result", "subtype": "success", "is_error": false,
        "usage": usage, "total_cost_usd": 0.25,
        "modelUsage": { "claude-opus-5-5": { "costUSD": 0.25 } } });
    for (field, value) in run.as_object().unwrap() {
        result[field] = value.clone();
    }
    format!("printf '%s' '{result}'")
}

#[tokio::test]
async fn every_kind_of_answer_counts_every_prompt_token_of_the_run() {
    let usage = json!({ "input_tokens": 10, "cache_creation_input_tokens": 100,
                        "cache_read_input_tokens": 1000, "output_tokens": 5 });
    let calls =
        json!({ "tool_calls": [{ "name": "add_fact", "arguments": { "text": "drinks tea" } }] });
    for (run, body, message) in [
        (json!({ "result": "a fact" }), plain(), "content"),
        (
            json!({ "result": calls.to_string() }),
            with_tools(plain()),
            "tool_calls",
        ),
        (
            json!({ "result": "I cannot help with that.", "stop_reason": "refusal" }),
            plain(),
            "refusal",
        ),
    ] {
        let rig = Rig::new(&spending(&run, &usage), SECOND);
        let answer = body_json(rig.call(body).await).await;
        assert!(
            !answer["choices"][0]["message"][message].is_null(),
            "{answer}"
        );
        assert_eq!(
            answer["usage"],
            json!({ "prompt_tokens": 1110, "completion_tokens": 5, "total_tokens": 1115,
                    "prompt_tokens_details": { "cached_tokens": 1000 } }),
            "{message}"
        );
    }
}

#[tokio::test]
async fn a_usage_field_that_is_missing_or_not_a_count_counts_nothing_and_spares_the_rest() {
    let run = json!({ "result": "a fact", "total_cost_usd": null,
        "modelUsage": { "claude-opus-5-5": { "costUSD": null } } });
    for (usage, expected) in [
        (
            json!({ "input_tokens": 10, "cache_creation_input_tokens": 100,
                    "cache_read_input_tokens": 1000, "output_tokens": null }),
            json!({ "prompt_tokens": 1110, "completion_tokens": 0, "total_tokens": 1110,
                    "prompt_tokens_details": { "cached_tokens": 1000 } }),
        ),
        (
            Value::Null,
            json!({ "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0,
                    "prompt_tokens_details": { "cached_tokens": 0 } }),
        ),
    ] {
        let rig = Rig::new(&spending(&run, &usage), SECOND);
        let answer = body_json(rig.call(plain()).await).await;
        assert_eq!(answer["choices"][0]["message"]["content"], "a fact");
        assert_eq!(answer["usage"], expected);
    }
}

#[tokio::test]
async fn a_label_is_asked_through_claude_code_with_no_tools_and_its_text_comes_back() {
    use construct_agent::activity::label::{Answer, Ask};

    let rig = Rig::new(&result("[]"), SECOND);
    let text = rig.gateway.ask("Label it.", SECRET).await;
    assert_eq!(text, Answer::Text("[]".to_owned()));
    let prompt = rig.read("prompt.txt");
    assert!(prompt.contains(SECRET) && prompt.contains("Label it."));
    let args = rig.read("args.txt");
    let args: Vec<&str> = args.lines().collect();
    let at = args.iter().position(|a| *a == "--tools").unwrap();
    assert_eq!(args[at + 1], "");
    assert_eq!(rig.runs(), 1);
}

#[tokio::test]
async fn a_usage_limit_and_a_signed_out_claude_are_no_answer_for_any_label() {
    use construct_agent::activity::label::{Answer, Ask};

    let limit = format!(
        "printf '%s' '{}'",
        json!({ "type": "result", "subtype": "success", "is_error": true,
                "result": "Claude AI usage limit reached|1900000000" })
    );
    let rig = Rig::new(&limit, SECOND);
    assert_eq!(rig.gateway.ask("s", "u").await, Answer::Unavailable);
    let rig = Rig::new("echo 'Not logged in' >&2\nexit 1", SECOND);
    assert_eq!(rig.gateway.ask("s", "u").await, Answer::Unavailable);
    // Claude Code the harness, and no `claude` attached.
    let bare = ModelGateway::new(
        Settings::open(&rig.base.join("config")).unwrap(),
        ModelState::default(),
    )
    .unwrap();
    assert_eq!(bare.ask("s", "u").await, Answer::Unavailable);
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
async fn an_answer_is_given_when_claude_says_it_and_a_claude_that_stays_is_ended() {
    // Claude Code ends its answer with a new line and then stays for most of a second; this one
    // would stay longer than the attempt may take.
    let script = format!(
        "echo $$ > \"$d/pid.txt\"\n{}\necho\nexec sleep 30",
        result("Noted.")
    );
    let rig = Rig::new(&script, 5 * SECOND);
    let response = rig.call(plain()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["choices"][0]["message"]["content"], "Noted.");
    assert_eq!(rig.runs(), 1);
    let pid = rig.read("pid.txt").trim().parse().unwrap();
    let pid = rustix::process::Pid::from_raw(pid).unwrap();
    for _ in 0..100 {
        if rustix::process::test_kill_process(pid).is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("claude is still running");
}

#[tokio::test]
async fn a_claude_that_has_answered_may_end_by_itself() {
    let script = format!(
        "{}\necho\nsleep 0.2\necho ended > \"$d/ended.txt\"",
        result("Noted.")
    );
    let rig = Rig::new(&script, 5 * SECOND);
    assert_eq!(rig.call(plain()).await.status(), StatusCode::OK);
    for _ in 0..100 {
        if rig.read("ended.txt") == "ended\n" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("claude was killed before it ended");
}

#[tokio::test]
async fn what_claude_says_on_stderr_after_an_error_result_is_heard() {
    let failed = json!({ "type": "result", "subtype": "success", "is_error": true, "result": "" });
    let rig = Rig::new(
        &format!("echo '{failed}'\nsleep 0.2\necho 'Claude usage limit reached' >&2\nexit 1"),
        5 * SECOND,
    );
    let response = rig.call(plain()).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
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
    assert_eq!(rig.runs(), 1);
}

/// A `claude` that keeps each run's prompt as `prompt-<run>.txt` and answers in words until its
/// third run, which gives a final text.
fn words_twice() -> String {
    format!(
        "n=$(wc -l < \"$d/runs.txt\" | tr -d ' ')\ncp \"$d/prompt.txt\" \"$d/prompt-$n.txt\"\nif [ \"$n\" -lt 3 ]; then {}; else {}; fi",
        result("I will add the fact"),
        result("{\"final\":\"No change\"}"),
    )
}

#[tokio::test]
async fn after_an_answer_that_is_not_taken_the_next_attempts_are_told_the_form_once() {
    let told = "Your last answer was not accepted";
    let rig = Rig::new(&words_twice(), SECOND);
    let response = rig.call(planned()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body_json(response).await["choices"][0]["message"]["content"],
        "No change"
    );
    assert_eq!(rig.runs(), 3);
    assert!(!rig.read("prompt-1.txt").contains(told));
    assert_eq!(rig.read("prompt-2.txt").matches(told).count(), 1);
    assert_eq!(rig.read("prompt-3.txt").matches(told).count(), 1);

    // Where a call is required, a final text is not accepted, so nothing tells the model to give one.
    let mut required = planned();
    required["tool_choice"] = json!("required");
    let rig = Rig::new(&words_twice(), SECOND);
    let unanswered = rig
        .gateway
        .proxy_request(SecurityContext::anonymous(), request(&required))
        .await;
    assert!(unanswered.is_err());
    assert_eq!(rig.runs(), 3);
    assert!(!rig.read("prompt-2.txt").contains(told));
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
    let mut legacy = plain();
    legacy["functions"] = json!([{ "name": "f" }]);
    let mut not_a_function = with_tools(plain());
    not_a_function["tools"][0]["type"] = json!("code_interpreter");
    let mut tools_and_json = with_tools(plain());
    tools_and_json["response_format"] = json!({ "type": "json_object" });
    let mut streaming = plain();
    streaming["stream"] = json!(true);
    let mut several = plain();
    several["n"] = json!(2);
    let mut image = plain();
    image["messages"][1]["content"] = json!([{ "type": "image_url", "image_url": { "url": "x" } }]);
    for body in [
        legacy,
        not_a_function,
        tools_and_json,
        streaming,
        several,
        image,
    ] {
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
    let search = Search {
        path: None,
        home: None,
        system: false,
        env: [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/tmp"),
            ("ANTHROPIC_API_KEY", "sk-planted"),
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_OAUTH_TOKEN", "planted"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .to_vec(),
    };
    let rig = Rig::build(&result("a fact"), SECOND, "claude-code", Some(search));
    rig.call(plain()).await;
    let env = rig.read("env.txt");
    assert!(
        env.contains("PATH=/usr/bin:/bin"),
        "the environment is passed: {env}"
    );
    for planted in [
        "ANTHROPIC_API_KEY",
        "CLAUDECODE=",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "sk-planted",
    ] {
        assert!(!env.contains(planted), "{planted} reached claude");
    }
    // The person's own memory is not read, and no settings of theirs are loaded.
    assert!(env.contains("CLAUDE_CODE_DISABLE_CLAUDE_MDS=1"));
    assert!(env.contains("CLAUDE_CODE_DISABLE_AUTO_MEMORY=1"));
    let args = rig.read("args.txt");
    let args: Vec<&str> = args.lines().collect();
    let at = args.iter().position(|a| *a == "--setting-sources").unwrap();
    assert_eq!(args[at + 1], "project");
}

#[tokio::test]
async fn a_field_that_is_not_known_is_refused_and_the_tuning_ones_are_not() {
    let rig = Rig::new(&result("x"), SECOND);
    for (key, value) in [
        ("stop", json!(["END"])),
        ("logprobs", json!(true)),
        (
            "tool_choice",
            json!({ "type": "function", "function": { "name": "f" } }),
        ),
        ("web_search_options", json!({})),
        ("response_format", json!({ "type": "grammar" })),
    ] {
        let mut body = plain();
        body[key] = value;
        assert_eq!(
            rig.call(body).await.status(),
            StatusCode::BAD_REQUEST,
            "{key}"
        );
    }
    assert_eq!(rig.runs(), 0);
    let mut tuned = plain();
    for (key, value) in [
        ("max_tokens", json!(100)),
        ("temperature", json!(0.2)),
        ("reasoning_effort", json!("low")),
        ("tools", json!([])),
        ("n", json!(1)),
    ] {
        tuned[key] = value;
    }
    assert_eq!(rig.call(tuned).await.status(), StatusCode::OK);
    assert_eq!(rig.runs(), 1);
}

#[tokio::test]
async fn a_json_answer_must_fit_what_was_asked() {
    let schema = json!({ "type": "object", "required": ["facts"] });
    let mut with_schema = plain();
    with_schema["response_format"] = json!({
        "type": "json_schema",
        "json_schema": { "name": "facts", "schema": schema },
    });
    // JSON, but not what the schema asks for: never passed on as the answer.
    let rig = Rig::new(&result("{\"other\":1}"), Duration::from_secs(1));
    let err = rig
        .gateway
        .proxy_request(SecurityContext::anonymous(), request(&with_schema))
        .await
        .unwrap_err();
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert_eq!(rig.runs(), 3);
    // A bare number is no `json_object`.
    let mut object = plain();
    object["response_format"] = json!({ "type": "json_object" });
    let rig = Rig::new(&result("5"), Duration::from_secs(1));
    let err = rig
        .gateway
        .proxy_request(SecurityContext::anonymous(), request(&object))
        .await
        .unwrap_err();
    // `claude` ran and answered every time; it is the answer that was refused.
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert_eq!(rig.runs(), 3);
    // A schema that is no schema is a 400.
    let mut broken = plain();
    broken["response_format"] = json!({
        "type": "json_schema",
        "json_schema": { "name": "x", "schema": { "type": 12 } },
    });
    assert_eq!(rig.call(broken).await.status(), StatusCode::BAD_REQUEST);
    assert_eq!(rig.runs(), 3, "claude was not started for the schema");
}

#[tokio::test]
async fn no_more_than_two_claude_calls_run_at_once() {
    // Each run marks its start and its end; the most marks open at once is what ran together.
    let rig = Rig::new(
        &format!(
            "echo + >> \"$d/events.txt\"\nsleep 0.5\necho - >> \"$d/events.txt\"\n{}",
            result("x")
        ),
        Duration::from_secs(10),
    );
    let (a, b, c) = (rig.call(plain()), rig.call(plain()), rig.call(plain()));
    let (a, b, c) = tokio::join!(a, b, c);
    for response in [a, b, c] {
        assert_eq!(response.status(), StatusCode::OK);
    }
    assert_eq!(rig.runs(), 3);
    let (mut open, mut most) = (0i32, 0i32);
    for mark in rig.read("events.txt").lines() {
        open += if mark == "+" { 1 } else { -1 };
        most = most.max(open);
    }
    assert_eq!(most, 2);
}

#[tokio::test]
async fn with_my_model_chosen_the_call_goes_to_the_api_and_claude_is_not_started() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            // The whole request is read (the head, then the body its length names) before the
            // reply: closing on a request not read would reset the connection.
            let mut seen = Vec::new();
            loop {
                let mut chunk = [0u8; 4096];
                let n = stream.read(&mut chunk).await.unwrap_or(0);
                seen.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&seen).to_lowercase();
                let Some(end) = text.find("\r\n\r\n") else {
                    if n == 0 {
                        break;
                    }
                    continue;
                };
                let length = text
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if seen.len() >= end + 4 + length || n == 0 {
                    break;
                }
            }
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"from the api"}}]}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    let rig = Rig::build(&result("from claude"), SECOND, "model", None);
    let model =
        json!({ "model": { "base_url": url, "model": "m", "api_key": "sk-test-key-0123456789" } });
    // The settings of the rig are not reachable: a gateway of its own shares the same file.
    let settings = Settings::open(&rig.base.join("config")).unwrap();
    settings
        .apply(Update::parse(&model.to_string()).unwrap())
        .unwrap();
    let gateway = ModelGateway::new(settings, ModelState::default())
        .unwrap()
        .with_claude(
            ClaudeModel::new(rig.base.join("data/model-gateway"))
                .with_program(rig.base.join("bin/claude")),
        );
    let response = gateway
        .proxy_request(SecurityContext::anonymous(), request(&plain()))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body_json(response).await["choices"][0]["message"]["content"],
        "from the api"
    );
    assert_eq!(rig.runs(), 0);
}

/// A fake `claude` that answers `text` at `cost` dollars.
fn costing(text: &str, cost: f64) -> String {
    spending(
        &json!({ "result": text, "total_cost_usd": cost }),
        &json!({ "input_tokens": 1, "output_tokens": 1 }),
    )
}

/// What `rig` counted as spent in the last hour, against its cap.
fn spent(rig: &Rig) -> f64 {
    rig.state.spend().check(rig.settings.spend_cap()).spent
}

#[tokio::test]
async fn every_flow_adds_its_cost_and_the_calls_a_person_waits_on_go_on_over_the_cap() {
    let rig = Rig::new(&costing("a fact", 0.6), SECOND);
    rig.cap(1.0);
    for flow in [Flow::Planner, Flow::Recommendations, Flow::MemoryMatch] {
        let response = rig
            .gateway_for(flow)
            .proxy_request(SecurityContext::anonymous(), request(&plain()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{flow:?}");
    }
    assert!((spent(&rig) - 1.8).abs() < 1e-9);
    assert!(rig.state.spend().check(rig.settings.spend_cap()).reached());
    // Over the cap the chat still gets its answer, and the call is counted as well.
    assert_eq!(rig.call(plain()).await.status(), StatusCode::OK);
    assert_eq!(rig.runs(), 4);
    assert!((spent(&rig) - 2.4).abs() < 1e-9);
}

#[tokio::test]
async fn the_calls_of_the_setup_are_counted_apart() {
    let rig = Rig::new(&costing("notes", 0.6), SECOND);
    for flow in [Flow::SessionNotes, Flow::Planner, Flow::Profile] {
        let response = rig
            .gateway_for(flow)
            .proxy_request(SecurityContext::anonymous(), request(&plain()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{flow:?}");
    }
    let used = rig.state.spend().setup();
    assert_eq!((used.calls, used.prompt, used.answer), (2, 2, 2));
    assert!((used.usd - 1.2).abs() < 1e-9);
    assert_eq!(rig.state.spend().planner().calls, 1);
}

/// The person's "now" for the suggester: only a turn of the same day is read.
const THE_PERSONS_NOW: &str = "2026-12-06T23:00:00+02:00";

/// The turn of a person that the suggester reads.
fn something_said() -> Turn {
    Turn {
        tool: "claude-code".into(),
        session: "s1".into(),
        time: "2026-12-06T20:55:00Z".into(),
        folder: "/w/atlas".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: "Anna asks: can you send me the Q3 numbers by Friday?".into(),
        tools: Vec::new(),
    }
}

/// Polls until `claude` has run `runs` times, five seconds at most.
async fn wait_for_runs(rig: &Rig, runs: usize) {
    for _ in 0..250 {
        if rig.runs() >= runs {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("claude ran {} times, not {runs}", rig.runs());
}

/// A suggester that asks through `rig`'s Claude Code, with a pass every 20 ms, and a turn queued.
fn suggester(rig: &Rig) -> Suggester {
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
        .unwrap();
    let suggest = Suggester::new(
        Suggestions::open(&rig.base.join("data")),
        rig.settings.clone(),
        Arc::new(rig.gateway_for(Flow::Suggestions)),
        Config {
            every: Duration::from_millis(20),
        },
    );
    suggest.set_clock(Arc::new(|| {
        chrono::DateTime::parse_from_rfc3339(THE_PERSONS_NOW).unwrap()
    }));
    suggest.set_spend(rig.state.spend().clone());
    suggest.offer(&something_said());
    suggest
}

#[tokio::test]
async fn the_suggestions_wait_over_the_cap_and_go_on_once_the_hour_has_freed_it() {
    let rig = Rig::new(&costing("{}", 0.6), SECOND);
    rig.cap(1.0);
    // Two calls of the planner reach the cap.
    for _ in 0..2 {
        rig.call(plain()).await;
    }
    let looping = tokio::spawn(suggester(&rig).run());
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.runs(), 2, "a pass ran over the cap");
    // The two costs leave the window: the spend is under the cap again, with nobody to tell.
    rig.clock.advance(WINDOW + SECOND);
    wait_for_runs(&rig, 3).await;
    looping.abort();
}

#[tokio::test]
async fn with_no_cap_set_the_suggestions_never_wait_however_much_was_spent() {
    let rig = Rig::new(&costing("{}", 50.0), SECOND);
    rig.call(plain()).await;
    assert!(spent(&rig) > 49.0);
    let looping = tokio::spawn(suggester(&rig).run());
    wait_for_runs(&rig, 2).await;
    looping.abort();
}

#[tokio::test]
async fn claude_code_as_the_harness_with_no_claude_attached_is_unavailable() {
    let rig = Rig::new(&result("x"), SECOND);
    let gateway = ModelGateway::new(
        Settings::open(&rig.base.join("config")).unwrap(),
        ModelState::default(),
    )
    .unwrap();
    let err = gateway
        .proxy_request(SecurityContext::anonymous(), request(&plain()))
        .await
        .unwrap_err();
    assert!(matches!(
        oagw_sdk::ServiceGatewayError::from(err),
        oagw_sdk::ServiceGatewayError::Unavailable { .. }
    ));
    assert_eq!(rig.runs(), 0);
}
