//! A Model Context Protocol server on stdin and stdout (`construct-agent mcp`), which another
//! tool on this computer, such as Claude Code, starts to read the person's memory. Each line is one
//! JSON-RPC message. Its two tools only read, and each is one command of the running agent:
//! `search_memory` is `memory-search` and `read_memory_entry` is `memory-entry` (see
//! `memory_tools`). The server keeps nothing and writes no log line of what it is asked or answers.
//!
//! `construct-agent mcp --chat` is the other server of this binary, which the app's own chat on
//! Claude Code starts (see `claude_chat`): it serves the chat's `render_dashboard` and nothing of
//! the memory, so the chat on Claude Code has the tool the chat on the model API has, with the
//! tool file's own description and arguments. The tool is the command `dashboard-render` of the
//! running agent, which runs the very tool of the API chat, so the numbers and the check of the
//! dashboard file are the same. The person's own Claude Code is never given this tool: the server
//! it connects is the first one.

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

/// The name the tool knows the server by.
pub const SERVER_NAME: &str = "construct";
/// The protocol versions the server speaks, the newest first; it answers a client that asks for
/// another one with the newest.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// How many entries a search answers when it is not told.
pub const DEFAULT_LIMIT: usize = 20;
/// The most entries a search answers.
pub const MAX_LIMIT: usize = 50;
const SEARCH: &str = "search_memory";
const READ: &str = "read_memory_entry";
/// The chat's tool that looks at the Time tracker, by its name in the tool file.
pub const RENDER: &str = "render_dashboard";

/// What a server of this binary serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    /// The person's memory, for their own Claude Code, which they connected (`mcp`).
    Memory,
    /// The tools of the app's own chat on Claude Code (`mcp --chat`): [`RENDER`] only.
    Chat,
}

/// The name Claude Code gives the tool `tool` of the chat's server: `mcp__construct__render_dashboard`.
#[must_use]
pub fn claude_name(tool: &str) -> String {
    format!("mcp__{SERVER_NAME}__{tool}")
}

/// The chat's tool a call of Claude Code is of, by the name Claude Code gave it: the chat stores
/// and shows the call as it does a call of the API chat to the same tool. Any other name is not
/// changed.
#[must_use]
pub fn chat_tool_of(name: &str) -> &str {
    let prefix = format!("mcp__{SERVER_NAME}__");
    name.strip_prefix(&prefix)
        .filter(|tool| *tool == RENDER)
        .unwrap_or(name)
}

/// What the server tells the model about itself.
const INSTRUCTIONS: &str = "Construct's memory of the person: the people, projects, products, \
tickets, commitments and decisions it learned from their chats, tools and screen. Search it \
before answering a question about the person's work, colleagues or promises, then read an entry \
by its id to see what it owns and links to.";
/// What the chat's server tells the model about itself.
const CHAT_INSTRUCTIONS: &str = "The person's Time tracker in Construct: where their time went, \
counted from their sessions with the AI tools and from the time on screen. Every number of their \
time comes from `render_dashboard`.";

/// The tools of `set`.
fn tools(set: Set) -> Value {
    match set {
        Set::Memory => memory_tools(),
        Set::Chat => json!(chat_tools()),
    }
}

/// `render_dashboard`, as the tool file of the chat gives it: the same description and the same
/// arguments. Without a tool file there is none to list.
#[cfg(unix)]
fn chat_tools() -> Vec<Value> {
    let Some((description, schema)) = crate::chat::tool::desktop_config()
        .ok()
        .and_then(|config| config.text(RENDER))
    else {
        return Vec::new();
    };
    let Ok(schema) = serde_json::from_str::<Value>(schema) else {
        return Vec::new();
    };
    vec![json!({
        "name": RENDER,
        "title": "Look at my Time tracker",
        "description": description,
        "inputSchema": schema,
        "annotations": { "readOnlyHint": true, "openWorldHint": false }
    })]
}

#[cfg(not(unix))]
fn chat_tools() -> Vec<Value> {
    Vec::new()
}

fn memory_tools() -> Value {
    json!([
        {
            "name": SEARCH,
            "title": "Search my memory",
            "description": "Search what Construct knows about the person's work: people, projects, \
    products, tickets, commitments and decisions. Answers the matching entries with their id, kind \
    and fields, those that hold the most words of the query first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Words to look for, such as a name or a topic." },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_LIMIT,
                        "description": format!("The most entries to answer ({DEFAULT_LIMIT} when left out).")
                    }
                },
                "required": ["query"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": READ,
            "title": "Read a memory entry",
            "description": "Read one entry of Construct's memory by its id (from search_memory), \
    with the entries it owns, such as a person's commitments, and the entries it links to.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "The id of the entry." }
                },
                "required": ["id"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }
    ])
}

fn result(id: &Value, result: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn failure(id: &Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

/// A tool's answer: the agent's reply as its text (for the chat's tool, the `text` of the reply,
/// which is the tool's own plain text), or the reason as an error the model reads.
fn tool_answer(set: Set, reply: Result<String, String>) -> Value {
    let text = |text: &str, error: bool| json!({ "content": [ { "type": "text", "text": text } ], "isError": error });
    match reply {
        Ok(line) => match serde_json::from_str::<Value>(&line) {
            Ok(value) => match (value["error"].as_str(), set, value["text"].as_str()) {
                (Some(reason), _, _) => text(reason, true),
                (None, Set::Chat, Some(plain)) => text(plain, false),
                (None, Set::Chat, None) => text("the answer of Construct could not be read", true),
                (None, Set::Memory, _) => text(&line, false),
            },
            Err(_) => text("the answer of Construct could not be read", true),
        },
        Err(reason) => text(&reason, true),
    }
}

/// The agent command of a tool call, or why the call is not one.
fn command(set: Set, params: &Value) -> Result<String, String> {
    let arguments = &params["arguments"];
    match (set, params["name"].as_str()) {
        (Set::Chat, Some(RENDER)) => {
            // The agent's tool reads the arguments and refuses what it does not take.
            match arguments {
                Value::Null => Ok("dashboard-render {}".to_owned()),
                Value::Object(_) => Ok(format!("dashboard-render {arguments}")),
                _ => Err("render_dashboard takes its arguments as an object".to_owned()),
            }
        }
        (Set::Memory, Some(SEARCH)) => {
            let query = arguments["query"]
                .as_str()
                .ok_or("search_memory needs a query")?;
            let mut request = json!({ "query": query });
            if let Some(limit) = arguments["limit"].as_u64() {
                request["limit"] = limit.into();
            }
            Ok(format!("memory-search {request}"))
        }
        (Set::Memory, Some(READ)) => {
            let id = arguments["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("read_memory_entry needs an id")?;
            Ok(format!("memory-entry {}", json!({ "id": id })))
        }
        _ => Err("there is no such tool".to_owned()),
    }
}

/// The answer to one line from the client of the server `set`, or `None` for a notification, which
/// has none. `ask` sends a command to the running agent and answers its reply line.
pub fn answer(
    line: &str,
    set: Set,
    ask: &dyn Fn(&str) -> Result<String, String>,
) -> Option<String> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(failure(&Value::Null, -32700, "the line is not JSON"));
    };
    // A batch or a bare value would otherwise wait forever for an answer.
    if !message.is_object() {
        return Some(failure(&Value::Null, -32600, "the line is not one request"));
    }
    let id = message.get("id")?;
    let params = &message["params"];
    Some(match message["method"].as_str() {
        Some("initialize") => {
            let asked = params["protocolVersion"].as_str();
            let version = VERSIONS
                .into_iter()
                .find(|v| Some(*v) == asked)
                .unwrap_or(VERSIONS[0]);
            result(
                id,
                &json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": SERVER_NAME, "title": "Construct", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": match set {
                        Set::Memory => INSTRUCTIONS,
                        Set::Chat => CHAT_INSTRUCTIONS,
                    },
                }),
            )
        }
        Some("ping") => result(id, &json!({})),
        Some("tools/list") => result(id, &json!({ "tools": tools(set) })),
        Some("tools/call") => match command(set, params) {
            Ok(line) => result(id, &tool_answer(set, ask(&line))),
            Err(reason) => failure(id, -32602, &reason),
        },
        _ => failure(id, -32601, "the server has no such method"),
    })
}

/// Answers the lines of `input` on `output`, as the server `set`, until `input` ends.
///
/// # Errors
/// A failed read or write of the streams.
pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    set: Set,
    ask: &dyn Fn(&str) -> Result<String, String>,
) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = answer(&line, set, ask) {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn reply(line: &str, ask: &dyn Fn(&str) -> Result<String, String>) -> Value {
        serde_json::from_str(&answer(line, Set::Memory, ask).unwrap()).unwrap()
    }

    fn chat_reply(line: &str, ask: &dyn Fn(&str) -> Result<String, String>) -> Value {
        serde_json::from_str(&answer(line, Set::Chat, ask).unwrap()).unwrap()
    }

    fn never(_: &str) -> Result<String, String> {
        panic!("the agent is asked nothing here")
    }

    #[test]
    fn initialize_answers_the_version_the_client_asks_for_when_it_speaks_it() {
        let got = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            &never,
        );
        assert_eq!(got["id"], 1);
        assert_eq!(got["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(got["result"]["serverInfo"]["name"], "construct");
        assert!(got["result"]["capabilities"]["tools"].is_object());
    }

    #[test]
    fn initialize_answers_its_newest_version_to_one_it_does_not_speak() {
        let got = reply(
            r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#,
            &never,
        );
        assert_eq!(got["result"]["protocolVersion"], VERSIONS[0]);
    }

    #[test]
    fn a_notification_has_no_answer() {
        assert_eq!(
            answer(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                Set::Memory,
                &never
            ),
            None
        );
    }

    #[test]
    fn the_tools_are_the_two_reads() {
        let got = reply(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &never);
        let names: Vec<&str> = got["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, [SEARCH, READ]);
    }

    #[test]
    fn a_search_is_the_agents_memory_search_and_answers_its_reply() {
        let asked = Mutex::new(Vec::new());
        let ask = |line: &str| {
            asked.lock().unwrap().push(line.to_owned());
            Ok(r#"{"entries":[{"id":"p1"}]}"#.to_owned())
        };
        let got = reply(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"search_memory","arguments":{"query":"Maria","limit":5}}}"#,
            &ask,
        );
        assert_eq!(
            *asked.lock().unwrap(),
            [r#"memory-search {"limit":5,"query":"Maria"}"#]
        );
        assert_eq!(got["result"]["isError"], false);
        assert_eq!(
            got["result"]["content"][0]["text"],
            r#"{"entries":[{"id":"p1"}]}"#
        );
    }

    #[test]
    fn a_read_is_the_agents_memory_entry() {
        let asked = Mutex::new(Vec::new());
        let ask = |line: &str| {
            asked.lock().unwrap().push(line.to_owned());
            Ok(r#"{"entry":{"id":"p1"}}"#.to_owned())
        };
        reply(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"read_memory_entry","arguments":{"id":"p1"}}}"#,
            &ask,
        );
        assert_eq!(*asked.lock().unwrap(), [r#"memory-entry {"id":"p1"}"#]);
    }

    #[test]
    fn an_agent_that_refuses_or_is_not_running_is_an_error_the_model_reads() {
        let refused = reply(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"search_memory","arguments":{"query":"x"}}}"#,
            &|_: &str| Ok(r#"{"error":"Construct did not answer"}"#.to_owned()),
        );
        assert_eq!(refused["result"]["isError"], true);
        assert_eq!(
            refused["result"]["content"][0]["text"],
            "Construct did not answer"
        );
        let stopped = reply(
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"search_memory","arguments":{"query":"x"}}}"#,
            &|_: &str| Err("Construct is not running".to_owned()),
        );
        assert_eq!(stopped["result"]["isError"], true);
        assert_eq!(
            stopped["result"]["content"][0]["text"],
            "Construct is not running"
        );
    }

    #[test]
    fn a_call_without_its_argument_or_of_another_tool_is_refused_without_asking() {
        let no_query = reply(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"search_memory","arguments":{}}}"#,
            &never,
        );
        assert_eq!(no_query["error"]["code"], -32602);
        let other = reply(
            r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"forget","arguments":{}}}"#,
            &never,
        );
        assert_eq!(other["error"]["code"], -32602);
    }

    #[test]
    fn an_unknown_method_a_line_that_is_not_json_and_one_that_is_not_a_request_are_errors() {
        let unknown = reply(
            r#"{"jsonrpc":"2.0","id":9,"method":"resources/list"}"#,
            &never,
        );
        assert_eq!(unknown["error"]["code"], -32601);
        let broken = reply("{not json", &never);
        assert_eq!(broken["error"]["code"], -32700);
        assert_eq!(broken["id"], Value::Null);
        for line in [r#"[{"jsonrpc":"2.0","id":3,"method":"ping"}]"#, "42"] {
            let refused = reply(line, &never);
            assert_eq!(refused["error"]["code"], -32600, "{line}");
            assert_eq!(refused["id"], Value::Null);
        }
    }

    const RENDER_CALL: &str = r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"render_dashboard","arguments":{"period":"last_week","group_by":"project"}}}"#;

    #[cfg(unix)]
    #[test]
    fn the_chat_server_lists_render_dashboard_alone_as_the_tool_file_has_it() {
        assert_eq!(RENDER, crate::chat::dashboard_view::NAME);
        let got = chat_reply(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &never);
        let tools = got["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        let (description, schema) = crate::chat::tool::desktop_config()
            .unwrap()
            .text(RENDER)
            .unwrap();
        assert_eq!(tools[0]["name"], RENDER);
        assert_eq!(tools[0]["description"], description);
        assert_eq!(
            tools[0]["inputSchema"],
            serde_json::from_str::<Value>(schema).unwrap()
        );
        assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);
    }

    #[test]
    fn a_render_call_is_the_agents_dashboard_render_and_answers_its_text() {
        let asked = Mutex::new(Vec::new());
        let ask = |line: &str| {
            asked.lock().unwrap().push(line.to_owned());
            Ok(
                json!({ "text": "Table for last_week\n  Total: 1 h 5 min (3 sessions)" })
                    .to_string(),
            )
        };
        let got = chat_reply(RENDER_CALL, &ask);
        assert_eq!(
            *asked.lock().unwrap(),
            [r#"dashboard-render {"group_by":"project","period":"last_week"}"#]
        );
        assert_eq!(got["result"]["isError"], false);
        assert_eq!(
            got["result"]["content"][0]["text"],
            "Table for last_week\n  Total: 1 h 5 min (3 sessions)"
        );
        // With no arguments it asks for the whole page, as the chat's tool does.
        chat_reply(
            r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"render_dashboard"}}"#,
            &ask,
        );
        assert_eq!(asked.lock().unwrap()[1], "dashboard-render {}");
    }

    #[test]
    fn the_reason_of_the_tool_and_an_agent_that_is_not_running_are_errors_the_model_reads() {
        let refused = chat_reply(RENDER_CALL, &|_: &str| {
            Ok(r#"{"error":"the arguments are not valid for this tool"}"#.to_owned())
        });
        assert_eq!(refused["result"]["isError"], true);
        assert_eq!(
            refused["result"]["content"][0]["text"],
            "the arguments are not valid for this tool"
        );
        let stopped = chat_reply(RENDER_CALL, &|_: &str| {
            Err("Construct is not running on this computer".to_owned())
        });
        assert_eq!(stopped["result"]["isError"], true);
        // A reply that holds no text is not taken for an answer.
        let odd = chat_reply(RENDER_CALL, &|_: &str| Ok(r#"{"entries":[]}"#.to_owned()));
        assert_eq!(odd["result"]["isError"], true);
    }

    #[test]
    fn each_server_serves_its_own_tools_and_refuses_the_other_ones_without_asking() {
        let chat_asks_memory = chat_reply(
            r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"search_memory","arguments":{"query":"x"}}}"#,
            &never,
        );
        assert_eq!(chat_asks_memory["error"]["code"], -32602);
        let memory_asks_render = reply(RENDER_CALL, &never);
        assert_eq!(memory_asks_render["error"]["code"], -32602);
        // Arguments that are not an object are refused here, before the agent is asked.
        let odd = chat_reply(
            r#"{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"render_dashboard","arguments":"last week"}}"#,
            &never,
        );
        assert_eq!(odd["error"]["code"], -32602);
    }

    #[test]
    fn claude_code_names_the_chats_tool_with_the_server_and_the_chat_stores_it_by_its_own() {
        assert_eq!(claude_name(RENDER), "mcp__construct__render_dashboard");
        assert_eq!(chat_tool_of("mcp__construct__render_dashboard"), RENDER);
        // Another tool of the server, another server and a plain name are not taken for it.
        for name in [
            "mcp__construct__search_memory",
            "mcp__other__render_dashboard",
            "render_dashboard",
            "Read",
        ] {
            assert_eq!(chat_tool_of(name), name);
        }
    }

    #[test]
    fn serve_answers_each_request_on_a_line_of_its_own_and_skips_notifications() {
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            "\n"
        );
        let mut out = Vec::new();
        serve(input.as_bytes(), &mut out, Set::Memory, &never).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[1]["id"], 2);
        assert_eq!(lines[1]["result"], json!({}));
    }
}
