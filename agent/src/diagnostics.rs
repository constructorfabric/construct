//! The agent log lives outside encrypted storage. Only the events below may leave a worker.
//! Both ordinary output streams stay closed to the supervisor, including host tracing, child
//! processes, panics and errors that may quote user data.
use crate::{
    claude_model::Spent,
    model::{ClaudeModelName, Flow},
    sync::lock,
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::Duration,
};

static CHANNEL: OnceLock<Mutex<UnixStream>> = OnceLock::new();

/// Use the return direction of the worker's existing parent-lifetime connection.
/// There is no socket path to discover and no access to the log file from the worker.
pub(crate) fn spawn(
    mut command: Command,
    mut log: impl Write + Send + 'static,
) -> io::Result<(Child, thread::JoinHandle<()>)> {
    let (parent, child) = UnixStream::pair()?;
    command
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let relay = thread::Builder::new()
        .name("worker-diagnostics".into())
        .spawn(move || relay(BufReader::new(parent), &mut log))?;
    Ok((command.spawn()?, relay))
}

const MAX_RECORD: u64 = 8192;

fn relay(mut reader: impl BufRead, log: &mut impl Write) {
    let mut record = Vec::new();
    // Discard incomplete records on worker shutdown. A failed log write must
    // never drop the lifetime connection or shut down the worker.
    loop {
        record.clear();
        match reader
            .by_ref()
            .take(MAX_RECORD)
            .read_until(b'\n', &mut record)
        {
            Ok(0) | Err(_) => break,
            Ok(_) if record.ends_with(b"\n") => {
                let _ = log.write_all(&record);
            }
            Ok(_) => {
                if reader.skip_until(b'\n').is_err() {
                    break;
                }
            }
        }
    }
}

/// Take the connection out of stdin before starting any services. The private handle is
/// close-on-exec, so a tool run by the worker cannot write records or keep the channel open.
pub(crate) fn connect() -> io::Result<UnixStream> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
    socket.set_write_timeout(Some(Duration::from_millis(100)))?;
    let watch = socket.try_clone()?;
    CHANNEL
        .set(Mutex::new(socket))
        .map_err(|_| io::Error::other("worker already connected"))?;
    Ok(watch)
}

/// Keep dynamic text out of this interface. Reasons are static diagnostic categories.
/// The only externally supplied names are model IDs, validated by `Spent::line`.
pub(crate) enum Event<'a> {
    Usage(Flow, &'a Spent, Duration),
    Tokens {
        input: u64,
        output: u64,
    },
    Limit(Flow),
    Fallback(Flow, ClaudeModelName),
    Failure {
        reason: crate::claude_model::Failure,
        attempt: u32,
        attempts: u32,
    },
    Answered {
        kind: &'static str,
        calls: Option<usize>,
        attempt: u32,
        attempts: u32,
    },
    Prompt {
        flow: Flow,
        rules: usize,
        functions: usize,
        system: usize,
        first: usize,
        profile: usize,
        later: usize,
        turns: usize,
    },
    Labels(crate::activity::label::Outcome),
    Suggestions(crate::suggest::Outcome),
    Recommendations {
        right: usize,
        total: usize,
    },
    MemoryMatch {
        reason: &'static str,
        failures: u32,
        seconds: u64,
    },
    Setup(crate::dashboard_setup::Step),
    SignedOut,
    NoFolder,
    InvalidRequest,
    NotConfigured,
    RejectedKey(http::StatusCode),
    ApiStatus(http::StatusCode, Option<(u32, u32)>),
    ApiFailure(&'static str, u32, u32),
}

impl Event<'_> {
    pub(crate) fn emit(&self) {
        let mut line = self.line();
        if line.len() as u64 >= MAX_RECORD || line.contains(['\n', '\r']) {
            return;
        }
        line.push('\n');
        if let Some(channel) = CHANNEL.get() {
            let _ = lock(channel).write_all(line.as_bytes());
        } else {
            let _ = io::stderr().write_all(line.as_bytes());
        }
    }

    pub(crate) fn line(&self) -> String {
        match self {
            Self::Usage(flow, spent, elapsed) => spent.line(*flow, *elapsed),
            Self::Tokens { input, output } => format!("model: tokens in={input} out={output}"),
            Self::Limit(flow) => format!(
                "model: Claude Code's usage limit is reached flow={}",
                flow.name()
            ),
            Self::Fallback(flow, model) => format!(
                "model: Claude Code cannot use {} on this account; its calls run on the account's default model flow={}",
                model.as_str(),
                flow.name()
            ),
            Self::Failure {
                reason,
                attempt,
                attempts,
            } => format!(
                "model: Claude Code failed: {} (attempt {attempt} of {attempts})",
                reason.description()
            ),
            Self::Answered {
                kind,
                calls,
                attempt,
                attempts,
            } => {
                let suffix = calls.map_or_else(String::new, |n| format!(": {n}"));
                format!(
                    "model: Claude Code answered on attempt {attempt} of {attempts}: {kind}{suffix}"
                )
            }
            Self::Prompt {
                flow,
                rules,
                functions,
                system,
                first,
                profile,
                later,
                turns,
            } => format!(
                "model: prompt bytes flow={} rules_functions={rules} functions={functions} system={system} first_turn={first} profile={profile} later_turns={later} turns={turns}",
                flow.name()
            ),
            Self::Labels(o) => format!(
                "labels: {} labelled, {} without a task, {} unattended, {} unreadable, {} refused, {} unanswered",
                o.labelled, o.empty, o.skipped, o.unreadable, o.refused, o.unanswered
            ),
            Self::Suggestions(o) => format!(
                "suggestions: {} turns, {} new ({} held), {} seen before, {} closed ({} unseen), {} released, {} not kept{}{}",
                o.asked,
                o.added,
                o.held,
                o.known,
                o.closed,
                o.closed_held,
                o.released,
                o.dropped,
                if o.unreadable > 0 {
                    format!(
                        ", {} answers unreadable, {} put back, {} given up",
                        o.unreadable, o.put_back, o.given_up
                    )
                } else {
                    String::new()
                },
                if o.unavailable { ", no answer" } else { "" }
            ),
            Self::Recommendations { right, total } => {
                format!("recommendations: {right} of {total} cards worded by the model")
            }
            Self::MemoryMatch {
                reason,
                failures,
                seconds,
            } => format!(
                "memory match: {reason} from the model ({failures} in a row), asked again in {seconds}s"
            ),
            Self::Setup(step) => format!("setup run: {}", step.as_str()),
            Self::SignedOut => "model: Claude Code is not signed in".into(),
            Self::NoFolder => {
                "model: Claude Code is the harness but the host has no folder for it".into()
            }
            Self::InvalidRequest => "model: Claude Code cannot answer this request".into(),
            Self::NotConfigured => {
                "model: not configured, set the address, the model and the key in Settings".into()
            }
            Self::RejectedKey(status) => format!(
                "model: the API rejected the key ({status}); save a working key in Settings"
            ),
            Self::ApiStatus(status, None) => format!("model: the API answered {status}"),
            Self::ApiStatus(status, Some((attempt, attempts))) => {
                format!("model: the API answered {status} (attempt {attempt} of {attempts})")
            }
            Self::ApiFailure(reason, attempt, attempts) => {
                format!("model: the call failed: {reason} (attempt {attempt} of {attempts})")
            }
        }
    }
}

#[cfg(test)]
mod tests;
