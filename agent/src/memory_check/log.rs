//! Session logs as the coding tools write them, for the cases of the memory check.
//!
//! A log of Claude Code or Codex holds much more than the prompts of the person: the replies of
//! the model, calls of tools and their results, and many lines of bookkeeping. The connectors
//! keep the text of the prompts and of the replies and the names of the tools, and drop the
//! rest. A check that feeds the agent bare prompts does not show what the planner sees in a real
//! log, so a case may give its `turns` and the writer here puts them in a log of the real shape.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// The format of the log a case is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    ClaudeCode,
    Codex,
}

/// One turn of a session, in the order it happened.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
pub enum Turn {
    /// A prompt of the person.
    User { text: String },
    /// A reply of the model.
    Assistant { text: String },
    /// A call of a tool by the model, and what the tool returned.
    Tool {
        name: String,
        #[serde(default)]
        input: Value,
        #[serde(default)]
        result: String,
    },
}

/// The writer of one session's log.
pub struct Log {
    format: Format,
    folder: String,
    session: String,
    started: bool,
    calls: u32,
}

impl Log {
    #[must_use]
    pub fn new(format: Format, folder: &str, session: &str) -> Self {
        Self {
            format,
            folder: folder.to_owned(),
            session: session_id(session),
            started: false,
            calls: 0,
        }
    }

    /// The file of the session under `home`, as the tool names it.
    #[must_use]
    pub fn path(&self, home: &Path) -> PathBuf {
        match self.format {
            Format::ClaudeCode => home
                .join(".claude/projects/p")
                .join(format!("{}.jsonl", self.session)),
            Format::Codex => home.join(".codex/sessions/2026/12/01").join(format!(
                "rollout-2026-12-01T10-00-00-{}.jsonl",
                self.session
            )),
        }
    }

    /// The lines for `turns`, with the bookkeeping lines a real log has around them.
    pub fn lines(&mut self, turns: &[Turn]) -> Vec<String> {
        let mut out = Vec::new();
        if !self.started {
            self.started = true;
            self.start(&mut out);
        }
        for turn in turns {
            match self.format {
                Format::ClaudeCode => self.claude(turn, &mut out),
                Format::Codex => self.codex(turn, &mut out),
            }
        }
        match self.format {
            Format::ClaudeCode => out.push(
                json!({"type": "last-prompt", "lastPrompt": "…", "sessionId": self.session})
                    .to_string(),
            ),
            Format::Codex => out.push(self.item(
                "event_msg",
                json!({"type": "token_count", "info": {"total_token_usage": {"total_tokens": 1}}}),
            )),
        }
        out
    }

    fn start(&self, out: &mut Vec<String>) {
        match self.format {
            Format::ClaudeCode => {
                out.push(
                    json!({"type": "mode", "mode": "normal", "sessionId": self.session})
                        .to_string(),
                );
                out.push(
                    json!({"type": "file-history-snapshot", "messageId": "m0",
                        "snapshot": {"trackedFileBackups": {}}, "isSnapshotUpdate": false})
                    .to_string(),
                );
            }
            Format::Codex => {
                out.push(self.item(
                    "session_meta",
                    json!({"id": self.session, "cwd": self.folder, "originator": "codex_cli_rs",
                        "cli_version": "0.0.0", "source": "cli",
                        "git": {"branch": "feature"}}),
                ));
                out.push(self.item(
                    "response_item",
                    json!({"type": "message", "role": "developer",
                        "content": [{"type": "input_text", "text": "<permissions>sandbox</permissions>"}]}),
                ));
                out.push(self.item(
                    "response_item",
                    json!({"type": "message", "role": "user",
                        "content": [{"type": "input_text",
                            "text": format!("<environment_context>\n  <cwd>{}</cwd>\n</environment_context>", self.folder)}]}),
                ));
                out.push(self.item(
                    "turn_context",
                    json!({"cwd": self.folder, "approval_policy": "never", "model": "m"}),
                ));
            }
        }
    }

    #[allow(clippy::needless_pass_by_value)] // the messages are built in place by the callers
    fn claude_line(&self, kind: &str, message: Value) -> String {
        json!({
            "type": kind, "timestamp": now(), "sessionId": self.session, "cwd": self.folder,
            "gitBranch": "feature", "version": "0.0.0", "isSidechain": false,
            "userType": "external", "message": message,
        })
        .to_string()
    }

    fn claude(&mut self, turn: &Turn, out: &mut Vec<String>) {
        match turn {
            Turn::User { text } => {
                out.push(
                    json!({"type": "queue-operation", "operation": "enqueue",
                        "timestamp": now(), "sessionId": self.session, "content": "…"})
                    .to_string(),
                );
                out.push(self.claude_line("user", json!({"role": "user", "content": text})));
            }
            Turn::Assistant { text } => {
                out.push(self.claude_line(
                    "assistant",
                    json!({"role": "assistant", "content": [
                        {"type": "thinking", "thinking": "Reading the request.", "signature": "s"}]}),
                ));
                out.push(self.claude_line(
                    "assistant",
                    json!({"role": "assistant", "content": [{"type": "text", "text": text}]}),
                ));
            }
            Turn::Tool {
                name,
                input,
                result,
            } => {
                self.calls += 1;
                let id = format!("toolu_{:04}", self.calls);
                out.push(self.claude_line(
                    "assistant",
                    json!({"role": "assistant", "content": [
                        {"type": "tool_use", "id": id, "name": name, "input": input}]}),
                ));
                out.push(self.claude_line(
                    "user",
                    json!({"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": id, "content": result}]}),
                ));
                out.push(
                    json!({"type": "attachment", "timestamp": now(), "sessionId": self.session,
                        "attachment": {"type": "diagnostics"}})
                    .to_string(),
                );
            }
        }
    }

    #[allow(clippy::needless_pass_by_value, clippy::unused_self)] // as the Claude lines are
    fn item(&self, kind: &str, payload: Value) -> String {
        json!({"timestamp": now(), "type": kind, "payload": payload}).to_string()
    }

    fn codex(&mut self, turn: &Turn, out: &mut Vec<String>) {
        match turn {
            Turn::User { text } => {
                out.push(self.item(
                    "event_msg",
                    json!({"type": "user_message", "message": text}),
                ));
                out.push(self.item(
                    "response_item",
                    json!({"type": "message", "role": "user",
                        "content": [{"type": "input_text", "text": text}]}),
                ));
            }
            Turn::Assistant { text } => {
                out.push(self.item(
                    "response_item",
                    json!({"type": "reasoning", "summary": [], "encrypted_content": "x"}),
                ));
                out.push(self.item(
                    "response_item",
                    json!({"type": "message", "role": "assistant",
                        "content": [{"type": "output_text", "text": text}]}),
                ));
                out.push(self.item(
                    "event_msg",
                    json!({"type": "agent_message", "message": text}),
                ));
            }
            Turn::Tool {
                name,
                input,
                result,
            } => {
                self.calls += 1;
                let id = format!("call_{:04}", self.calls);
                out.push(self.item(
                    "response_item",
                    json!({"type": "function_call", "name": name,
                        "arguments": input.to_string(), "call_id": id}),
                ));
                out.push(self.item(
                    "response_item",
                    json!({"type": "function_call_output", "call_id": id, "output": result}),
                ));
            }
        }
    }

    /// Appends the lines for `turns` to the session file under `home`.
    ///
    /// # Errors
    /// The file cannot be made or written.
    pub fn append(&mut self, home: &Path, turns: &[Turn]) -> std::io::Result<()> {
        let path = self.path(home);
        std::fs::create_dir_all(path.parent().ok_or(std::io::ErrorKind::NotFound)?)?;
        let lines = self.lines(turns);
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        for line in lines {
            writeln!(file, "{line}")?;
        }
        Ok(())
    }
}

/// The turns of a step: `turns` when it has them, else its messages as prompts.
#[must_use]
pub fn turns_of(messages: &[String], turns: &[Turn]) -> Vec<Turn> {
    if turns.is_empty() {
        messages
            .iter()
            .map(|text| Turn::User { text: text.clone() })
            .collect()
    } else {
        turns.to_vec()
    }
}

/// The prompts among `turns`.
#[must_use]
pub fn prompts(turns: &[Turn]) -> Vec<&str> {
    turns
        .iter()
        .filter_map(|t| match t {
            Turn::User { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// A session id in the shape the tools use: the file name of Codex ends with a UUID.
fn session_id(name: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    let hex = format!("{hash:016x}{:016x}", hash.rotate_left(17));
    format!(
        "{}-{}-4{}-a{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[13..16],
        &hex[17..20],
        &hex[20..32]
    )
}

fn now() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use connectors::{ClaudeCode, Codex, Parsed, Record, Role, Tool};

    fn turns() -> Vec<Turn> {
        vec![
            Turn::User {
                text: "Open the Lantern board and list what is left for Marta".to_owned(),
            },
            Turn::Assistant {
                text: "Looking at the board for Marta now.".to_owned(),
            },
            Turn::Tool {
                name: "mcp__tracker__get_issue".to_owned(),
                input: json!({"id": "LAN-7", "secret": "kiwi-input"}),
                result: "project: Lantern; subproject: Harbor; kiwi-result".to_owned(),
            },
            Turn::Assistant {
                text: "Two tasks are left on the Lantern board.".to_owned(),
            },
            Turn::User {
                text: "Thanks, close the second one".to_owned(),
            },
        ]
    }

    /// What the real connector keeps of the log the writer makes: the turns, and the names of
    /// the tools on the marks. Everything else of a line is dropped.
    fn read(format: Format, tool: &dyn Tool) -> (Vec<(Role, String)>, Vec<String>, usize) {
        let dir = std::env::temp_dir().join(format!("cb-log-{format:?}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut log = Log::new(format, "/w/lantern", "fixture");
        log.append(&dir, &turns()).unwrap();
        let path = log.path(&dir);
        let mut state = tool.open_file(&path);
        let (mut kept, mut names, mut other) = (Vec::new(), Vec::new(), 0);
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            match tool.parse_line(&mut state, line) {
                Parsed::Record(Record::Turn(t)) => {
                    assert_eq!(t.folder, "/w/lantern");
                    names.extend(t.tools.clone());
                    kept.push((t.role, t.text));
                }
                Parsed::Record(Record::Mark(m)) => {
                    assert_eq!(m.folder, "/w/lantern");
                    names.extend(m.tools);
                }
                Parsed::Skipped => panic!("a line the connector cannot read: {line}"),
                _ => other += 1,
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        (kept, names, other)
    }

    fn check(format: Format, tool: &dyn Tool) {
        let (kept, names, other) = read(format, tool);
        let want = [
            (
                Role::User,
                "Open the Lantern board and list what is left for Marta",
            ),
            (Role::Assistant, "Looking at the board for Marta now."),
            (Role::Assistant, "Two tasks are left on the Lantern board."),
            (Role::User, "Thanks, close the second one"),
        ];
        assert_eq!(
            kept.iter()
                .map(|(r, t)| (*r, t.as_str()))
                .collect::<Vec<_>>(),
            want
        );
        // The tool call is a name on a mark; its input and its result are nowhere.
        assert_eq!(names, ["mcp__tracker__get_issue"]);
        assert!(
            kept.iter()
                .all(|(_, t)| !t.contains("kiwi") && !t.contains("Harbor"))
        );
        // The bookkeeping lines are read and left out.
        assert!(other >= 2, "{other} lines of bookkeeping");
    }

    #[test]
    fn the_claude_code_connector_reads_the_log_as_it_reads_a_real_one() {
        check(Format::ClaudeCode, &ClaudeCode);
    }

    #[test]
    fn the_codex_connector_reads_the_log_as_it_reads_a_real_one() {
        check(Format::Codex, &Codex);
    }

    #[test]
    fn steps_without_turns_are_their_prompts() {
        let messages = vec!["one".to_owned(), "two".to_owned()];
        let turns = turns_of(&messages, &[]);
        assert_eq!(prompts(&turns), ["one", "two"]);
        assert_eq!(prompts(&self::turns()).len(), 2);
    }
}
