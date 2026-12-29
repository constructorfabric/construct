// Worker stdout and stderr are discarded. Route model diagnostics through Event.
#![deny(clippy::print_stderr, clippy::print_stdout)]
//! Construct's model calls answered by Claude Code (the `claude-code` harness).
//!
//! The gateway hands a chat-completions request here when the harness is Claude Code. One
//! `claude -p` runs per attempt, on the model the caller gives (`--model`, the model chosen for
//! the call's flow), in one turn and with none of its own tools, in a folder of its
//! own that the Claude Code reader skips (see `workspace::agent_session_folders`), and no session
//! is kept. The text never goes in the arguments. It goes in on stdin, except for a request with
//! functions: the part of its text that stays the same from one request to the next until the
//! profile changes (the instructions, the functions and the `<profile>` block of the first turn)
//! goes in a file given with `--system-prompt-file`, so Claude Code reads it from the cache, and
//! the turns go on stdin.
//! That file takes the place of Claude Code's own system prompt. Only this user can read
//! it; it is removed after the run, and a file left by an agent that stopped during a run is
//! removed by the next run.
//!
//! A model the account cannot use is not a failure: the attempt runs again on the account's
//! default model and, once that answers, so do the flow's next calls for that model until the
//! agent starts again.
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
//! tried again; where a final text is accepted, the next attempts are told to reply in the JSON
//! form. The answer's `usage` is the tokens of the attempt that gave it, every token of the prompt
//! counted, read from the cache or not; each attempt with a result logs its tokens, its cost and
//! the names of the models it used under the call's [`Flow`] (an attempt that times out has no
//! result and logs none). The cost of every answered call also goes to the spend (see `spend`);
//! a run without a result (timed out or killed) is not counted. The person's text and the text of
//! `claude`'s answer are never logged; for an answer in neither form, the log names only its keys
//! that are words of the answer's forms or names of recognized offered functions. The sign-in is Claude
//! Code's own. The person's Claude Code
//! settings, hooks, memory files and skills are not loaded (the sign-in is not among them).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::StatusCode;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::claude_chat::{Group, claude_command, drain_stderr, end_process, stderr_text};
use crate::claude_code::{SIGN_IN_HINT, Search};
use crate::claude_stream::{signed_out, usage_limit};
use crate::diagnostics::Event;
use crate::model::{ClaudeModelName, Flow};
use crate::spend::{Spend, Used};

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
    /// A refusal is scoped to the flow and selected model. Gateways of the running
    /// agent share this history so a lock need not probe an unavailable model again.
    pub(crate) fallback: Arc<Mutex<crate::model::Fallback>>,
    /// Where the cost of each attempt that gets a result is added, for the cap on the background
    /// work; none for the tests that do not look at it.
    spend: Option<Spend>,
}

/// The tokens of one `claude` run, as the `usage` of its result object gives them.
#[derive(Clone, Copy, Debug, Default)]
struct Tokens {
    input: u64,
    cache_write: u64,
    cache_read: u64,
    output: u64,
}

impl Tokens {
    /// The tokens in `usage`; a field that is missing or not a count is 0.
    fn of(usage: &Value) -> Self {
        let count = |name: &str| usage[name].as_u64().unwrap_or(0);
        Self {
            input: count("input_tokens"),
            cache_write: count("cache_creation_input_tokens"),
            cache_read: count("cache_read_input_tokens"),
            output: count("output_tokens"),
        }
    }

    /// Every token of the prompt, read from the cache or not.
    fn prompt(self) -> u64 {
        self.input + self.cache_write + self.cache_read
    }

    /// The `usage` of a chat-completions answer.
    fn usage(self) -> Value {
        json!({
            "prompt_tokens": self.prompt(),
            "completion_tokens": self.output,
            "total_tokens": self.prompt() + self.output,
            "prompt_tokens_details": { "cached_tokens": self.cache_read },
        })
    }
}

/// What one `claude` run spent: its tokens, its cost, and the cost of each model it used.
#[derive(Debug, Default)]
pub(crate) struct Spent {
    usage: Tokens,
    total_cost_usd: f64,
    model_usage: BTreeMap<String, f64>,
}

impl Spent {
    /// What the result object says. Each field is read on its own: one that is missing or of
    /// another shape counts 0 and leaves the others as they are.
    pub(crate) fn of(result: &Value) -> Self {
        let model_usage = result["modelUsage"]
            .as_object()
            .map(|models| {
                models
                    .iter()
                    .map(|(model, used)| (model.clone(), used["costUSD"].as_f64().unwrap_or(0.0)))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            usage: Tokens::of(&result["usage"]),
            total_cost_usd: result["total_cost_usd"].as_f64().unwrap_or(0.0),
            model_usage,
        }
    }

    /// The run as one call.
    pub(crate) fn used(&self) -> Used {
        Used {
            calls: 1,
            prompt: self.usage.prompt(),
            answer: self.usage.output,
            usd: self.total_cost_usd,
            unpriced: 0,
        }
    }

    /// The log line of an attempt of `flow` that took `took`: the numbers, and the names of the
    /// models as `modelUsage` gives them.
    pub(crate) fn line(&self, flow: Flow, took: Duration) -> String {
        // modelUsage keys come from a subprocess. Only log known Claude model ID shapes,
        // never a custom name, a path or text that could inject another record.
        static MODEL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"\Aclaude-(?:[0-9]{1,2}-){0,2}(?:haiku|sonnet|opus)(?:-[0-9]{1,2}){0,2}(?:-[0-9]{8})?(?:\[1m\])?\z")
                .unwrap_or_else(|_| unreachable!("fixed model ID pattern"))
        });
        let t = self.usage;
        let mut line = format!(
            "model: usage flow={} in={} cache_write={} cache_read={} out={} cost={:.4} ms={}",
            flow.name(),
            t.input,
            t.cache_write,
            t.cache_read,
            t.output,
            self.total_cost_usd,
            took.as_millis(),
        );
        for (model, cost) in self
            .model_usage
            .iter()
            .filter(|(name, _)| MODEL.is_match(name))
            .take(16)
        {
            let _ = write!(line, " {model}={cost:.4}");
        }
        line
    }
}

/// Where the `<profile>` block of `text` is, its tags included; none when it has none or the block
/// is not closed. The planner of Construct puts the person's profile there, after the record, and
/// writes every `<` and `>` of its data as a JSON escape, so the tags are its own.
fn profile_span(text: &str) -> Option<Range<usize>> {
    const END: &str = "</profile>";
    let start = text.find("<profile>")?;
    let end = start + text[start..].find(END)? + END.len();
    Some(start..end)
}

/// Why an answer is a JSON object that holds neither form.
const NEITHER: &str = "the answer was a JSON object with neither tool_calls nor final";
/// What the attempts after an answer that was not taken are told, below the turns.
const NOT_TAKEN: &str = "Your last answer was not accepted. Reply with one JSON object only, with no words around it: call functions, or give {\"final\": \"<one line>\"} when you are done or nothing changes.";
/// The keys of an answer the log may name: the words of the two forms and of the shapes a call is
/// often written in. Any other key may be the person's words, and is only counted.
const KNOWN_KEYS: [&str; 12] = [
    "tool_calls",
    "final",
    "name",
    "arguments",
    "function",
    "tool",
    "call",
    "calls",
    "type",
    "id",
    "input",
    "parameters",
];

/// Only this module can construct a failure from a fixed reason and validated answer keys.
pub(crate) struct Failure(Cow<'static, str>);

impl Failure {
    pub(crate) fn description(&self) -> &str {
        &self.0
    }
}

/// Report the shape of a successful retry without the text or the names of tools.
fn answered(attempt: u32, attempts: u32, answer: Option<&Shaped>) -> Option<Event<'static>> {
    let (kind, calls) = match answer {
        Some(Shaped::Text(_)) => ("a text", None),
        Some(Shaped::Calls(calls)) => ("function calls", Some(calls.len())),
        None => ("a refusal", None),
    };
    (attempt > 1).then_some(Event::Answered {
        attempt,
        attempts,
        kind,
        calls,
    })
}

/// What one attempt came to.
enum Once {
    Answer(String),
    Refused(String),
    UsageLimit,
    SignedOut,
    /// The model asked for does not exist or the account may not use it.
    ModelUnavailable,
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
            fallback: Arc::default(),
            spend: None,
        }
    }

    /// Add the cost of every attempt that gets a result to `spend`.
    #[must_use]
    pub fn with_spend(mut self, spend: Spend) -> Self {
        self.spend = Some(spend);
        self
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

    /// Answer the chat-completions request `body` of `flow` on `model` (on the account's default
    /// model when the account cannot use `model`): up to `attempts` attempts of `limit` each, with
    /// `pause` times the attempt's number between them. Every attempt that gets a result logs its
    /// usage.
    pub async fn complete(
        &self,
        body: &[u8],
        flow: Flow,
        model: ClaudeModelName,
        attempts: u32,
        limit: Duration,
        pause: Duration,
    ) -> Reply {
        let request = match Request::parse(body) {
            Ok(request) => request,
            Err(message) => {
                // Unknown field names can contain arbitrary text. Only return details to the caller.
                Event::InvalidRequest.emit();
                return Some(error(
                    StatusCode::BAD_REQUEST,
                    "invalid_request_error",
                    message,
                ));
            }
        };
        let mut prompt = request.prompt();
        let mut told_not_taken = false;
        if let Some(event) = request.sizes(flow) {
            event.emit();
        }
        // Waiting for a place counts against the caller's own limit for the whole call.
        let Ok(_slot) = self.slots.acquire().await else {
            return None;
        };
        for attempt in 1..=attempts {
            let (once, spent) =
                match timeout(limit, self.once_or_default(&prompt, flow, model)).await {
                    Ok(attempted) => attempted,
                    Err(_) => (Once::Failed("timeout"), None),
                };
            let tokens = spent.map(|s| s.usage).unwrap_or_default();
            let failure: Cow<'static, str> = match once {
                Once::Answer(text) => {
                    if let Some(shaped) = request.shape(&text) {
                        if let Some(event) = answered(attempt, attempts, Some(&shaped)) {
                            event.emit();
                        }
                        return Some(match shaped {
                            Shaped::Text(text) => text_answer(&text, tokens),
                            Shaped::Calls(calls) => calls_answer(&calls, tokens),
                        });
                    }
                    // The same prompt gets the same answer again: the next attempts are told the
                    // form.
                    if request.takes_final() && !told_not_taken {
                        let _ = write!(prompt.stdin, "\n\n{NOT_TAKEN}");
                        told_not_taken = true;
                    }
                    let why = request.why_not_shaped(&text);
                    if why == NEITHER {
                        format!("{why}, {}", request.keys_line(&text)).into()
                    } else {
                        why.into()
                    }
                }
                Once::Refused(text) => {
                    if let Some(event) = answered(attempt, attempts, None) {
                        event.emit();
                    }
                    return Some(refusal_answer(&text, tokens));
                }
                // Not retried: the limit stays until it resets.
                Once::UsageLimit => {
                    Event::Limit(flow).emit();
                    return Some(error(
                        StatusCode::TOO_MANY_REQUESTS,
                        "rate_limit_error",
                        "Claude Code's usage limit is reached; try again after it resets",
                    ));
                }
                Once::SignedOut => {
                    Event::SignedOut.emit();
                    return Some(error(
                        StatusCode::UNAUTHORIZED,
                        "authentication_error",
                        SIGN_IN_HINT,
                    ));
                }
                // With no model asked for, or after the default did not answer either.
                Once::ModelUnavailable => "the model is not available".into(),
                Once::Failed(kind) => kind.into(),
            };
            // The kind of failure only: the text is the person's.
            Event::Failure {
                reason: Failure(failure),
                attempt,
                attempts,
            }
            .emit();
            if attempt < attempts {
                tokio::time::sleep(pause * attempt).await;
            }
        }
        None
    }

    /// One run of `claude` on `model`, or on the account's default model when the account cannot
    /// use `model`: then the run is made again at once with no model asked for. Once the default
    /// answers, the model is remembered, so the next calls do not ask for it.
    async fn once_or_default(
        &self,
        prompt: &Prompt,
        flow: Flow,
        model: ClaudeModelName,
    ) -> (Once, Option<Spent>) {
        let probe = {
            let state = crate::sync::lock(&self.fallback);
            (!state.unavailable.contains(&(flow, model))).then_some(state.generation)
        };
        if let Some(generation) = probe {
            let (once, spent) = self.once(prompt, flow, Some(model)).await;
            if !matches!(once, Once::ModelUnavailable) {
                return (once, spent);
            }
            let (once, spent) = self.once(prompt, flow, None).await;
            if matches!(once, Once::Answer(_) | Once::Refused(_)) {
                let mut state = crate::sync::lock(&self.fallback);
                if state.generation == generation {
                    state.unavailable.insert((flow, model));
                    drop(state);
                    Event::Fallback(flow, model).emit();
                }
            }
            return (once, spent);
        }
        self.once(prompt, flow, None).await
    }

    /// One run of `claude` on `model`, or on the account's default model with none: what it came
    /// to, and what it spent when it gave a result, which it logs under `flow`.
    async fn once(
        &self,
        prompt: &Prompt,
        flow: Flow,
        model: Option<ClaudeModelName>,
    ) -> (Once, Option<Spent>) {
        let started = Instant::now();
        let search = self.search.clone().unwrap_or_else(Search::from_env);
        let program = self
            .program
            .clone()
            .or_else(|| crate::claude_code::find(&search).map(|found| found.path));
        let Some(program) = program else {
            return (Once::Failed("Claude Code is not installed"), None);
        };
        if std::fs::create_dir_all(&self.folder).is_err() {
            return (Once::Failed("the folder cannot be opened"), None);
        }
        let system = match &prompt.system {
            Some(text) => match SystemFile::write(&self.folder, text) {
                Some(file) => Some(file),
                None => return (Once::Failed("the system prompt cannot be written"), None),
            },
            None => None,
        };
        let arguments = arguments(model, system.as_ref().map(SystemFile::path));
        let mut command = claude_command(&program, &search, &self.folder, arguments);
        let Ok(mut child) = command.spawn() else {
            return (Once::Failed("Claude Code does not start"), None);
        };
        let mut group = Group(child.id());
        let stderr = child.stderr.take().map(drain_stderr);
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return (Once::Failed("Claude Code does not start"), None);
        };
        // Written on its own task: a `claude` that does not read must not hold this one.
        let text = prompt.stdin.clone();
        let writer = tokio::spawn(async move {
            let _ = stdin.write_all(text.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
        let result = read_result(stdout).await;
        writer.abort();
        let spent = result.as_ref().map(Spent::of);
        if let Some(spent) = &spent {
            let elapsed = started.elapsed();
            if let Some(spend) = &self.spend {
                spend.add(spent.total_cost_usd);
                spend.add_used(flow, spent.used());
            }
            Event::Usage(flow, spent, elapsed).emit();
        }
        if result.as_ref().is_some_and(|v| !errored(v)) {
            // Claude Code stays for most of a second after its answer, and the time the host gives
            // a plan runs on in each of its rounds, so the process is ended on a task of its own.
            tokio::spawn(async move {
                end_process(&mut child, &group, true).await;
                group.disarm();
                let _ = stderr_text(stderr).await;
            });
            return (classify(result.as_ref(), "", true), spent);
        }
        end_process(&mut child, &group, true).await;
        group.disarm();
        let said = stderr_text(stderr).await;
        let exited_well = child.try_wait().ok().flatten().is_some_and(|s| s.success());
        (classify(result.as_ref(), &said, exited_well), spent)
    }
}

/// What `claude` is given: the system prompt that stays the same from one request to the next,
/// when the request has one, and the text on stdin.
struct Prompt {
    system: Option<String>,
    stdin: String,
}

/// A system prompt written for one run of `claude`. Only this user can read it, and it is removed
/// when the run is over.
struct SystemFile(PathBuf);

impl SystemFile {
    /// Writes `text` in `folder`, after the files that an agent which stopped during a run left
    /// there are removed: they hold what the person said.
    fn write(folder: &Path, text: &str) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let own = format!(".system-{}-", std::process::id());
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(".system-") && name.ends_with(".txt") && !name.starts_with(&own) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!("{own}{n}.txt"));
        let mut file = crate::records::private_options()
            .write(true)
            .create_new(true)
            .open(&path)
            .ok()?;
        let written = Self(path);
        file.write_all(text.as_bytes()).ok()?;
        Some(written)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for SystemFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The arguments of `claude`: one turn on `model` (with none, the account's default model), with
/// the system prompt in `system` when there is one, the answer as one JSON object, no tool, no
/// session.
fn arguments(model: Option<ClaudeModelName>, system: Option<&Path>) -> Vec<String> {
    let model = model.map(|m| ["--model", m.as_str()]);
    let mut arguments: Vec<String> = ["-p"]
        .into_iter()
        .chain(model.into_iter().flatten())
        .chain([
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
        ])
        .map(str::to_owned)
        .collect();
    if let Some(path) = system {
        arguments.push("--system-prompt-file".to_owned());
        arguments.push(path.to_string_lossy().into_owned());
    }
    arguments
}

/// What an attempt came to, from the result object of `claude`'s output, what it said on stderr
/// and whether it exited well.
fn classify(result: Option<&Value>, said: &str, exited_well: bool) -> Once {
    let text = result
        .and_then(|v| v["result"].as_str())
        .unwrap_or_default();
    let heard = format!("{said} {text}").to_ascii_lowercase();
    let errored = result.is_some_and(errored);
    if (errored || result.is_none()) && usage_limit(&heard) {
        return Once::UsageLimit;
    }
    if (errored || result.is_none()) && signed_out(&heard) {
        return Once::SignedOut;
    }
    if errored && result.is_some_and(model_unavailable) {
        return Once::ModelUnavailable;
    }
    match result {
        Some(v) if !errored => {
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

/// Whether the result object tells of an error, not of an answer.
fn errored(result: &Value) -> bool {
    result["is_error"].as_bool() == Some(true) || result["subtype"] != "success"
}

/// Whether an error result says the model asked for does not exist or the account may not use
/// it: the API does not find the model (`not_found_error`), or Claude Code says so.
pub(crate) fn model_unavailable(result: &Value) -> bool {
    result["api_error_type"] == "not_found_error"
        || result["result"]
            .as_str()
            .is_some_and(|text| text.contains("issue with the selected model"))
}

/// The `result` object of `claude`'s output, as soon as a line completes it; the end of the output
/// is waited for only when none does.
async fn read_result(stdout: impl AsyncRead + Unpin) -> Option<Value> {
    let mut stdout = BufReader::new(stdout.take(OUTPUT_LIMIT));
    let mut out = Vec::new();
    while stdout
        .read_until(b'\n', &mut out)
        .await
        .is_ok_and(|n| n > 0)
    {
        if let Some(result) = result_of(&out) {
            return Some(result);
        }
    }
    None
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

/// What a field of an answer that is neither a call nor a final text holds.
enum Field {
    Absent,
    Empty,
    Other,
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

    /// Whether the answer may be the final text in the JSON form: functions are offered and none
    /// must be called.
    fn takes_final(&self) -> bool {
        self.calls_functions() && !self.must_call
    }

    /// The keys of the first JSON object in `text`, for the log: the keys in [`KNOWN_KEYS`] and the
    /// names of known offered functions are named, any other key is only counted, and the line says
    /// whether the object was the whole answer or was found among words.
    fn keys_line(&self, text: &str) -> String {
        let Some((object, inner)) = json_values(text)
            .find_map(|(value, inner)| value.as_object().cloned().map(|object| (object, inner)))
        else {
            return "keys: none".to_owned();
        };
        let known = |key: &&String| {
            // Function names are supplied in the request. Only name the planner's known
            // tools when actually offered. Count other names like any unrecognized key.
            KNOWN_KEYS.contains(&key.as_str())
                || (matches!(
                    key.as_str(),
                    "add" | "link" | "replace" | "remove" | "add_fact"
                ) && self.functions.iter().any(|f| &f.name == *key))
        };
        let named: Vec<&str> = object.keys().filter(known).map(String::as_str).collect();
        let others = object.len() - named.len();
        let mut line = String::from("keys: ");
        line.push_str(&if named.is_empty() {
            "none named".to_owned()
        } else {
            named.join(", ")
        });
        if others > 0 {
            let _ = write!(line, " and {others} other");
        }
        line.push_str(if inner == unfenced(text) {
            ", the whole answer"
        } else {
            ", among words"
        });
        line
    }

    /// What `claude` is given. With functions, the instructions, the functions and the `<profile>`
    /// block of the first turn are the system prompt, and the turns, with the profile cut out of
    /// the first, go on stdin. The system prompt is then the same in every round and in every
    /// request until the profile changes, so Claude Code reads it from the cache: a part that
    /// changes from one request to the next, such as the record, would stop the whole block from
    /// being read. Without functions, everything goes on stdin.
    fn prompt(&self) -> Prompt {
        let mut head = self.head();
        if !self.calls_functions() {
            if let [("User", only)] = self.turns.as_slice() {
                let _ = write!(head, "\n{only}\n");
            } else {
                Self::write_turns(&mut head, &self.turns);
            }
            return Prompt {
                system: None,
                stdin: head,
            };
        }
        let mut turns = self.turns.clone();
        if let Some((_, first)) = turns.first_mut()
            && let Some(span) = profile_span(first)
        {
            let _ = write!(head, "\n{}\n", &first[span.clone()]);
            first.replace_range(span, "");
            first.truncate(first.trim_end().len());
        }
        let mut stdin = String::new();
        Self::write_turns(&mut stdin, &turns);
        stdin.push_str("\nReply to the conversation now, in one of the two forms.");
        Prompt {
            system: Some(head),
            stdin,
        }
    }

    /// `turns`, each with who it is from.
    fn write_turns(out: &mut String, turns: &[(&'static str, String)]) {
        for (who, text) in turns {
            let _ = write!(out, "\n{who}:\n{text}\n");
        }
    }

    /// The log line of the sizes in bytes of the parts of a request with functions: the rules of
    /// the answer with the functions in them, the functions alone, the request's system texts,
    /// the first turn, the `<profile>` block in it (0 when it has none) and the later turns. Never
    /// their text. None for a request without functions.
    fn sizes(&self, flow: Flow) -> Option<Event<'static>> {
        if !self.calls_functions() {
            return None;
        }
        let (first, later) = self.turns.split_at(1);
        let bytes = |turns: &[(&'static str, String)]| -> usize {
            turns.iter().map(|(_, text)| text.len()).sum()
        };
        let profile = first
            .first()
            .and_then(|(_, text)| profile_span(text))
            .map_or(0, |span| span.len());
        Some(Event::Prompt {
            flow,
            rules: self.rules().len(),
            functions: self.described().to_string().len(),
            system: self.system.iter().map(String::len).sum(),
            first: bytes(first),
            profile,
            later: bytes(later),
            turns: self.turns.len(),
        })
    }

    /// The functions as `claude` is told of them.
    fn described(&self) -> Value {
        self.functions.iter().map(|f| f.described.clone()).collect()
    }

    /// What `claude` is told before the turns: the rules of the answer with the functions, and the
    /// request's system texts.
    fn head(&self) -> String {
        let mut out = self.rules();
        for text in &self.system {
            let _ = write!(out, "\n<instructions>\n{text}\n</instructions>\n");
        }
        out
    }

    /// How to answer, and the functions `claude` may call.
    fn rules(&self) -> String {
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
            let _ = write!(out, "\n<functions>\n{}\n</functions>\n", self.described());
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
        out
    }

    /// The answer as it is given back: a JSON one is cut out of a code fence, or out of the words
    /// the model put around it, and checked (an object for `json_object`, what the schema accepts
    /// for `json_schema`); with functions, the calls of offered functions with arguments that fit,
    /// or the final text. After the results of calls, a plain text with no JSON in it is the final
    /// text, as it is for any chat completion. `None` when it is none of these.
    fn shape(&self, text: &str) -> Option<Shaped> {
        if self.calls_functions() {
            return json_values(text)
                .find_map(|(answer, _)| self.calls_or_final(&answer))
                .or_else(|| self.plain_final(text));
        }
        if !self.json {
            return Some(Shaped::Text(text.to_owned()));
        }
        json_values(text)
            .find(|(value, _)| self.fits(value))
            .map(|(_, inner)| Shaped::Text(inner.to_owned()))
    }

    /// Whether `value` is the JSON answer the request asked for.
    fn fits(&self, value: &Value) -> bool {
        match &self.validator {
            Some(validator) => validator.is_valid(value),
            None => value.is_object(),
        }
    }

    /// The text as the final answer, when the model, after the results of its calls, answered in
    /// words and not in the JSON form: the planner of Construct is told to end its plan with one
    /// line. Not before a call has been made (words then may be a plan that was not carried out),
    /// not where a call is required, and not when the text holds a JSON object, which is a call
    /// or a final text that did not come out right.
    fn plain_final(&self, text: &str) -> Option<Shaped> {
        let text = text.trim();
        let after_calls = self.turns.iter().any(|(who, _)| *who == "Tool result");
        (!self.must_call && after_calls && !text.is_empty() && !text.contains(['{', '}']))
            .then(|| Shaped::Text(text.to_owned()))
    }

    /// Why `text` is not what was asked for, for the log: the kind of failure, never the text,
    /// which is the person's.
    fn why_not_shaped(&self, text: &str) -> &'static str {
        let Some((answer, _)) = json_values(text).next() else {
            return if text.contains('{') {
                "the answer was not JSON: a JSON object that cannot be read"
            } else {
                "the answer was not JSON: words only"
            };
        };
        if !self.calls_functions() {
            return "the answer was JSON that does not fit what was asked";
        }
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
        let Some(object) = answer.as_object() else {
            return "the answer was a JSON value that is not an object";
        };
        // A list of calls with calls in it, and a final text with words in it, were dealt with
        // above: what is left of each is absent, empty or of another kind.
        let calls = match object.get("tool_calls") {
            None | Some(Value::Null) => Field::Absent,
            Some(Value::Array(_)) => Field::Empty,
            Some(_) => Field::Other,
        };
        let last = match object.get("final") {
            None | Some(Value::Null) => Field::Absent,
            Some(Value::String(_)) => Field::Empty,
            Some(_) => Field::Other,
        };
        match (calls, last) {
            (Field::Absent, Field::Absent) => NEITHER,
            (Field::Empty, Field::Absent) => "the answer was an empty list of calls",
            (Field::Absent, Field::Empty) => "the answer was an empty final text",
            (Field::Empty, Field::Empty) => {
                "the answer was an empty list of calls and an empty final text"
            }
            (Field::Other, _) => "the answer's tool_calls was not a list",
            (_, Field::Other) => "the answer's final was not text",
        }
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

/// The most places in an answer that are tried as the start of a JSON value.
const MAX_STARTS: usize = 64;

/// The JSON values an answer holds, in order, each with the text it was read from: the whole text
/// (a code fence around it taken off) when it is one, else the values that begin at a `{` or a
/// `[` in it, one after another, each read as far as it goes and the words behind it left. A value
/// inside one that was read is not another. The model is asked for JSON only, and now and then
/// puts a sentence in front of it, or after it, or a fence among the words.
fn json_values(text: &str) -> impl Iterator<Item = (Value, &str)> + '_ {
    let whole_text = unfenced(text);
    let whole = serde_json::from_str::<Value>(whole_text)
        .ok()
        .map(|value| (value, whole_text));
    let scan = whole.is_none();
    let mut at = 0;
    let mut tried = 0;
    let scanned = std::iter::from_fn(move || {
        while scan && tried < MAX_STARTS {
            let start = at + text.get(at..)?.find(['{', '['])?;
            tried += 1;
            let mut values =
                serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
            if let Some(Ok(value)) = values.next() {
                let end = start + values.byte_offset();
                at = end;
                return Some((value, &text[start..end]));
            }
            // Not a value after all (a brace in a sentence): the next start is looked for.
            at = start + 1;
        }
        None
    });
    whole.into_iter().chain(scanned)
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

fn text_answer(text: &str, tokens: Tokens) -> (StatusCode, Bytes) {
    answer(
        &json!({ "role": "assistant", "content": text }),
        "stop",
        tokens,
    )
}

fn refusal_answer(refusal: &str, tokens: Tokens) -> (StatusCode, Bytes) {
    answer(
        &json!({ "role": "assistant", "content": null, "refusal": refusal }),
        "stop",
        tokens,
    )
}

/// The calls as `tool_calls`, each with an id of its own and its arguments as a JSON text.
fn calls_answer(calls: &[(String, Value)], tokens: Tokens) -> (StatusCode, Bytes) {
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
        tokens,
    )
}

/// A chat-completions answer with `message`, which used `tokens`.
fn answer(message: &Value, finish_reason: &str, tokens: Tokens) -> (StatusCode, Bytes) {
    let body = json!({
        "id": "chatcmpl-claude-code",
        "object": "chat.completion",
        "created": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        "model": "claude-code",
        "choices": [{ "index": 0, "message": message, "finish_reason": finish_reason }],
        "usage": tokens.usage(),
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

    #[test]
    fn the_log_lines_name_the_flow_and_hold_numbers_and_model_names_only() {
        let result = json!({
            "type": "result",
            "result": "the-persons-own-words-4711",
            "usage": { "input_tokens": 10, "cache_creation_input_tokens": 100,
                       "cache_read_input_tokens": 1000, "output_tokens": 5 },
            "total_cost_usd": 0.25,
            "modelUsage": {
                "claude-opus-5-5": { "costUSD": 0.2 },
                "claude-haiku-5-5": { "costUSD": 0.05 },
            },
        });
        assert_eq!(
            Spent::of(&result).line(Flow::Labeller, Duration::from_millis(1500)),
            "model: usage flow=labeller in=10 cache_write=100 cache_read=1000 out=5 \
             cost=0.2500 ms=1500 claude-haiku-5-5=0.0500 claude-opus-5-5=0.2000"
        );
        // A result with no usage, or with a usage of another shape, counts nothing.
        for result in [
            json!({ "type": "result" }),
            json!({ "type": "result", "usage": "many" }),
        ] {
            assert_eq!(
                Spent::of(&result).line(Flow::Planner, Duration::ZERO),
                "model: usage flow=planner in=0 cache_write=0 cache_read=0 out=0 cost=0.0000 ms=0"
            );
        }
        assert_eq!(
            Event::Limit(Flow::Suggestions).line(),
            "model: Claude Code's usage limit is reached flow=suggestions"
        );
        let calls = Shaped::Calls(vec![
            ("add_fact".to_owned(), json!({ "text": "x" })),
            ("add_fact".to_owned(), json!({ "text": "y" })),
        ]);
        assert_eq!(
            answered(2, 3, Some(&calls))
                .as_ref()
                .map(Event::line)
                .as_deref(),
            Some("model: Claude Code answered on attempt 2 of 3: function calls: 2")
        );
        let text = Shaped::Text("the person's words".to_owned());
        assert_eq!(
            answered(3, 3, Some(&text))
                .as_ref()
                .map(Event::line)
                .as_deref(),
            Some("model: Claude Code answered on attempt 3 of 3: a text")
        );
        // An answer at the first attempt follows no failure: there is nothing to say.
        assert!(answered(1, 3, Some(&text)).is_none());
    }

    #[test]
    fn a_model_the_account_cannot_use_is_told_apart_from_other_errors() {
        // What `claude -p --model <name>` gives for a model that does not exist or is not allowed.
        let refused = json!({
            "type": "result", "subtype": "success", "is_error": true,
            "api_error_status": 404, "api_error_type": "not_found_error",
            "result": "There's an issue with the selected model (claude-x). It may not exist or you may not have access to it.",
        });
        assert!(matches!(
            classify(Some(&refused), "", true),
            Once::ModelUnavailable
        ));
        let said_only = json!({
            "type": "result", "subtype": "success", "is_error": true,
            "result": "There is an issue with the selected model (opus).",
        });
        assert!(matches!(
            classify(Some(&said_only), "", true),
            Once::ModelUnavailable
        ));
        // A refusal of the account is not a refused model, and a sign-in comes first.
        let forbidden = json!({
            "type": "result", "subtype": "success", "is_error": true,
            "api_error_type": "permission_error", "result": "forbidden",
        });
        assert!(matches!(
            classify(Some(&forbidden), "", true),
            Once::Failed(_)
        ));
        let signed_out = json!({
            "type": "result", "subtype": "success", "is_error": true,
            "api_error_type": "not_found_error", "result": "Not logged in. Run /login",
        });
        assert!(matches!(
            classify(Some(&signed_out), "", true),
            Once::SignedOut
        ));
        // Another error, an answer that names a model, and a usage limit are not.
        let other = json!({
            "type": "result", "subtype": "success", "is_error": true,
            "api_error_status": 500, "api_error_type": "api_error", "result": "Overloaded",
        });
        assert!(matches!(classify(Some(&other), "", true), Once::Failed(_)));
        let answer = json!({
            "type": "result", "subtype": "success", "is_error": false,
            "result": "There's an issue with the selected model in your plan.",
        });
        assert!(matches!(classify(Some(&answer), "", true), Once::Answer(_)));
        let limit = json!({
            "type": "result", "subtype": "success", "is_error": true,
            "api_error_type": "not_found_error",
            "result": "Claude usage limit reached; it resets at 5pm",
        });
        assert!(matches!(classify(Some(&limit), "", true), Once::UsageLimit));
    }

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
    fn the_log_gives_the_size_of_each_part_of_a_request_with_functions_and_none_of_its_text() {
        let request = planned(
            "<record>r</record>\n\n<profile>\nfacts\n</profile>",
            &[json!({ "role": "user", "content": "more" })],
        );
        let functions = json!([{
            "name": "add_fact",
            "description": null,
            "parameters": { "type": "object" },
        }])
        .to_string();
        // The rules hold the functions, so their size counts them.
        assert!(request.rules().contains(&functions));
        assert_eq!(
            request.sizes(Flow::Planner).as_ref().map(Event::line).as_deref(),
            Some(
                format!(
                    "model: prompt bytes flow=planner rules_functions={} functions={} system=15 first_turn=46 profile=26 later_turns=4 turns=2",
                    request.rules().len(),
                    functions.len(),
                )
                .as_str()
            )
        );
        let plain = json!({ "messages": [{ "role": "user", "content": "hello" }] });
        let plain = Request::parse(plain.to_string().as_bytes()).expect("a request that parses");
        assert!(plain.sizes(Flow::Planner).is_none());
        // A first turn with no profile, or with one that is not closed, has none to count.
        assert_eq!(profile_span("<record>r</record>"), None);
        assert_eq!(profile_span("<record>r</record>\n<profile>\nfacts"), None);
    }

    fn planned(first: &str, later: &[Value]) -> Request {
        let mut messages = vec![
            json!({ "role": "system", "content": "Keep the facts." }),
            json!({ "role": "user", "content": first }),
        ];
        messages.extend_from_slice(later);
        let body = json!({
            "messages": messages,
            "tools": [{
                "type": "function",
                "function": { "name": "add_fact", "parameters": { "type": "object" } },
            }],
        });
        Request::parse(body.to_string().as_bytes()).expect("a request that parses")
    }

    #[test]
    fn the_profile_is_in_the_system_prompt_and_the_record_and_the_later_turns_are_on_stdin() {
        let later = [json!({ "role": "user", "content": "more" })];
        let one = planned("<record>one</record>\n\n<profile>\nfacts\n</profile>", &[]);
        let two = planned(
            "<record>two</record>\n\n<profile>\nfacts\n</profile>",
            &later,
        );
        let (one, two) = (one.prompt(), two.prompt());
        let system = one.system.expect("a system prompt");
        // Two records with the same profile have the same system prompt, so the second reads it
        // from the cache.
        assert_eq!(two.system.as_deref(), Some(system.as_str()));
        assert!(
            system.contains("Keep the facts.")
                && system.ends_with("\n<profile>\nfacts\n</profile>\n")
        );
        assert!(!system.contains("<record>"));
        assert_eq!(
            one.stdin,
            "\nUser:\n<record>one</record>\n\nReply to the conversation now, in one of the two forms."
        );
        assert_eq!(
            two.stdin,
            "\nUser:\n<record>two</record>\n\nUser:\nmore\n\nReply to the conversation now, in one of the two forms."
        );
        // With no profile, the system prompt holds the rules and the system texts only.
        let bare = planned("<record>r</record>", &[]).prompt();
        assert!(!bare.system.expect("a system prompt").contains("<record>"));
        assert!(bare.stdin.contains("<record>r</record>"));
    }

    #[test]
    fn the_log_says_why_an_answer_is_neither_a_call_nor_a_final_text() {
        let auto = offering("auto");
        let required = offering("required");
        for (request, answer, why) in [
            (
                &auto,
                "I will add the fact",
                "the answer was not JSON: words only",
            ),
            (
                &auto,
                r#"I will add it: {"tool_calls": [{"name": "add_fact""#,
                "the answer was not JSON: a JSON object that cannot be read",
            ),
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
                r#"{"answer":"done"}"#,
                "the answer was a JSON object with neither tool_calls nor final",
            ),
            (
                &auto,
                r#"{"tool_calls":[]}"#,
                "the answer was an empty list of calls",
            ),
            (
                &auto,
                r#"{"final":"  ","tool_calls":null}"#,
                "the answer was an empty final text",
            ),
            (
                &auto,
                r#"{"tool_calls":[],"final":""}"#,
                "the answer was an empty list of calls and an empty final text",
            ),
            (
                &auto,
                r#"{"final":null}"#,
                "the answer was a JSON object with neither tool_calls nor final",
            ),
            (
                &auto,
                r#"{"tool_calls":{"name":"add_fact"},"final":""}"#,
                "the answer's tool_calls was not a list",
            ),
            (
                &auto,
                r#"{"tool_calls":[],"final":5}"#,
                "the answer's final was not text",
            ),
            (
                &auto,
                r#"["add_fact"]"#,
                "the answer was a JSON value that is not an object",
            ),
            (
                &required,
                r#"{"final":"done"}"#,
                "the answer was a final text where a call is required",
            ),
        ] {
            assert!(request.shape(answer).is_none(), "{answer}");
            assert_eq!(request.why_not_shaped(answer), why, "{answer}");
        }
        // An answer that is taken has nothing to explain.
        let taken = r#"{"tool_calls":[{"name":"add_fact","arguments":{"text":"x"}}]}"#;
        assert!(matches!(auto.shape(taken), Some(Shaped::Calls(_))));
    }

    #[test]
    fn the_log_names_only_the_keys_of_the_forms_and_the_functions_and_none_of_the_text() {
        let auto = offering("auto");
        // Any other key may be the person's words, a name among them: it is counted only.
        assert_eq!(
            auto.keys_line(r#"{"name":"add_fact","Priya":1,"divorce_lawyer":true}"#),
            "keys: name and 2 other, the whole answer"
        );
        assert_eq!(
            auto.keys_line(r#"I add it: {"add_fact":{"text":"x"}}"#),
            "keys: add_fact, among words"
        );
        assert_eq!(auto.keys_line("{}"), "keys: none named, the whole answer");
        assert_eq!(auto.keys_line("words"), "keys: none");
        let mut custom = auto;
        custom.functions[0].name = "private_name".into();
        assert_eq!(
            custom.keys_line(r#"{"private_name":true}"#),
            "keys: none named and 1 other, the whole answer"
        );
    }

    fn call_of(shaped: Option<Shaped>) -> Vec<(String, Value)> {
        match shaped {
            Some(Shaped::Calls(calls)) => calls,
            _ => panic!("not a call"),
        }
    }

    #[test]
    fn a_call_is_taken_from_the_words_and_the_fence_the_model_put_around_it() {
        let request = offering("auto");
        let call = r#"{"tool_calls":[{"name":"add_fact","arguments":{"text":"x"}}]}"#;
        for answer in [
            call.to_owned(),
            format!("```json\n{call}\n```"),
            format!("I will add the fact now.\n{call}"),
            format!("{call}\nLet me know if that is what you wanted."),
            format!("Here is the call:\n```json\n{call}\n```\nDone."),
            // A brace in a sentence is not a value; the call behind it is.
            format!("The {{name}} of it: {call}"),
        ] {
            let calls = call_of(request.shape(&answer));
            assert_eq!(
                calls,
                [("add_fact".to_owned(), json!({ "text": "x" }))],
                "{answer}"
            );
        }
        // A value inside one that does not fit is not another one.
        let wrong = r#"{"tool_calls":[{"name":"drop_table","arguments":{"final":"x"}}]}"#;
        assert!(request.shape(wrong).is_none());
        assert!(request.shape(&format!("Hmm: {wrong}")).is_none());
        assert!(request.shape(r#"Sure: {"final": "  "}"#).is_none());
        // A final text in words around it is the final text.
        assert!(matches!(
            request.shape(r#"Done: {"final": "Added it."}"#),
            Some(Shaped::Text(text)) if text == "Added it."
        ));
    }

    #[test]
    fn a_json_answer_is_found_among_words_and_given_as_the_model_wrote_it() {
        let body = json!({
            "messages": [{ "role": "user", "content": "hello" }],
            "response_format": { "type": "json_object" },
        });
        let request = Request::parse(body.to_string().as_bytes()).expect("a request that parses");
        let object = r#"{"b": 1.0, "a": [1, 2]}"#;
        for answer in [
            object.to_owned(),
            format!("```json\n{object}\n```"),
            format!("Here you are.\n{object}\nAnything else?"),
        ] {
            assert!(
                matches!(request.shape(&answer), Some(Shaped::Text(text)) if text == object),
                "{answer}"
            );
        }
        assert!(request.shape("no object here, only words").is_none());
        assert_eq!(
            request.why_not_shaped("no object here, only words"),
            "the answer was not JSON: words only"
        );
        assert!(request.shape("[1, 2]").is_none());
        assert_eq!(
            request.why_not_shaped("[1, 2]"),
            "the answer was JSON that does not fit what was asked"
        );
    }

    fn after_a_call(tool_choice: &str) -> Request {
        let body = json!({
            "messages": [
                { "role": "user", "content": "hello" },
                { "role": "assistant", "content": null, "tool_calls": [{
                    "id": "c1", "type": "function",
                    "function": { "name": "add_fact", "arguments": "{\"text\":\"x\"}" },
                }] },
                { "role": "tool", "tool_call_id": "c1", "content": "added fact as 1" },
            ],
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
    fn words_after_the_results_of_calls_are_the_final_text_and_words_before_any_call_are_not() {
        let after = after_a_call("auto");
        assert!(matches!(
            after.shape("  Added the fact.\n"),
            Some(Shaped::Text(text)) if text == "Added the fact."
        ));
        // JSON that did not come out right is retried, not taken for words.
        assert!(
            after
                .shape(r#"Then {"tool_calls": [{"name": "x""#)
                .is_none()
        );
        assert!(after.shape("   ").is_none());
        // Where a call is required, words are not an answer.
        assert!(after_a_call("required").shape("Added the fact.").is_none());
        // Nothing has been called: words may be a plan that was not carried out.
        assert!(offering("auto").shape("Added the fact.").is_none());
    }
}
