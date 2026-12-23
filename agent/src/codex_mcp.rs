//! Construct's memory in the person's own Codex: `codex-memory-get` says whether this agent is
//! Codex's `construct` MCP server, `codex-memory-connect` makes it that and
//! `codex-memory-disconnect` takes it out. Each answers as the `claude-memory-*` commands do (see
//! `claude_mcp`).
//!
//! The changes are made by Codex's own commands (`codex mcp add`, `remove`, `get --json`), so the
//! file Codex keeps its servers in is never written here. A person without a `codex` of their own
//! may have the one the ChatGPT app brings; it keeps its servers in the same file.
//!
//! The server is given the runtime directory of this agent's socket: Codex passes a server only
//! some variables of its own environment, `XDG_RUNTIME_DIR` not among them, and a Codex started
//! from a shell with another `TMPDIR` would look for another agent. A `construct` server whose
//! answer to `codex mcp get --json` is not exactly the one a connect gives (another program, other
//! arguments, another runtime directory, switched off, or a setting that answer shows and
//! `codex mcp add` leaves unset) is not this one, and a connect replaces it. Settings that answer
//! does not show are not seen here.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::claude_code::{self, Search};
use crate::claude_mcp::{State, is_agent_of_app, left_by_the_rename, outcome_name, reply};
use crate::ipc::RUNTIME_VAR;
use crate::mcp::SERVER_NAME;

/// The limit for one call of `codex mcp`.
const CALL_LIMIT: Duration = Duration::from_secs(15);

/// The settings of a server that `codex mcp get --json` shows and `codex mcp add` leaves unset: one
/// with any of them is not the server a connect adds, for they can hide its tools or stop it from
/// starting.
const UNSET_BY_ADD: [&str; 4] = [
    "enabled_tools",
    "disabled_tools",
    "startup_timeout_sec",
    "tool_timeout_sec",
];

/// The `codex` the ChatGPT app brings, inside its bundle in an applications folder.
const CHATGPT_APP_CODEX: &str = "ChatGPT.app/Contents/Resources/codex-cli/bin/codex";

/// The commands, run with the person's `codex`.
#[derive(Clone, Debug)]
pub struct CodexMemory {
    search: Search,
    exe: String,
    runtime_dir: Option<PathBuf>,
    /// The applications folders searched for the ChatGPT app when `codex` is nowhere else.
    apps: Vec<PathBuf>,
}

impl CodexMemory {
    /// `exe` is the path of the agent binary Codex is to start, and `runtime_dir` the runtime
    /// directory of this agent's socket.
    #[must_use]
    pub fn new(search: Search, exe: String, runtime_dir: Option<PathBuf>) -> Self {
        Self {
            search,
            exe,
            runtime_dir,
            apps: Vec::new(),
        }
    }

    /// The person's Codex, starting `exe` so that it finds the agent where this process has its
    /// socket. Without a `codex` of its own, the one of the ChatGPT app.
    #[must_use]
    pub fn of_this_agent(exe: String) -> Self {
        let search = Search::from_env();
        let mut apps = vec![PathBuf::from("/Applications")];
        apps.extend(search.home.as_ref().map(|home| home.join("Applications")));
        Self {
            apps,
            ..Self::new(search, exe, crate::ipc::server_runtime_dir())
        }
    }

    fn codex(&self) -> Option<PathBuf> {
        claude_code::find_program(&self.search, "codex")
            .map(|found| found.path)
            .or_else(|| {
                self.apps
                    .iter()
                    .map(|dir| dir.join(CHATGPT_APP_CODEX))
                    .find(|path| claude_code::is_program(path))
            })
    }

    fn runtime_dir(&self) -> Option<String> {
        self.runtime_dir
            .as_ref()
            .map(|dir| dir.to_string_lossy().into_owned())
    }

    /// Whether the answer of `codex mcp get --json` is the server a connect adds: besides the
    /// program, its arguments and its environment, none of the settings `codex mcp add` leaves out.
    fn is_this(&self, answer: &str) -> bool {
        let Ok(server) = serde_json::from_str::<Value>(answer) else {
            return false;
        };
        let env = self.env();
        let transport = &server["transport"];
        server["enabled"] == true
            && transport["type"] == "stdio"
            && transport["command"] == self.exe.as_str()
            && transport["args"] == json!(["mcp"])
            && transport["env"] == env
            && transport["env_vars"].as_array().is_none_or(Vec::is_empty)
            && transport["cwd"].is_null()
            && UNSET_BY_ADD.iter().all(|key| server[*key].is_null())
    }

    /// The `env` of the server a connect adds, as `codex mcp get --json` shows it.
    fn env(&self) -> Value {
        self.runtime_dir()
            .map_or(Value::Null, |dir| json!({ RUNTIME_VAR: dir }))
    }

    /// The arguments of `codex mcp add` that make this binary the `construct` server.
    fn add_args(&self) -> Vec<String> {
        let mut args = vec!["mcp".to_owned(), "add".to_owned(), SERVER_NAME.to_owned()];
        if let Some(dir) = self.runtime_dir() {
            args.extend(["--env".to_owned(), format!("{RUNTIME_VAR}={dir}")]);
        }
        args.extend(["--".to_owned(), self.exe.clone(), "mcp".to_owned()]);
        args
    }

    fn state_with(&self, codex: &Path) -> Result<State, &'static str> {
        let done = claude_code::run(
            &self.search,
            codex,
            &["mcp", "get", SERVER_NAME, "--json"],
            CALL_LIMIT,
        )
        .ok_or("Codex did not answer in time")?;
        Ok(if done.success && self.is_this(&done.out) {
            State::Connected
        } else {
            State::NotConnected
        })
    }

    /// The answer to `codex-memory-get`.
    #[must_use]
    pub fn get(&self) -> String {
        reply(match self.codex() {
            None => Ok(State::NotInstalled),
            Some(codex) => self.state_with(&codex),
        })
    }

    /// The answer to `codex-memory-connect`.
    #[must_use]
    pub fn connect(&self) -> String {
        let outcome = self.connected();
        eprintln!("codex memory: connect: {}", outcome_name(outcome));
        reply(outcome)
    }

    fn connected(&self) -> Result<State, &'static str> {
        let Some(codex) = self.codex() else {
            return Ok(State::NotInstalled);
        };
        if self.state_with(&codex)? == State::Connected {
            return Ok(State::Connected);
        }
        // `codex mcp add` replaces a server of the same name.
        let args = self.add_args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let added = claude_code::run(&self.search, &codex, &args, CALL_LIMIT);
        if !added.is_some_and(|done| done.success) {
            return Err("Codex did not add Construct");
        }
        self.state_with(&codex)
    }

    /// Connects again when Codex's `construct` server still starts the agent of the app under
    /// its old name. A server that differs from what a connect writes in more than the program
    /// and the runtime directory is left alone: `codex mcp add` would drop what the person set.
    pub fn repoint(&self) {
        if !is_agent_of_app(&self.exe) {
            return;
        }
        let Some(codex) = self.codex() else {
            return;
        };
        let Some(done) = claude_code::run(
            &self.search,
            &codex,
            &["mcp", "get", SERVER_NAME, "--json"],
            CALL_LIMIT,
        ) else {
            return;
        };
        let Ok(mut server) = serde_json::from_str::<Value>(&done.out) else {
            return;
        };
        let transport = &server["transport"];
        let old = transport["command"]
            .as_str()
            .is_some_and(|command| left_by_the_rename(command, &self.exe));
        let only_the_runtime_dir = match &transport["env"] {
            Value::Null => true,
            Value::Object(env) => env.keys().all(|key| key == RUNTIME_VAR),
            _ => false,
        };
        if !(done.success && old && only_the_runtime_dir) {
            return;
        }
        // With the program and the runtime directory of this agent, is it what a connect writes?
        server["transport"]["command"] = json!(self.exe);
        server["transport"]["env"] = self.env();
        if self.is_this(&server.to_string()) {
            let _ = self.connect();
        }
    }

    /// The answer to `codex-memory-disconnect`.
    #[must_use]
    pub fn disconnect(&self) -> String {
        let outcome = self.disconnected();
        eprintln!("codex memory: disconnect: {}", outcome_name(outcome));
        reply(outcome)
    }

    fn disconnected(&self) -> Result<State, &'static str> {
        let Some(codex) = self.codex() else {
            return Ok(State::NotInstalled);
        };
        let _ = claude_code::run(
            &self.search,
            &codex,
            &["mcp", "remove", SERVER_NAME],
            CALL_LIMIT,
        );
        match self.state_with(&codex)? {
            State::Connected => Err("Codex did not take Construct out"),
            state => Ok(state),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::claude_code::tests::{fake_program, on_path, scratch};
    use crate::claude_mcp::tests::{error, state};
    use std::fs;

    /// The agent's path in the app bundle has a space, as the real one has.
    const AGENT: &str = "/My Apps/Construct.app/agent";
    const RUNTIME: &str = "/var/folders/xy/abc/T/";

    /// What `codex mcp get construct --json` printed for a server added by `connect` (Codex 0.172).
    const GET_ANSWER: &str = r#"{
  "name": "construct",
  "enabled": true,
  "disabled_reason": null,
  "transport": {
    "type": "stdio",
    "command": "/My Apps/Construct.app/agent",
    "args": [
      "mcp"
    ],
    "env": {
      "TMPDIR": "/var/folders/xy/abc/T/"
    },
    "env_vars": [],
    "cwd": null
  },
  "enabled_tools": null,
  "disabled_tools": null,
  "startup_timeout_sec": null,
  "tool_timeout_sec": null
}"#;

    /// A `codex` in `dir` that keeps its one server in the file `server` next to it, as `codex mcp`
    /// keeps them in its own: `add` replaces it, `remove` deletes it (or fails while a file `stuck`
    /// is there), `get --json` prints it, or fails when there is none. Every call is written to
    /// `calls`.
    fn fake_codex(dir: &Path) -> Search {
        let (calls, server, stuck) = (dir.join("calls"), dir.join("server"), dir.join("stuck"));
        fake_program(
            dir,
            "codex",
            &format!(
                "echo \"$@\" >> '{calls}'\n\
                 case \"$2\" in\n\
                 add) shift 3; env=null\n\
                      if [ \"$1\" = --env ]; then env=\"{{\\\"${{2%%=*}}\\\": \\\"${{2#*=}}\\\"}}\"; shift 2; fi\n\
                      shift\n\
                      printf '{{\"enabled\": true, \"transport\": {{\"type\": \"stdio\", \"command\": \"%s\", \"args\": [\"%s\"], \"env\": %s}}}}\\n' \"$1\" \"$2\" \"$env\" > '{server}' ;;\n\
                 remove) [ -e '{stuck}' ] && exit 1; rm -f '{server}' ;;\n\
                 get) [ -e '{server}' ] || {{ echo \"Error: No MCP server named 'construct' found.\" >&2; exit 1; }}\n\
                      cat '{server}' ;;\n\
                 esac",
                calls = calls.display(),
                server = server.display(),
                stuck = stuck.display(),
            ),
        );
        on_path(dir)
    }

    #[test]
    fn only_a_server_as_a_connect_wrote_it_for_the_old_app_is_repointed() {
        let dir = scratch("codex-renamed");
        let search = fake_codex(&dir);
        let old = "/nonexistent/Construct Browser.app/Contents/Resources/construct-agent";
        let new = "/Apps/Construct.app/Contents/Resources/construct-agent";
        let after = CodexMemory::new(search, new.into(), Some(RUNTIME.into()));
        let written = |change: fn(&mut Value)| {
            let mut server: Value = serde_json::from_str(GET_ANSWER).unwrap();
            server["transport"]["command"] = json!(old);
            server["transport"]["env"] = json!({ RUNTIME_VAR: "/gone/memory/tmp" });
            change(&mut server);
            fs::write(dir.join("server"), server.to_string()).unwrap();
            after.repoint();
            fs::read_to_string(dir.join("server")).unwrap()
        };
        let changes: [fn(&mut Value); 6] = [
            |server| server["enabled"] = json!(false),
            |server| server["transport"]["args"] = json!(["mcp", "--verbose"]),
            |server| server["transport"]["env"]["A"] = json!("b"),
            |server| server["transport"]["env_vars"] = json!(["HOME"]),
            |server| server["transport"]["cwd"] = json!("/nonexistent"),
            |server| server["tool_timeout_sec"] = json!(30),
        ];
        for change in changes {
            assert!(written(change).contains(old));
        }
        assert!(written(|_| {}).contains(new));
        assert_eq!(state(&after.get()), "connected");
        let _ = fs::remove_dir_all(dir);
    }

    fn codex_in(dir: &Path) -> CodexMemory {
        CodexMemory::new(fake_codex(dir), AGENT.into(), Some(RUNTIME.into()))
    }

    #[test]
    fn the_answer_of_get_is_this_server_only_when_it_is_exactly_what_a_connect_adds() {
        let codex = CodexMemory::new(
            on_path(Path::new("/nonexistent")),
            AGENT.into(),
            Some(RUNTIME.into()),
        );
        // The answer of a Mac; elsewhere the runtime directory has another variable.
        let real = GET_ANSWER.replace("TMPDIR", RUNTIME_VAR);
        assert!(codex.is_this(&real));
        let mut answer: Value = serde_json::from_str(&real).unwrap();
        for (pointer, value) in [
            ("/enabled", json!(false)),
            ("/transport/command", json!("/Old/Construct.app/agent")),
            ("/transport/args", json!(["run"])),
            (
                "/transport/env",
                json!({ RUNTIME_VAR: "/var/folders/old/T/" }),
            ),
            ("/transport/env", Value::Null),
            ("/transport/type", json!("streamable_http")),
            ("/transport/env_vars", json!(["HOME"])),
            ("/transport/cwd", json!("/nonexistent")),
            ("/enabled_tools", json!([])),
            ("/disabled_tools", json!(["render_dashboard"])),
            ("/startup_timeout_sec", json!(0.001)),
            ("/tool_timeout_sec", json!(0.001)),
        ] {
            let before = answer.pointer(pointer).unwrap().clone();
            *answer.pointer_mut(pointer).unwrap() = value;
            assert!(!codex.is_this(&answer.to_string()), "{pointer}");
            *answer.pointer_mut(pointer).unwrap() = before;
        }
        assert!(!codex.is_this("Error: No MCP server named 'construct' found."));
    }

    #[test]
    fn connect_adds_this_binary_with_the_runtime_directory_and_disconnect_takes_it_out() {
        let dir = scratch("codex-connect");
        let codex = codex_in(&dir);
        assert_eq!(state(&codex.get()), "not_connected");
        assert_eq!(state(&codex.connect()), "connected");
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        assert!(
            calls.contains(&format!(
                "mcp add construct --env {RUNTIME_VAR}={RUNTIME} -- {AGENT} mcp"
            )),
            "{calls}"
        );
        assert_eq!(state(&codex.get()), "connected");
        assert_eq!(state(&codex.disconnect()), "not_connected");
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        assert!(calls.contains("mcp remove construct"), "{calls}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_construct_server_that_would_not_find_this_agent_is_not_connected_and_a_connect_mends_it() {
        for (exe, runtime_dir) in [
            ("/Old/Construct.app/agent", Some(RUNTIME)),
            (AGENT, Some("/var/folders/old/T/")),
            (AGENT, None),
        ] {
            let dir = scratch("codex-replace");
            let search = fake_codex(&dir);
            let other =
                CodexMemory::new(search.clone(), exe.into(), runtime_dir.map(PathBuf::from));
            assert_eq!(state(&other.connect()), "connected");
            let codex = CodexMemory::new(search, AGENT.into(), Some(RUNTIME.into()));
            assert_eq!(
                state(&codex.get()),
                "not_connected",
                "{exe} {runtime_dir:?}"
            );
            assert_eq!(
                state(&codex.connect()),
                "connected",
                "{exe} {runtime_dir:?}"
            );
            assert_eq!(
                state(&other.get()),
                "not_connected",
                "{exe} {runtime_dir:?}"
            );
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_connect_that_codex_refuses_is_an_error() {
        let dir = scratch("codex-refused");
        fake_program(&dir, "codex", "exit 1");
        let codex = CodexMemory::new(on_path(&dir), AGENT.into(), Some(RUNTIME.into()));
        assert_eq!(error(&codex.connect()), "Codex did not add Construct");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_disconnect_that_codex_refuses_is_an_error_not_a_state() {
        let dir = scratch("codex-stuck");
        let codex = codex_in(&dir);
        assert_eq!(state(&codex.connect()), "connected");
        fs::write(dir.join("stuck"), "").unwrap();
        assert_eq!(
            error(&codex.disconnect()),
            "Codex did not take Construct out"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_codex_of_the_chatgpt_app_is_used_when_there_is_no_other() {
        let dir = scratch("codex-chatgpt-app");
        let (apps, path) = (dir.join("Applications"), dir.join("bin"));
        let bundled = apps.join(CHATGPT_APP_CODEX);
        let bundled_dir = bundled.parent().unwrap();
        fs::create_dir_all(bundled_dir).unwrap();
        fs::create_dir_all(&path).unwrap();
        let _ = fake_codex(bundled_dir);
        let codex = CodexMemory {
            apps: vec![dir.join("Elsewhere"), apps],
            ..CodexMemory::new(on_path(&path), AGENT.into(), Some(RUNTIME.into()))
        };
        assert_eq!(state(&codex.connect()), "connected");
        assert!(bundled_dir.join("calls").exists());

        let _ = fake_codex(&path);
        assert_eq!(state(&codex.get()), "not_connected");
        assert!(path.join("calls").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn without_codex_there_is_nothing_to_connect() {
        let dir = scratch("codex-none");
        let codex = CodexMemory::new(on_path(&dir), AGENT.into(), Some(RUNTIME.into()));
        assert_eq!(state(&codex.get()), "not_installed");
        assert_eq!(state(&codex.connect()), "not_installed");
        assert_eq!(state(&codex.disconnect()), "not_installed");
        let _ = fs::remove_dir_all(dir);
    }
}
