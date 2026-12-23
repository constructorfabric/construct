//! Construct's memory in the person's Claude desktop app: `claude-app-memory-get` says whether this
//! agent is the app's `construct` MCP server, `claude-app-memory-connect` makes it that and
//! `claude-app-memory-disconnect` takes it out. Each answers as the `claude-memory-*` commands do
//! (see `claude_mcp`); `not_installed` means the app has never run for this person.
//!
//! The server is the entry `construct` of `mcpServers` in the app's `claude_desktop_config.json`.
//! The app reads that file when it starts, so a change takes effect the next time it is opened. The
//! file belongs to the app: every other key keeps its value, the file a symbolic link names is the
//! one written, and a file that is not a JSON object is left alone. An entry `construct` that is
//! not exactly the one a connect writes (another program, other arguments, another runtime
//! directory) is not this one, and a connect replaces it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::claude_mcp::{State, left_by_the_rename, outcome_name, reply};
use crate::host::write_private;
use crate::mcp::SERVER_NAME;

const CONFIG_FILE: &str = "claude_desktop_config.json";
const SERVERS: &str = "mcpServers";

/// The commands, run on the app's own settings file.
#[derive(Clone, Debug)]
pub struct ClaudeAppMemory {
    dir: PathBuf,
    exe: String,
    /// Where the server finds the agent's socket: the app starts its servers with none of this
    /// process's environment.
    runtime_dir: Option<PathBuf>,
}

impl ClaudeAppMemory {
    /// `dir` is the app's folder of this person, `exe` the path of the agent binary the app is to
    /// start, and `runtime_dir` the runtime directory of this agent's socket.
    #[must_use]
    pub fn new(dir: PathBuf, exe: String, runtime_dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            exe,
            runtime_dir,
        }
    }

    /// The app of the person whose home is `home`, starting `exe` so that it finds the agent
    /// where this process has its socket.
    #[must_use]
    pub fn of_this_agent(home: &Path, exe: String) -> Self {
        Self::new(
            connectors::claude_app_dir(home),
            exe,
            crate::ipc::server_runtime_dir(),
        )
    }

    /// The settings file, or the file it links to.
    fn file(&self) -> PathBuf {
        let file = self.dir.join(CONFIG_FILE);
        fs::canonicalize(&file).unwrap_or(file)
    }

    fn entry(&self) -> Value {
        let mut server = json!({ "command": self.exe, "args": ["mcp"] });
        if let Some(dir) = &self.runtime_dir {
            server["env"] = json!({ crate::ipc::RUNTIME_VAR: dir.to_string_lossy() });
        }
        server
    }

    fn is_this(&self, server: &Value) -> bool {
        *server == self.entry()
    }

    /// The file, or nothing when the app has not written it yet.
    fn read(&self) -> Result<Map<String, Value>, &'static str> {
        match fs::read(self.file()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
            Err(_) => Err("the Claude app's settings could not be read"),
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(Value::Object(config)) => Ok(config),
                _ => Err("the Claude app's settings are not a JSON object"),
            },
        }
    }

    fn write(&self, config: &Map<String, Value>) -> Result<(), &'static str> {
        let mut text = serde_json::to_string_pretty(config)
            .map_err(|_| "the Claude app's settings could not be written")?;
        text.push('\n');
        write_private(&self.file(), text.as_bytes())
            .map_err(|_| "the Claude app's settings could not be written")
    }

    fn state_of(&self, config: &Map<String, Value>) -> State {
        match config
            .get(SERVERS)
            .and_then(|servers| servers.get(SERVER_NAME))
        {
            Some(server) if self.is_this(server) => State::Connected,
            _ => State::NotConnected,
        }
    }

    fn installed(&self) -> bool {
        self.dir.is_dir()
    }

    fn state(&self) -> Result<State, &'static str> {
        if !self.installed() {
            return Ok(State::NotInstalled);
        }
        Ok(self.state_of(&self.read()?))
    }

    /// The answer to `claude-app-memory-get`.
    #[must_use]
    pub fn get(&self) -> String {
        reply(self.state())
    }

    /// The answer to `claude-app-memory-connect`.
    #[must_use]
    pub fn connect(&self) -> String {
        let outcome = self.connected();
        eprintln!("claude app memory: connect: {}", outcome_name(outcome));
        reply(outcome)
    }

    fn connected(&self) -> Result<State, &'static str> {
        if !self.installed() {
            return Ok(State::NotInstalled);
        }
        let mut config = self.read()?;
        if self.state_of(&config) == State::Connected {
            return Ok(State::Connected);
        }
        let Value::Object(servers) = config
            .entry(SERVERS)
            .or_insert_with(|| Value::Object(Map::new()))
        else {
            return Err("the Claude app's MCP servers are not a JSON object");
        };
        servers.insert(SERVER_NAME.to_owned(), self.entry());
        self.write(&config)?;
        self.state()
    }

    /// Points the `construct` server at this agent when it still starts the one of the app under
    /// its old name. The command changes, and the runtime directory when the entry names one,
    /// as an old entry may name a directory that is gone; the rest is kept.
    pub fn repoint(&self) {
        let Ok(mut config) = self.read() else {
            return;
        };
        let Some(server) = config
            .get_mut(SERVERS)
            .and_then(|servers| servers.get_mut(SERVER_NAME))
        else {
            return;
        };
        if !server["command"]
            .as_str()
            .is_some_and(|old| left_by_the_rename(old, &self.exe))
        {
            return;
        }
        server["command"] = Value::String(self.exe.clone());
        let named = server
            .get_mut("env")
            .and_then(|env| env.get_mut(crate::ipc::RUNTIME_VAR));
        if let (Some(dir), Some(value)) = (&self.runtime_dir, named) {
            *value = json!(dir.to_string_lossy());
        }
        let written = self.write(&config).map(|()| State::Connected);
        eprintln!("claude app memory: repoint: {}", outcome_name(written));
    }

    /// The answer to `claude-app-memory-disconnect`.
    #[must_use]
    pub fn disconnect(&self) -> String {
        let outcome = self.disconnected();
        eprintln!("claude app memory: disconnect: {}", outcome_name(outcome));
        reply(outcome)
    }

    fn disconnected(&self) -> Result<State, &'static str> {
        if !self.installed() {
            return Ok(State::NotInstalled);
        }
        let mut config = self.read()?;
        let removed = match config.get_mut(SERVERS) {
            None => None,
            Some(Value::Object(servers)) => servers.remove(SERVER_NAME),
            Some(_) => return Err("the Claude app's MCP servers are not a JSON object"),
        };
        if removed.is_some() {
            self.write(&config)?;
        }
        self.state()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::claude_code::tests::scratch;
    use crate::claude_mcp::tests::{error, state};
    use std::os::unix::fs::PermissionsExt;

    /// The agent's path in the app bundle has a space, as the real one has.
    const AGENT: &str = "/My Apps/Construct.app/agent";
    const RUNTIME: &str = "/var/folders/xy/abc/T/";

    /// The entry a connect writes.
    fn ours() -> Value {
        json!({ "command": AGENT, "args": ["mcp"], "env": { crate::ipc::RUNTIME_VAR: RUNTIME } })
    }

    #[test]
    fn only_the_command_of_the_old_app_s_server_is_repointed() {
        let new = "/Apps/Construct.app/Contents/Resources/construct-agent";
        let mut config = app_config();
        config[SERVERS][SERVER_NAME] = json!({
            "command": "/nonexistent/Construct Browser.app/Contents/Resources/construct-agent",
            "args": ["mcp"],
            "env": { "A": "b", crate::ipc::RUNTIME_VAR: "/gone/memory/tmp" }
        });
        let (dir, _) = app_with(Some(&config));
        ClaudeAppMemory::new(dir.clone(), new.into(), Some(RUNTIME.into())).repoint();
        config[SERVERS][SERVER_NAME]["command"] = json!(new);
        config[SERVERS][SERVER_NAME]["env"][crate::ipc::RUNTIME_VAR] = json!(RUNTIME);
        assert_eq!(on_disk(&dir), config);
        let _ = fs::remove_dir_all(dir);
    }

    /// What the app keeps in the file besides the servers, and a server of the person's own.
    fn app_config() -> Value {
        json!({
            "preferences": { "sidebarMode": "chat", "quickEntryShortcut": "off" },
            "coworkUserFilesPath": "/Users/someone/Claude",
            "mcpServers": { "files": { "command": "npx", "args": ["files-server"], "env": { "A": "b" } } }
        })
    }

    fn app_with(config: Option<&Value>) -> (PathBuf, ClaudeAppMemory) {
        let dir = scratch("app-memory");
        if let Some(config) = config {
            fs::write(dir.join(CONFIG_FILE), config.to_string()).unwrap();
        }
        let app = ClaudeAppMemory::new(dir.clone(), AGENT.into(), Some(RUNTIME.into()));
        (dir, app)
    }

    fn on_disk(dir: &Path) -> Value {
        serde_json::from_slice(&fs::read(dir.join(CONFIG_FILE)).unwrap()).unwrap()
    }

    #[test]
    fn connect_adds_this_binary_beside_everything_else_and_disconnect_takes_only_it_out() {
        let (dir, app) = app_with(Some(&app_config()));
        assert_eq!(state(&app.get()), "not_connected");
        assert_eq!(state(&app.connect()), "connected");
        let mut expected = app_config();
        expected["mcpServers"]["construct"] = ours();
        assert_eq!(on_disk(&dir), expected);
        let mode = fs::metadata(dir.join(CONFIG_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(state(&app.get()), "connected");

        assert_eq!(state(&app.disconnect()), "not_connected");
        assert_eq!(on_disk(&dir), app_config());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_first_connect_writes_the_file_the_app_has_not_written_yet() {
        let (dir, app) = app_with(None);
        assert_eq!(state(&app.get()), "not_connected");
        assert_eq!(state(&app.connect()), "connected");
        assert_eq!(
            on_disk(&dir),
            json!({ "mcpServers": { "construct": ours() } })
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_construct_server_of_another_binary_is_not_this_one_and_a_connect_replaces_it() {
        let mut config = app_config();
        config["mcpServers"]["construct"] =
            json!({ "command": "/Old/Construct.app/agent", "args": ["mcp"] });
        let (dir, app) = app_with(Some(&config));
        assert_eq!(state(&app.get()), "not_connected");
        assert_eq!(state(&app.connect()), "connected");
        assert_eq!(on_disk(&dir)["mcpServers"]["construct"], ours());
        assert_eq!(
            on_disk(&dir)["mcpServers"]["files"],
            app_config()["mcpServers"]["files"]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn this_binary_that_would_not_find_this_agent_is_not_connected_and_a_connect_mends_it() {
        let var = crate::ipc::RUNTIME_VAR;
        for server in [
            json!({ "command": AGENT, "args": ["run"], "env": { var: RUNTIME } }),
            json!({ "command": AGENT, "args": ["mcp"], "env": { var: "/var/folders/old/T/" } }),
            json!({ "command": AGENT, "args": ["mcp"] }),
        ] {
            let mut config = app_config();
            config["mcpServers"]["construct"] = server.clone();
            let (dir, app) = app_with(Some(&config));
            assert_eq!(state(&app.get()), "not_connected", "{server}");
            assert_eq!(state(&app.connect()), "connected", "{server}");
            assert_eq!(on_disk(&dir)["mcpServers"]["construct"], ours());
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_file_that_is_not_settings_is_left_as_it_was() {
        for (text, reason) in [
            (
                "{\"preferences\": ",
                "the Claude app's settings are not a JSON object",
            ),
            ("[1, 2]", "the Claude app's settings are not a JSON object"),
            (
                "{\"mcpServers\": [\"construct\"]}",
                "the Claude app's MCP servers are not a JSON object",
            ),
        ] {
            let (dir, app) = app_with(None);
            fs::write(dir.join(CONFIG_FILE), text).unwrap();
            assert_eq!(error(&app.connect()), reason, "{text}");
            assert_eq!(fs::read_to_string(dir.join(CONFIG_FILE)).unwrap(), text);
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_disconnect_with_nothing_to_take_out_leaves_the_file_as_it_was() {
        let text = "{\"preferences\":{\"sidebarMode\":\"chat\"}}";
        let (dir, app) = app_with(None);
        fs::write(dir.join(CONFIG_FILE), text).unwrap();
        assert_eq!(state(&app.disconnect()), "not_connected");
        assert_eq!(fs::read_to_string(dir.join(CONFIG_FILE)).unwrap(), text);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn without_the_claude_app_there_is_nothing_to_connect_and_nothing_is_made() {
        let (dir, _) = app_with(None);
        let app = ClaudeAppMemory::new(dir.join("Claude"), AGENT.into(), Some(RUNTIME.into()));
        assert_eq!(state(&app.get()), "not_installed");
        assert_eq!(state(&app.connect()), "not_installed");
        assert_eq!(state(&app.disconnect()), "not_installed");
        assert!(!dir.join("Claude").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_settings_file_that_links_elsewhere_stays_a_link_and_the_file_it_names_is_written() {
        let (dir, app) = app_with(None);
        let real = dir.join("dotfiles-claude.json");
        fs::write(&real, app_config().to_string()).unwrap();
        std::os::unix::fs::symlink(&real, dir.join(CONFIG_FILE)).unwrap();
        assert_eq!(state(&app.connect()), "connected");
        let link = fs::symlink_metadata(dir.join(CONFIG_FILE)).unwrap();
        assert!(link.file_type().is_symlink());
        let written: Value = serde_json::from_slice(&fs::read(&real).unwrap()).unwrap();
        assert_eq!(written["mcpServers"]["construct"], ours());
        assert_eq!(state(&app.disconnect()), "not_connected");
        assert!(
            fs::symlink_metadata(dir.join(CONFIG_FILE))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let _ = fs::remove_dir_all(dir);
    }
}
