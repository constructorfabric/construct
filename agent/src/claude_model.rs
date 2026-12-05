//! Construct's model calls answered by Claude Code (the `claude-code` harness).
//!
//! The gateway hands a chat-completions request here when the harness is Claude Code. One
//! `claude -p` runs per attempt, in one turn and with none of its own tools, in a folder of its
//! own that the Claude Code reader skips (see `workspace::agent_session_folders`), and no session
//! is kept. The text goes in on stdin, never in the arguments.
//!
//! The request's function tools are described in the text, with the earlier calls and their
//! results; Claude Code answers with one JSON object that either calls functions or gives the
//! final text, and the calls come back as `tool_calls` once each one names an offered function
//! and fits its parameters. What `claude -p` cannot do (streaming, more than one answer, images,
//! log probabilities, a stop sequence, any field this module does not know) is refused with a
//! plain `400`, not answered wrongly; only the fields in [`IGNORED`] are accepted and not
//! applied, since they tune the answer and do not change its shape. A JSON answer
//! (`response_format`) is asked for in the instruction and checked: `json_object` must give a JSON
//! object, `json_schema` a JSON value that the schema accepts. An answer that does not fit is
//! tried again. The person's text and `claude`'s output are never logged; the sign-in is Claude
//! Code's own. The person's Claude Code settings, hooks, memory files and skills are not loaded
//! (the sign-in is not among them).

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::StatusCode;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::claude_chat::{Group, claude_command, drain_stderr, end_process, stderr_text};
use crate::claude_code::{SIGN_IN_HINT, Search};
use crate::claude_stream::{signed_out, usage_limit};

/// Most bytes of `claude`'s output read for one attempt.
const OUTPUT_LIMIT: u64 = chat_core::model::ANSWER_LIMIT as u64;
/// Most calls that run `claude` at once: they share one subscription and one `~/.claude`.
const CONCURRENT_CALLS: usize = 2;
/// The request fields that are accepted and not applied: they tune the answer (its length, its
/// randomness, its depth) and do not change its shape. Any other field is refused.
const IGNORED: &[&str] = &[
    "model",
    "messages",
    "response_format",
    "temperature",
    "top_p",
    "max_tokens",
    "max_completion_tokens",
    "seed",
    "user",
    "reasoning_effort",
    "frequency_penalty",
    "presence_penalty",
    "store",
    "metadata",
    "service_tier",
    "prompt_cache_key",
    "safety_identifier",
    "stream_options",
    "parallel_tool_calls",
    // Refused when they are set, tolerated as null: checked by name.
    "logprobs",
    "top_logprobs",
    "stop",
    "logit_bias",
    // Read on their own.
    "tools",
    "tool_choice",
    // Refused when they ask for something, checked by name.
    "functions",
    "stream",
    "n",
];

/// The answer to one call: the HTTP status and body an OpenAI-compatible API would give, or
/// nothing to say after every attempt failed (`503`, as for an API that cannot be reached).
pub type Reply = Option<(StatusCode, Bytes)>;

/// Claude Code as the model of Construct.
#[derive(Clone, Debug)]
pub struct ClaudeModel {
    folder: PathBuf,
    program: Option<PathBuf>,
    search: Option<Search>,
    slots: Arc<Semaphore>,
}

/// What one attempt came to.
enum Once {
    Answer(String),
    Refused(String),
    UsageLimit,
    SignedOut,
    /// Another failure; the next attempt may work.
    Failed(&'static str),
}

impl ClaudeModel {
    /// Calls run `claude` in `folder`.
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            program: None,
            search: None,
            slots: Arc::new(Semaphore::new(CONCURRENT_CALLS)),
        }
    }

    /// Use the program at `path` instead of searching for `claude`; for the tests.
    #[must_use]
    pub fn with_program(mut self, path: PathBuf) -> Self {
        self.program = Some(path);
        self
    }

    /// Search `search` for `claude`, not this process's own `PATH` and home; for the tests.
    #[must_use]
    pub fn with_search(mut self, search: Search) -> Self {
        self.search = Some(search);
        self
    }

    /// Answer the chat-completions request `body`: up to `attempts` attempts of `limit` each,
    /// with `pause` times the attempt's number between them.
    pub async fn complete(
        &self,
        body: &[u8],
        attempts: u32,
        limit: Duration,
        pause: Duration,
    ) -> Reply {
        let request = match Request::parse(body) {
            Ok(request) => request,
            Err(message) => {
                // The reason names fields and kinds of messages, never their text.
                eprintln!("model: Claude Code cannot answer this request: {message}");
                return Some(error(
                    StatusCode::BAD_REQUEST,
                    "invalid_request_error",
                    message,
                ));
            }
        };
        let prompt = request.prompt();
        // Waiting for a place counts against the caller's own limit for the whole call.
        let Ok(_slot) = self.slots.acquire().await else {
            return None;
        };
        for attempt in 1..=attempts {
            let once = match timeout(limit, self.once(&prompt)).await {
                Ok(once) => once,
                Err(_) => Once::Failed("timeout"),
            };
            let failure = match once {
                Once::Answer(text) => match request.shape(&text) {
                    Some(Shaped::Text(text)) => return Some(text_answer(&text)),
                    Some(Shaped::Calls(calls)) => return Some(calls_answer(&calls)),
                    None if request.calls_functions() => request.why_no_call(&text),
                    None => "the answer was not JSON",
                },
                Once::Refused(text) => return Some(refusal_answer(&text)),
                // Not retried: the limit stays until it resets.
                Once::UsageLimit => {
                    eprintln!("model: Claude Code's usage limit is reached");
                    return Some(error(
                        StatusCode::TOO_MANY_REQUESTS,
                        "rate_limit_error",
                        "Claude Code's usage limit is reached; try again after it resets",
                    ));
                }
                Once::SignedOut => {
                    eprintln!("model: Claude Code is not signed in");
                    return Some(error(
                        StatusCode::UNAUTHORIZED,
                        "authentication_error",
                        SIGN_IN_HINT,
                    ));
                }
                Once::Failed(kind) => kind,
            };
            // The kind of failure only: the text is the person's.
            eprintln!("model: Claude Code failed: {failure} (attempt {attempt} of {attempts})");
            if attempt < attempts {
                tokio::time::sleep(pause * attempt).await;
            }
        }
        None
    }

    async fn once(&self, prompt: &str) -> Once {
        let search = self.search.clone().unwrap_or_else(Search::from_env);
        let program = self
            .program
            .clone()
            .or_else(|| crate::claude_code::find(&search).map(|found| found.path));
        let Some(program) = program else {
            return Once::Failed("Claude Code is not installed");
        };
        if std::fs::create_dir_all(&self.folder).is_err() {
            return Once::Failed("the folder cannot be opened");
        }
        let mut command = claude_command(&program, &search, &self.folder, arguments());
        let Ok(mut child) = command.spawn() else {
            return Once::Failed("Claude Code does not start");
        };
        let mut group = Group(child.id());
        let stderr = child.stderr.take().map(drain_stderr);
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Once::Failed("Claude Code does not start");
        };
        // Written on its own task: a `claude` that does not read must not hold this one.
        let text = prompt.to_owned();
        let writer = tokio::spawn(async move {
            let _ = stdin.write_all(text.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
        let mut out = Vec::new();
        let _ = stdout.take(OUTPUT_LIMIT).read_to_end(&mut out).await;
        writer.abort();
        end_process(&mut child, &group, true).await;
        group.disarm();
        let said = stderr_text(stderr).await;
        classify(
            &out,
            &said,
            child.try_wait().ok().flatten().is_some_and(|s| s.success()),
        )
    }
}

/// The arguments of `claude`: one turn, the answer as one JSON object, no tool, no session.
fn arguments() -> Vec<String> {
    [
        "-p",
        "--output-format",
        "json",
        "--tools",
        "",
        "--permission-mode",
        "dontAsk",
        "--strict-mcp-config",
        // Only the settings of the folder (it holds none), not the person's: their hooks would
        // receive the text and could run commands.
        "--setting-sources",
        "project",
        "--disable-slash-commands",
        "--no-session-persistence",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// What an attempt came to, from `claude`'s output, what it said on stderr and whether it exited
/// well.
fn classify(out: &[u8], said: &str, exited_well: bool) -> Once {
    let result = result_of(out);
    let text = result
        .as_ref()
        .and_then(|v| v["result"].as_str())
        .unwrap_or_default();
    let heard = format!("{said} {text}").to_ascii_lowercase();
    let errored = result
        .as_ref()
        .is_some_and(|v| v["is_error"].as_bool() == Some(true) || v["subtype"] != "success");
    if (errored || result.is_none()) && usage_limit(&heard) {
        return Once::UsageLimit;
    }
    if (errored || result.is_none()) && signed_out(&heard) {
        return Once::SignedOut;
    }
    match result {
        Some(ref v) if !errored => {
            if v["stop_reason"] == "refusal" {
                Once::Refused(text.to_owned())
            } else if text.trim().is_empty() {
                Once::Failed("an empty answer")
            } else {
                Once::Answer(text.to_owned())
            }
        }
        Some(_) => Once::Failed("Claude Code reported an error"),
        None if exited_well => Once::Failed("no result"),
        None => Once::Failed("Claude Code stopped unexpectedly"),
    }
}

/// The `result` object of the output: the whole output is one, or a list that holds it.
fn result_of(out: &[u8]) -> Option<Value> {
    match serde_json::from_slice::<Value>(out).ok()? {
        v @ Value::Object(_) if v["type"] == "result" => Some(v),
        Value::Array(items) => items.into_iter().rev().find(|v| v["type"] == "result"),
        _ => None,
    }
}

/// The request's messages: the system texts, and the turns with who each is from.
struct Conversation {
    system: Vec<String>,
    turns: Vec<(&'static str, String)>,
}

/// What a request asks for, once it is known `claude -p` can give it.
struct Request {
    system: Vec<String>,
    turns: Vec<(&'static str, String)>,
    /// Whether the answer must be JSON, and the schema it must match, when one is given.
    json: bool,
    schema: Option<Value>,
    /// The schema, compiled, when a `json_schema` is asked for.
    validator: Option<jsonschema::Validator>,
    /// The functions Claude Code may call; empty when none is offered or `tool_choice` is
    /// `none`.
    functions: Vec<Function>,
    /// Whether the answer must call at least one function (`tool_choice: required`).
    must_call: bool,
}

/// A function tool of the request.
struct Function {
    name: String,
    /// What Claude Code is told of it: its name, description and parameters.
    described: Value,
    /// Its parameters, compiled: a call's arguments must fit them.
    parameters: jsonschema::Validator,
}

/// An answer in the shape the request asked for.
enum Shaped {
    Text(String),
    /// Calls of offered functions, each with arguments that fit its parameters.
    Calls(Vec<(String, Value)>),
}

impl Request {
    /// Read a chat-completions body; the error is the plain reason it cannot be answered.
    fn parse(body: &[u8]) -> Result<Self, String> {
        let v: Value = serde_json::from_slice(body)
            .map_err(|_| "the request is not a JSON chat-completions request".to_owned())?;
        let unknown = v
            .as_object()
            .and_then(|o| o.keys().find(|k| !IGNORED.contains(&k.as_str())));
        if let Some(key) = unknown {
            return Err(unsupported(&format!("the field `{key}`")));
        }
        if ["logprobs", "top_logprobs", "stop", "logit_bias"]
            .iter()
            .any(|k| !v[*k].is_null())
        {
            return Err(unsupported("logprobs, stop or logit_bias"));
        }
        if v["functions"].as_array().is_some_and(|a| !a.is_empty()) {
            return Err(unsupported("`functions` (use `tools`)"));
        }
        let (offered, must_call) = match &v["tool_choice"] {
            Value::Null => (true, false),
            Value::String(s) if s == "auto" => (true, false),
            Value::String(s) if s == "required" => (true, true),
            Value::String(s) if s == "none" => (false, false),
            _ => return Err(unsupported("this tool_choice")),
        };
        let functions = if offered {
            functions_of(&v["tools"])?
        } else {
            Vec::new()
        };
        if must_call && functions.is_empty() {
            return Err("tool_choice `required` with no tool to call".into());
        }
        if v["stream"].as_bool() == Some(true) {
            return Err(unsupported("streaming"));
        }
        if v["n"].as_u64().is_some_and(|n| n > 1) {
            return Err(unsupported("more than one answer (n)"));
        }
        let (json, schema) = match v["response_format"]["type"].as_str() {
            None | Some("text") => (false, None),
            Some("json_object") => (true, None),
            Some("json_schema") => (
                true,
                Some(v["response_format"]["json_schema"]["schema"].clone()),
            ),
            Some(_) => return Err(unsupported("this response_format")),
        };
        if json && !functions.is_empty() {
            return Err(unsupported("tools with a JSON answer"));
        }
        let Conversation { system, turns } = conversation(&v["messages"])?;
        if turns.is_empty() {
            return Err("the request has no user message".into());
        }
        let validator = match schema.as_ref().filter(|s| !s.is_null()) {
            Some(schema) => Some(
                jsonschema::options()
                    .build(schema)
                    .map_err(|_| "the json_schema of response_format is not a valid schema")?,
            ),
            None => None,
        };
        Ok(Self {
            system,
            turns,
            json,
            schema,
            validator,
            functions,
            must_call,
        })
    }

    /// Whether the answer is to call functions or give the final text.
    fn calls_functions(&self) -> bool {
        !self.functions.is_empty()
    }

    /// The one text `claude` is given.
    fn prompt(&self) -> String {
        let mut out = String::from(
            "Answer the request below in one reply. You have no tools of your own and no files: do not try to use any.",
        );
        if self.calls_functions() {
            out.push_str(
                " You may call the functions in <functions>. Reply with one JSON object only, with no prose and no code fence, in one of two forms:\n\
                 - to call functions: {\"tool_calls\": [{\"name\": \"<function>\", \"arguments\": {<arguments that fit its parameters>}}]}\n\
                 - when you are done: {\"final\": \"<your answer as text>\"}\n\
                 The results of earlier calls are in the conversation, as Tool result.",
            );
            if self.must_call {
                out.push_str(" Call at least one function: the final form is not accepted now.");
            }
            let described: Vec<Value> =
                self.functions.iter().map(|f| f.described.clone()).collect();
            let _ = write!(
                out,
                "\n<functions>\n{}\n</functions>\n",
                Value::from(described)
            );
        } else {
            out.push_str(" Reply with the answer only.\n");
        }
        if self.json {
            out.push_str("Reply with one JSON value only: no prose, no code fence.");
            if let Some(schema) = self.schema.as_ref().filter(|s| !s.is_null()) {
                let _ = write!(out, " It must match this JSON Schema: {schema}");
            }
            out.push('\n');
        }
        for text in &self.system {
            let _ = write!(out, "\n<instructions>\n{text}\n</instructions>\n");
        }
        if let [("User", only)] = self.turns.as_slice() {
            let _ = write!(out, "\n{only}\n");
        } else {
            for (who, text) in &self.turns {
                let _ = write!(out, "\n{who}:\n{text}\n");
            }
        }
        out
    }

    /// The answer as it is given back: a JSON one is cut out of a code fence and checked (an
    /// object for `json_object`, what the schema accepts for `json_schema`); with functions, the
    /// calls of offered functions with arguments that fit, or the final text. `None` when it is
    /// none of these.
    fn shape(&self, text: &str) -> Option<Shaped> {
        if self.calls_functions() {
            return self.calls_or_final(&serde_json::from_str(unfenced(text)).ok()?);
        }
        if !self.json {
            return Some(Shaped::Text(text.to_owned()));
        }
        let inner = unfenced(text);
        let value = serde_json::from_str::<Value>(inner).ok()?;
        let fits = match &self.validator {
            Some(validator) => validator.is_valid(&value),
            None => value.is_object(),
        };
        fits.then(|| Shaped::Text(inner.to_owned()))
    }

    /// Why `text` is neither calls nor a final text, for the log: the kind of failure, never the
    /// text, which is the person's. Only for a request that offers functions.
    fn why_no_call(&self, text: &str) -> &'static str {
        let Ok(answer) = serde_json::from_str::<Value>(unfenced(text)) else {
            return "the answer was not JSON";
        };
        if let Some(calls) = answer["tool_calls"].as_array().filter(|c| !c.is_empty()) {
            for call in calls {
                let Some(name) = call["name"].as_str() else {
                    return "a call has no function name";
                };
                let Some(function) = self.functions.iter().find(|f| f.name == name) else {
                    return "a call names a function that was not offered";
                };
                let arguments = match &call["arguments"] {
                    Value::Null => json!({}),
                    other => other.clone(),
                };
                if !function.parameters.is_valid(&arguments) {
                    return "the arguments of a call do not fit the parameters of its function";
                }
            }
            return "the calls were not accepted";
        }
        if answer["final"]
            .as_str()
            .is_some_and(|t| !t.trim().is_empty())
        {
            // Only a request that must call a function refuses a final text.
            return "the answer was a final text where a call is required";
        }
        "the answer was neither a call nor a final text"
    }

    fn calls_or_final(&self, answer: &Value) -> Option<Shaped> {
        if let Some(calls) = answer["tool_calls"].as_array().filter(|c| !c.is_empty()) {
            return calls
                .iter()
                .map(|call| {
                    let name = call["name"].as_str()?;
                    let arguments = match &call["arguments"] {
                        Value::Null => json!({}),
                        other => other.clone(),
                    };
                    let function = self.functions.iter().find(|f| f.name == name)?;
                    function
                        .parameters
                        .is_valid(&arguments)
                        .then(|| (name.to_owned(), arguments))
                })
                .collect::<Option<Vec<_>>>()
                .map(Shaped::Calls);
        }
        let text = answer["final"].as_str().filter(|t| !t.trim().is_empty())?;
        (!self.must_call).then(|| Shaped::Text(text.to_owned()))
    }
}

/// The plain reason a request cannot be answered: `what` is not supported.
fn unsupported(what: &str) -> String {
    format!("Claude Code answers text, JSON and function calls only: {what} is not supported")
}

/// The system texts and the turns of the request's messages, in order. An assistant turn that
/// called functions carries the calls, and a tool result names the call it answers.
fn conversation(messages: &Value) -> Result<Conversation, String> {
    let mut system = Vec::new();
    let mut turns = Vec::new();
    for message in messages.as_array().ok_or("the request has no messages")? {
        let calls = message["tool_calls"].as_array().filter(|c| !c.is_empty());
        // An assistant turn that only calls functions has no text.
        let text = match (&message["content"], calls) {
            (Value::Null, Some(_)) => String::new(),
            (content, _) => {
                text_of(content).ok_or_else(|| unsupported("a message that is not text"))?
            }
        };
        match message["role"].as_str() {
            Some("system" | "developer") => system.push(text),
            Some("user") => turns.push(("User", text)),
            Some("assistant") => match calls {
                None => turns.push(("Assistant", text)),
                Some(calls) => turns.push(("Assistant", called(&text, calls)?)),
            },
            Some("tool") => {
                let id = message["tool_call_id"]
                    .as_str()
                    .ok_or_else(|| unsupported("a tool result with no tool_call_id"))?;
                turns.push(("Tool result", format!("(call {id})\n{text}")));
            }
            _ => return Err(unsupported("this kind of message")),
        }
    }
    Ok(Conversation { system, turns })
}

/// The text with a code fence around it taken off.
fn unfenced(text: &str) -> &str {
    let trimmed = text.trim();
    trimmed
        .strip_prefix("```")
        .and_then(|t| t.strip_suffix("```"))
        .map_or(trimmed, |t| t.strip_prefix("json").unwrap_or(t).trim())
}

/// The function tools of a request: each one's name, what Claude Code is told of it and its
/// parameters, compiled. Only `function` tools with a name are known.
fn functions_of(tools: &Value) -> Result<Vec<Function>, String> {
    let Some(tools) = tools.as_array() else {
        return Ok(Vec::new());
    };
    tools
        .iter()
        .map(|tool| {
            let function = &tool["function"];
            let name = function["name"]
                .as_str()
                .filter(|n| tool["type"] == "function" && !n.is_empty())
                .ok_or("Claude Code answers function tools with a name only")?;
            let parameters = match &function["parameters"] {
                Value::Null => json!({ "type": "object" }),
                schema => schema.clone(),
            };
            let compiled = jsonschema::options().build(&parameters).map_err(|_| {
                format!("the parameters of the tool `{name}` are not a valid schema")
            })?;
            Ok(Function {
                name: name.to_owned(),
                described: json!({
                    "name": name,
                    "description": function["description"],
                    "parameters": parameters,
                }),
                parameters: compiled,
            })
        })
        .collect()
}

/// An assistant turn that called functions, as Claude Code reads it: its text, if any, then the
/// calls with their ids, in the form Claude Code answers in.
fn called(text: &str, calls: &[Value]) -> Result<String, String> {
    let calls = calls
        .iter()
        .map(|call| {
            let function = &call["function"];
            let name = function["name"]
                .as_str()
                .ok_or("a tool call with no function name")?;
            // The arguments come as a JSON text; one that is not JSON is passed on as it is.
            let arguments = function["arguments"].as_str().map_or(Value::Null, |a| {
                serde_json::from_str(a).unwrap_or_else(|_| Value::from(a))
            });
            Ok(json!({ "id": call["id"], "name": name, "arguments": arguments }))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    let calls = json!({ "tool_calls": calls });
    Ok(if text.trim().is_empty() {
        calls.to_string()
    } else {
        format!("{text}\n{calls}")
    })
}

/// The text of a message's content: a string, or the text parts of a list. `None` for any other
/// kind of part (an image, audio, a file).
fn text_of(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(parts) => parts
            .iter()
            .map(|p| (p["type"] == "text").then(|| p["text"].as_str()).flatten())
            .collect::<Option<Vec<_>>>()
            .map(|t| t.join("\n")),
        _ => None,
    }
}

fn text_answer(text: &str) -> (StatusCode, Bytes) {
    answer(&json!({ "role": "assistant", "content": text }), "stop")
}

fn refusal_answer(refusal: &str) -> (StatusCode, Bytes) {
    answer(
        &json!({ "role": "assistant", "content": null, "refusal": refusal }),
        "stop",
    )
}

/// The calls as `tool_calls`, each with an id of its own and its arguments as a JSON text.
fn calls_answer(calls: &[(String, Value)]) -> (StatusCode, Bytes) {
    let tool_calls: Vec<Value> = calls
        .iter()
        .map(|(name, arguments)| {
            json!({
                "id": format!("call_{}", uuid::Uuid::new_v4().simple()),
                "type": "function",
                "function": { "name": name, "arguments": arguments.to_string() },
            })
        })
        .collect();
    answer(
        &json!({ "role": "assistant", "content": null, "tool_calls": tool_calls }),
        "tool_calls",
    )
}

/// A chat-completions answer with `message`.
fn answer(message: &Value, finish_reason: &str) -> (StatusCode, Bytes) {
    let body = json!({
        "id": "chatcmpl-claude-code",
        "object": "chat.completion",
        "created": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        "model": "claude-code",
        "choices": [{ "index": 0, "message": message, "finish_reason": finish_reason }],
        "usage": { "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 },
    });
    (StatusCode::OK, Bytes::from(body.to_string()))
}

/// An OpenAI-style error answer.
fn error(status: StatusCode, kind: &str, message: impl Into<String>) -> (StatusCode, Bytes) {
    let body = json!({ "error": { "message": message.into(), "type": kind, "param": null, "code": null } });
    (status, Bytes::from(body.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offering(tool_choice: &str) -> Request {
        let body = json!({
            "model": "model",
            "messages": [{ "role": "user", "content": "hello" }],
            "tool_choice": tool_choice,
            "tools": [{
                "type": "function",
                "function": {
                    "name": "add_fact",
                    "parameters": {
                        "type": "object",
                        "properties": { "text": { "type": "string" } },
                        "required": ["text"],
                    },
                },
            }],
        });
        Request::parse(body.to_string().as_bytes()).expect("a request that parses")
    }

    #[test]
    fn the_log_says_why_an_answer_is_neither_a_call_nor_a_final_text() {
        let auto = offering("auto");
        let required = offering("required");
        for (request, answer, why) in [
            (&auto, "I will add the fact", "the answer was not JSON"),
            (
                &auto,
                r#"{"tool_calls":[{"arguments":{}}]}"#,
                "a call has no function name",
            ),
            (
                &auto,
                r#"{"tool_calls":[{"name":"drop_table","arguments":{"text":"x"}}]}"#,
                "a call names a function that was not offered",
            ),
            (
                &auto,
                r#"{"tool_calls":[{"name":"add_fact","arguments":{"text":5}}]}"#,
                "the arguments of a call do not fit the parameters of its function",
            ),
            (
                &auto,
                r#"{"final":"  "}"#,
                "the answer was neither a call nor a final text",
            ),
            (
                &required,
                r#"{"final":"done"}"#,
                "the answer was a final text where a call is required",
            ),
        ] {
            assert!(request.shape(answer).is_none(), "{answer}");
            assert_eq!(request.why_no_call(answer), why, "{answer}");
        }
        // An answer that is taken has nothing to explain.
        let taken = r#"{"tool_calls":[{"name":"add_fact","arguments":{"text":"x"}}]}"#;
        assert!(matches!(auto.shape(taken), Some(Shaped::Calls(_))));
    }
}
