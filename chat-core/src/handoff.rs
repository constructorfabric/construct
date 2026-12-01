//! What a harness with a session of its own (Claude Code) has seen of a conversation.
//!
//! The chat keeps the account in the conversation's own records, never in the harness's files: when
//! an answer of the harness ends, a hidden `claude_session` call and its result are stored after it,
//! naming the session. The session has seen every record up to the last such pair. A conversation
//! whose records after that pair hold anything but hidden calls (a turn a model answered, a message
//! written elsewhere) has turns the session has not seen: the next turn starts a new session and
//! gets the conversation from the records, as [`earlier`] writes it.

use connectors::{Record, Role};
use serde_json::Value;

use crate::recall;

/// The name of the hidden call that marks what a session has seen.
pub const SEEN: &str = "claude_session";
/// The result of that call.
pub(super) const SEEN_RESULT: &str = "seen";
/// Most bytes of the earlier conversation handed to a new session; the oldest part is left out.
const EARLIER_LIMIT: usize = 200 * 1024;
/// Most bytes of one tool result handed over.
const RESULT_LIMIT: usize = 2000;

/// Whether a call of this name is stored for the chat's own use and not shown.
pub(super) fn hidden(name: &str) -> bool {
    name == recall::NAME || name == SEEN
}

/// The arguments of the marker for `session`.
pub(super) fn marker_arguments(session: &str) -> String {
    serde_json::json!({ "session": session }).to_string()
}

fn marked_session(arguments: &str) -> Option<String> {
    let value: Value = serde_json::from_str(arguments).ok()?;
    value.get("session")?.as_str().map(str::to_owned)
}

/// The session that has seen all of `records`, when there is one.
pub(super) fn session(records: &[Record]) -> Option<String> {
    let at = records
        .iter()
        .rposition(|r| matches!(r, Record::ToolCall(c) if c.name == SEEN))?;
    let Record::ToolCall(call) = &records[at] else {
        return None;
    };
    let unseen = records[at + 1..].iter().any(|r| match r {
        Record::Turn(_) => true,
        Record::ToolCall(c) => !hidden(&c.name),
        Record::ToolResult(_) | Record::Mark(_) => false,
    });
    if unseen {
        None
    } else {
        marked_session(&call.arguments)
    }
}

/// Whether a session of the harness was used in `records` before.
pub(super) fn used(records: &[Record]) -> bool {
    records
        .iter()
        .any(|r| matches!(r, Record::ToolCall(c) if c.name == SEEN))
}

fn cut(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The conversation in `records` as one text for a new session: the turns, the tool calls and their
/// results, not the facts or the markers. Empty when there is nothing to tell.
pub(super) fn earlier(records: &[Record]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for record in records {
        match record {
            Record::Turn(t) => {
                let who = match t.role {
                    Role::User => "User",
                    Role::Assistant => "Assistant",
                };
                parts.push(format!("{who}: {}", t.text));
            }
            Record::ToolCall(c) if !hidden(&c.name) => {
                parts.push(format!("Assistant called {} with {}", c.name, c.arguments));
            }
            Record::ToolResult(r) => {
                let hidden_call = records.iter().any(|c| {
                    matches!(c, Record::ToolCall(c) if c.call_id == r.call_id && hidden(&c.name))
                });
                if !hidden_call {
                    let text = cut(&r.text, RESULT_LIMIT);
                    let more = if text.len() < r.text.len() {
                        " [cut]"
                    } else {
                        ""
                    };
                    parts.push(format!("Result: {text}{more}"));
                }
            }
            _ => {}
        }
    }
    // The newest parts that fit.
    let mut kept = 0usize;
    let mut start = parts.len();
    while start > 0 && kept + parts[start - 1].len() < EARLIER_LIMIT {
        start -= 1;
        kept += parts[start].len() + 1;
    }
    let mut text = String::new();
    if start > 0 {
        text.push_str("(The earlier part of the conversation is left out.)\n");
    }
    text.push_str(&parts[start..].join("\n"));
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use connectors::{ToolCall, ToolResult, Turn};

    fn turn(role: Role, text: &str) -> Record {
        Record::Turn(Turn {
            tool: "chat".into(),
            session: "c".into(),
            time: "2026-01-01T00:00:00Z".into(),
            folder: String::new(),
            branch: String::new(),
            role,
            author: connectors::Author::Unknown,
            text: text.into(),
            tools: Vec::new(),
        })
    }

    fn pair(id: &str, name: &str, arguments: &str, result: &str) -> [Record; 2] {
        [
            Record::ToolCall(ToolCall {
                tool: "chat".into(),
                session: "c".into(),
                time: "2026-01-01T00:00:00Z".into(),
                call_id: id.into(),
                name: name.into(),
                arguments: arguments.into(),
            }),
            Record::ToolResult(ToolResult {
                tool: "chat".into(),
                session: "c".into(),
                time: "2026-01-01T00:00:00Z".into(),
                call_id: id.into(),
                text: result.into(),
            }),
        ]
    }

    #[test]
    fn a_session_has_seen_what_came_before_its_marker() {
        let mut records = vec![turn(Role::User, "hi"), turn(Role::Assistant, "hello")];
        assert_eq!(session(&records), None);
        records.extend(pair("a", SEEN, &marker_arguments("s1"), SEEN_RESULT));
        assert_eq!(session(&records).as_deref(), Some("s1"));
        // Hidden facts do not make a turn unseen.
        records.extend(pair("b", recall::NAME, "{}", "No facts."));
        assert_eq!(session(&records).as_deref(), Some("s1"));
        // A turn after the marker does.
        records.push(turn(Role::User, "from the phone"));
        assert_eq!(session(&records), None);
        assert!(used(&records));
    }

    #[test]
    fn the_earlier_conversation_leaves_out_the_hidden_calls() {
        let mut records = vec![turn(Role::User, "hi")];
        records.extend(pair("a", recall::NAME, "{}", "secret facts"));
        records.extend(pair("b", "read_file", "{\"p\":1}", "contents"));
        records.push(turn(Role::Assistant, "done"));
        records.extend(pair("c", SEEN, &marker_arguments("s1"), SEEN_RESULT));
        let text = earlier(&records);
        assert_eq!(
            text,
            "User: hi\nAssistant called read_file with {\"p\":1}\nResult: contents\nAssistant: done"
        );
        assert_eq!(earlier(&[]), "");
    }
}
