//! The dashboard setup as one Claude Code session in the workspace folder, while the person has
//! chosen Claude Code (the `claude-code` harness).
//!
//! The session's first message holds the setup's instruction and its start. Claude Code works with
//! its own `Read`, `Glob`, `Grep`, `Write` and `Edit`, in the workspace folder only, with `history` and
//! `setup-notes` closed to writes and its own `.claude` closed to all of them, with no shell and no sub-agents,
//! and keeps its own context. When its turn ends the app checks the files; what the check finds is
//! told to the same session, at most [`FIXES`] times. The sessions run in the workspace folder, which the Claude Code reader
//! skips, and no settings file of the person is read.

use std::path::PathBuf;
use std::time::Duration;

use chat_core::chat::{Counter, Outcome, Step};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::chat::setup::{Outcome as SetupOutcome, SetupFiles};
use crate::claude_chat::{Attempt, ClaudeSession, Rules, SessionTurn};
use crate::claude_code::Search;
use crate::diagnostics::Event;
use crate::model::ClaudeModelName;

/// What the setup's Claude Code may do in the workspace folder.
const SETUP_RULES: Rules = Rules {
    tools: &["Read", "Glob", "Grep", "Edit", "Write"],
    allowed: &["Read", "Glob", "Grep", "Edit", "Write"],
    denied: &[
        (".claude", &["Read", "Glob", "Grep", "Edit", "Write"]),
        ("history", &["Edit", "Write"]),
        (crate::session_notes::DIR, &["Edit", "Write"]),
    ],
    // The app checks its files after each turn: it has no tool of the app's server.
    app_tools: &[],
    prompt: "",
    prompt_no_dashboard: "",
    also_allowed: &[],
    keeps_the_persons_setup: false,
    browser: false,
};

/// The model that builds the dashboard. It is named so that what a setup makes, takes and costs does
/// not change with the default of the person's account; an account that cannot use it builds on
/// its default.
const MODEL: ClaudeModelName = ClaudeModelName::Opus;

/// How many times what the check finds is told to the session.
pub const FIXES: usize = 2;

/// The dashboard setup on Claude Code.
pub struct ClaudeSetup {
    session: ClaudeSession,
}

impl ClaudeSetup {
    /// The setup in the workspace folder `workspace`.
    #[must_use]
    pub fn new(workspace: PathBuf) -> Self {
        Self {
            session: ClaudeSession::new(workspace, SETUP_RULES),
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

    /// Run the session with `instruction` and `start`, then tell it what `files` find wrong, until
    /// they find nothing or [`FIXES`] such turns have run. Once a turn is over, `files` are told
    /// each file it wrote. `meter` counts the text sent to Claude Code (the messages and what its
    /// tools read) and received from it (its text, and its calls as they are written).
    ///
    /// # Errors
    /// The plain reason Claude Code could not run the session.
    pub(crate) async fn run(
        &self,
        instruction: &str,
        start: &str,
        files: &dyn SetupFiles,
        cancel: &CancellationToken,
        meter: &Counter,
    ) -> Result<SetupOutcome, String> {
        let ready = self.session.ready()?;
        let mut id = uuid::Uuid::new_v4().to_string();
        let mut model = Some(MODEL);
        let mut content = vec![text(instruction), text(start)];
        let mut resume = false;
        // What the session has cost so far, in dollars.
        let mut cost = 0.0;
        let mut fix = 0;
        while fix <= FIXES {
            meter.sent(content.iter().map(text_len).sum());
            let turn = SessionTurn {
                resume,
                id: &id,
                model,
                content: content.clone(),
                browser: None,
                cancel,
            };
            let mut written = Vec::new();
            // The pieces of the call being written, counted as they came: its whole arguments
            // count only what they did not.
            let mut streamed = 0;
            let mut count = |step: Step<'_>| {
                match step {
                    Step::Text(text) => meter.received(text.len()),
                    Step::Arguments(piece) => {
                        streamed += piece.len();
                        meter.received(piece.len());
                    }
                    Step::Call {
                        name, arguments, ..
                    } => {
                        let whole = name.len() + arguments.len();
                        meter.received(whole.saturating_sub(std::mem::take(&mut streamed)));
                        if WRITING_TOOLS.contains(&name) {
                            written.extend(written_path(arguments));
                        }
                    }
                    Step::Result { text, .. } => meter.sent(text.len()),
                    Step::Session(_) => {}
                }
                true
            };
            let (attempt, used) = self
                .session
                .attempt_counted(&ready, &turn, &mut count)
                .await;
            if matches!(attempt, Attempt::ModelUnavailable) && !cancel.is_cancelled() {
                Event::Setup(
                    "Claude Code cannot use the model of the dashboard on this account; its default model builds it",
                )
                .emit();
                model = None;
                if !resume {
                    // The first id may be held by the session that was refused.
                    id = uuid::Uuid::new_v4().to_string();
                }
                continue;
            }
            if let Some(mut used) = used {
                // The result of a resumed session holds the cost of the turns before it, unless
                // this Claude Code is an older one.
                if resume && used.usd >= cost {
                    used.usd -= cost;
                }
                cost += used.usd;
                files.used(used);
            }
            // The process of the turn is gone: the files are as it left them.
            for path in &written {
                if let Some(inside) = ready.inside(path) {
                    files.wrote(&inside);
                }
            }
            match attempt {
                Attempt::Ended(Outcome::Done) => {}
                // The model is not to be had only when the run was stopped meanwhile (see above).
                Attempt::Ended(Outcome::Stopped) | Attempt::ModelUnavailable => {
                    return Ok(SetupOutcome::Stopped);
                }
                Attempt::Ended(Outcome::Failed(reason)) => return Err(reason),
                Attempt::WrongSession => {
                    return Err("Claude Code could not open the session".into());
                }
            }
            if cancel.is_cancelled() {
                return Ok(SetupOutcome::Stopped);
            }
            // After the last fix what is still wrong is the run's own check to refuse.
            let Some(problem) = files.problems().filter(|_| fix < FIXES) else {
                return Ok(SetupOutcome::Done);
            };
            content = vec![text(&format!(
                "The app checked the files and found this: {problem} Fix it, then answer with one \
                 short text."
            ))];
            if crate::vault::worker_root().is_some() {
                content.insert(0, text(instruction));
                content.insert(1, text(start));
            } else {
                resume = true;
            }
            fix += 1;
        }
        Ok(SetupOutcome::Done)
    }
}

/// The tools of Claude Code that write a file, named by their `file_path`.
const WRITING_TOOLS: &[&str] = &["Write", "Edit", "MultiEdit"];

/// The file a call of a writing tool names.
fn written_path(arguments: &str) -> Option<String> {
    serde_json::from_str::<Value>(arguments)
        .ok()?
        .get("file_path")?
        .as_str()
        .map(str::to_owned)
}

fn text(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn text_len(block: &Value) -> usize {
    block["text"].as_str().map_or(0, str::len)
}
