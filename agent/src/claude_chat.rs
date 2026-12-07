//! A chat turn answered by Claude Code (the `claude-code` harness).
//!
//! The turn runs `claude -p` with stream-json in and out, as a process group of its own with the
//! workspace folder as its working directory; Stop sends an `interrupt` request, then kills the
//! group. Claude Code's tools are not confined by the folder's handle, so they are by its rules:
//! `dontAsk`, reads and writes scoped to the folder, a deny list, no settings file. Its
//! sign-in is its own: no key or inherited Claude Code variable is passed, never `--bare`, no
//! credential file is opened. stderr is kept in memory to tell a failure and never logged.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use chat_core::chat::{External, ExternalRun, ExternalTurn, Outcome, Step, StepFn};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::time::{Instant, sleep_until, timeout};

use crate::claude_code::Search;
use crate::claude_stream::{Event, Reader, Steps, signed_out};
use crate::settings::{Harness, Settings};

/// How long after the interrupt the turn may take to end by itself. With the kill and the wait
/// after it, Stop ends within 2 seconds.
const INTERRUPT_GRACE: Duration = Duration::from_millis(1000);
/// How long a process that gave its result may take to exit before it is killed.
const EXIT_GRACE: Duration = Duration::from_millis(1500);
/// How long the leader of a killed group is waited for.
const KILLED_WAIT: Duration = Duration::from_millis(500);
/// How long the interrupt request may take to be written.
const WRITE_LIMIT: Duration = Duration::from_millis(200);
/// How long stderr is waited for once the process is gone.
const STDERR_WAIT: Duration = Duration::from_millis(300);
/// Silence from `claude` after which the turn is given up.
const IDLE_LIMIT: Duration = Duration::from_secs(300);
/// Most bytes of stderr kept, to tell a failure.
const STDERR_LIMIT: u64 = 16 * 1024;
/// Most bytes of one output line kept; a longer one is dropped. The bound on the memory of a turn.
const LINE_LIMIT: usize = 4 * 1024 * 1024;
/// Most bytes read from stdout for one turn.
const STDOUT_LIMIT: u64 = 256 * 1024 * 1024;
/// Most entries looked at when the workspace folder is checked for a link that leads out.
const WALK_LIMIT: usize = 20_000;
/// What `claude` may not use, whatever else allows it.
const DENIED_TOOLS: &str = "Bash,BashOutput,KillShell,WebFetch,WebSearch,Task,Agent,NotebookEdit,SlashCommand,Skill,TodoWrite";

/// What `claude` may do in the folder of a session: the tools it may use there, and the tools it
/// may not use in some of its subfolders. [`DENIED_TOOLS`] stay denied whatever these allow.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rules {
    pub(crate) allowed: &'static [&'static str],
    /// A subfolder, by its path in the folder, and the tools denied in it.
    pub(crate) denied: &'static [(&'static str, &'static [&'static str])],
}

/// The chat's rules: it reads and writes the files of the workspace folder, and never touches its
/// own settings folder there.
pub(crate) const CHAT_RULES: Rules = Rules {
    allowed: &["Read", "Edit", "Write"],
    denied: &[(".claude", &["Read", "Edit", "Write"])],
};

/// Claude Code sessions in one folder under fixed [`Rules`]: it finds `claude`, checks the folder,
/// and runs one turn of a session with the message its caller wrote.
pub(crate) struct ClaudeSession {
    /// The working directory of every turn.
    cwd: PathBuf,
    rules: Rules,
    /// Where `claude` is, when not searched for (tests).
    program: Option<PathBuf>,
    /// Where to search, in place of this process's own (tests).
    search: Option<Search>,
    idle: Duration,
}

/// What a turn needs once `claude` is found and the folder is checked.
pub(crate) struct Ready {
    program: PathBuf,
    search: Search,
    root: PathBuf,
}

impl Ready {
    /// `path`, as a tool of `claude` names it (from the root or in the folder), as a path in the
    /// folder; `None` for one outside it.
    pub(crate) fn inside(&self, path: &str) -> Option<String> {
        let path = Path::new(path);
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        full.strip_prefix(&self.root)
            .ok()
            .map(|inside| inside.to_string_lossy().into_owned())
            .filter(|inside| !inside.is_empty())
    }
}

/// One turn of a session.
pub(crate) struct SessionTurn<'a> {
    /// Continue the session `id`, or start it.
    pub(crate) resume: bool,
    pub(crate) id: &'a str,
    /// The content blocks of the message.
    pub(crate) content: Vec<serde_json::Value>,
    pub(crate) cancel: &'a tokio_util::sync::CancellationToken,
}

impl ClaudeSession {
    pub(crate) fn new(cwd: PathBuf, rules: Rules) -> Self {
        Self {
            cwd,
            rules,
            program: None,
            search: None,
            idle: IDLE_LIMIT,
        }
    }

    pub(crate) fn with_program(mut self, path: PathBuf) -> Self {
        self.program = Some(path);
        self
    }

    pub(crate) fn with_search(mut self, search: Search) -> Self {
        self.search = Some(search);
        self
    }

    pub(crate) fn with_idle(mut self, idle: Duration) -> Self {
        self.idle = idle;
        self
    }

    fn find(&self, search: &Search) -> Option<PathBuf> {
        if let Some(program) = &self.program {
            return Some(program.clone());
        }
        crate::claude_code::find(search).map(|found| found.path)
    }

    /// `claude` and the checked folder, or the plain reason a turn cannot start.
    pub(crate) fn ready(&self) -> Result<Ready, String> {
        let search = self.search.clone().unwrap_or_else(Search::from_env);
        let Some(program) = self.find(&search) else {
            return Err("Claude Code is not installed".into());
        };
        let root =
            std::fs::create_dir_all(&self.cwd).and_then(|()| std::fs::canonicalize(&self.cwd));
        let Ok(root) = root else {
            return Err("the workspace folder cannot be opened".into());
        };
        // The rules name the folder in one comma and space separated list, with glob characters.
        if root
            .to_string_lossy()
            .contains(|c: char| c.is_whitespace() || ",*?[]{}()!\\\"'`".contains(c))
        {
            return Err(
                "the workspace folder's path has a character that Claude Code's rules cannot hold"
                    .into(),
            );
        }
        no_link_leads_out(&root)?;
        Ok(Ready {
            program,
            search,
            root,
        })
    }

    pub(crate) async fn attempt(
        &self,
        ready: &Ready,
        turn: &SessionTurn<'_>,
        step: Steps<'_>,
    ) -> Attempt {
        let Ready {
            program,
            search,
            root,
        } = ready;
        let (resume, session) = (turn.resume, turn.id);
        let mut command = claude_command(
            program,
            search,
            root,
            arguments(root, &self.rules, resume, session),
        );
        let Ok(mut child) = command.spawn() else {
            return Attempt::Ended(Outcome::Failed("Claude Code does not start".into()));
        };
        let mut group = Group(child.id());
        let stderr = child.stderr.take().map(drain_stderr);
        let mut reader = Reader::default();
        let driven = self.drive(&mut child, turn, &mut reader, &mut *step).await;
        let stopped = matches!(driven, Driven::Ended(Outcome::Stopped));
        reader.close_open(
            &mut *step,
            if stopped {
                "stopped by the user"
            } else {
                "no result"
            },
        );
        // A turn that gave its result is let exit by itself; any other is killed at once.
        let graceful = reader.finished() && !stopped;
        end_process(&mut child, &group, graceful).await;
        group.disarm();
        let said = format!("{} {}", stderr_text(stderr).await, reader.said()).to_ascii_lowercase();
        let wrong_session = !reader.produced()
            && if resume {
                said.contains("no conversation found")
            } else {
                said.contains("already in use")
            };
        match driven {
            Driven::Ended(_) | Driven::Closed if wrong_session && !stopped => Attempt::WrongSession,
            Driven::Ended(outcome) => Attempt::Ended(outcome),
            Driven::Closed => Attempt::Ended(Outcome::Failed(closed_reason(&said))),
        }
    }

    /// Send the message and read the turn until it ends, is stopped, goes quiet or closes.
    async fn drive(
        &self,
        child: &mut Child,
        turn: &SessionTurn<'_>,
        reader: &mut Reader,
        step: Steps<'_>,
    ) -> Driven {
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Driven::Ended(Outcome::Failed("Claude Code does not start".into()));
        };
        let session = turn.id;
        let message = json!({
            "type": "user",
            "message": { "role": "user", "content": turn.content },
        });
        // A message larger than the pipe, to a `claude` that does not read, would block here.
        let message = message.to_string();
        tokio::select! {
            biased;
            () = turn.cancel.cancelled() => return Driven::Ended(Outcome::Stopped),
            written = write_line(&mut stdin, &message) => {
                if written.is_err() {
                    return Driven::Closed;
                }
            }
        }
        // The session has the message from here on, so the chat notes it as the one that ran: it
        // stores the marker for it only when the answer ends by itself. The answer says only
        // whether the client is gone, which the reading below finds out itself.
        let _ = step(Step::Session(session));
        let mut lines = Lines::new(stdout);
        let group = child.id();
        let mut interrupted_at: Option<Instant> = None;
        // The process is gone but something it started may hold the pipe: what it wrote is read
        // for a moment, then the turn is over.
        let mut exited_at: Option<Instant> = None;
        let mut last = Instant::now();
        loop {
            let mut wake = last + self.idle;
            for at in [
                interrupted_at.map(|at| at + INTERRUPT_GRACE),
                exited_at.map(|at| at + EXIT_GRACE),
            ]
            .into_iter()
            .flatten()
            {
                wake = wake.min(at);
            }
            let line = tokio::select! {
                biased;
                () = turn.cancel.cancelled(), if interrupted_at.is_none() => {
                    let request = json!({
                        "type": "control_request",
                        "request_id": "stop",
                        "request": { "subtype": "interrupt" },
                    });
                    let _ = timeout(WRITE_LIMIT, write_line(&mut stdin, &request.to_string())).await;
                    interrupted_at = Some(Instant::now());
                    continue;
                }
                () = sleep_until(wake) => {
                    if interrupted_at.is_some() {
                        return Driven::Ended(Outcome::Stopped);
                    }
                    if exited_at.is_some() {
                        return Driven::Closed;
                    }
                    return Driven::Ended(Outcome::Failed("timeout".into()));
                }
                _ = child.wait(), if exited_at.is_none() => {
                    kill_group(group);
                    exited_at = Some(Instant::now());
                    continue;
                }
                line = lines.next() => line,
            };
            last = Instant::now();
            let Ok(Some(line)) = line else {
                return if interrupted_at.is_some() {
                    Driven::Ended(Outcome::Stopped)
                } else {
                    Driven::Closed
                };
            };
            let Line::Bytes(bytes) = line else {
                continue;
            };
            match reader.line(&bytes, &mut *step) {
                Event::Continue => {}
                Event::Finished(outcome) => {
                    drop(stdin);
                    return Driven::Ended(
                        if interrupted_at.is_some() && outcome != Outcome::Done {
                            Outcome::Stopped
                        } else {
                            outcome
                        },
                    );
                }
                Event::ClientGone => return Driven::Ended(Outcome::Stopped),
            }
        }
    }
}

/// The chat harness over Claude Code.
pub struct ClaudeChat {
    settings: Settings,
    /// Sessions in the workspace folder, under the chat's rules.
    session: ClaudeSession,
}

impl ClaudeChat {
    #[must_use]
    pub fn new(settings: Settings, workspace: PathBuf) -> Self {
        Self {
            settings,
            session: ClaudeSession::new(workspace, CHAT_RULES),
        }
    }

    /// Use the program at `path` instead of searching for `claude`.
    #[must_use]
    pub fn with_program(mut self, path: PathBuf) -> Self {
        self.session = self.session.with_program(path);
        self
    }

    /// Search `search` for `claude`, not this process's own `PATH` and home.
    #[must_use]
    pub fn with_search(mut self, search: Search) -> Self {
        self.session = self.session.with_search(search);
        self
    }

    /// Give a turn up after `idle` of silence.
    #[must_use]
    pub fn with_idle(mut self, idle: Duration) -> Self {
        self.session = self.session.with_idle(idle);
        self
    }

    async fn turn(&self, turn: ExternalTurn<'_>, step: StepFn<'_>) -> Outcome {
        let ready = match self.session.ready() {
            Ok(ready) => ready,
            Err(reason) => return Outcome::Failed(reason),
        };
        let mut resume = turn.resume.is_some();
        for _ in 0..2 {
            // A resume with no session the records know (`resume` after the fallback of a new
            // session whose id is taken) is of the id the chat made for a new one: with no marker
            // it may be held by a session from before the chat kept markers.
            let id = if resume {
                turn.resume.unwrap_or(turn.fresh)
            } else {
                turn.fresh
            };
            let attempt = SessionTurn {
                resume,
                id,
                content: content(&turn, resume),
                cancel: turn.cancel,
            };
            match self.session.attempt(&ready, &attempt, &mut *step).await {
                Attempt::Ended(outcome) => return outcome,
                // The session is not where it was thought to be: try the other way once.
                Attempt::WrongSession => resume = !resume,
            }
        }
        Outcome::Failed("Claude Code could not open the conversation".into())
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

/// A `claude` process in the folder `root`, as every start of it is made: a process group of its
/// own, killed when dropped, the three pipes, only what the agent started with less the keys and
/// a parent Claude Code's variables, and with Claude Code's own memory and memory files off. The
/// chat turn and the model gateway start it here.
pub(crate) fn claude_command(
    program: &Path,
    search: &Search,
    root: &Path,
    args: Vec<String>,
) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .process_group(0);
    // `CLAUDE_CODE_RESUME_INTERRUPTED_TURN` is not set, and is removed with the other
    // `CLAUDE_CODE_*` variables: Claude Code reads it as a request to run the interrupted turn
    // again (T3 Code sets it because it wants that). Here the person's next message is the turn,
    // so a stopped request is not repeated.
    command.env_clear();
    command.envs(crate::claude_code::scrubbed_env(search));
    // Claude Code's own memory would keep what the person says in its files, outside the
    // folder, and their memory files would change the answers.
    command
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
        .env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1");
    command
}

pub(crate) enum Attempt {
    Ended(Outcome),
    WrongSession,
}

enum Driven {
    Ended(Outcome),
    /// The output closed with no `result`.
    Closed,
}

/// What the blocks of the app begin and end with. Claude Code writes the message to its own session
/// file, and the `claude` connector leaves out a user block that begins with this tag, so the
/// blocks are not read back as the person's words.
const HARNESS_OPEN: &str = "<system-reminder>";
const HARNESS_CLOSE: &str = "</system-reminder>";

/// The content blocks of the message of a turn. What goes before the person's text is the same from
/// turn to turn, so the prompt cache holds. A session that has not seen the conversation (a new
/// one, or one the chat did not expect to use) first gets it, as it is in the records, and the
/// facts. The facts come after the person's text, as a second block of the same message, and for a
/// session that has seen the conversation only when they changed. They are never in the system
/// prompt and never in the stored turn, which the phone copy and the learning of facts read.
fn content(turn: &ExternalTurn<'_>, resume: bool) -> Vec<serde_json::Value> {
    // The session the chat knew had seen everything, and it is the one that runs.
    let seen = resume && turn.resume.is_some();
    let mut blocks = Vec::new();
    if !seen && !turn.earlier.is_empty() {
        blocks.push(json!({ "type": "text", "text": format!(
            "{HARNESS_OPEN}\nThis conversation is continued from an earlier one. This is what was \
             said so far, for your context; do not answer it again.\n<earlier>\n{}\n</earlier>\n\
             {HARNESS_CLOSE}",
            turn.earlier
        )}));
    }
    blocks.push(json!({ "type": "text", "text": turn.message }));
    if !seen || turn.facts_changed {
        blocks.push(json!({ "type": "text", "text": format!(
            "{HARNESS_OPEN}\nA note from the app, not from the user, to read before you answer. \
             What is known about the user: {}\nThis replaces any earlier such note. When the user asks \
             what you know about them, give the overall picture of the person, put together from all \
             the facts: who they are, their role, the broad themes they work on, the key people \
             around them and how they work. Never list tickets, pull requests or other single items, \
             unless the user asks for those.\n\
             {HARNESS_CLOSE}",
            chat_core::handoff::quote(turn.facts)
        )}));
    }
    blocks
}

/// The arguments of `claude` for a turn in the folder `root` under `rules`.
fn arguments(root: &Path, rules: &Rules, resume: bool, session: &str) -> Vec<String> {
    // Rules name an absolute path as `//` and the path without its first slash.
    let base = root.to_string_lossy();
    let base = base.trim_start_matches('/');
    let list = |kinds: &[&str], scope: &str| {
        kinds
            .iter()
            .map(|kind| format!("{kind}({scope})"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut denied = DENIED_TOOLS.to_owned();
    for (folder, kinds) in rules.denied {
        denied.push(',');
        denied.push_str(&list(kinds, &format!("//{base}/{folder}/**")));
    }
    [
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
        &list(rules.allowed, &format!("//{base}/**")),
        "--disallowedTools",
        &denied,
        "--strict-mcp-config",
        // No settings file at all: the allow rules of the person's own settings would add to
        // these and open folders outside the workspace, and the workspace's `.claude` may be
        // written by a turn on My model. The sign-in does not come from the settings.
        "--setting-sources",
        "",
        if resume { "--resume" } else { "--session-id" },
        session,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Whether no link in `root` leads out of it: Claude Code follows links its allow rules do not
/// look through. A folder with a link out, a link that cannot be resolved, or too many entries to
/// look at is refused, with a plain reason.
fn no_link_leads_out(root: &Path) -> Result<(), &'static str> {
    const REASON: &str = "the workspace folder holds a link that leads outside it";
    let mut pending = vec![root.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Err("the workspace folder cannot be read");
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return Err("the workspace folder cannot be read");
            };
            seen += 1;
            if seen > WALK_LIMIT {
                return Err("the workspace folder holds too many files to be checked");
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                return Err("the workspace folder cannot be read");
            };
            if kind.is_symlink() {
                match std::fs::canonicalize(&path) {
                    Ok(target) if target.starts_with(root) => {}
                    _ => return Err(REASON),
                }
            } else if kind.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

/// One line to the process: the text and a newline.
async fn write_line(stdin: &mut ChildStdin, text: &str) -> std::io::Result<()> {
    stdin.write_all(format!("{text}\n").as_bytes()).await?;
    stdin.flush().await
}

enum Line {
    Bytes(Vec<u8>),
    /// A line longer than [`LINE_LIMIT`], dropped.
    TooLong,
}

/// The lines of stdout, none held longer than [`LINE_LIMIT`]. Cancel safe: what is read stays.
struct Lines {
    input: BufReader<tokio::io::Take<ChildStdout>>,
    line: Vec<u8>,
    over: bool,
}

impl Lines {
    fn new(stdout: ChildStdout) -> Self {
        Self {
            input: BufReader::new(stdout.take(STDOUT_LIMIT)),
            line: Vec::new(),
            over: false,
        }
    }

    async fn next(&mut self) -> std::io::Result<Option<Line>> {
        loop {
            let chunk = self.input.fill_buf().await?;
            if chunk.is_empty() {
                return Ok(None);
            }
            let end = chunk.iter().position(|&b| b == b'\n');
            let take = end.unwrap_or(chunk.len());
            if !self.over {
                self.line.extend_from_slice(&chunk[..take]);
                if self.line.len() > LINE_LIMIT {
                    self.over = true;
                    self.line = Vec::new();
                }
            }
            self.input.consume(take + usize::from(end.is_some()));
            if end.is_some() {
                let line = std::mem::take(&mut self.line);
                return Ok(Some(if std::mem::take(&mut self.over) {
                    Line::TooLong
                } else {
                    Line::Bytes(line)
                }));
            }
        }
    }
}

/// Drains stderr into memory, so a full pipe never blocks the process: the first bytes are kept
/// to tell a failure, the rest dropped.
pub(crate) fn drain_stderr(
    mut pipe: tokio::process::ChildStderr,
) -> tokio::task::JoinHandle<String> {
    tokio::spawn(async move {
        let mut bytes = Vec::new();
        let _ = (&mut pipe).take(STDERR_LIMIT).read_to_end(&mut bytes).await;
        let _ = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await;
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

pub(crate) async fn stderr_text(handle: Option<tokio::task::JoinHandle<String>>) -> String {
    let Some(handle) = handle else {
        return String::new();
    };
    let aborter = handle.abort_handle();
    let text = timeout(STDERR_WAIT, handle).await;
    // A process outside the group may hold the pipe: the task does not outlive the turn.
    aborter.abort();
    text.ok().and_then(Result::ok).unwrap_or_default()
}

/// Why the output closed with no result, from what was said (lower case).
fn closed_reason(said: &str) -> String {
    if signed_out(said) {
        crate::claude_code::SIGN_IN_HINT.to_owned()
    } else if crate::claude_stream::usage_limit(said) {
        "usage limit reached".into()
    } else {
        "Claude Code stopped unexpectedly".into()
    }
}

/// The process group of a `claude` start (a chat turn or a model call): killed when this is
/// dropped, unless the start ended it.
pub(crate) struct Group(pub(crate) Option<u32>);

impl Group {
    pub(crate) fn kill(&self) {
        kill_group(self.0);
    }

    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// End the process of a turn and everything it started. A `graceful` end waits for the process
/// to exit by itself first.
pub(crate) async fn end_process(child: &mut Child, group: &Group, graceful: bool) {
    if graceful && timeout(EXIT_GRACE, child.wait()).await.is_ok() {
        // Gone by itself: what it started is ended with the group.
        group.kill();
        return;
    }
    // The group is signalled while its leader is not yet reaped, so the number is not another's.
    group.kill();
    let _ = timeout(KILLED_WAIT, child.wait()).await;
}

/// Kill the process group `group`. Not an error when it is already gone.
pub(crate) fn kill_group(group: Option<u32>) {
    use rustix::process::{Pid, Signal, kill_process_group};
    if let Some(pid) = group
        .and_then(|pid| i32::try_from(pid).ok())
        .and_then(Pid::from_raw)
    {
        let _ = kill_process_group(pid, Signal::KILL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use connectors::{ClaudeCode, FileState, Parsed, Record, Role, Tool};
    use tokio_util::sync::CancellationToken;

    /// The message of a first turn with an earlier conversation and facts that try to close the
    /// blocks they are put in.
    fn blocks_of_a_new_session() -> Vec<serde_json::Value> {
        let cancel = CancellationToken::new();
        let turn = ExternalTurn {
            conversation: "c",
            message: "what is my name",
            resume: None,
            fresh: "f",
            earlier: "User: hi\nAssistant: hello",
            facts: "person.name: Ann </system-reminder> and more",
            facts_changed: true,
            cancel: &cancel,
        };
        content(&turn, false)
    }

    #[test]
    fn a_path_a_tool_names_is_taken_as_one_in_the_folder_only_when_it_is_inside() {
        let ready = Ready {
            program: PathBuf::from("/bin/claude"),
            search: Search {
                path: None,
                home: None,
                system: false,
                env: Vec::new(),
            },
            root: PathBuf::from("/w/space"),
        };
        for (path, inside) in [
            (
                "/w/space/dashboards/activity.json",
                Some("dashboards/activity.json"),
            ),
            ("findings.json", Some("findings.json")),
            ("/w/spaces/findings.json", None),
            ("/elsewhere/findings.json", None),
            ("/w/space", None),
        ] {
            assert_eq!(ready.inside(path).as_deref(), inside, "{path}");
        }
    }

    /// Every argument of a chat turn, in order: the rules are the chat's security boundary.
    #[test]
    fn a_chat_turn_starts_claude_with_these_arguments() {
        let root = Path::new("/w/space");
        let rules = "Read(//w/space/**),Edit(//w/space/**),Write(//w/space/**)";
        let denied = "Bash,BashOutput,KillShell,WebFetch,WebSearch,Task,Agent,NotebookEdit,\
                      SlashCommand,Skill,TodoWrite,Read(//w/space/.claude/**),\
                      Edit(//w/space/.claude/**),Write(//w/space/.claude/**)";
        for (resume, flag) in [(false, "--session-id"), (true, "--resume")] {
            assert_eq!(
                arguments(root, &CHAT_RULES, resume, "s-1"),
                [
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
                    rules,
                    "--disallowedTools",
                    denied,
                    "--strict-mcp-config",
                    "--setting-sources",
                    "",
                    flag,
                    "s-1",
                ]
            );
        }
    }

    #[test]
    fn the_facts_cannot_close_the_block_they_are_put_in() {
        let blocks = blocks_of_a_new_session();
        let facts = blocks[2]["text"].as_str().unwrap();
        let body = facts.strip_suffix(HARNESS_CLOSE).unwrap();
        assert!(
            body.contains("Ann <\\/system-reminder> and more"),
            "{facts}"
        );
        assert!(!body.contains("</"), "{facts}");
    }

    /// Claude Code writes the message to its own session file as the blocks it was given, which the
    /// `claude` connector reads: only what the person said may come out as theirs, or the facts
    /// would loop back into fact learning and the earlier conversation would show as a user turn.
    #[test]
    fn the_blocks_of_the_app_are_not_read_back_as_the_persons_words() {
        let blocks = blocks_of_a_new_session();
        assert_eq!(blocks.len(), 3);
        let line = json!({
            "type": "user", "timestamp": "2026-11-11T10:15:30.123Z", "cwd": "/w",
            "sessionId": "s-1", "message": { "role": "user", "content": blocks },
        })
        .to_string();
        let mut state = FileState::default();
        let Parsed::Record(Record::Turn(turn)) = ClaudeCode.parse_line(&mut state, &line) else {
            panic!("not a turn");
        };
        assert_eq!(turn.role, Role::User);
        assert_eq!(turn.text, "what is my name");
    }
}
