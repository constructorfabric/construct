//! The chat on the `claude-code` harness has the Time tracker's tool `render_dashboard`, through
//! the agent's own MCP server (`construct-agent mcp --chat`) that asks the running agent.
//!
//! No `claude` that is signed in is used. Its stand-in is a shell script that records its
//! arguments, starts the server the way the `--mcp-config` it was given says (with that config's
//! environment and nothing else), speaks the MCP lines a client sends on the way (`initialize`,
//! `tools/list`, `tools/call`), and then prints the stream-json lines of a turn that calls the tool
//! and gets the server's text as the result. The lines are written by hand from the documented
//! shapes of Claude Code's output and of the protocol, not captured from a real run. What a real
//! Claude Code does with the config and the tool is not shown here.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use construct_agent::chat::tool::{ChatTool, chat_list, standard_tools};
use construct_agent::chat::{Chat, Deadlines};
use construct_agent::claude_chat::{AppServer, ClaudeChat};
use construct_agent::dashboard::ACTIVITY_FILE;
use construct_agent::ipc::{RUNTIME_VAR, Server, ToolAccess};
use construct_agent::mcp::TOKEN_VAR;
use construct_agent::settings::{Settings, Update};
use construct_agent::workspace::{DIR_NAME, Workspace};
use serde_json::{Value, json};

mod common;

use common::claude::{after, call, delta, echo, success};
use common::sessions::render_tool;
use common::stand::connect;

include!("common/classic.rs");

static NEXT: AtomicU32 = AtomicU32::new(0);

const MESSAGE: &str = "what did I do this week";
/// The arguments of the call, as the model writes them.
const THIS_WEEK: &str = r#"{"period":"this_week","group_by":"project"}"#;
const AGENT: &str = env!("CARGO_BIN_EXE_construct-agent");

/// What the stand-in `claude` does before it prints the turn: the client's side of the MCP
/// handshake and one call of the tool, over the server its `--mcp-config` names. The reply to the
/// call, its text as the server wrote it, is what the call of the turn gets as its result.
const CLIENT: &str = r#"
config=$(awk 'f{print; exit} $0=="--mcp-config"{f=1}' "$d/args.txt")
cmd=$(printf '%s' "$config" | sed -n 's/.*"command":"\([^"]*\)".*/\1/p')
margs=$(printf '%s' "$config" | sed -n 's/.*"args":\[\([^]]*\)\].*/\1/p' | tr -d '"' | tr ',' ' ')
tok=$(printf '%s' "$config" | sed -n 's/.*"CONSTRUCT_CHAT_TOKEN":"\([^"]*\)".*/\1/p')
val=$(printf '%s' "$config" | sed -n 's/.*"@RUNTIME_VAR@":"\([^"]*\)".*/\1/p')
printf '%s\n' \
 '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2.1.331"}}}' \
 '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
 '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
 '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"render_dashboard","arguments":{"period":"this_week","group_by":"project"}}}' \
 | env -i "@RUNTIME_VAR@=$val" "CONSTRUCT_CHAT_TOKEN=$tok" "$cmd" $margs > "$d/mcp-out.txt"
text=$(sed -n 3p "$d/mcp-out.txt" | sed -n 's/.*"content":\[{"text":"\(.*\)","type":"text"}\],"isError":false.*/\1/p')
"#;

struct Rig {
    base: PathBuf,
    workspace: PathBuf,
    tool: Arc<dyn ChatTool>,
    chat: Chat,
    /// What the agent wants in a command of the chat's tools.
    token: String,
    _rt: tokio::runtime::Runtime,
}

impl Rig {
    /// A chat on Claude Code with a dashboard: a stand-in agent on a socket (the real server of
    /// the socket, with the real tool over the fixture sessions) and the app's server the turns
    /// are given, the real binary, which finds that agent by the runtime directory of its config.
    fn new(script: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "cb-cdash-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("bin")).unwrap();
        let program = base.join("bin/claude");
        let body = format!(
            "#!/bin/sh\nd=\"$(dirname \"$0\")\"\nprintf '%s\\n' \"$@\" > \"$d/args.txt\"\nread -r message\nprintf '%s\\n' \"$message\" > \"$d/message.txt\"\n{script}\n"
        );
        fs::write(&program, body).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

        let settings = Settings::open(&base.join("config")).unwrap();
        common::stand::answer(&settings);
        settings
            .apply(Update::parse(r#"{"chat":{"harness":"claude-code"}}"#).unwrap())
            .unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let data = base.join("data");
        fs::create_dir_all(&data).unwrap();
        let workspace = Arc::new(Workspace::open(&data).unwrap());
        let tool = render_tool(&workspace);
        let folder = data.join(DIR_NAME);
        fs::create_dir_all(folder.join("dashboards")).unwrap();
        fs::write(folder.join(ACTIVITY_FILE), classic_activity().to_string()).unwrap();

        let runtime_dir = base.join("run");
        let socket = runtime_dir.join("construct/agent.sock");
        let access = ToolAccess::random(|| true);
        let token = access.token().to_owned();
        let server = Server::bind(&socket)
            .unwrap()
            .with_chat_tools(vec![Arc::clone(&tool)], access);
        thread::spawn(move || server.serve());

        // The turn has the app's server alone: no Browser page of this computer, which a running app
        // would open to it and put in the config next to the app's server.
        let harness = ClaudeChat::new(settings.clone(), folder.clone())
            .with_program(program)
            .with_browser_dir(base.join("no-browser-page"))
            .with_app_server(
                AppServer::with_runtime_dir(PathBuf::from(AGENT), runtime_dir)
                    .with_token(&token)
                    .with_listed(vec![tool.name().to_owned()]),
            );
        let tools = chat_list(standard_tools(&workspace, Some(Arc::clone(&tool))), true).unwrap();
        let chat = Chat::new(settings, &data, rt.handle().clone(), Deadlines::default())
            .unwrap()
            .with_tools(tools)
            .with_claude_chat(harness);
        Self {
            base,
            workspace: folder,
            tool,
            chat,
            token,
            _rt: rt,
        }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.base.join("bin").join(name)).unwrap_or_default()
    }

    fn args(&self) -> Vec<String> {
        self.read("args.txt").lines().map(str::to_owned).collect()
    }

    fn send(&self, message: &str) -> Vec<Value> {
        self.send_in("", message)
    }

    /// A message of the conversation `conversation` (a new one when empty).
    fn send_in(&self, conversation: &str, message: &str) -> Vec<Value> {
        let lines = std::sync::Mutex::new(Vec::new());
        self.chat.send(
            &json!({ "conversation": conversation, "message": message }).to_string(),
            &mut |l| {
                lines.lock().unwrap().push(serde_json::from_str(l).unwrap());
                true
            },
        );
        lines.into_inner().unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// The stand-in `claude` of a turn: the client of the server, then the call and its result.
fn turn() -> String {
    let result = r#"printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"%s"}]}}\n' "$text""#;
    format!(
        "{}{}{result}\n{}",
        CLIENT.replace("@RUNTIME_VAR@", RUNTIME_VAR),
        echo(&[call(
            "toolu_1",
            "mcp__construct__render_dashboard",
            &serde_json::from_str::<Value>(THIS_WEEK).unwrap(),
        )]),
        echo(&[delta("Your week is above."), success()]),
    )
}

#[test]
fn the_chat_on_claude_code_looks_at_the_time_tracker_as_the_chat_on_the_model_api_does() {
    let rig = Rig::new(&turn());
    let events = rig.send(MESSAGE);
    assert_eq!(
        events.last().unwrap(),
        &json!({ "event": "done" }),
        "{events:?}"
    );

    // What the model API's tool gives for the same call, from the same document and the same time.
    let expected = rig.tool.run(THIS_WEEK).unwrap();
    assert!(expected.contains("shop: 55 min"), "{expected}");

    // The server answered the way a client reads it.
    let out: Vec<Value> = rig
        .read("mcp-out.txt")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[0]["id"], 1);
    assert_eq!(out[0]["result"]["serverInfo"]["name"], "construct");
    let tools = out[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "render_dashboard");
    assert_eq!(out[2]["result"]["isError"], false);
    assert_eq!(out[2]["result"]["content"][0]["text"], expected.as_str());

    // The chat shows and stores the call as it does a call of the model API to the same tool,
    // and stores the numbers the server gave.
    let lines: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "tool")
        .map(|e| e["line"].as_str().unwrap())
        .collect();
    assert_eq!(lines, ["Looked at your dashboard: this_week, by project"]);
    let id = events.iter().find(|e| e["event"] == "start").unwrap()["conversation"]
        .as_str()
        .unwrap();
    let records: Vec<Value> = rig
        .chat
        .get(id)
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let call = records.iter().find(|r| r["kind"] == "toolcall").unwrap();
    assert_eq!(call["name"], "render_dashboard");
    let result = records
        .iter()
        .find(|r| r["kind"] == "toolresult" && r["text"] != "seen")
        .unwrap();
    assert_eq!(result["text"], expected.as_str());
}

#[test]
fn the_turn_has_that_server_and_its_tool_next_to_the_persons_own_and_is_otherwise_as_confined_as_before()
 {
    let rig = Rig::new(&echo(&[success()]));
    rig.send(MESSAGE);
    let args = rig.args();
    let root = fs::canonicalize(&rig.workspace).unwrap();
    let scope = format!("//{}/**", root.to_string_lossy().trim_start_matches('/'));
    assert_eq!(
        after(&args, "--allowedTools"),
        format!(
            "Read({scope}),Edit({scope}),Write({scope}),mcp__construct__render_dashboard,\
             WebSearch,WebFetch,mcp__claude-in-chrome"
        )
    );
    // Only these built-in tools exist: not the ones a newer `claude` adds, and no lookup of tools.
    assert_eq!(
        after(&args, "--tools"),
        "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch"
    );
    let denied = after(&args, "--disallowedTools");
    for tool in ["Bash", "BashOutput", "Task", "Agent", "Skill"] {
        assert!(denied.split(',').any(|d| d == tool), "{tool} in {denied}");
    }
    // The app's server is one server among the person's own, which are not shut out.
    assert!(!args.iter().any(|a| a == "--strict-mcp-config"));
    assert_eq!(args.iter().filter(|a| *a == "--mcp-config").count(), 1);
    let config: Value = serde_json::from_str(after(&args, "--mcp-config")).unwrap();
    let servers = config["mcpServers"].as_object().unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers["construct"]["command"], AGENT);
    assert_eq!(servers["construct"]["args"], json!(["mcp", "--chat"]));
    assert_eq!(after(&args, "--permission-mode"), "dontAsk");
    assert_eq!(after(&args, "--setting-sources"), "user");
    // The system prompt is not passed (Claude Code records it on a conversation's first request
    // and reuses it on every resume): the message of the turn carries the note that tells where
    // the numbers of the person's time come from.
    assert!(
        !args.iter().any(|a| a.contains("system-prompt")),
        "{args:?}"
    );
    let message: Value = serde_json::from_str(&rig.read("message.txt")).unwrap();
    let blocks = message["message"]["content"].as_array().unwrap();
    assert_eq!(blocks[0]["text"], MESSAGE);
    let note = blocks.last().unwrap()["text"].as_str().unwrap();
    assert!(note.starts_with("<system-reminder>"), "{note}");
    assert!(
        note.contains("`mcp__construct__render_dashboard`"),
        "{note}"
    );
    assert!(note.contains("Time tracker"), "{note}");
}

#[test]
fn a_conversation_that_goes_on_is_told_the_note_again_with_every_message() {
    let rig = Rig::new(&echo(&[success()]));
    let events = rig.send(MESSAGE);
    let id = events.iter().find(|e| e["event"] == "start").unwrap()["conversation"]
        .as_str()
        .unwrap()
        .to_owned();
    for text in ["and last week", "and the week before"] {
        let events = rig.send_in(&id, text);
        assert_eq!(
            events.last().unwrap(),
            &json!({"event":"done"}),
            "{events:?}"
        );
        assert_eq!(after(&rig.args(), "--resume"), id);
        let message: Value = serde_json::from_str(&rig.read("message.txt")).unwrap();
        let blocks = message["message"]["content"].as_array().unwrap();
        assert_eq!(blocks[0]["text"], text);
        let note = blocks.last().unwrap()["text"].as_str().unwrap();
        assert!(
            note.contains("`mcp__construct__render_dashboard`"),
            "{note}"
        );
    }
}

/// A server started as `claude` starts it, speaking to the agent of the runtime directory `run`.
struct McpServer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl McpServer {
    fn start(run: &Path, token: &str) -> Self {
        let mut child = Command::new(AGENT)
            .args(["mcp", "--chat"])
            .env_clear()
            .env(RUNTIME_VAR, run)
            .env(TOKEN_VAR, token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
        }
    }

    fn ask(&mut self, request: &Value) -> Value {
        writeln!(self.input, "{request}").unwrap();
        self.input.flush().unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, id: u32, name: &str, arguments: &Value) -> Value {
        self.ask(&json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }))
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text_of(answer: &Value) -> &str {
    answer["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn the_server_gives_the_numbers_by_period_and_grouping_and_checks_the_file_after_an_edit() {
    let rig = Rig::new(&echo(&[success()]));
    let mut server = McpServer::start(&rig.base.join("run"), &rig.token);
    let init = server.ask(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {},
    }));
    assert_eq!(init["result"]["serverInfo"]["name"], "construct");

    // The numbers of a period by a grouping, as the tool of the model API gives them.
    for arguments in [
        json!({ "period": "this_week", "group_by": "project" }),
        json!({ "period": "this_week", "group_by": "ticket" }),
        json!({ "period": "last_week", "group_by": "tool", "sessions": "all" }),
        json!({}),
    ] {
        let answer = server.call(2, "render_dashboard", &arguments);
        assert_eq!(answer["result"]["isError"], false, "{answer}");
        assert_eq!(
            text_of(&answer),
            rig.tool.run(&arguments.to_string()).unwrap(),
            "{arguments}"
        );
    }

    // The file is checked after an edit: the errors with their places, then the page again.
    let file = rig.workspace.join(ACTIVITY_FILE);
    let good = fs::read_to_string(&file).unwrap();
    let mut broken = classic_activity();
    broken["payload"]["period"] = json!("next_year");
    fs::write(&file, broken.to_string()).unwrap();
    let answer = server.call(3, "render_dashboard", &json!({}));
    assert!(
        text_of(&answer).starts_with(
            "The dashboard file has an error. The page keeps showing the last good version.\n- /payload/period: "
        ),
        "{answer}"
    );
    assert_eq!(text_of(&answer), rig.tool.run("{}").unwrap());
    fs::write(&file, good).unwrap();
    let answer = server.call(4, "render_dashboard", &json!({}));
    assert!(
        text_of(&answer).starts_with("Dashboard \"Classic\""),
        "{answer}"
    );
}

#[test]
fn the_reason_of_the_tool_reaches_the_model_and_the_server_serves_no_other_tool() {
    let rig = Rig::new(&echo(&[success()]));
    let mut server = McpServer::start(&rig.base.join("run"), &rig.token);
    // A period with no grouping is the tool's own refusal, with its plain reason.
    let answer = server.call(1, "render_dashboard", &json!({ "period": "this_week" }));
    assert_eq!(answer["result"]["isError"], true);
    let reason = rig.tool.run(r#"{"period":"this_week"}"#).unwrap_err();
    assert_eq!(text_of(&answer), reason);
    // The memory is the person's own Claude Code's, never this chat's.
    for name in ["search_memory", "read_memory_entry"] {
        let answer = server.call(2, name, &json!({ "query": "x", "id": "x" }));
        assert_eq!(answer["error"]["code"], -32602, "{name}");
    }
    // A tool the agent does not list is its own refusal, with a plain reason.
    for name in ["Bash", "forget"] {
        let answer = server.call(2, name, &json!({}));
        assert_eq!(answer["result"]["isError"], true, "{name}");
        assert_eq!(text_of(&answer), "there is no such tool", "{name}");
    }
    let listed = server.ask(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }));
    let names: Vec<_> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["render_dashboard"]);
}

#[test]
fn the_socket_command_answers_the_tools_text_or_its_reason_and_the_tool_is_never_open_without_it() {
    let rig = Rig::new(&echo(&[success()]));
    let socket = rig.base.join("run/construct/agent.sock");
    let with_token = |command: &str, mut fields: Value| {
        fields["token"] = json!(rig.token);
        format!("{command} {fields}")
    };
    let call = |name: &str, arguments: &str| {
        with_token(
            "chat-tool-call",
            json!({ "name": name, "arguments": serde_json::from_str::<Value>(arguments).unwrap() }),
        )
    };
    let reply = connect(&socket, &call("render_dashboard", THIS_WEEK));
    assert_eq!(reply.len(), 1);
    assert_eq!(reply[0]["text"], rig.tool.run(THIS_WEEK).unwrap().as_str());
    let reply = connect(
        &socket,
        &call("render_dashboard", r#"{"group_by":"project"}"#),
    );
    assert_eq!(
        reply[0]["error"],
        rig.tool
            .run(r#"{"group_by":"project"}"#)
            .unwrap_err()
            .as_str()
    );
    // The list is the tool's own text, as the model API is given it.
    let reply = connect(&socket, &with_token("chat-tools", json!({})));
    let listed = reply[0]["tools"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["name"], "render_dashboard");
    assert_eq!(listed[0]["description"], rig.tool.description());
    assert_eq!(
        listed[0]["inputSchema"],
        serde_json::from_str::<Value>(rig.tool.schema()).unwrap()
    );
    // A tool the agent does not have, and a call that names none, are refused with a plain reason.
    let reply = connect(&socket, &call("forget", "{}"));
    assert_eq!(reply[0]["error"], "there is no such tool");
    let reply = connect(&socket, &with_token("chat-tool-call", json!({})));
    assert_eq!(
        reply[0]["error"],
        "the call needs a tool name and its arguments"
    );
    // A command with no token is no one's: the tool is not run and nothing is listed.
    let reply = connect(
        &socket,
        &format!(r#"chat-tool-call {{"name":"render_dashboard","arguments":{THIS_WEEK}}}"#),
    );
    assert_eq!(
        reply[0]["error"],
        "the tools of the chat are for its own server only"
    );
    let reply = connect(&socket, "chat-tools");
    assert!(reply[0].get("tools").is_none(), "{reply:?}");
    // An agent with no tool to run has none to list or call, token or not.
    let bare = rig.base.join("bare/construct/agent.sock");
    let server = Server::bind(&bare).unwrap();
    thread::spawn(move || server.serve());
    let reply = connect(&bare, &with_token("chat-tools", json!({})));
    assert_eq!(reply[0]["error"], "the tools of the chat are not available");
    let reply = connect(&bare, &call("render_dashboard", THIS_WEEK));
    assert_eq!(reply[0]["error"], "the tools of the chat are not available");
}

#[test]
fn with_no_agent_running_the_server_says_so_to_the_model() {
    let rig = Rig::new(&echo(&[success()]));
    let mut server = McpServer::start(&rig.base.join("nobody-runs-here"), &rig.token);
    let answer = server.call(1, "render_dashboard", &json!({}));
    assert_eq!(answer["result"]["isError"], true);
    assert_eq!(
        text_of(&answer),
        "Construct is not running on this computer: open the Construct app"
    );
}
