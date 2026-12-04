//! A model the host gives that answers whole, with no stream: the loop of a session runs on it as
//! it runs on the person's model.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chat_core::chat::{Counter, WholeModel, WholeReply};
use chat_core::model::{ANSWER_LIMIT, ModelSource};
use chat_core::subagent::Halt;
use chat_core::tool::{ChatTools, ToolConfig, ToolHandler};
use chat_core::{Chat, Deadlines, Failure, Provider, Run, ToolCount};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

mod common;

use common::{Answering, Fake, Fixed, Memory, WEATHER_FILE, model_at};

/// Answers each request with the next of `replies`, and keeps the requests as they came.
struct Scripted {
    replies: Mutex<VecDeque<Result<Vec<u8>, Failure>>>,
    bodies: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(replies: Vec<Result<Vec<u8>, Failure>>) -> Self {
        Self {
            replies: Mutex::new(replies.into()),
            bodies: Mutex::default(),
        }
    }
}

impl WholeModel for Scripted {
    fn name(&self) -> &'static str {
        "harness"
    }

    // As an `async fn`: nothing happens until the answer is awaited.
    fn complete(&self, body: Vec<u8>) -> WholeReply<'_> {
        Box::pin(async move {
            self.bodies
                .lock()
                .unwrap()
                .push(String::from_utf8(body).unwrap());
            self.replies.lock().unwrap().pop_front().unwrap()
        })
    }
}

fn answer(message: &Value, finish: &str) -> Vec<u8> {
    json!({ "choices": [{ "index": 0, "message": message, "finish_reason": finish }] })
        .to_string()
        .into_bytes()
}

/// A call with no `id` and the index 0, as some models number every call of a whole answer.
fn weather_call(city: &str) -> Value {
    json!({ "index": 0, "type": "function", "function": { "name": "weather",
        "arguments": json!({ "city": city }).to_string() } })
}

/// The most bytes of one answer in these tests: room for a text over the text limit.
const WIRE_LIMIT: usize = 2 * ANSWER_LIMIT;

/// Runs one session of the loop on `model` with the weather tool, from a thread of its own as a
/// host does; the arguments the tool got and how the session ended.
fn session(
    model: &Scripted,
    cancel: &CancellationToken,
) -> (Vec<String>, Result<String, Halt>, Counter) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let handler: Arc<dyn ToolHandler> = Arc::new(Answering {
        name: "weather",
        answer: "sunny, 21 degrees",
        calls: Arc::clone(&calls),
    });
    let tools =
        ChatTools::configured(&ToolConfig::parse(WEATHER_FILE).unwrap(), &[handler]).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    // The person's model is set and must never be asked: nothing listens on its address.
    let source: Arc<dyn ModelSource> = Arc::new(Fixed(model_at(Fake::closed())));
    let deadline = Duration::from_secs(5);
    let chat = Chat::new(
        source,
        Box::new(Memory::default()),
        rt.handle().clone(),
        Deadlines {
            connect: deadline,
            first_word: deadline,
            silence: deadline,
        },
    )
    .unwrap()
    .with_wire_limit(WIRE_LIMIT);
    let usage = Counter::default();
    let count = ToolCount::default();
    let run = Run {
        provider: Provider::Whole(model),
        cancel,
        usage: &usage,
        tools: &count,
    };
    let end = rt.block_on(chat.converse(
        &run,
        ("You look up the weather.", &tools),
        None,
        "weather in Zürich and Sofia?".into(),
        &mut |_| true,
    ));
    let calls = calls.lock().unwrap().clone();
    (calls, end, usage)
}

#[test]
fn a_whole_model_runs_the_loop_through_a_tool_round_to_its_last_text() {
    // Two calls with no id and the same index: each is a call of its own, in the order written.
    let model = Scripted::new(vec![
        Ok(answer(
            &json!({ "role": "assistant", "content": null,
                "tool_calls": [weather_call("Zürich"), weather_call("Sofia")] }),
            "tool_calls",
        )),
        Ok(answer(
            &json!({ "role": "assistant", "content": "Sunny in both." }),
            "stop",
        )),
    ]);
    let (calls, end, usage) = session(&model, &CancellationToken::new());

    assert_eq!(end, Ok("Sunny in both.".to_string()));
    assert_eq!(calls, [r#"{"city":"Zürich"}"#, r#"{"city":"Sofia"}"#]);
    let raw = model.bodies.lock().unwrap();
    assert_eq!(raw.len(), 2);
    let bodies: Vec<Value> = raw
        .iter()
        .map(|b| serde_json::from_str(b).unwrap())
        .collect();
    for (raw, body) in raw.iter().zip(&bodies) {
        // Written as a streamed request is, in its own field order, but asked whole, under the
        // name the host gave, with the tool offered.
        assert!(
            raw.starts_with(r#"{"model":"harness","messages":"#),
            "{raw}"
        );
        assert_eq!(body["stream"], false, "{body}");
        assert_eq!(body["tools"][0]["function"]["name"], "weather", "{body}");
    }
    // The second request carries both calls and both results.
    let second = bodies[1]["messages"].as_array().unwrap();
    let results: Vec<_> = second
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(results, ["sunny, 21 degrees", "sunny, 21 degrees"]);
    // Received is counted as for a streamed answer: the text, and each call's name and arguments.
    let received = [
        "Sunny in both.",
        "weather",
        r#"{"city":"Zürich"}"#,
        "weather",
        r#"{"city":"Sofia"}"#,
    ];
    assert_eq!(
        usage.total().received,
        received.iter().map(|part| part.len() as u64).sum::<u64>()
    );
}

#[test]
fn a_whole_answer_that_is_no_answer_ends_the_loop_and_runs_no_tool() {
    let cut_call = Ok(answer(
        &json!({ "role": "assistant", "content": null, "tool_calls": [weather_call("Zürich")] }),
        "length",
    ));
    for (reply, failure) in [
        (
            Err(Failure::Reason("not signed in".into())),
            Failure::Reason("not signed in".into()),
        ),
        (Ok(b"not json".to_vec()), Failure::Status(200)),
        (Ok(br#"{"choices":[]}"#.to_vec()), Failure::Status(200)),
        // Over the wire limit with a short text: a field nobody reads makes it long.
        (
            Ok(json!({ "choices": [{ "message": { "content": "short" }, "finish_reason": "stop" }],
                "padding": "x".repeat(WIRE_LIMIT) })
            .to_string()
            .into_bytes()),
            Failure::Cut,
        ),
        (
            Ok(answer(
                &json!({ "content": "x".repeat(ANSWER_LIMIT + 1) }),
                "stop",
            )),
            Failure::Cut,
        ),
        (cut_call, Failure::Cut),
    ] {
        let model = Scripted::new(vec![reply]);
        let (calls, end, _) = session(&model, &CancellationToken::new());
        assert_eq!(end, Err(Halt::Failed(failure)));
        assert!(calls.is_empty(), "{calls:?}");
    }
}

#[test]
fn a_stopped_session_asks_the_whole_model_nothing() {
    let model = Scripted::new(vec![Ok(answer(&json!({ "content": "late" }), "stop"))]);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let (_, end, _) = session(&model, &cancel);
    assert_eq!(end, Err(Halt::Stopped));
    assert!(model.bodies.lock().unwrap().is_empty());
}
