//! The agent log lives outside encrypted storage. Only the events below may leave a worker.
//! Both ordinary output streams stay closed to the supervisor, including host tracing, child
//! processes, panics and errors that may quote user data.
use crate::{
    claude_model::Spent,
    model::{ClaudeModelName, Flow},
    spend::{Cap, Change, Spend},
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
    sync::{Mutex, OnceLock, mpsc},
    thread,
    time::Duration,
};

static CHANNEL: OnceLock<Mutex<UnixStream>> = OnceLock::new();

/// Use the return direction of the worker's existing parent-lifetime connection.
/// There is no socket path to discover and no access to the log file from the worker.
pub(crate) fn spawn(
    mut command: Command,
    spend: Spend,
    mut log: impl Write + Send + 'static,
) -> io::Result<(Child, thread::JoinHandle<()>, thread::JoinHandle<()>)> {
    let (mut parent, child) = UnixStream::pair()?;
    command
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // A slow or broken log sink must not delay accounting or lock. Only the logging
    // thread is allowed to block on stderr. Drop excess diagnostics under backpressure.
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
    let logger = thread::Builder::new()
        .name("worker-log".into())
        .spawn(move || {
            for line in rx {
                let _ = log.write_all(&line);
            }
        })?;
    let relay = thread::Builder::new()
        .name("worker-relay".into())
        .spawn(move || {
            // The supervisor sends a single snapshot before the worker accepts requests.
            let Ok(mut snapshot) = serde_json::to_vec(&spend.snapshot()) else {
                return;
            };
            snapshot.push(b'\n');
            if parent.write_all(&snapshot).is_ok() {
                relay(BufReader::new(parent), &spend, |line| {
                    let _ = tx.try_send(line.to_vec());
                });
            }
        })?;
    Ok((command.spawn()?, relay, logger))
}

// The private stream carries both log lines and accounting changes. A tagged record
// is never written to the log, even if malformed.
const ACCOUNTING: u8 = 0;

fn mirror(change: Change) {
    let mut record = vec![ACCOUNTING];
    if serde_json::to_writer(&mut record, &change).is_ok()
        && let Some(channel) = CHANNEL.get()
    {
        record.push(b'\n');
        let _ = lock(channel).write_all(&record);
    }
}

const MAX_RECORD: u64 = 8192;

fn relay(mut reader: impl BufRead, spend: &Spend, mut log: impl FnMut(&[u8])) {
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
                if let Some(data) = record.strip_prefix(&[ACCOUNTING]) {
                    if let Ok(change) = serde_json::from_slice(data) {
                        spend.record(change);
                    }
                } else {
                    log(&record);
                }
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
pub(crate) fn connect() -> io::Result<(UnixStream, Spend)> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
    let mut snapshot = Vec::new();
    BufReader::new(&socket).read_until(b'\n', &mut snapshot)?;
    let spend = Spend::restore(serde_json::from_slice(&snapshot)?, mirror);
    let watch = socket.try_clone()?;
    CHANNEL
        .set(Mutex::new(socket))
        .map_err(|_| io::Error::other("worker already connected"))?;
    Ok((watch, spend))
}

/// Write where each panic of this process is to the log. A worker has no other output that is kept,
/// so without it a panic leaves no trace.
pub(crate) fn note_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(at) = info.location() {
            Event::Panicked(at.file(), at.line()).emit();
        }
        usual(info);
    }));
}

/// A source file without the folders of the computer that built it: from the name of the crate on.
fn source_name(file: &str) -> &str {
    if !file.starts_with('/') {
        return file;
    }
    match file.split_once("/registry/src/") {
        Some((_, rest)) => rest.split_once('/').map_or(rest, |(_, name)| name),
        None => file.rsplit('/').next().unwrap_or_default(),
    }
}

/// Keep dynamic text out of this interface. Reasons are static diagnostic categories.
/// The only externally supplied names are model IDs, validated by `Spent::line`.
pub(crate) enum Event<'a> {
    CheckpointFailed,
    SpendCap(Cap),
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
    /// That a setup run is paused.
    Setup(&'static str),
    /// How a setup run ended, what it read and what that took.
    SetupEnded {
        step: &'static str,
        sessions: u64,
        text_bytes: u64,
        seconds: u64,
        used: crate::spend::Used,
    },
    /// A panic: where in the source it is, and never what it says, which may quote the person.
    Panicked(&'a str, u32),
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
            Self::CheckpointFailed => "memory: could not save all pending worker state".into(),
            Self::SpendCap(cap) => cap.line(),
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
            Self::Suggestions(o) => suggestions_line(o),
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
            Self::Setup(step) => format!("setup run: {step}"),
            Self::SetupEnded {
                step,
                sessions,
                text_bytes,
                seconds,
                used,
            } => format!(
                "setup run: {step} sessions={sessions} text={text_bytes} seconds={seconds} calls={} in={} out={} cost={:.4} unpriced={}",
                used.calls, used.prompt, used.answer, used.usd, used.unpriced
            ),
            Self::Panicked(file, line) => format!("panic at {}:{line}", source_name(file)),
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

/// What became of the turns of one round of suggestions, in counts.
fn suggestions_line(o: &crate::suggest::Outcome) -> String {
    format!(
        "suggestions: {} turns, {} new ({} held), {} seen before, {} closed ({} unseen), {} released, {} not kept{}{}{}{}",
        o.asked,
        o.added,
        o.held,
        o.known,
        o.closed,
        o.closed_held,
        o.released,
        o.dropped,
        left_out(o.too_old, "of an earlier day"),
        left_out(o.not_theirs, "not for the person"),
        if o.unreadable > 0 {
            format!(
                ", {} answers unreadable, {} put back, {} given up",
                o.unreadable, o.put_back, o.given_up
            )
        } else {
            String::new()
        },
        if o.unavailable { ", no answer" } else { "" }
    )
}

/// How many found suggestions a pass left out, and why; nothing when there are none.
fn left_out(count: usize, why: &str) -> String {
    if count > 0 {
        format!(", {count} {why} left out")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests;
