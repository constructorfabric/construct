//! The lines of Claude Code's `stream-json` output, read as the steps of a chat turn.
//!
//! Text comes from the `text_delta` events (`--include-partial-messages`); a whole `assistant`
//! message gives text only when no delta of it came. Calls come from `tool_use` blocks, results
//! from `tool_result` blocks. The shapes are the documented ones; no line is kept or logged.

use std::collections::HashSet;

use chat_core::chat::{Outcome, Step};
use serde_json::Value;

/// A step handler: `false` when the client is gone.
pub type Steps<'a> = &'a mut dyn FnMut(Step<'_>) -> bool;

/// What a line came to.
pub enum Event {
    Continue,
    Finished(Outcome),
    ClientGone,
}

/// Reads the lines of one turn.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // four flags of one stream, none worth an enum
pub struct Reader {
    /// Text came as deltas in the message that is going.
    streamed: bool,
    seen_calls: HashSet<String>,
    /// Calls with no result yet.
    open: Vec<String>,
    /// When Claude Code said the limit resets (epoch seconds).
    resets_at: Option<i64>,
    limit_hit: bool,
    /// Some text or call has been given as a step.
    produced: bool,
    /// The `result` line came.
    finished: bool,
    /// The text of the `result`, lower case. Kept in memory to tell a failure, never logged.
    said: String,
    /// The `result` is an error that says the account cannot use the model asked for.
    model_unavailable: bool,
    /// What the turn used, as the `result` says.
    used: Option<crate::spend::Used>,
}

impl Reader {
    #[must_use]
    pub fn used(&self) -> Option<crate::spend::Used> {
        self.used
    }

    #[must_use]
    pub fn produced(&self) -> bool {
        self.produced
    }

    #[must_use]
    pub fn model_unavailable(&self) -> bool {
        self.model_unavailable
    }

    #[must_use]
    pub fn finished(&self) -> bool {
        self.finished
    }

    #[must_use]
    pub fn said(&self) -> &str {
        &self.said
    }

    /// Answer every call that has no result with `text`: a stopped or cut turn leaves none open.
    pub fn close_open(&mut self, step: Steps<'_>, text: &str) {
        for id in std::mem::take(&mut self.open) {
            step(Step::Result { id: &id, text });
        }
    }

    pub fn line(&mut self, line: &[u8], step: Steps<'_>) -> Event {
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            return Event::Continue;
        };
        match v["type"].as_str() {
            Some("stream_event") => self.stream_event(&v["event"], step),
            Some("assistant") => self.assistant(&v["message"], step),
            Some("user") => self.results(&v["message"], step),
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

    fn text(&mut self, text: &str, step: Steps<'_>) -> Event {
        self.produced = true;
        if step(Step::Text(text)) {
            Event::Continue
        } else {
            Event::ClientGone
        }
    }

    fn stream_event(&mut self, event: &Value, step: Steps<'_>) -> Event {
        match event["type"].as_str() {
            Some("message_start") => self.streamed = false,
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                if let Some(text) = event["delta"]["text"].as_str().filter(|t| !t.is_empty()) {
                    self.streamed = true;
                    return self.text(text, step);
                }
            }
            Some("content_block_delta") if event["delta"]["type"] == "input_json_delta" => {
                if let Some(piece) = event["delta"]["partial_json"]
                    .as_str()
                    .filter(|p| !p.is_empty())
                    && !step(Step::Arguments(piece))
                {
                    return Event::ClientGone;
                }
            }
            _ => {}
        }
        Event::Continue
    }

    fn assistant(&mut self, message: &Value, step: Steps<'_>) -> Event {
        let Some(blocks) = message["content"].as_array() else {
            return Event::Continue;
        };
        for block in blocks {
            match block["type"].as_str() {
                Some("text") if !self.streamed => {
                    if let Some(text) = block["text"].as_str().filter(|t| !t.is_empty())
                        && matches!(self.text(text, step), Event::ClientGone)
                    {
                        return Event::ClientGone;
                    }
                }
                Some("tool_use") => {
                    let id = block["id"].as_str().unwrap_or_default();
                    if id.is_empty() || !self.seen_calls.insert(id.to_owned()) {
                        continue;
                    }
                    self.produced = true;
                    self.open.push(id.to_owned());
                    // The arguments as Claude Code wrote them: the chat's own tools take the
                    // same names (`file_path`, `pattern`), so the line is the chat's. A Claude
                    // Code tool the chat does not have gets its line from the chat core's table.
                    let arguments = block["input"].to_string();
                    // A call of the app's own tool is the chat's: stored and shown as the chat on
                    // the model API has it, not by the name Claude Code gives the server's tool.
                    let name = crate::mcp::chat_tool_of(block["name"].as_str().unwrap_or("tool"));
                    if !step(Step::Call {
                        id,
                        name,
                        arguments: &arguments,
                    }) {
                        return Event::ClientGone;
                    }
                }
                _ => {}
            }
        }
        Event::Continue
    }

    fn results(&mut self, message: &Value, step: Steps<'_>) -> Event {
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
            self.open.retain(|open| open != id);
            if !step(Step::Result { id, text: &text }) {
                return Event::ClientGone;
            }
        }
        Event::Continue
    }

    fn result(&mut self, v: &Value) -> Outcome {
        self.used = Some(crate::claude_model::Spent::of(v).used());
        self.said = v["result"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if v["is_error"].as_bool() != Some(true) && v["subtype"] == "success" {
            return Outcome::Done;
        }
        self.model_unavailable = crate::claude_model::model_unavailable(v);
        if self.limit_hit || usage_limit(&self.said) {
            return Outcome::Failed(self.limit_reason());
        }
        if signed_out(&self.said) {
            return Outcome::Failed(crate::claude_code::SIGN_IN_HINT.to_owned());
        }
        if v["subtype"] == "error_during_execution" {
            // What an interrupt ends with; the caller maps it to a stop when one was asked.
            return Outcome::Failed("Claude Code stopped the answer".into());
        }
        Outcome::Failed("Claude Code could not answer".into())
    }

    /// "usage limit reached", with the reset time when Claude Code gave it, in UTC. Only the
    /// time Claude Code sent as a number is used, never its text.
    fn limit_reason(&self) -> String {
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
        "usage limit reached".into()
    }
}

/// Whether `said` (lower case) tells that the usage limit is reached ("Claude AI usage limit
/// reached|<time>", "you've hit your limit, resets at ...").
#[must_use]
pub fn usage_limit(said: &str) -> bool {
    said.contains("limit") && (said.contains("reset") || said.contains("usage"))
}

/// Whether `said` (lower case) tells that Claude Code is not signed in.
#[must_use]
pub fn signed_out(said: &str) -> bool {
    [
        "not logged in",
        "/login",
        "invalid api key",
        "authentication",
    ]
    .iter()
    .any(|p| said.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usage_limit_is_told_with_or_without_a_reset_time() {
        // The older wording names no reset; the newer one does.
        assert!(usage_limit("claude ai usage limit reached|1900000000"));
        assert!(usage_limit("you've hit your limit · resets 3pm"));
        assert!(!usage_limit("rate limited by the proxy"));
        assert!(!usage_limit("5 hour usage report"));
    }

    fn run(lines: &[&str]) -> (Vec<String>, Vec<Outcome>) {
        let mut reader = Reader::default();
        let mut seen = Vec::new();
        let mut ends = Vec::new();
        for l in lines {
            let mut step = |s: Step<'_>| {
                seen.push(match s {
                    Step::Text(t) => format!("text {t}"),
                    Step::Call { id, name, .. } => format!("call {id} {name}"),
                    Step::Arguments(piece) => format!("arguments {piece}"),
                    Step::Result { id, text } => format!("result {id} {text}"),
                    Step::Session(id) => format!("session {id}"),
                });
                true
            };
            if let Event::Finished(o) = reader.line(l.as_bytes(), &mut step) {
                ends.push(o);
            }
        }
        (seen, ends)
    }

    #[test]
    fn a_whole_message_gives_text_only_when_no_delta_came() {
        let whole = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"}]}}"#;
        let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}}"#;
        assert_eq!(run(&[whole]).0, ["text hi"]);
        assert_eq!(run(&[delta, whole]).0, ["text hi"]);
    }

    #[test]
    fn a_call_is_told_once_and_its_result_closes_it() {
        let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"a"}}]}}"#;
        let result = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"x"}]}}"#;
        assert_eq!(
            run(&[call, call, result]).0,
            ["call t1 Read", "result t1 x"]
        );
    }

    #[test]
    fn a_call_of_the_apps_tool_is_told_by_the_name_the_chat_has_for_it() {
        let call = |name: &str| {
            format!(
                r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"t1","name":"{name}","input":{{}}}}]}}}}"#
            )
        };
        assert_eq!(
            run(&[&call("mcp__construct__render_dashboard")]).0,
            ["call t1 render_dashboard"]
        );
        // The memory tools of the person's own Claude Code and other servers keep their names.
        for name in [
            "mcp__construct__search_memory",
            "mcp__other__render_dashboard",
        ] {
            assert_eq!(run(&[&call(name)]).0, [format!("call t1 {name}")]);
        }
    }

    #[test]
    fn the_arguments_of_a_call_are_told_as_they_are_written_and_the_call_once_whole() {
        let piece = |json: &str| {
            format!(
                r#"{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"input_json_delta","partial_json":{}}}}}}}"#,
                serde_json::to_string(json).unwrap()
            )
        };
        let (first, empty, second) = (piece(r#"{"file_path":"#), piece(""), piece(r#""a"}"#));
        let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"a"}}]}}"#;
        assert_eq!(
            run(&[&first, &empty, &second, call]).0,
            [
                r#"arguments {"file_path":"#,
                r#"arguments "a"}"#,
                "call t1 Write"
            ]
        );
    }

    #[test]
    fn an_open_call_is_answered_when_the_turn_is_cut() {
        let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Read","input":{}}]}}"#;
        let mut reader = Reader::default();
        let mut seen = Vec::new();
        let mut step = |s: Step<'_>| {
            if let Step::Result { id, text } = s {
                seen.push(format!("{id} {text}"));
            }
            true
        };
        let _ = reader.line(call.as_bytes(), &mut step);
        reader.close_open(&mut step, "stopped by the user");
        assert_eq!(seen, ["t1 stopped by the user"]);
    }
}
