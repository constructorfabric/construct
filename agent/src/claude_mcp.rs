//! Construct's memory in the person's own Claude Code: `claude-memory-get` says whether this agent
//! is one of Claude Code's MCP servers, `claude-memory-connect` makes it one for every folder (the
//! user scope) and `claude-memory-disconnect` takes it out. Each answers
//! `{"state": "connected" | "not_connected" | "not_installed"}`, or `{"error": ...}`.
//!
//! The changes are made by Claude Code's own commands (`claude mcp add`, `remove`, `get`), so
//! Claude Code's files are never written here. The server is `construct-agent mcp` of this binary
//! (see `mcp`); one named `construct` that starts another program is not this one, and a connect
//! replaces it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use crate::claude_code::{self, Search};
use crate::mcp::SERVER_NAME;

/// The limit for one call of `claude mcp`: `get` starts the server to see that it answers.
const CALL_LIMIT: Duration = Duration::from_secs(15);

/// Where the agent is in the person's Claude Code, Claude app or Codex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connected,
    NotConnected,
    NotInstalled,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::NotConnected => "not_connected",
            Self::NotInstalled => "not_installed",
        }
    }
}

/// The answer line of a command: the state, or the reason it could not be had.
#[must_use]
pub fn reply(state: Result<State, &str>) -> String {
    match state {
        Ok(state) => json!({ "state": state.name() }).to_string(),
        Err(reason) => json!({ "error": reason }).to_string(),
    }
}

/// What a log line says of an outcome: the state or the reason, nothing of the person.
#[must_use]
pub fn outcome_name(outcome: Result<State, &str>) -> &str {
    match outcome {
        Ok(state) => state.name(),
        Err(reason) => reason,
    }
}

/// Whether the answer of `claude mcp get` is of a server that starts `exe`: its `Command:` line
/// names that program.
#[must_use]
pub fn starts(answer: &str, exe: &str) -> bool {
    answer
        .lines()
        .any(|line| line.trim().strip_prefix("Command:").map(str::trim) == Some(exe))
}

/// Where the agent is in the app, and where it was while the app was `Construct Browser.app`.
const AGENT_OF_APP: &str = "/Construct.app/Contents/Resources/construct-agent";
const AGENT_BEFORE_RENAME: &str = "/Construct Browser.app/Contents/Resources/construct-agent";

/// Whether `exe` is the agent of an installed app, one that may take over from the old name.
pub(crate) fn is_agent_of_app(exe: &str) -> bool {
    exe.ends_with(AGENT_OF_APP)
}

/// Whether a server's `command` is the agent of the app under its old name, which is gone, and
/// `exe` the agent that took its place. A program that is still there is left as it is.
pub(crate) fn left_by_the_rename(command: &str, exe: &str) -> bool {
    is_agent_of_app(exe) && command.ends_with(AGENT_BEFORE_RENAME) && !Path::new(command).exists()
}

/// The arguments of `claude mcp add` that make `exe` the `construct` server of every folder.
#[must_use]
pub fn add_args(exe: &str) -> Vec<&str> {
    vec![
        "mcp",
        "add",
        "--transport",
        "stdio",
        "--scope",
        "user",
        SERVER_NAME,
        "--",
        exe,
        "mcp",
    ]
}

/// The arguments of `claude mcp remove` for the `construct` server of every folder.
#[must_use]
pub fn remove_args() -> Vec<&'static str> {
    vec!["mcp", "remove", SERVER_NAME, "--scope", "user"]
}

/// The commands, run with the person's `claude`.
#[derive(Clone, Debug)]
pub struct ClaudeMemory {
    search: Search,
    exe: String,
}

impl ClaudeMemory {
    /// `exe` is the path of the agent binary Claude Code is to start.
    #[must_use]
    pub fn new(search: Search, exe: String) -> Self {
        Self { search, exe }
    }

    fn claude(&self) -> Option<PathBuf> {
        claude_code::find(&self.search).map(|found| found.path)
    }

    fn state_with(&self, claude: &Path) -> Result<State, &'static str> {
        let done = claude_code::run(
            &self.search,
            claude,
            &["mcp", "get", SERVER_NAME],
            CALL_LIMIT,
        )
        .ok_or("Claude Code did not answer in time")?;
        Ok(if done.success && starts(&done.out, &self.exe) {
            State::Connected
        } else {
            State::NotConnected
        })
    }

    /// The answer to `claude-memory-get`.
    #[must_use]
    pub fn get(&self) -> String {
        reply(match self.claude() {
            None => Ok(State::NotInstalled),
            Some(claude) => self.state_with(&claude),
        })
    }

    /// The answer to `claude-memory-connect`: a `construct` server of every folder that starts
    /// another program is taken out first.
    #[must_use]
    pub fn connect(&self) -> String {
        let outcome = self.connected();
        eprintln!("claude code memory: connect: {}", outcome_name(outcome));
        reply(outcome)
    }

    fn connected(&self) -> Result<State, &'static str> {
        let Some(claude) = self.claude() else {
            return Ok(State::NotInstalled);
        };
        if self.state_with(&claude)? == State::Connected {
            return Ok(State::Connected);
        }
        // Absent is fine: a remove of nothing fails, and the add below says what counts.
        let _ = claude_code::run(&self.search, &claude, &remove_args(), CALL_LIMIT);
        let added = claude_code::run(&self.search, &claude, &add_args(&self.exe), CALL_LIMIT);
        if !added.is_some_and(|done| done.success) {
            return Err("Claude Code did not add Construct");
        }
        self.state_with(&claude)
    }

    /// Connects again when the `construct` server of every folder still starts the agent of the
    /// app under its old name. One with arguments, variables or a timeout of the person's own is
    /// left alone: the connect would drop them.
    pub fn repoint(&self) {
        if !is_agent_of_app(&self.exe) {
            return;
        }
        let Some(claude) = self.claude() else {
            return;
        };
        let Some(done) = claude_code::run(
            &self.search,
            &claude,
            &["mcp", "get", SERVER_NAME],
            CALL_LIMIT,
        ) else {
            return;
        };
        let lines: Vec<&str> = done.out.lines().map(str::trim).collect();
        let of_every_folder = lines
            .iter()
            .any(|line| line.starts_with("Scope: User config"));
        let command = lines.iter().find_map(|line| line.strip_prefix("Command:"));
        let own_arguments = !lines.contains(&"Args: mcp");
        // `get` lists the variables under `Environment:`, up to an empty line.
        let own_variables = lines
            .iter()
            .position(|line| *line == "Environment:")
            .and_then(|at| lines.get(at + 1))
            .is_some_and(|line| !line.is_empty());
        let own_timeout = lines.iter().any(|line| line.starts_with("Timeout:"));
        if done.success
            && of_every_folder
            && !own_arguments
            && !own_variables
            && !own_timeout
            && command.is_some_and(|c| left_by_the_rename(c.trim(), &self.exe))
        {
            let _ = self.connect();
        }
    }

    /// The answer to `claude-memory-disconnect`.
    #[must_use]
    pub fn disconnect(&self) -> String {
        let outcome = self.disconnected();
        eprintln!("claude code memory: disconnect: {}", outcome_name(outcome));
        reply(outcome)
    }

    fn disconnected(&self) -> Result<State, &'static str> {
        let Some(claude) = self.claude() else {
            return Ok(State::NotInstalled);
        };
        let _ = claude_code::run(&self.search, &claude, &remove_args(), CALL_LIMIT);
        match self.state_with(&claude)? {
            State::Connected => Err("Claude Code did not take Construct out"),
            state => Ok(state),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;
    use crate::claude_code::tests::{fake, on_path, scratch};
    use std::fs;

    /// What `claude mcp get construct` printed for a server added by `connect` (Claude Code 2.x).
    const GET_ANSWER: &str = "construct:\n  Scope: User config (available in all your projects)\n  \
Status: ✔ Connected\n  Type: stdio\n  Command: /My Apps/Construct.app/agent\n  Args: mcp\n  Environment:\n\n\
To remove this server, run: claude mcp remove construct -s user\n";

    /// The agent's path in the app bundle has a space, as the real one has.
    const AGENT: &str = "/My Apps/Construct.app/agent";

    /// A `claude` in `dir` that keeps its one server in a file next to it, as `claude mcp` keeps
    /// them in its own: `add` writes the program after `--` and its arguments, `remove` empties
    /// it (or fails while a file `stuck` is there), `get` prints it as Claude Code does, or fails.
    /// Every call is written to `calls`.
    fn fake_claude(dir: &Path) -> Search {
        let (calls, server, stuck) = (dir.join("calls"), dir.join("server"), dir.join("stuck"));
        fake(
            dir,
            &format!(
                "echo \"$@\" >> '{calls}'\n\
                 case \"$2\" in\n\
                 add) while [ \"$1\" != \"--\" ]; do shift; done; shift\n\
                      printf '%s\\n' \"$1\" > '{server}'; shift; printf '%s\\n' \"$*\" >> '{server}' ;;\n\
                 remove) [ -e '{stuck}' ] && exit 1; [ -s '{server}' ] || exit 1; : > '{server}' ;;\n\
                 get) [ -s '{server}' ] || {{ echo 'No MCP server named \"construct\".' >&2; exit 1; }}\n\
                      {{ IFS= read -r program; IFS= read -r args; }} < '{server}'\n\
                      echo 'construct:'; echo \"  Command: $program\"; echo \"  Args: $args\" ;;\n\
                 esac",
                calls = calls.display(),
                server = server.display(),
                stuck = stuck.display(),
            ),
        );
        on_path(dir)
    }

    #[test]
    fn the_answer_of_get_is_of_this_binary_only_when_its_command_is_this_binary() {
        assert!(starts(GET_ANSWER, AGENT));
        assert!(!starts(GET_ANSWER, "/Apps/Construct"));
        assert!(!starts(GET_ANSWER, "/My Apps/Construct.app/agent-old"));
        assert!(!starts("No MCP server named \"construct\".", AGENT));
    }

    #[test]
    fn a_server_of_the_old_app_is_repointed_only_when_that_program_is_gone() {
        let dir = scratch("mcp-renamed");
        let search = fake_claude(&dir);
        // `get` of the real one names the scope, which the stub leaves out.
        let claude = dir.join("claude");
        let script = fs::read_to_string(&claude).unwrap();
        fs::write(
            &claude,
            script.replace(
                "echo 'construct:'; ",
                "echo 'construct:'; echo '  Scope: User config'; ",
            ),
        )
        .unwrap();
        let old = dir.join("Construct Browser.app/Contents/Resources/construct-agent");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "").unwrap();
        let new = dir.join("Construct.app/Contents/Resources/construct-agent");
        let before = ClaudeMemory::new(search.clone(), old.to_str().unwrap().into());
        let after = ClaudeMemory::new(search.clone(), new.to_str().unwrap().into());
        assert_eq!(state(&before.connect()), "connected");

        after.repoint();
        assert_eq!(state(&before.get()), "connected");
        fs::remove_file(&old).unwrap();
        // An agent that is not in the app, such as a developer's build, takes nothing over.
        let other = ClaudeMemory::new(search, AGENT.into());
        other.repoint();
        assert_eq!(state(&before.get()), "connected");
        // Arguments, variables or a timeout of the person's own would be lost, so the server stays.
        let server = dir.join("server");
        let as_connected = fs::read_to_string(&server).unwrap();
        fs::write(&server, format!("{}\nmcp --verbose\n", old.display())).unwrap();
        after.repoint();
        assert_eq!(state(&before.get()), "connected");
        let script = fs::read_to_string(&claude).unwrap();
        fs::write(
            &claude,
            script.replace(
                "echo \"  Args: $args\"",
                "echo \"  Args: $args\"; echo '  Environment:'; echo '    A=b'",
            ),
        )
        .unwrap();
        fs::write(&server, &as_connected).unwrap();
        after.repoint();
        assert_eq!(state(&before.get()), "connected");
        // As `get` prints an entry with a `timeout`.
        fs::write(
            &claude,
            script.replace(
                "echo \"  Args: $args\"",
                "echo \"  Args: $args\"; echo '  Timeout: 60000ms'",
            ),
        )
        .unwrap();
        after.repoint();
        assert_eq!(state(&before.get()), "connected");
        fs::write(&claude, script).unwrap();
        after.repoint();
        assert_eq!(state(&after.get()), "connected");
        let _ = fs::remove_dir_all(dir);
    }

    /// The state a command answered.
    pub(crate) fn state(reply: &str) -> String {
        serde_json::from_str::<serde_json::Value>(reply).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The reason a command answered instead of a state.
    pub(crate) fn error(reply: &str) -> String {
        serde_json::from_str::<serde_json::Value>(reply).unwrap()["error"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn connect_adds_this_binary_for_every_folder_and_disconnect_takes_it_out() {
        let dir = scratch("mcp-connect");
        let memory = ClaudeMemory::new(fake_claude(&dir), AGENT.into());
        assert_eq!(state(&memory.get()), "not_connected");
        assert_eq!(state(&memory.connect()), "connected");
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        assert!(
            calls.contains(&format!(
                "mcp add --transport stdio --scope user construct -- {AGENT} mcp"
            )),
            "{calls}"
        );
        assert_eq!(state(&memory.get()), "connected");
        assert_eq!(state(&memory.disconnect()), "not_connected");
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        assert!(
            calls.contains("mcp remove construct --scope user"),
            "{calls}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_construct_server_of_another_binary_is_not_this_one_and_a_connect_replaces_it() {
        let dir = scratch("mcp-replace");
        let search = fake_claude(&dir);
        let old = ClaudeMemory::new(search.clone(), "/Old/Construct.app/agent".into());
        assert_eq!(state(&old.connect()), "connected");
        let new = ClaudeMemory::new(search, AGENT.into());
        assert_eq!(state(&new.get()), "not_connected");
        assert_eq!(state(&new.connect()), "connected");
        assert_eq!(state(&old.get()), "not_connected");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_connect_that_claude_code_refuses_is_an_error() {
        let dir = scratch("mcp-refused");
        fake(&dir, "exit 1");
        let memory = ClaudeMemory::new(on_path(&dir), AGENT.into());
        assert_eq!(
            error(&memory.connect()),
            "Claude Code did not add Construct"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_disconnect_that_claude_code_refuses_is_an_error_not_a_state() {
        let dir = scratch("mcp-stuck");
        let memory = ClaudeMemory::new(fake_claude(&dir), AGENT.into());
        assert_eq!(state(&memory.connect()), "connected");
        fs::write(dir.join("stuck"), "").unwrap();
        assert_eq!(
            error(&memory.disconnect()),
            "Claude Code did not take Construct out"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn without_claude_code_there_is_nothing_to_connect() {
        let dir = scratch("mcp-none");
        let memory = ClaudeMemory::new(on_path(&dir), AGENT.into());
        assert_eq!(state(&memory.get()), "not_installed");
        assert_eq!(state(&memory.connect()), "not_installed");
        let _ = fs::remove_dir_all(dir);
    }
}
