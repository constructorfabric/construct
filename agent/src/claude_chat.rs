//! A chat turn answered by Claude Code (the `claude-code` harness).
//!
//! The turn runs in `claude -p --input-format stream-json --output-format stream-json --verbose
//! --include-partial-messages`, as a process of its own, in its own process group, with the
//! workspace folder as its working directory. `--session-id <conversation>` starts the session of
//! a new conversation and `--resume <conversation>` goes on with it, also after an agent restart,
//! since Claude Code keeps its sessions itself.
//!
//! Claude Code's own tools are not confined by the workspace folder's handle, so they are
//! confined by what it is told: `--permission-mode dontAsk` (anything not allowed is refused,
//! never asked), `--allowedTools` for `Read`, `Glob`, `Grep`, `Write` and `Edit` only, a deny list
//! for the shell and the network, no MCP servers, and the folder as `cwd`.
//!
//! The person's sign-in is Claude Code's own: no key and no inherited Claude Code variable is
//! passed on, `--bare` is never given (it skips the subscription), and no credential file or
//! keychain entry is opened. What it writes to stderr is read to classify a failure, kept in
//! memory and dropped; neither stderr nor an answer is ever logged.
//!
//! Stop sends an `interrupt` control request and waits a moment for the turn to end; whatever has
//! not ended by then is killed, as a group. No `claude` process outlives its turn.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use chat_core::chat::{External, ExternalRun, ExternalTurn, Outcome, Step, StepFn};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::time::{Instant, timeout, timeout_at};

use crate::settings::{Harness, Settings};

/// How long after the interrupt the turn may take to end by itself: Stop ends within 2 seconds.
const INTERRUPT_GRACE: Duration = Duration::from_millis(1200);
/// How long a finished turn's process may take to exit before it is killed.
const EXIT_GRACE: Duration = Duration::from_millis(1500);
/// Most bytes of stderr kept, to classify a failure.
const STDERR_LIMIT: u64 = 16 * 1024;
/// Most bytes read from stdout for one turn.
const STDOUT_LIMIT: u64 = 256 * 1024 * 1024;
const ALLOWED_TOOLS: &str = "Read,Glob,Grep,Write,Edit";
const DENIED_TOOLS: &str = "Bash,BashOutput,KillShell,WebFetch,WebSearch,Task,Agent,NotebookEdit,SlashCommand,Skill,TodoWrite";

/// The chat harness over Claude Code.
pub struct ClaudeChat {
    settings: Settings,
    /// The workspace folder: the working directory of every turn.
    cwd: PathBuf,
    /// Where `claude` is, when not searched for (tests).
    program: Option<PathBuf>,
}

impl ClaudeChat {
    #[must_use]
    pub fn new(settings: Settings, workspace: PathBuf) -> Self {
        Self {
            settings,
            cwd: workspace,
            program: None,
        }
    }

    /// Use the program at `path` instead of searching for `claude`.
    #[must_use]
    pub fn with_program(mut self, path: PathBuf) -> Self {
        self.program = Some(path);
        self
    }

    fn find(&self) -> Option<PathBuf> {
        if let Some(program) = &self.program {
            return Some(program.clone());
        }
        let home = crate::ipc::absolute_env_path("HOME");
        crate::claude_code::find(std::env::var_os("PATH").as_deref(), home.as_deref())
            .map(|found| found.path)
    }

    async fn turn(&self, turn: ExternalTurn<'_>, step: StepFn<'_>) -> Outcome {
        let Some(program) = self.find() else {
            return Outcome::Failed("Claude Code is not installed".into());
        };
        if std::fs::create_dir_all(&self.cwd).is_err() {
            return Outcome::Failed("the workspace folder cannot be opened".into());
        }
        let mut resume = turn.resume;
        let mut step = step;
        for _ in 0..2 {
            match self.attempt(&program, &turn, resume, &mut step).await {
                Attempt::Ended(outcome) => return outcome,
                // The session is not where it was thought to be: try the other way once.
                Attempt::WrongSession => resume = !resume,
            }
        }
        Outcome::Failed("Claude Code could not open the conversation".into())
    }

    async fn attempt(
        &self,
        program: &Path,
        turn: &ExternalTurn<'_>,
        resume: bool,
        step: &mut StepFn<'_>,
    ) -> Attempt {
        let mut command = Command::new(program);
        command
            .args([
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--permission-mode",
                "dontAsk",
                "--allowedTools",
                ALLOWED_TOOLS,
                "--disallowedTools",
                DENIED_TOOLS,
                "--strict-mcp-config",
                if resume { "--resume" } else { "--session-id" },
                turn.conversation,
            ])
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .process_group(0);
        for (name, _) in std::env::vars_os() {
            if crate::claude_code::is_inherited(&name) {
                command.env_remove(&name);
            }
        }
        command.env_remove("ELECTRON_RUN_AS_NODE");
        if resume {
            command.env("CLAUDE_CODE_RESUME_INTERRUPTED_TURN", "1");
            command.env("CLAUDE_CODE_RESUME_REASON", "user_resume");
        }
        let Ok(mut child) = command.spawn() else {
            return Attempt::Ended(Outcome::Failed("Claude Code does not start".into()));
        };
        let group = child.id();
        let stderr = child.stderr.take().map(drain_stderr);
        let outcome = self.drive(&mut child, turn, step).await;
        end_process(&mut child, group).await;
        let stderr = stderr_text(stderr).await;
        match outcome {
            Driven::Ended(outcome) => Attempt::Ended(outcome),
            Driven::Closed { saw_output } => {
                let said = stderr.to_ascii_lowercase();
                if !saw_output
                    && (said.contains("no conversation found") || said.contains("already in use"))
                {
                    return Attempt::WrongSession;
                }
                Attempt::Ended(Outcome::Failed(closed_reason(&said)))
            }
        }
    }

    /// Send the message and read the turn until it ends, is stopped or the output closes.
    async fn drive(
        &self,
        child: &mut Child,
        turn: &ExternalTurn<'_>,
        step: &mut StepFn<'_>,
    ) -> Driven {
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Driven::Ended(Outcome::Failed("Claude Code does not start".into()));
        };
        let message = json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": turn.message }] },
        });
        if stdin
            .write_all(format!("{message}\n").as_bytes())
            .await
            .is_err()
            || stdin.flush().await.is_err()
        {
            return Driven::Closed { saw_output: false };
        }
        let mut lines = BufReader::new(stdout.take(STDOUT_LIMIT)).lines();
        let mut state = Reader::new(&self.cwd);
        let mut interrupted_at: Option<Instant> = None;
        // The process is gone but something it started may hold the pipe: what it wrote is read
        // for a moment, then the turn is over.
        let mut exited_at: Option<Instant> = None;
        let group = child.id();
        loop {
            let deadline = match (interrupted_at, exited_at) {
                (_, Some(at)) => Some(at + EXIT_GRACE),
                (Some(at), None) => Some(at + INTERRUPT_GRACE),
                (None, None) => None,
            };
            let next = async {
                match deadline {
                    Some(at) => timeout_at(at, lines.next_line()).await.ok(),
                    None => Some(lines.next_line().await),
                }
            };
            let line = tokio::select! {
                biased;
                () = turn.cancel.cancelled(), if interrupted_at.is_none() => {
                    let request = json!({
                        "type": "control_request",
                        "request_id": "stop",
                        "request": { "subtype": "interrupt" },
                    });
                    let _ = stdin.write_all(format!("{request}\n").as_bytes()).await;
                    let _ = stdin.flush().await;
                    interrupted_at = Some(Instant::now());
                    continue;
                }
                _ = child.wait(), if exited_at.is_none() => {
                    kill_group(group);
                    exited_at = Some(Instant::now());
                    continue;
                }
                line = next => line,
            };
            let line = match line {
                // Past the grace: the turn did not end by itself.
                None if exited_at.is_some() && interrupted_at.is_none() => {
                    return Driven::Closed {
                        saw_output: state.saw_output,
                    };
                }
                None => return Driven::Ended(Outcome::Stopped),
                Some(Ok(Some(line))) => line,
                Some(_) => {
                    if interrupted_at.is_some() {
                        return Driven::Ended(Outcome::Stopped);
                    }
                    return Driven::Closed {
                        saw_output: state.saw_output,
                    };
                }
            };
            match state.line(&line, step) {
                Event::Continue => {}
                Event::Finished(outcome) => {
                    drop(stdin);
                    let outcome = if interrupted_at.is_some() && outcome != Outcome::Done {
                        Outcome::Stopped
                    } else {
                        outcome
                    };
                    return Driven::Ended(outcome);
                }
                Event::ClientGone => return Driven::Ended(Outcome::Stopped),
            }
            if interrupted_at.is_some() && turn.cancel.is_cancelled() && state.finished {
                return Driven::Ended(Outcome::Stopped);
            }
        }
    }
}

impl External for ClaudeChat {
    fn takes(&self) -> bool {
        self.settings.harness() == Harness::ClaudeCode
    }

    fn run<'a>(&'a self, turn: ExternalTurn<'a>, step: StepFn<'a>) -> ExternalRun<'a> {
        Box::pin(self.turn(turn, step))
    }
}

enum Attempt {
    Ended(Outcome),
    WrongSession,
}

enum Driven {
    Ended(Outcome),
    /// The output closed with no `result`.
    Closed {
        saw_output: bool,
    },
}

enum Event {
    Continue,
    Finished(Outcome),
    ClientGone,
}

/// Drains stderr into memory, so a full pipe never blocks the process: the first bytes are kept
/// for [`stderr_text`], the rest dropped.
fn drain_stderr(mut pipe: tokio::process::ChildStderr) -> tokio::task::JoinHandle<String> {
    tokio::spawn(async move {
        let mut bytes = Vec::new();
        let _ = (&mut pipe).take(STDERR_LIMIT).read_to_end(&mut bytes).await;
        let _ = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await;
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

async fn stderr_text(handle: Option<tokio::task::JoinHandle<String>>) -> String {
    match handle {
        Some(handle) => timeout(Duration::from_millis(300), handle)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default(),
        None => String::new(),
    }
}

/// Reads the lines of one turn.
#[allow(clippy::struct_excessive_bools)]
struct Reader {
    cwd: String,
    saw_output: bool,
    /// Text came as deltas in the message that is going.
    streamed: bool,
    seen_calls: HashSet<String>,
    /// When Claude Code said the limit resets (epoch seconds).
    resets_at: Option<i64>,
    limit_hit: bool,
    finished: bool,
}

impl Reader {
    fn new(cwd: &Path) -> Self {
        let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        Self {
            cwd: cwd.to_string_lossy().into_owned(),
            saw_output: false,
            streamed: false,
            seen_calls: HashSet::new(),
            resets_at: None,
            limit_hit: false,
            finished: false,
        }
    }

    fn line(&mut self, line: &str, step: &mut StepFn<'_>) -> Event {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Event::Continue;
        };
        self.saw_output = true;
        match v["type"].as_str() {
            Some("stream_event") => self.stream_event(&v["event"], step),
            Some("assistant") => self.assistant(&v["message"], step),
            Some("user") => Self::results(&v["message"], step),
            Some("rate_limit_event") => {
                let info = &v["rate_limit_info"];
                if info["status"].as_str() == Some("rejected") {
                    self.limit_hit = true;
                }
                if let Some(at) = info["resetsAt"].as_i64() {
                    self.resets_at = Some(at);
                }
                Event::Continue
            }
            Some("result") => {
                self.finished = true;
                Event::Finished(self.result(&v))
            }
            _ => Event::Continue,
        }
    }

    fn stream_event(&mut self, event: &Value, step: &mut StepFn<'_>) -> Event {
        match event["type"].as_str() {
            Some("message_start") => self.streamed = false,
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                if let Some(text) = event["delta"]["text"].as_str().filter(|t| !t.is_empty()) {
                    self.streamed = true;
                    if !step(Step::Text(text)) {
                        return Event::ClientGone;
                    }
                }
            }
            _ => {}
        }
        Event::Continue
    }

    fn assistant(&mut self, message: &Value, step: &mut StepFn<'_>) -> Event {
        let Some(blocks) = message["content"].as_array() else {
            return Event::Continue;
        };
        for block in blocks {
            match block["type"].as_str() {
                Some("text") if !self.streamed => {
                    if let Some(text) = block["text"].as_str().filter(|t| !t.is_empty())
                        && !step(Step::Text(text))
                    {
                        return Event::ClientGone;
                    }
                }
                Some("tool_use") => {
                    let id = block["id"].as_str().unwrap_or_default();
                    if id.is_empty() || !self.seen_calls.insert(id.to_owned()) {
                        continue;
                    }
                    let name = block["name"].as_str().unwrap_or("tool");
                    let (arguments, line) = self.call(name, &block["input"]);
                    if !step(Step::Call {
                        id,
                        name,
                        arguments: &arguments,
                        line: &line,
                    }) {
                        return Event::ClientGone;
                    }
                }
                _ => {}
            }
        }
        // The text the deltas gave is stored; a later message starts again.
        Event::Continue
    }

    fn results(message: &Value, step: &mut StepFn<'_>) -> Event {
        let Some(blocks) = message["content"].as_array() else {
            return Event::Continue;
        };
        for block in blocks.iter().filter(|b| b["type"] == "tool_result") {
            let id = block["tool_use_id"].as_str().unwrap_or_default();
            let mut text = match &block["content"] {
                Value::String(s) => s.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            if block["is_error"].as_bool() == Some(true) {
                text = format!("Error: {text}");
            }
            if !step(Step::Result { id, text: &text }) {
                return Event::ClientGone;
            }
        }
        Event::Continue
    }

    /// The arguments as the chat's own tools write them (`path`, not `file_path`, relative to the
    /// workspace folder), and the line to show.
    fn call(&self, name: &str, input: &Value) -> (String, String) {
        let mut args = input.as_object().cloned().unwrap_or_default();
        if let Some(path) = args.remove("file_path") {
            args.insert("path".into(), path);
        }
        if let Some(Value::String(path)) = args.get_mut("path")
            && let Some(rest) = path.strip_prefix(&self.cwd)
        {
            *path = rest.trim_start_matches('/').to_owned();
        }
        let target = ["path", "pattern"]
            .iter()
            .find_map(|k| args.get(*k).and_then(Value::as_str))
            .unwrap_or_default();
        let line = if target.is_empty() {
            name.to_owned()
        } else {
            format!("{name} {target}")
        };
        (Value::Object(args).to_string(), line)
    }

    fn result(&self, v: &Value) -> Outcome {
        if v["is_error"].as_bool() != Some(true) && v["subtype"] == "success" {
            return Outcome::Done;
        }
        let said = v["result"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if self.limit_hit || (said.contains("limit") && said.contains("reset")) {
            return Outcome::Failed(self.limit_reason(&said));
        }
        if signed_out(&said) {
            return Outcome::Failed(crate::claude_code::SIGN_IN_HINT.to_owned());
        }
        if v["subtype"] == "error_during_execution" {
            // What an interrupt ends with; the caller maps it to a stop when one was asked.
            return Outcome::Failed("Claude Code stopped the answer".into());
        }
        Outcome::Failed("Claude Code could not answer".into())
    }

    fn limit_reason(&self, said: &str) -> String {
        if let Some(at) = self.resets_at
            && let Ok(t) = time::OffsetDateTime::from_unix_timestamp(at)
        {
            return format!(
                "usage limit reached, resets {:04}-{:02}-{:02} {:02}:{:02} UTC",
                t.year(),
                u8::from(t.month()),
                t.day(),
                t.hour(),
                t.minute()
            );
        }
        match said.split_once("resets") {
            Some((_, rest)) if !rest.trim().is_empty() && rest.len() < 60 => {
                format!("usage limit reached, resets{}", rest.trim_end())
            }
            _ => "usage limit reached".into(),
        }
    }
}

fn signed_out(said: &str) -> bool {
    [
        "not logged in",
        "/login",
        "invalid api key",
        "authentication",
    ]
    .iter()
    .any(|p| said.contains(p))
}

/// Why the output closed with no result, from what stderr said.
fn closed_reason(said: &str) -> String {
    if signed_out(said) {
        crate::claude_code::SIGN_IN_HINT.to_owned()
    } else if said.contains("limit") && said.contains("reset") {
        "usage limit reached".into()
    } else {
        "Claude Code stopped unexpectedly".into()
    }
}

/// End the process of a turn and everything it started: the group is killed, then the child is
/// waited for.
async fn end_process(child: &mut Child, group: Option<u32>) {
    // A turn that finished by itself closed stdin; give it a moment to exit.
    if timeout(EXIT_GRACE, child.wait()).await.is_err() {
        let _ = child.start_kill();
    }
    kill_group(group);
    let _ = timeout(Duration::from_secs(2), child.wait()).await;
}

/// `kill -KILL -<pgid>`: the workspace forbids unsafe code, so the signal goes through the
/// program that sends it.
fn kill_group(group: Option<u32>) {
    if let Some(pid) = group {
        let _ = std::process::Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
