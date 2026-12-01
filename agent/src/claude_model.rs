//! Construct's model calls answered by Claude Code (the `claude-code` harness).
//!
//! The gateway hands a chat-completions request here when the harness is Claude Code. One
//! `claude -p` runs per attempt, in one turn and with no tools, in a folder of its own that the
//! Claude Code reader skips (see `workspace::agent_session_folders`), and no session is kept. The
//! text goes in on stdin, never in the arguments. What `claude -p` cannot do (tools, streaming,
//! more than one answer, images, log probabilities, a stop sequence, any field this module does
//! not know) is refused with a plain `400`, not answered wrongly; only the fields in [`IGNORED`]
//! are accepted and not applied, since they tune the answer and do not change its shape. A JSON
//! answer (`response_format`) is asked for in the instruction and checked: `json_object` must
//! give a JSON object, `json_schema` a JSON value that the schema accepts. The person's text and
//! `claude`'s output are never logged; the sign-in is Claude Code's own. The person's Claude Code
//! settings, hooks, memory files and skills are not loaded (the sign-in is not among them).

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
    // Refused when they ask for something, checked by name.
    "tools",
    "functions",
    "tool_choice",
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
                    Some(text) => return Some(answer(&text, None)),
                    None => "the answer was not JSON",
                },
                Once::Refused(text) => return Some(answer("", Some(&text))),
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
        // The person's memory files and auto-memory would change the answers.
        command
            .env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1")
            .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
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

/// What a request asks for, once it is known `claude -p` can give it.
struct Request {
    system: Vec<String>,
    turns: Vec<(&'static str, String)>,
    /// Whether the answer must be JSON, and the schema it must match, when one is given.
    json: bool,
    schema: Option<Value>,
    /// The schema, compiled, when a `json_schema` is asked for.
    validator: Option<jsonschema::Validator>,
}

impl Request {
    /// Read a chat-completions body; the error is the plain reason it cannot be answered.
    fn parse(body: &[u8]) -> Result<Self, String> {
        let v: Value = serde_json::from_slice(body)
            .map_err(|_| "the request is not a JSON chat-completions request".to_owned())?;
        let unsupported = |what: &str| {
            format!(
                "Claude Code answers plain text and JSON requests only: {what} is not supported"
            )
        };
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
        for key in ["tools", "functions"] {
            if v[key].as_array().is_some_and(|a| !a.is_empty()) {
                return Err(unsupported("calling tools"));
            }
        }
        if !v["tool_choice"].is_null() && v["tool_choice"].as_str() != Some("none") {
            return Err(unsupported("tool_choice"));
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
        let mut system = Vec::new();
        let mut turns = Vec::new();
        for message in v["messages"]
            .as_array()
            .ok_or("the request has no messages")?
        {
            let text = text_of(&message["content"])
                .ok_or_else(|| unsupported("a message that is not text"))?;
            match message["role"].as_str() {
                Some("system" | "developer") => system.push(text),
                Some("user") => turns.push(("User", text)),
                Some("assistant") if message["tool_calls"].as_array().is_none_or(Vec::is_empty) => {
                    turns.push(("Assistant", text));
                }
                _ => return Err(unsupported("this kind of message")),
            }
        }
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
        })
    }

    /// The one text `claude` is given.
    fn prompt(&self) -> String {
        let mut out = String::from(
            "Answer the request below in one reply. You have no tools and no files: do not try to use any. Reply with the answer only.\n",
        );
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
    /// object for `json_object`, what the schema accepts for `json_schema`); `None` when it is
    /// not.
    fn shape(&self, text: &str) -> Option<String> {
        if !self.json {
            return Some(text.to_owned());
        }
        let trimmed = text.trim();
        let inner = trimmed
            .strip_prefix("```")
            .and_then(|t| t.strip_suffix("```"))
            .map_or(trimmed, |t| t.strip_prefix("json").unwrap_or(t).trim());
        let value = serde_json::from_str::<Value>(inner).ok()?;
        let fits = match &self.validator {
            Some(validator) => validator.is_valid(&value),
            None => value.is_object(),
        };
        fits.then(|| inner.to_owned())
    }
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

/// A chat-completions answer: `text`, or a refusal.
fn answer(text: &str, refusal: Option<&str>) -> (StatusCode, Bytes) {
    let message = match refusal {
        Some(r) => json!({ "role": "assistant", "content": null, "refusal": r }),
        None => json!({ "role": "assistant", "content": text }),
    };
    let body = json!({
        "id": "chatcmpl-claude-code",
        "object": "chat.completion",
        "created": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        "model": "claude-code",
        "choices": [{ "index": 0, "message": message, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 },
    });
    (StatusCode::OK, Bytes::from(body.to_string()))
}

/// An OpenAI-style error answer.
fn error(status: StatusCode, kind: &str, message: impl Into<String>) -> (StatusCode, Bytes) {
    let body = json!({ "error": { "message": message.into(), "type": kind, "param": null, "code": null } });
    (status, Bytes::from(body.to_string()))
}
