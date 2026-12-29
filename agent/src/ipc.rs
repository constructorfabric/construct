//! App <-> agent channel: one request per connection over a Unix socket in the
//! user's runtime directory. The directory and the socket are user-only (`DIR_MODE`,
//! `SOCKET_MODE`), so only the user can connect. The agent opens no TCP port.
//!
//! Protocol: the client sends one line, the agent answers one JSON line. Commands:
//! `status` (the reply has `service`: `registered` or `not_registered`, whether the login
//! service of the agent is registered, and no `service` when that cannot be told; `database`
//! and `construct` are each `{"state": ..., "reason": ...}`, see [`status_response`]),
//! `settings-get`, `settings-set <JSON object>` (the fields to change; see `settings`), and
//! `settings-test [JSON object]` (the checks on the model; see `model_test`). With the
//! `claude-code` harness chosen (the `chat.harness` setting) it
//! answers one line for Claude Code instead, without tokens (see `claude_code`): `result` is
//! `works`, `not installed`, `not signed in` or `does not start`. `status` has a `chat` object
//! with the `harness` and a `label` such as `Claude Code (Max)`, and a `spend_cap` object: `state`
//! (`off`, `under` or `reached`), `cap_usd_per_hour`, `spent_usd` in the last hour and, while the
//! cap is reached, `frees_at` (see `spend`). With the suggester on, `status`
//! has a `suggestions` object: what the last passes did, as counts and times (see
//! `suggest::Suggester::status`).
//! `backfill [JSON object]` sends the prompts of the past to Construct (see `manage`).
//! `memory-erase` switches all collection off, has Construct erase everything about the person and
//! erases the agent's own copies: the collected sessions, the chats and the activity time (see
//! `erase`).
//! `memory-match <JSON object>` asks which entry of the profile each name of the Time tracker that
//! Memory could not match by itself stands for (see `memory_match`): it answers at once, with the
//! matches kept or `working` while the model is asked.
//! `memory-search <JSON object>` and `memory-entry <JSON object>` read the person's memory for the
//! tools outside the app (see `memory_tools`); `claude-memory-get`, `claude-memory-connect` and
//! `claude-memory-disconnect` add this agent to the person's Claude Code as the server of those
//! reads, or take it out (see `claude_mcp`); the `claude-app-memory-*` commands do the same for the
//! Claude desktop app (see `claude_app_mcp`), and the `codex-memory-*` commands for Codex (see
//! `codex_mcp`).
//! `recommendations <JSON object>` (`{"days": [...]}`, the last 30 days, as `dashboard-numbers`
//! takes them) answers up to three recommendations to save time, at least one of them to build a
//! skill or an agent when recurring work allows it, or an empty list (see `recommendation_cards`):
//! `state` is `working` while the model is asked.
//! `dashboard-get` answers the current dashboard document and, when the file does not pass its
//! type, the error with its place (see `dashboard_document`). `dashboard-hide <JSON object>`,
//! `dashboard-show <JSON object>` (`{"project": <folder>}`) and `dashboard-rename <JSON object>`
//! (`{"project": <folder>, "name": <name to show>}`) change the document in the file and answer
//! as `dashboard-get` does once the change is read back; an error is a plain text.
//! `dashboard-forget-activity <JSON object>` (`{"activity": <name>}`) takes an activity off the
//! tasks the Time tracker counts it for, which then count as not classified, and answers
//! `{"ok": true, "sessions": <how many>}` (see `activity::forgotten`).
//! `dashboard-numbers <JSON object>` answers the numbers of a widget, or of a period, for the days
//! the request lists (see `dashboard_numbers`); the answer is longer than a status.
//! `dashboard-render <JSON object>` runs the chat's `render_dashboard` with those arguments and
//! answers as `chat-tool-call` does, with no token: it only reads, and it is how the person's own
//! MCP server has the tool (see `mcp_app`).
//! `chat-tools <JSON object>` (`{"token": <token>}`) answers `{"tools": [{"name", "description",
//! "inputSchema"}, ...]}`: the tools of the chat that this agent runs (the Time tracker's
//! `render_dashboard`, the tools for the other apps open on a Mac), as the chat on the model API has
//! them. `chat-tool-call <JSON object>` (`{"token": <token>, "name": <tool>, "arguments":
//! <object>}`) runs one of them and answers `{"text": ...}`, the tool's text, or an error that is
//! the tool's own reason. It is how the chat on Claude Code has the tools (see `mcp`): a tool added
//! to the agent's list is in both chats, and the server and this protocol do not change. Both
//! commands are for the app's own server of that chat alone: the socket is open to every program of
//! the person, and these tools act in their other apps, so a command with no token, or the wrong
//! one, is refused (see `ToolAccess`), and so is one while the chat does not run on Claude Code. A
//! `chat-tool-call` line may be as long as a `chat-send` line, for a text to type.
//! `dashboard-sessions <JSON object>`, `dashboard-summary <JSON object>` and `dashboard-state` answer
//! the sessions behind a group, the summary of a day and how far the data is (see
//! `dashboard_details`).
//! `dashboard-setup-start [JSON object]` (`{"days": <period>}`, or nothing) starts the setup of the
//! dashboard as a background job of the agent, `dashboard-setup-status` answers where the run is
//! and how much it has read, sent and used, and `dashboard-setup-cancel` stops it.
//! `dashboard-setup-estimate`, with the same object, answers what such a run would take, and starts
//! nothing (see `dashboard_setup`).
//! `phone-pairing-open` answers the QR payload and the short code of a new pairing,
//! `phone-pairing-status` checks if the offer is usable, and `phone-pairing-close` closes it.
//! `phone-list` answers the paired phones and `phone-unpair` removes one (see `phone::service`).
//! `settings-test` answers with several JSON lines when its request has `"progress": true`.
//! `memory-check` runs the committed memory cases on the connected model and answers with a line
//! for each case and each type of entity, then the verdict and the tokens used (see
//! `memory_check`); one run at a time.
//! The chat commands (see `chat`) answer with several JSON lines: `chat-send <JSON object>`
//! streams an answer, `chat-get` sends one line per record. A request line is at most
//! `MAX_REQUEST` bytes, and a `chat-send` or `chat-tool-call` line at most `chat::MAX_REQUEST`.

use std::io;
use std::path::PathBuf;

/// Socket file name inside the `construct` runtime directory.
pub const SOCKET_NAME: &str = "agent.sock";

/// The JSON line the agent answers to `status`.
///
/// `database` and `construct` are objects: `state` is `starting`, `ready` or `failed`, and
/// `reason`, only when the part is not ready, is a fixed short text of the agent (see
/// `database::reason`), never a path, a secret or the text of an error. The app accepts a
/// part as that object or as the state alone, a plain string.
#[must_use]
// One argument per field of the reply; a struct would only move the list.
#[allow(clippy::too_many_arguments)]
pub fn status_response(
    pid: u32,
    database: &serde_json::Value,
    construct: &serde_json::Value,
    connectors: &serde_json::Value,
    model: &str,
    model_state: &str,
    spend_cap: &serde_json::Value,
    chat: &serde_json::Value,
    service_registered: Option<bool>,
    facts: Option<serde_json::Value>,
    activity: Option<serde_json::Value>,
    screen: Option<serde_json::Value>,
    suggestions: Option<serde_json::Value>,
) -> String {
    let mut reply = serde_json::json!({
        "status": "running",
        "version": env!("CARGO_PKG_VERSION"),
        "pid": pid,
        "database": database,
        "construct": construct,
        "connectors": connectors,
        "model": model,
        "model_state": model_state,
        "spend_cap": spend_cap,
        "chat": chat,
    });
    if let Some(facts) = facts {
        reply["facts"] = facts;
    }
    if let Some(activity) = activity {
        reply["activity"] = activity;
    }
    if let Some(screen) = screen {
        reply["screen"] = screen;
    }
    if let Some(suggestions) = suggestions {
        reply["suggestions"] = suggestions;
    }
    if let Some(registered) = service_registered {
        reply["service"] = if registered {
            "registered"
        } else {
            "not_registered"
        }
        .into();
    }
    reply.to_string()
}

/// Longest request line the agent reads, in bytes, for every command but `chat-send`. A longer
/// one is refused.
pub const MAX_REQUEST: usize = 16 * 1024;
/// Longest command word the agent repeats in an error.
const MAX_ECHO: usize = 24;

/// The JSON line the agent answers to anything else.
///
/// The line may be a `settings-set` with a key in it, so no argument is ever repeated: the
/// command is named only when the whole line is one short word of lowercase letters, digits
/// and dashes.
#[must_use]
pub fn unknown_command_response(line: &str) -> String {
    let line = line.trim();
    let plain = !line.is_empty()
        && line.len() <= MAX_ECHO
        && line
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if plain {
        serde_json::json!({ "error": "unknown command", "command": line }).to_string()
    } else {
        serde_json::json!({ "error": "unknown command" }).to_string()
    }
}

/// The JSON line for a refused request; `message` is a fixed text.
#[must_use]
pub fn error_response(message: &str) -> String {
    serde_json::json!({ "error": message }).to_string()
}

/// The path in the environment variable `var`, when it is set to an absolute path.
#[must_use]
pub fn absolute_env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The `construct` directory inside the runtime directory (`$XDG_RUNTIME_DIR` on
/// Linux, the per-user `$TMPDIR` on macOS).
///
/// # Errors
/// Fails when that variable is not set to an absolute path.
pub fn runtime_dir() -> io::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    if let Some(dir) = absolute_env_path("CONSTRUCT_RUNTIME") {
        return Ok(dir);
    }
    let var = RUNTIME_VAR;
    let dir = absolute_env_path(var)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{var} is not set")))?;
    Ok(dir.join("construct"))
}

/// The environment variable the runtime directory is read from.
pub const RUNTIME_VAR: &str = if cfg!(target_os = "macos") {
    "TMPDIR"
} else {
    "XDG_RUNTIME_DIR"
};

/// The value of [`RUNTIME_VAR`] with which a program that another tool starts finds this agent.
/// A Mac's memory worker has a `TMPDIR` of its own, inside the encrypted volume, so it takes the
/// one that holds the supervisor's runtime directory.
#[must_use]
pub fn server_runtime_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    if let Some(runtime) = absolute_env_path("CONSTRUCT_RUNTIME") {
        return holder_of(&runtime);
    }
    absolute_env_path(RUNTIME_VAR)
}

/// The directory that holds `runtime`, written as macOS writes `TMPDIR`: with a slash at its end.
#[cfg(any(target_os = "macos", all(unix, test)))]
fn holder_of(runtime: &std::path::Path) -> Option<PathBuf> {
    runtime.parent().map(|dir| dir.join(""))
}

/// Socket path of the agent.
///
/// # Errors
/// Fails when the runtime directory is not set, see [`runtime_dir`].
pub fn socket_path() -> io::Result<PathBuf> {
    if crate::vault::worker_root().is_some() {
        let name =
            std::env::var("CONSTRUCT_WORKER_SOCKET").map_err(|_| io::ErrorKind::InvalidInput)?;
        if name.len() != 17
            || !name.starts_with('w')
            || !name[1..].bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        return Ok(runtime_dir()?.join(name));
    }
    Ok(runtime_dir()?.join(SOCKET_NAME))
}

#[cfg(unix)]
pub use unix::{
    Server, ToolAccess, create_private_dir, query_status, request, request_all, request_stream,
};

#[cfg(unix)]
mod unix {
    use std::fs;
    use std::io::{self, BufRead, BufReader, Read, Write};
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::Duration;

    use super::{MAX_REQUEST, error_response, status_response, unknown_command_response};
    use crate::activity::Feed;
    use crate::chat::tool::{ChatTool, limited};
    use crate::chat::{self, Chat};
    use crate::claude_app_mcp::ClaudeAppMemory;
    use crate::claude_mcp::ClaudeMemory;
    use crate::codex_mcp::CodexMemory;
    use crate::dashboard_details::Details;
    use crate::dashboard_document::Dashboard;
    use crate::dashboard_numbers::Numbers;
    use crate::dashboard_projects::Edit;
    use crate::dashboard_setup::SetupJob;
    use crate::database::Health;
    use crate::follow::Stats;
    use crate::manage::Manager;
    use crate::memory_match::Matcher;
    use crate::memory_tools::Memory;
    use crate::model::{ModelHealth, ModelState};
    use crate::phone::Service as Phones;
    use crate::recommendation_cards::Recommender;
    use crate::screen::Screen;
    use crate::settings::{Harness, Settings, Update};
    use crate::suggest::Suggester;
    use crate::suggest::store::State as SuggestionState;

    /// Mode of the `construct` runtime directory: the user only.
    const DIR_MODE: u32 = 0o700;
    /// Mode of the socket file: the user only.
    const SOCKET_MODE: u32 = 0o600;
    /// How much of an over-long request line is read and dropped after refusing it.
    const DRAIN_LIMIT: usize = 1024 * 1024;
    /// Pause after a failed `accept`, so a persistent error (no free file
    /// descriptors) does not spin the CPU.
    const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);
    /// How long one `status` call may take in total, connect included.
    const QUERY_TIMEOUT: Duration = Duration::from_secs(5);

    /// Create `dir` (and its parents) and make it user-only.
    ///
    /// # Errors
    /// Fails when the directory cannot be created or its mode cannot be set.
    pub fn create_private_dir(dir: &Path) -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(DIR_MODE)
            .create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(DIR_MODE))
    }

    /// Who may use the chat's tools through the socket, and while.
    ///
    /// The socket is open to every program of the person, and the chat's tools act in their other
    /// apps with the grant Construct has. So a call carries a token that only the app's own server
    /// of the chat is started with (it is made at the start of the agent and put in that server's
    /// environment), and the tools are served only while the chat runs on Claude Code. A program
    /// that can read another one's command line or environment can read the token too: it keeps
    /// out what only has the socket, not what has the person's whole account.
    #[derive(Clone)]
    pub struct ToolAccess {
        token: Arc<str>,
        open: Arc<dyn Fn() -> bool + Send + Sync>,
    }

    impl ToolAccess {
        /// A new random token, and `open`, which says whether the chat runs on Claude Code now.
        #[must_use]
        pub fn random(open: impl Fn() -> bool + Send + Sync + 'static) -> Self {
            let token = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            Self {
                token: token.into(),
                open: Arc::new(open),
            }
        }

        /// The token the app's server of the chat is started with.
        #[must_use]
        pub fn token(&self) -> &str {
            &self.token
        }

        /// The fixed reason the call that carries `given` is refused, `None` when it may go on.
        fn refusal(&self, given: &str) -> Option<&'static str> {
            let (given, token) = (given.as_bytes(), self.token.as_bytes());
            // Compared in a time that does not tell how much of it is right.
            let same = given.len() == token.len()
                && given
                    .iter()
                    .zip(token)
                    .fold(0_u8, |all, (a, b)| all | (a ^ b))
                    == 0;
            if !same {
                Some("the tools of the chat are for its own server only")
            } else if !(self.open)() {
                Some("the chat does not run on Claude Code now, so it has no tools here")
            } else {
                None
            }
        }
    }

    pub struct Server {
        listener: UnixListener,
        path: PathBuf,
        database: Health,
        construct: Health,
        connectors: Stats,
        model: ModelState,
        service: Arc<dyn Fn() -> Option<bool> + Send + Sync>,
        settings: Option<Settings>,
        chat: Option<Chat>,
        manage: Option<Manager>,
        activity: Option<Feed>,
        dashboard: Option<Dashboard>,
        numbers: Option<Numbers>,
        chat_tools: Arc<[Arc<dyn ChatTool>]>,
        tool_access: Option<ToolAccess>,
        details: Option<Details>,
        setup: Option<SetupJob>,
        screen: Option<Screen>,
        screen_reads: Option<crate::screen_reads::ScreenReads>,
        phones: Option<Phones>,
        suggest: Option<Suggester>,
        matcher: Option<Matcher>,
        memory: Option<Memory>,
        claude_memory: Option<ClaudeMemory>,
        claude_app_memory: Option<ClaudeAppMemory>,
        codex_memory: Option<CodexMemory>,
        recommender: Option<Recommender>,
    }

    impl Server {
        /// Bind the socket, replacing a stale file left by a dead agent but
        /// refusing to replace a live one.
        ///
        /// # Errors
        /// Fails when the socket path has no parent, another agent is listening
        /// on it, or the directory or socket cannot be created.
        pub fn bind(path: &Path) -> io::Result<Self> {
            let Some(dir) = path.parent() else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "socket path has no parent directory",
                ));
            };
            create_private_dir(dir)?;
            remove_stale_socket(path)?;
            let listener = UnixListener::bind(path)?;
            if let Err(e) = fs::set_permissions(path, fs::Permissions::from_mode(SOCKET_MODE)) {
                let _ = fs::remove_file(path);
                return Err(e);
            }
            Ok(Self {
                listener,
                path: path.to_path_buf(),
                database: Health::default(),
                construct: Health::default(),
                connectors: Stats::default(),
                model: ModelState::default(),
                service: Arc::new(|| None),
                settings: None,
                chat: None,
                manage: None,
                activity: None,
                dashboard: None,
                numbers: None,
                chat_tools: Arc::from([]),
                tool_access: None,
                details: None,
                setup: None,
                screen: None,
                screen_reads: None,
                phones: None,
                suggest: None,
                matcher: None,
                memory: None,
                claude_memory: None,
                claude_app_memory: None,
                codex_memory: None,
                recommender: None,
            })
        }

        /// Report this database state in `status`.
        #[must_use]
        pub fn with_database(mut self, database: Health) -> Self {
            self.database = database;
            self
        }

        /// Report this Construct host state in `status`.
        #[must_use]
        pub fn with_construct(mut self, construct: Health) -> Self {
            self.construct = construct;
            self
        }

        /// Report these log readers in `status`.
        #[must_use]
        pub fn with_connectors(mut self, connectors: Stats) -> Self {
            self.connectors = connectors;
            self
        }

        /// Report the outcome of the model calls in `status` as `model_state`: `not_configured`, `configured` or `key_rejected`.
        #[must_use]
        pub fn with_model(mut self, model: ModelState) -> Self {
            self.model = model;
            self
        }

        /// Report in `status` as `service` whether `check` finds the login service registered; a
        /// `None` leaves the field out. It runs at every `status`, so it must be cheap: a file
        /// test, no program started.
        #[must_use]
        pub fn with_service(
            mut self,
            check: impl Fn() -> Option<bool> + Send + Sync + 'static,
        ) -> Self {
            self.service = Arc::new(check);
            self
        }

        /// Serve `settings-get`, `settings-set` and `settings-test` from these settings, and
        /// report their
        /// model in `status`. Without them the settings commands answer an error.
        #[must_use]
        pub fn with_settings(mut self, settings: Settings) -> Self {
            self.settings = Some(settings);
            self
        }

        /// Serve the phone commands from this service. Without it they answer an error.
        #[must_use]
        pub fn with_phones(mut self, phones: Phones) -> Self {
            self.phones = Some(phones);
            self
        }

        /// Serve the chat commands from this chat. Without it they answer an error.
        #[must_use]
        pub fn with_chat(mut self, chat: Chat) -> Self {
            self.chat = Some(chat);
            self
        }

        /// Serve `backfill` from this manager and report it in `status` as `facts`.
        #[must_use]
        pub fn with_manage(mut self, manage: Manager) -> Self {
            self.manage = Some(manage);
            self
        }

        /// Report the activity store in `status` as `activity`.
        #[must_use]
        pub fn with_activity(mut self, activity: Feed) -> Self {
            self.activity = Some(activity);
            self
        }

        /// Serve `dashboard-get` from this document. Without it the command answers an error.
        #[must_use]
        pub fn with_dashboard(mut self, dashboard: Dashboard) -> Self {
            self.dashboard = Some(dashboard);
            self
        }

        /// Serve `dashboard-numbers` from the activity time and the dashboard document. Without
        /// it the command answers an error.
        #[must_use]
        pub fn with_numbers(mut self, numbers: Numbers) -> Self {
            self.numbers = Some(numbers);
            self
        }

        /// Serve `chat-tools` and `chat-tool-call` with `tools`: the tools the chat has that are
        /// run by this agent, which the chat on Claude Code has through the app's MCP server (see
        /// `mcp`), to the callers `access` lets in. Without them both commands answer an error.
        #[must_use]
        pub fn with_chat_tools(
            mut self,
            tools: Vec<Arc<dyn ChatTool>>,
            access: ToolAccess,
        ) -> Self {
            self.chat_tools = tools.into();
            self.tool_access = Some(access);
            self
        }

        /// Serve `dashboard-sessions`, `dashboard-summary` and `dashboard-state`. Without it
        /// they answer an error.
        #[must_use]
        pub fn with_details(mut self, details: Details) -> Self {
            self.details = Some(details);
            self
        }

        /// Serve `dashboard-setup-start`, `dashboard-setup-estimate`, `dashboard-setup-status` and
        /// `dashboard-setup-cancel` from this job. Without it they answer an error.
        #[must_use]
        pub fn with_setup(mut self, setup: SetupJob) -> Self {
            self.setup = Some(setup);
            self
        }

        /// Serve `recommendations` from this recommender. Without it the command answers an
        /// error.
        #[must_use]
        pub fn with_recommender(mut self, recommender: Recommender) -> Self {
            self.recommender = Some(recommender);
            self
        }

        /// Serve `memory-match` from this matcher. Without it the command answers an error.
        #[must_use]
        pub fn with_matcher(mut self, matcher: Matcher) -> Self {
            self.matcher = Some(matcher);
            self
        }

        /// Serve `memory-search` and `memory-entry` from this memory. Without it they answer an
        /// error.
        #[must_use]
        pub fn with_memory(mut self, memory: Memory) -> Self {
            self.memory = Some(memory);
            self
        }

        /// Serve the `claude-memory-*` commands. Without it they answer an error.
        #[must_use]
        pub fn with_claude_memory(mut self, claude_memory: ClaudeMemory) -> Self {
            self.claude_memory = Some(claude_memory);
            self
        }

        /// Serve the `claude-app-memory-*` commands. Without it they answer an error.
        #[must_use]
        pub fn with_claude_app_memory(mut self, claude_app_memory: ClaudeAppMemory) -> Self {
            self.claude_app_memory = Some(claude_app_memory);
            self
        }

        /// Serve the `codex-memory-*` commands. Without it they answer an error.
        #[must_use]
        pub fn with_codex_memory(mut self, codex_memory: CodexMemory) -> Self {
            self.codex_memory = Some(codex_memory);
            self
        }

        /// Show the screen samples as the `screen` row of `status`.
        #[must_use]
        pub fn with_screen(mut self, screen: Screen) -> Self {
            self.screen = Some(screen);
            self
        }

        /// Show the reads of the window text as the `text` part of the `screen` row of `status`.
        #[must_use]
        pub fn with_screen_reads(mut self, reads: crate::screen_reads::ScreenReads) -> Self {
            self.screen_reads = Some(reads);
            self
        }

        /// Serve `suggestions-list`, `suggestion-dismiss` and `suggestion-close` from this suggester.
        #[must_use]
        pub fn with_suggest(mut self, suggest: Suggester) -> Self {
            self.suggest = Some(suggest);
            self
        }

        #[must_use]
        pub fn path(&self) -> &Path {
            &self.path
        }

        /// Accept connections forever, one thread each.
        ///
        /// # Errors
        /// Never fails today; the signature leaves room for a fatal accept error.
        pub fn serve(&self) -> io::Result<()> {
            for conn in self.listener.incoming() {
                match conn {
                    Ok(stream) => {
                        let database = self.database.clone();
                        let construct = self.construct.clone();
                        let connectors = self.connectors.clone();
                        let model = self.model.clone();
                        let service = Arc::clone(&self.service);
                        let settings = self.settings.clone();
                        let chat = self.chat.clone();
                        let manage = self.manage.clone();
                        let activity = self.activity.clone();
                        let dashboard = self.dashboard.clone();
                        let numbers = self.numbers.clone();
                        let chat_tools = Arc::clone(&self.chat_tools);
                        let tool_access = self.tool_access.clone();
                        let details = self.details.clone();
                        let setup = self.setup.clone();
                        let screen = self.screen.clone();
                        let screen_reads = self.screen_reads.clone();
                        let phones = self.phones.clone();
                        let suggest = self.suggest.clone();
                        let matcher = self.matcher.clone();
                        let memory = self.memory.clone();
                        let claude_memory = self.claude_memory.clone();
                        let claude_app_memory = self.claude_app_memory.clone();
                        let codex_memory = self.codex_memory.clone();
                        let recommender = self.recommender.clone();
                        thread::spawn(move || {
                            let shared = Shared {
                                database: &database,
                                construct: &construct,
                                connectors: &connectors,
                                model: &model,
                                service: service.as_ref(),
                                settings: settings.as_ref(),
                                chat: chat.as_ref(),
                                manage: manage.as_ref(),
                                activity: activity.as_ref(),
                                dashboard: dashboard.as_ref(),
                                numbers: numbers.as_ref(),
                                chat_tools: &chat_tools,
                                tool_access: tool_access.as_ref(),
                                details: details.as_ref(),
                                setup: setup.as_ref(),
                                screen: screen.as_ref(),
                                screen_reads: screen_reads.as_ref(),
                                phones: phones.as_ref(),
                                suggest: suggest.as_ref(),
                                matcher: matcher.as_ref(),
                                memory: memory.as_ref(),
                                claude_memory: claude_memory.as_ref(),
                                claude_app_memory: claude_app_memory.as_ref(),
                                codex_memory: codex_memory.as_ref(),
                                recommender: recommender.as_ref(),
                            };
                            if let Err(e) = handle(stream, &shared) {
                                eprintln!("connection error: {e}");
                            }
                        });
                    }
                    Err(e) => {
                        eprintln!("accept error: {e}");
                        thread::sleep(ACCEPT_BACKOFF);
                    }
                }
            }
            Ok(())
        }
    }

    /// Remove a socket file left by a dead agent. A live agent is refused, and
    /// so is anything that is not a socket: the path is never unlinked blindly.
    fn remove_stale_socket(path: &Path) -> io::Result<()> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if !meta.file_type().is_socket() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} exists and is not a socket", path.display()),
            ));
        }
        match UnixStream::connect(path) {
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("another agent is already listening on {}", path.display()),
            )),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// The trimmed line, its command word and the rest of it.
    fn split_command(line: &str) -> (&str, &str, &str) {
        let line = line.trim();
        match line.split_once(char::is_whitespace) {
            Some((command, rest)) => (line, command, rest.trim()),
            None => (line, line, ""),
        }
    }

    /// The commands whose request line may be longer than `MAX_REQUEST`, up to `chat::MAX_REQUEST`:
    /// a message of the chat, and the arguments of a call of one of its tools (a text to type).
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Long {
        ChatSend,
        ToolCall,
    }

    /// What `read_request` found.
    enum Request {
        Line(Vec<u8>),
        /// A line over its limit; `long` is the command that has the greater limit, when it is one.
        TooLong {
            long: Option<Long>,
        },
    }

    /// Whether `line` starts with the command word `word`.
    fn starts_with_command(line: &[u8], word: &[u8]) -> bool {
        line.strip_prefix(word)
            .is_some_and(|rest| rest.first().is_none_or(u8::is_ascii_whitespace))
    }

    /// The command of `line` that has the greater limit on its length, when it is one.
    fn long_command(line: &[u8]) -> Option<Long> {
        if starts_with_command(line, b"chat-send") {
            Some(Long::ChatSend)
        } else if starts_with_command(line, b"chat-tool-call") {
            Some(Long::ToolCall)
        } else {
            None
        }
    }

    /// Read one request line without its line end: at most `MAX_REQUEST` bytes, or
    /// `chat::MAX_REQUEST` for a `chat-send` or a `chat-tool-call`.
    fn read_request(stream: &UnixStream) -> io::Result<Request> {
        let mut line = Vec::new();
        let limit = u64::try_from(MAX_REQUEST + 1).unwrap_or(u64::MAX);
        BufReader::new(io::Read::take(stream, limit)).read_until(b'\n', &mut line)?;
        if line.len() <= MAX_REQUEST {
            return Ok(Request::Line(line));
        }
        let long = long_command(&line);
        if long.is_some() && line.ends_with(b"\n") {
            return Ok(Request::Line(line));
        }
        if long.is_some() {
            // The first read took everything it was given, so the second starts where it ended.
            let more = u64::try_from(chat::MAX_REQUEST - MAX_REQUEST).unwrap_or(u64::MAX);
            BufReader::new(io::Read::take(stream, more)).read_until(b'\n', &mut line)?;
            if line.len() <= chat::MAX_REQUEST {
                return Ok(Request::Line(line));
            }
        }
        if !line.ends_with(b"\n") {
            discard_rest(stream);
        }
        Ok(Request::TooLong { long })
    }

    /// Read and drop the rest of an over-long line, up to `DRAIN_LIMIT` bytes, so that closing
    /// the connection does not reset it before the client has read the refusal.
    fn discard_rest(stream: &UnixStream) {
        let limit = u64::try_from(DRAIN_LIMIT).unwrap_or(u64::MAX);
        let mut reader = BufReader::new(io::Read::take(stream, limit));
        loop {
            let Ok(buf) = reader.fill_buf() else { return };
            if buf.is_empty() {
                return;
            }
            let newline = buf.contains(&b'\n');
            let n = buf.len();
            reader.consume(n);
            if newline {
                return;
            }
        }
    }

    /// What the connection threads answer from.
    struct Shared<'a> {
        database: &'a Health,
        construct: &'a Health,
        connectors: &'a Stats,
        model: &'a ModelState,
        service: &'a (dyn Fn() -> Option<bool> + Send + Sync),
        settings: Option<&'a Settings>,
        chat: Option<&'a Chat>,
        manage: Option<&'a Manager>,
        activity: Option<&'a Feed>,
        dashboard: Option<&'a Dashboard>,
        numbers: Option<&'a Numbers>,
        chat_tools: &'a [Arc<dyn ChatTool>],
        tool_access: Option<&'a ToolAccess>,
        details: Option<&'a Details>,
        setup: Option<&'a SetupJob>,
        screen: Option<&'a Screen>,
        screen_reads: Option<&'a crate::screen_reads::ScreenReads>,
        phones: Option<&'a Phones>,
        suggest: Option<&'a Suggester>,
        matcher: Option<&'a Matcher>,
        memory: Option<&'a Memory>,
        claude_memory: Option<&'a ClaudeMemory>,
        claude_app_memory: Option<&'a ClaudeAppMemory>,
        codex_memory: Option<&'a CodexMemory>,
        recommender: Option<&'a Recommender>,
    }

    /// The reason the call of the chat's tools that carries `token` is refused, `None` when it may
    /// go on. A fixed text, never the arguments.
    fn tool_refusal(access: Option<&ToolAccess>, token: &str) -> Option<&'static str> {
        access.map_or(Some("the tools of the chat are not available"), |access| {
            access.refusal(token)
        })
    }

    /// The answer to `chat-tools`: each tool by its name, its description and its argument schema
    /// as the chat gives them to a model. A tool whose schema is not JSON is left out.
    fn chat_tools_reply(
        tools: &[Arc<dyn ChatTool>],
        access: Option<&ToolAccess>,
        request: &str,
    ) -> String {
        #[derive(serde::Deserialize, Default)]
        struct Ask {
            #[serde(default)]
            token: String,
        }
        let ask: Ask = serde_json::from_str(request).unwrap_or_default();
        if let Some(reason) = tool_refusal(access, &ask.token) {
            return error_response(reason);
        }
        let listed: Vec<serde_json::Value> = tools
            .iter()
            .filter_map(|tool| {
                let schema: serde_json::Value = serde_json::from_str(tool.schema()).ok()?;
                Some(serde_json::json!({
                    "name": tool.name(),
                    "description": tool.description(),
                    "inputSchema": schema,
                }))
            })
            .collect();
        serde_json::json!({ "tools": listed }).to_string()
    }

    /// The answer to `chat-tool-call`: the text the chat's tool gives for the arguments, cut as the
    /// chat cuts a result, or the tool's own reason, which is a fixed text and never the arguments.
    fn chat_tool_reply(
        tools: &[Arc<dyn ChatTool>],
        access: Option<&ToolAccess>,
        request: &str,
    ) -> String {
        #[derive(serde::Deserialize, Default)]
        struct Who {
            #[serde(default)]
            token: String,
        }
        #[derive(serde::Deserialize)]
        struct Call {
            name: String,
            #[serde(default)]
            arguments: serde_json::Value,
        }
        let who: Who = serde_json::from_str(request).unwrap_or_default();
        if let Some(reason) = tool_refusal(access, &who.token) {
            return error_response(reason);
        }
        let Ok(call) = serde_json::from_str::<Call>(request) else {
            return error_response("the call needs a tool name and its arguments");
        };
        let Some(tool) = tools.iter().find(|tool| tool.name() == call.name) else {
            return error_response("there is no such tool");
        };
        let arguments = match call.arguments {
            serde_json::Value::Null => "{}".to_owned(),
            other => other.to_string(),
        };
        tool_text(tool.as_ref(), &arguments)
    }

    /// The answer to `dashboard-render`: the chat's `render_dashboard` for `arguments`, with no
    /// token. It only reads the person's Time tracker, as `dashboard-sessions` does; the tools that
    /// act in other apps stay behind the token of `chat-tool-call`.
    fn render_reply(tools: &[Arc<dyn ChatTool>], arguments: &str) -> String {
        tools
            .iter()
            .find(|tool| tool.name() == crate::chat::dashboard_view::NAME)
            .map_or_else(
                || error_response("the dashboard is not available"),
                |tool| tool_text(tool.as_ref(), arguments),
            )
    }

    /// The text `tool` gives for `arguments`, cut as the chat cuts a result, or the tool's own
    /// reason, which is a fixed text and never the arguments.
    fn tool_text(tool: &dyn ChatTool, arguments: &str) -> String {
        match tool.run(arguments) {
            Ok(text) => serde_json::json!({ "text": limited(text) }).to_string(),
            Err(reason) => error_response(&reason),
        }
    }

    /// The `screen` row of `status`, with the state of the window text reads as its `text` part.
    fn screen_row(
        screen: Option<&Screen>,
        reads: Option<&crate::screen_reads::ScreenReads>,
    ) -> Option<serde_json::Value> {
        let mut row = screen.map(Screen::status);
        if let Some(reads) = reads {
            row.get_or_insert_with(|| serde_json::json!({}))["text"] = reads.status();
        }
        row
    }

    /// The model name and the `chat` field of `status`: which harness the chat runs on. Claude
    /// Code is asked only while it is the chosen one, and a check of the last 15 seconds is reused.
    fn chat_status(
        harness: Option<Harness>,
        model_name: String,
        model_state: ModelHealth,
        model: &ModelState,
    ) -> (String, serde_json::Value) {
        if harness == Some(Harness::ClaudeCode) {
            let health = model.claude_code().get();
            let mut chat = health.to_json();
            chat["label"] = health.label().into();
            let name = if health.works() {
                "Claude Code".to_string()
            } else {
                model_name
            };
            return (name, chat);
        }
        let label = if model_state == ModelHealth::NotConfigured {
            "my model (not set)"
        } else {
            "my model"
        };
        (
            model_name,
            serde_json::json!({ "harness": "model", "label": label }),
        )
    }

    /// Never log, or return in an error, any part of `line`: it can hold a key.
    // One arm for each command of the socket.
    #[allow(clippy::too_many_lines)]
    fn reply(line: &[u8], shared: &Shared) -> String {
        let settings = shared.settings;
        let Ok(line) = std::str::from_utf8(line) else {
            return error_response("invalid request");
        };
        let (line, command, argument) = split_command(line);
        let (model_name, model_state) = settings.map_or_else(
            || ("not set".to_string(), ModelHealth::NotConfigured),
            |s| {
                let model = s.model();
                let health = shared.model.health(&model);
                let name = if health == ModelHealth::NotConfigured {
                    "not set"
                } else {
                    &model.model
                };
                (name.to_string(), health)
            },
        );
        match (command, settings) {
            ("status", _) if argument.is_empty() => {
                let spend_cap = shared
                    .model
                    .spend()
                    .check(settings.map_or(0.0, Settings::spend_cap))
                    .to_json();
                let (model_name, chat) = chat_status(
                    settings.map(Settings::harness),
                    model_name,
                    model_state,
                    shared.model,
                );
                status_response(
                    std::process::id(),
                    &shared.database.to_json(),
                    &shared.construct.to_json(),
                    &shared.connectors.to_json(),
                    &model_name,
                    model_state.as_str(),
                    &spend_cap,
                    &chat,
                    (shared.service)(),
                    shared.manage.map(Manager::status),
                    shared.activity.map(Feed::to_json),
                    screen_row(shared.screen, shared.screen_reads),
                    shared.suggest.map(Suggester::status),
                )
            }
            ("backfill", _) => shared.manage.map_or_else(
                || error_response("backfill is not available"),
                |manage| manage.backfill(argument),
            ),
            ("dashboard-get", _) if argument.is_empty() => shared.dashboard.map_or_else(
                || error_response("the dashboard is not available"),
                Dashboard::to_json_line,
            ),
            ("dashboard-hide" | "dashboard-show" | "dashboard-rename", _) => {
                shared.dashboard.map_or_else(
                    || error_response("the dashboard is not available"),
                    |dashboard| match Edit::parse(command, argument)
                        .map_err(str::to_owned)
                        .and_then(|edit| dashboard.edit(&edit))
                    {
                        Ok(()) => dashboard.to_json_line(),
                        Err(message) => error_response(&message),
                    },
                )
            }
            ("dashboard-forget-activity", _) => shared.activity.map_or_else(
                || error_response("the activity time is not available"),
                |activity| match forget_argument(argument)
                    .and_then(|name| activity.forget_activity(&name))
                {
                    Ok(sessions) => {
                        serde_json::json!({ "ok": true, "sessions": sessions }).to_string()
                    }
                    Err(message) => error_response(&message),
                },
            ),
            ("dashboard-numbers", _) => shared.numbers.map_or_else(
                || error_response("the dashboard numbers are not available"),
                |numbers| numbers.answer(argument),
            ),
            ("dashboard-render", _) => render_reply(shared.chat_tools, argument),
            ("chat-tools", _) => chat_tools_reply(shared.chat_tools, shared.tool_access, argument),
            ("chat-tool-call", _) => {
                chat_tool_reply(shared.chat_tools, shared.tool_access, argument)
            }
            ("dashboard-sessions", _) => shared.details.map_or_else(
                || error_response("the dashboard details are not available"),
                |details| details.sessions(argument),
            ),
            ("dashboard-summary", _) => shared.details.map_or_else(
                || error_response("the dashboard details are not available"),
                |details| details.summary(argument),
            ),
            ("dashboard-state", _) if argument.is_empty() => shared.details.map_or_else(
                || error_response("the dashboard details are not available"),
                Details::state,
            ),
            ("dashboard-setup-start", _) => shared.setup.map_or_else(
                || error_response("the dashboard setup is not available"),
                |setup| setup.start(argument),
            ),
            ("dashboard-setup-estimate", _) => shared.setup.map_or_else(
                || error_response("the dashboard setup is not available"),
                |setup| setup.estimate(argument),
            ),
            ("dashboard-setup-status", _) if argument.is_empty() => shared.setup.map_or_else(
                || error_response("the dashboard setup is not available"),
                SetupJob::status_line,
            ),
            ("dashboard-setup-cancel", _) if argument.is_empty() => shared.setup.map_or_else(
                || error_response("the dashboard setup is not available"),
                SetupJob::cancel,
            ),
            ("settings-get", Some(s)) if argument.is_empty() => s.get_response(),
            ("settings-set", Some(s)) => {
                let update = Update::parse(argument).map_err(|e| e.as_str().to_string());
                let applied = update.and_then(|update| match shared.manage {
                    Some(manage) => manage.apply_settings(update),
                    None => s.apply(update).map_err(|e| e.as_str().to_string()),
                });
                match applied {
                    Ok(()) => s.get_response(),
                    Err(reason) => error_response(&reason),
                }
            }
            ("recommendations", _) => shared.recommender.map_or_else(
                || error_response("recommendations are not available"),
                |recommender| recommender.answer(argument),
            ),
            ("memory-match", _) => shared.matcher.map_or_else(
                || error_response("memory-match is not available"),
                |matcher| matcher.answer(argument),
            ),
            ("memory-erase", _) if argument.is_empty() => shared.manage.map_or_else(
                || error_response("memory-erase is not available"),
                Manager::erase,
            ),
            ("memory-search", _) => shared.memory.map_or_else(
                || error_response("the memory is not available"),
                |memory| memory.search_reply(argument),
            ),
            ("memory-entry", _) => shared.memory.map_or_else(
                || error_response("the memory is not available"),
                |memory| memory.entry_reply(argument),
            ),
            ("claude-memory-get", _) if argument.is_empty() => shared.claude_memory.map_or_else(
                || error_response("Claude Code is not available"),
                ClaudeMemory::get,
            ),
            ("claude-memory-connect", _) if argument.is_empty() => {
                shared.claude_memory.map_or_else(
                    || error_response("Claude Code is not available"),
                    ClaudeMemory::connect,
                )
            }
            ("claude-memory-disconnect", _) if argument.is_empty() => {
                shared.claude_memory.map_or_else(
                    || error_response("Claude Code is not available"),
                    ClaudeMemory::disconnect,
                )
            }
            ("claude-app-memory-get", _) if argument.is_empty() => {
                shared.claude_app_memory.map_or_else(
                    || error_response("the Claude app is not available"),
                    ClaudeAppMemory::get,
                )
            }
            ("claude-app-memory-connect", _) if argument.is_empty() => {
                shared.claude_app_memory.map_or_else(
                    || error_response("the Claude app is not available"),
                    ClaudeAppMemory::connect,
                )
            }
            ("claude-app-memory-disconnect", _) if argument.is_empty() => {
                shared.claude_app_memory.map_or_else(
                    || error_response("the Claude app is not available"),
                    ClaudeAppMemory::disconnect,
                )
            }
            ("codex-memory-get", _) if argument.is_empty() => shared.codex_memory.map_or_else(
                || error_response("Codex is not available"),
                CodexMemory::get,
            ),
            ("codex-memory-connect", _) if argument.is_empty() => shared.codex_memory.map_or_else(
                || error_response("Codex is not available"),
                CodexMemory::connect,
            ),
            ("codex-memory-disconnect", _) if argument.is_empty() => {
                shared.codex_memory.map_or_else(
                    || error_response("Codex is not available"),
                    CodexMemory::disconnect,
                )
            }
            ("suggestions-list", _) if argument.is_empty() => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                Suggester::list_line,
            ),
            ("suggestions-all", _) if argument.is_empty() => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                Suggester::all_line,
            ),
            ("suggestion-time-card", _) if argument.is_empty() => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                Suggester::time_card_line,
            ),
            ("suggestion-preview", _) => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                |s| s.preview_line(argument),
            ),
            ("suggestion-progress", _) => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                |s| s.progress_line(argument),
            ),
            ("suggestion-session", _) => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                |s| s.session_line(argument),
            ),
            ("suggestion-dismiss", _) => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                |s| s.settle_line(argument, SuggestionState::Dismissed),
            ),
            ("suggestion-add-item", _) => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                |s| s.add_item_line(argument),
            ),
            ("suggestion-close", _) => shared.suggest.map_or_else(
                || error_response("suggestions are not available"),
                |s| s.settle_line(argument, SuggestionState::Closed),
            ),
            ("settings-get" | "settings-set", None) => error_response("settings are not available"),
            _ => unknown_command_response(line),
        }
    }

    /// The activity of a `dashboard-forget-activity` request: a JSON object with `activity` alone.
    fn forget_argument(argument: &str) -> Result<String, String> {
        let bad = "the request needs an activity, and nothing else";
        let value: serde_json::Value = serde_json::from_str(argument).map_err(|_| bad)?;
        let object = value.as_object().ok_or(bad)?;
        match (
            object.len(),
            object.get("activity").and_then(|a| a.as_str()),
        ) {
            (1, Some(name)) if !name.trim().is_empty() => Ok(name.to_owned()),
            _ => Err(bad.to_owned()),
        }
    }

    /// Serve the phone commands; `None` when the line is not one.
    fn phone_command(line: &[u8], shared: &Shared) -> Option<String> {
        let (_, command, argument) = split_command(std::str::from_utf8(line).ok()?);
        Phones::handles(command).then(|| {
            shared.phones.map_or_else(
                || error_response("phones are not available"),
                |phones| phones.command(command, argument),
            )
        })
    }

    fn handle(stream: UnixStream, shared: &Shared) -> io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut stream = stream;
        let reply = match read_request(&stream)? {
            Request::Line(line) => {
                if let Some(chat_reply) = chat_command(&line, shared, &mut stream)? {
                    return Ok(chat_reply);
                }
                if let Some(run_reply) = suggestion_command(&line, shared, &mut stream)? {
                    return Ok(run_reply);
                }
                if let Some(phone_reply) = phone_command(&line, shared) {
                    return writeln!(stream, "{phone_reply}");
                }
                if let Some(test_reply) = settings_test_command(&line, shared, &mut stream)? {
                    return Ok(test_reply);
                }
                if let Some(check_reply) = memory_check_command(&line, shared, &mut stream)? {
                    return Ok(check_reply);
                }
                reply(&line, shared)
            }
            Request::TooLong {
                long: Some(Long::ChatSend),
            } => chat::event_error("request too large"),
            Request::TooLong {
                long: Some(Long::ToolCall),
            } => error_response("request too large"),
            Request::TooLong { long: None } => error_response("request too long"),
        };
        writeln!(stream, "{reply}")
    }

    /// What the multi-line commands give their lines to: writes each line and a newline, and
    /// answers `false` once the client is gone.
    fn line_writer(out: &mut UnixStream) -> impl FnMut(&str) -> bool + '_ {
        |l| out.write_all(format!("{l}\n").as_bytes()).is_ok()
    }

    /// Serve `settings-test`; `None` when the line is not one. With `progress` in its request
    /// it answers with a line for each check, and a Test can take longer than the read timeout
    /// of the request line: a client that is gone is found by a failed write. Never log, or
    /// return in an error, any part of `line`.
    fn settings_test_command(
        line: &[u8],
        shared: &Shared,
        stream: &mut UnixStream,
    ) -> io::Result<Option<()>> {
        let Ok(line) = std::str::from_utf8(line) else {
            return Ok(None);
        };
        let (_, command, argument) = split_command(line);
        if command != "settings-test" {
            return Ok(None);
        }
        let Some(settings) = shared.settings else {
            writeln!(stream, "{}", error_response("settings are not available"))?;
            return Ok(Some(()));
        };
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(Some(chat::WRITE_TIMEOUT))?;
        let mut out = stream.try_clone()?;
        if settings.harness() == Harness::ClaudeCode {
            // No tokens: the version and the sign-in only. The answer is kept for `status`.
            let health = shared.model.claude_code().refresh();
            let mut answer = health.to_json();
            answer["label"] = health.label().into();
            writeln!(stream, "{answer}")?;
            return Ok(Some(()));
        }
        crate::model_test::run(
            argument,
            &settings.model(),
            crate::model_test::DEADLINE,
            &mut line_writer(&mut out),
        );
        Ok(Some(()))
    }

    /// Serve `memory-check`; `None` when the line is not one. It runs the committed memory cases on
    /// the model the person connected and answers with a line for each case and each type of
    /// entity, then the verdict with the tokens used (see `memory_check`). A run is many model
    /// calls, so only one goes at a time; a client that is gone is found by a failed write. Never
    /// log, or return in an error, any part of `line`.
    fn memory_check_command(
        line: &[u8],
        shared: &Shared,
        stream: &mut UnixStream,
    ) -> io::Result<Option<()>> {
        let Ok(line) = std::str::from_utf8(line) else {
            return Ok(None);
        };
        if split_command(line).1 != "memory-check" {
            return Ok(None);
        }
        let Some(settings) = shared.settings else {
            writeln!(stream, "{}", error_response("settings are not available"))?;
            return Ok(Some(()));
        };
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(Some(chat::WRITE_TIMEOUT))?;
        let mut out = stream.try_clone()?;
        crate::memory_check::real::serve(settings, &mut line_writer(&mut out));
        Ok(Some(()))
    }

    /// Serve `suggestion-run` and `suggestion-reply`; `None` when the line is not one. The answer
    /// comes when the person's coding agent has finished, which can take long, so the read
    /// timeout of the request line is lifted; a client that is gone is found by a failed write.
    /// Never log, or return in an error, any part of `line`.
    fn suggestion_command(
        line: &[u8],
        shared: &Shared,
        stream: &mut UnixStream,
    ) -> io::Result<Option<()>> {
        let Ok(line) = std::str::from_utf8(line) else {
            return Ok(None);
        };
        let (_, command, argument) = split_command(line);
        if !matches!(command, "suggestion-run" | "suggestion-reply") {
            return Ok(None);
        }
        let Some(suggest) = shared.suggest else {
            writeln!(
                stream,
                "{}",
                error_response("suggestions are not available")
            )?;
            return Ok(Some(()));
        };
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(Some(chat::WRITE_TIMEOUT))?;
        let answer = if command == "suggestion-run" {
            suggest.run_line(argument)
        } else {
            suggest.reply_line(argument)
        };
        writeln!(stream, "{answer}")?;
        Ok(Some(()))
    }

    /// Serve a chat command; `None` when the line is not one. An answer can take minutes, so
    /// the read timeout of the request line is lifted; a client that is gone is found by a
    /// failed write. Never log, or return in an error, any part of `line`.
    fn chat_command(
        line: &[u8],
        shared: &Shared,
        stream: &mut UnixStream,
    ) -> io::Result<Option<()>> {
        let Ok(line) = std::str::from_utf8(line) else {
            return Ok(None);
        };
        let (_, command, argument) = split_command(line);
        if !matches!(
            command,
            "chat-send" | "chat-stop" | "chat-list" | "chat-get" | "chat-delete"
        ) {
            return Ok(None);
        }
        let Some(chat) = shared.chat else {
            let unavailable = if command == "chat-send" {
                chat::event_error("chat is not available")
            } else {
                error_response("chat is not available")
            };
            writeln!(stream, "{unavailable}")?;
            return Ok(Some(()));
        };
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(Some(chat::WRITE_TIMEOUT))?;
        match command {
            "chat-send" => {
                let mut out = stream.try_clone()?;
                chat.send(argument, &mut line_writer(&mut out));
            }
            "chat-stop" => {
                writeln!(
                    stream,
                    "{}",
                    serde_json::json!({ "stopped": chat.stop(argument) })
                )?;
            }
            "chat-list" => writeln!(stream, "{}", chat.list())?,
            "chat-get" => {
                for l in chat.get(argument) {
                    writeln!(stream, "{l}")?;
                }
            }
            _ => writeln!(stream, "{}", chat.delete(argument))?,
        }
        Ok(Some(()))
    }

    /// Ask the agent on `path` for its status; returns the JSON line. The whole
    /// call, connect included, gives up after `QUERY_TIMEOUT`.
    ///
    /// # Errors
    /// Fails when nothing listens on `path`, the agent does not answer in time, or it
    /// sends an empty reply.
    pub fn query_status(path: &Path) -> io::Result<String> {
        let (tx, rx) = mpsc::channel();
        let path = path.to_path_buf();
        thread::spawn(move || {
            let _ = tx.send(ask_status(&path));
        });
        rx.recv_timeout(QUERY_TIMEOUT).unwrap_or_else(|_| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the agent did not answer in time",
            ))
        })
    }

    /// Send one request line to the agent on `path` and return its one JSON line. The agent
    /// gets `timeout` to answer.
    ///
    /// # Errors
    /// Fails when nothing listens on `path`, the agent does not answer in time, or it
    /// sends an empty reply.
    pub fn request(path: &Path, line: &str, timeout: Duration) -> io::Result<String> {
        let mut reply = String::new();
        if BufReader::new(send(path, line, timeout)?).read_line(&mut reply)? == 0 {
            return Err(no_reply());
        }
        Ok(reply.trim().to_string())
    }

    /// The connection to the agent on `path` once `line` is sent, with `timeout` for each read.
    fn send(path: &Path, line: &str, timeout: Duration) -> io::Result<UnixStream> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(QUERY_TIMEOUT))?;
        writeln!(stream, "{line}")?;
        Ok(stream)
    }

    fn no_reply() -> io::Error {
        io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the agent closed the connection without a reply",
        )
    }

    /// Send one request line to the agent on `path` and give each line of its answer to `each` as
    /// it comes, up to the end of the connection. The agent gets `timeout` for each read.
    ///
    /// # Errors
    /// Fails when nothing listens on `path`, or a read fails or times out.
    pub fn request_stream(
        path: &Path,
        line: &str,
        timeout: Duration,
        mut each: impl FnMut(&str),
    ) -> io::Result<()> {
        for answer in BufReader::new(send(path, line, timeout)?).lines() {
            each(&answer?);
        }
        Ok(())
    }

    /// The most bytes of an answer [`request_all`] reads.
    const MAX_ANSWER_BYTES: u64 = 16 * 1024 * 1024;

    /// Send one request line to the agent on `path` and return every line of its answer, up to
    /// the end of the connection: `chat-get` answers with one line for each record. The agent gets
    /// `timeout` for each read.
    ///
    /// # Errors
    /// Fails when nothing listens on `path`, the agent does not answer in time, it sends an empty
    /// reply, or a reply longer than [`MAX_ANSWER_BYTES`].
    pub fn request_all(path: &Path, line: &str, timeout: Duration) -> io::Result<String> {
        let mut reply = String::new();
        send(path, line, timeout)?
            .take(MAX_ANSWER_BYTES + 1)
            .read_to_string(&mut reply)?;
        if reply.len() as u64 > MAX_ANSWER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the answer of the agent is too long",
            ));
        }
        if reply.trim().is_empty() {
            return Err(no_reply());
        }
        Ok(reply.trim().to_string())
    }

    fn ask_status(path: &Path) -> io::Result<String> {
        request(path, "status", QUERY_TIMEOUT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_supervisor_s_tmpdir_is_read_back_from_its_runtime_directory() {
        let held = holder_of(std::path::Path::new("/var/folders/xy/abc/T/construct"));
        assert_eq!(
            held.as_deref().and_then(std::path::Path::to_str),
            Some("/var/folders/xy/abc/T/")
        );
    }

    #[test]
    fn status_carries_the_state_and_the_reason_of_the_database_and_construct() {
        let database = serde_json::json!({
            "state": "failed",
            "reason": "pgvector is not built for this platform yet"
        });
        let construct =
            serde_json::json!({ "state": "failed", "reason": "the database is not running" });
        let line = status_response(
            7,
            &database,
            &construct,
            &serde_json::json!({}),
            "not set",
            "not_configured",
            &serde_json::json!({ "state": "off" }),
            &serde_json::json!({ "harness": "model" }),
            None,
            None,
            None,
            None,
            None,
        );
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["status"], "running");
        assert_eq!(v["pid"], 7);
        assert_eq!(v["database"], database);
        assert_eq!(v["construct"], construct);
        assert_eq!(v["chat"]["harness"], "model");
        assert!(v.get("service").is_none());
        assert!(v.get("facts").is_none());
    }

    #[test]
    fn a_ready_part_has_no_reason() {
        let ready = serde_json::json!({ "state": "ready" });
        let line = status_response(
            1,
            &ready,
            &ready,
            &serde_json::json!({}),
            "m",
            "configured",
            &serde_json::json!({ "state": "off" }),
            &serde_json::json!({ "harness": "model" }),
            Some(true),
            None,
            None,
            None,
            None,
        );
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["database"], serde_json::json!({ "state": "ready" }));
        assert_eq!(v["construct"]["state"], "ready");
        assert!(v["construct"].get("reason").is_none());
        assert_eq!(v["service"], "registered");
    }
}
