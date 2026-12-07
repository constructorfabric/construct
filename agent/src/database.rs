//! The agent's own PostgreSQL: bundled binaries, started as a child of the agent
//! on a Unix socket only (no TCP), with its data in the user's data directory.
//!
//! The data directory outlives the agent and the service: stopping the agent or
//! removing the service keeps it. pgvector is not part of the PostgreSQL
//! binaries; the agent carries its own build of it (see `pgvector`) and copies it in at start.

use std::fmt;
use std::fs;
use std::future::Future;
use std::io;
use std::mem::ManuallyDrop;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use postgresql_embedded::{PostgreSQL, Settings, VersionReq};

use crate::ipc::{absolute_env_path, create_private_dir};

mod postmaster;

pub use postmaster::running_postmaster;

/// The PostgreSQL release bundled into the binary (set in `.cargo/config.toml`).
const POSTGRESQL_VERSION: &str = env!("POSTGRESQL_VERSION");
/// Port number used only to name the socket file (`.s.PGSQL.5432`); nothing listens on TCP.
pub const SOCKET_PORT: u16 = 5432;
/// The user everything connects as over the socket (see `PG_HBA`).
pub const SUPERUSER: &str = "postgres";
/// Only the local socket is reachable, and only by the user (the socket directory is `0700`):
/// the user connects as the superuser `postgres` without a password.
const PG_HBA: &str = "local all all trust\n";
/// Written into the installation directory once the unpack is complete. Without it an
/// unpack that was killed half way would be trusted as done.
const INSTALL_DONE: &str = ".complete";
/// Written into the data directory once PostgreSQL has started on it for the first time.
/// A data directory without it comes from a first run that never finished and is rebuilt.
const DATA_STARTED: &str = "construct-started";
/// How often the agent checks that PostgreSQL still accepts connections.
const WATCH_INTERVAL: Duration = Duration::from_secs(2);
/// Failed checks in a row before the database counts as gone.
const WATCH_FAILURES: u32 = 3;
/// Failed starts in a row before `status` says `failed`; until then the database is `starting`
/// and a try again is on its way. A start that meets the PostgreSQL of the agent before, still
/// stopping, is mended by the next try.
const FAILED_AFTER: u32 = 3;
/// The pauses after the first failed starts; the last one is then repeated.
const RETRY_PAUSES: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
];
const RETRY_PAUSE_LAST: Duration = Duration::from_secs(60);

/// What the agent tells in `status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Unpacking, initializing or starting; `status` does not wait for it.
    Starting,
    Ready,
    Failed,
}

impl State {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            State::Starting => "starting",
            State::Ready => "ready",
            State::Failed => "failed",
        }
    }
}

/// Why a part is not ready, as `status` tells it. The reasons are fixed texts of the agent, so
/// none can carry a path, a secret or the text of an error.
pub mod reason {
    /// The agent has no pgvector for this system.
    pub const PGVECTOR_MISSING: &str = "pgvector is not built for this platform yet";
    /// The PostgreSQL that runs offers another pgvector than the one the agent carries.
    pub const PGVECTOR_MISMATCH: &str = "PostgreSQL does not offer the pgvector the agent carries";
    pub const PGVECTOR_INSTALL: &str = "pgvector cannot be copied into PostgreSQL";
    pub const DATA_DIRECTORY: &str = "the database directories cannot be prepared";
    pub const UNPACK: &str = "PostgreSQL cannot be unpacked";
    pub const OLD_POSTGRES: &str = "a PostgreSQL left by an earlier agent cannot be stopped";
    pub const START: &str = "PostgreSQL does not start";
    /// The PostgreSQL of the agent before is still shutting down; the start waits for it.
    pub const PREVIOUS_STOPPING: &str = "waiting for the previous PostgreSQL to stop";
    /// A start failed, and the next try has not failed yet (see `FAILED_AFTER`).
    pub const TRYING_AGAIN: &str = "PostgreSQL did not start; trying again";
    /// Running PostgreSQL stopped accepting connections.
    pub const STOPPED_ANSWERING: &str = "PostgreSQL stopped answering";
    pub const WAITING_FOR_DATABASE: &str = "waiting for the database";
    pub const NO_DATABASE: &str = "the database is not running";
    pub const GRAPH_DATABASE: &str = "the graph database cannot be created";
    pub const GEAR_START: &str = "the Construct gear did not start; the agent log has the details";
    pub const GEAR_STOPPED: &str = "the Construct gear stopped; the agent log has the details";
}

/// A state and, when the part is not ready, why.
type Reported = (State, Option<&'static str>);

/// The state of the database or of the Construct gear, shared between the task that starts it
/// and the socket threads.
#[derive(Clone, Debug)]
pub struct Health(Arc<Mutex<Reported>>);

impl Default for Health {
    fn default() -> Self {
        Self(Arc::new(Mutex::new((State::Starting, None))))
    }
}

impl Health {
    #[must_use]
    pub fn get(&self) -> State {
        crate::sync::lock(&self.0).0
    }

    /// The state and, when the part is not ready, why; read together under one lock.
    #[must_use]
    fn snapshot(&self) -> Reported {
        let (state, reason) = *crate::sync::lock(&self.0);
        (state, if state == State::Ready { None } else { reason })
    }

    /// Set the state and forget the reason of the one before.
    pub fn set(&self, state: State) {
        *crate::sync::lock(&self.0) = (state, None);
    }

    pub fn wait(&self, reason: &'static str) {
        *crate::sync::lock(&self.0) = (State::Starting, Some(reason));
    }

    pub fn fail(&self, reason: &'static str) {
        *crate::sync::lock(&self.0) = (State::Failed, Some(reason));
    }

    /// The part of the `status` reply: `{"state": "...", "reason": "..."}`, with no `reason`
    /// when the part is ready or none is known.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let (state, reason) = self.snapshot();
        let mut part = serde_json::json!({ "state": state.as_str() });
        if let Some(reason) = reason {
            part["reason"] = reason.into();
        }
        part
    }
}

/// Where the database lives.
#[derive(Clone, Debug)]
pub struct Paths {
    /// PostgreSQL data directory; kept across restarts and `uninstall-service`.
    pub data_dir: PathBuf,
    /// Unpacked PostgreSQL binaries (and pgvector); can be rebuilt.
    pub install_dir: PathBuf,
    /// Directory of the Unix socket; user-only.
    pub socket_dir: PathBuf,
}

impl Paths {
    /// `$XDG_DATA_HOME/construct/postgres` (default `~/.local/share/construct/postgres`)
    /// and a `pg` directory next to the agent socket.
    ///
    /// # Errors
    /// Fails when `HOME` or the runtime directory is not set.
    pub fn from_env() -> io::Result<Self> {
        let data_home = match absolute_env_path("XDG_DATA_HOME") {
            Some(dir) => dir,
            None => absolute_env_path("HOME")
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?
                .join(".local")
                .join("share"),
        };
        let root = data_home.join("construct");
        let runtime = crate::ipc::runtime_dir()?;
        Ok(Self {
            data_dir: root.join("postgres"),
            install_dir: root.join("postgres-bin"),
            socket_dir: runtime.join("pg"),
        })
    }

    /// The socket file PostgreSQL listens on.
    #[must_use]
    pub fn socket_file(&self) -> PathBuf {
        self.socket_dir.join(format!(".s.PGSQL.{SOCKET_PORT}"))
    }
}

/// A failed step: the full message for the log, and a fixed reason for `status`.
#[derive(Debug)]
pub struct Error {
    message: String,
    reason: &'static str,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl Error {
    /// The fixed text `status` tells (see [`reason`]); never the message, which can hold a path.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        self.reason
    }

    #[must_use]
    fn because(mut self, reason: &'static str) -> Self {
        self.reason = reason;
        self
    }
}

pub(crate) fn err(context: &str, e: impl fmt::Display) -> Error {
    Error {
        message: format!("{context}: {e}"),
        reason: reason::START,
    }
}

/// The reason of a failed pgvector step: missing on this platform, built for another
/// PostgreSQL release, or `otherwise`.
fn pgvector_reason(e: &io::Error, otherwise: &'static str) -> &'static str {
    match e.kind() {
        io::ErrorKind::Unsupported => reason::PGVECTOR_MISSING,
        io::ErrorKind::InvalidData => reason::PGVECTOR_MISMATCH,
        _ => otherwise,
    }
}

/// A running PostgreSQL. Call [`Database::stop`] before the agent exits.
pub struct Database {
    /// Never dropped by Rust: the crate's own drop stops whatever PostgreSQL runs on the data
    /// directory, also one of another agent. [`Database`]'s drop stops only the agent's own.
    postgres: ManuallyDrop<PostgreSQL>,
    paths: Paths,
    /// The postmaster this agent started, from its `postmaster.pid`; `None` until it has
    /// started, or when the file could not be read. Another agent of ours may share the data
    /// directory for a moment while the agents of an update overlap, and a stop must not take
    /// its PostgreSQL down.
    pid: Option<u32>,
}

impl Drop for Database {
    /// A database that was not stopped (a panic) is asked to stop, but only the agent's own.
    fn drop(&mut self) {
        use postmaster::Processes;
        if let Some(pid) = self.pid
            && stop_target(self.pid, postmaster::pid_in_file(&self.paths.data_dir)) == Stop::Ours
            && postmaster::System.alive(pid)
        {
            postmaster::System.interrupt(pid);
        }
    }
}

/// Whether the agent has begun to start its own PostgreSQL. When a stop signal comes before it
/// has, a PostgreSQL on the data directory is somebody else's (one that is still stopping, or
/// one of another agent), and not the agent's to stop.
#[derive(Clone, Debug, Default)]
pub struct Launch(Arc<AtomicBool>);

impl Launch {
    fn set(&self, begun: bool) {
        self.0.store(begun, Ordering::SeqCst);
    }

    fn begun(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What a stop does about the postmaster `postmaster.pid` names.
#[derive(Debug, PartialEq, Eq)]
enum Stop {
    /// It is the one the agent started, or the agent does not know which it started.
    Ours,
    /// No file: PostgreSQL has stopped already.
    Gone,
    /// Another agent's PostgreSQL has taken the data directory; it is left running.
    Another(u32),
}

fn stop_target(started: Option<u32>, on_disk: Option<u32>) -> Stop {
    match (started, on_disk) {
        (_, None) => Stop::Gone,
        (Some(ours), Some(on_disk)) if on_disk != ours => Stop::Another(on_disk),
        _ => Stop::Ours,
    }
}

/// The pause after the `failures`-th failed start in a row: 2 s, 5 s, 15 s, 30 s, then a minute.
#[must_use]
pub fn retry_pause(failures: u32) -> Duration {
    usize::try_from(failures.saturating_sub(1))
        .ok()
        .and_then(|i| RETRY_PAUSES.get(i))
        .copied()
        .unwrap_or(RETRY_PAUSE_LAST)
}

/// Starts the database, and starts it again, with growing pauses, until it is up; a start that
/// fails is never final. `status` tells `starting` (with the reason `TRYING_AGAIN`) for the
/// first failures, then `failed` with the reason of the last one, and `failed` is called each
/// time to mark what depends on the database. The caller marks the database `ready`.
///
/// The future is cancel-safe: drop it to stop trying (a stop signal), then call
/// [`stop_leftover`].
pub async fn start_until_up(
    paths: &Paths,
    health: &Health,
    launch: &Launch,
    failed: impl Fn(),
) -> Database {
    retry_start(health, failed, retry_pause, || {
        Database::start_with(paths.clone(), health, launch)
    })
    .await
}

async fn retry_start<T, Fut>(
    health: &Health,
    failed: impl Fn(),
    pause: impl Fn(u32) -> Duration,
    mut attempt: impl FnMut() -> Fut,
) -> T
where
    Fut: Future<Output = Result<T, Error>>,
{
    let mut failures = 0_u32;
    loop {
        match attempt().await {
            Ok(done) => return done,
            Err(e) => {
                failures = failures.saturating_add(1);
                let wait = pause(failures);
                eprintln!(
                    "database failed: {e}; trying again in {} s (failed {failures} in a row)",
                    wait.as_secs()
                );
                if failures >= FAILED_AFTER {
                    health.fail(e.reason());
                    failed();
                } else {
                    health.wait(reason::TRYING_AGAIN);
                }
                tokio::time::sleep(wait).await;
            }
        }
    }
}

fn settings(paths: &Paths) -> Result<Settings, Error> {
    let version = VersionReq::parse(POSTGRESQL_VERSION)
        .map_err(|e| err("bad bundled PostgreSQL version", e).because(reason::UNPACK))?;
    let mut s = Settings::new();
    s.version = version;
    s.installation_dir.clone_from(&paths.install_dir);
    s.data_dir.clone_from(&paths.data_dir);
    // The superuser password is only used by `initdb`; the socket needs none.
    s.password_file = paths.socket_dir.join("initdb.pw");
    s.host = "localhost".into();
    s.port = SOCKET_PORT;
    s.temporary = false;
    // The crate starts PostgreSQL with `-F` (fsync off); the user's data is kept, so turn it on.
    s.configuration.insert("fsync".into(), "on".into());
    // No TCP, and a user-only socket file.
    s.configuration
        .insert("listen_addresses".into(), "''".into());
    s.configuration
        .insert("unix_socket_permissions".into(), "0700".into());
    s.socket_dir = Some(paths.socket_dir.clone());
    // `initdb` and a first start unpack and create files; give them time.
    s.timeout = Some(std::time::Duration::from_secs(120));
    Ok(s)
}

fn write_hba(data_dir: &Path) -> io::Result<()> {
    fs::write(data_dir.join("pg_hba.conf"), PG_HBA)
}

/// Remove what a first run that was killed half way left behind: an installation without
/// its completion mark, and a data directory PostgreSQL never started on.
fn discard_partial_setup(paths: &Paths) -> io::Result<()> {
    if paths.install_dir.exists() && !paths.install_dir.join(INSTALL_DONE).exists() {
        fs::remove_dir_all(&paths.install_dir)?;
    }
    if paths.data_dir.exists() && !paths.data_dir.join(DATA_STARTED).exists() {
        fs::remove_dir_all(&paths.data_dir)?;
    }
    Ok(())
}

/// After a failed `setup()`: remove the installation, which is rebuilt from the binary at the
/// next start. The data directory is left alone, it may hold the user's database; one that
/// never started is removed by `discard_partial_setup`.
fn discard_failed_unpack(paths: &Paths) {
    let _ = fs::remove_dir_all(&paths.install_dir);
}

impl Database {
    /// [`Database::start_with`] for a caller that has no `status` to keep.
    ///
    /// # Errors
    /// Fails when a step cannot be done; the message names the step.
    pub async fn start(paths: Paths) -> Result<Self, Error> {
        Self::start_with(paths, &Health::default(), &Launch::default()).await
    }

    /// Wait for the PostgreSQL of an agent before to stop, unpack and initialize (first run),
    /// copy pgvector in, start, and check that pgvector is available. While it waits for the
    /// old PostgreSQL `health` says `starting` with the reason `PREVIOUS_STOPPING`; `launch`
    /// tells when the agent begins to start its own.
    ///
    /// # Errors
    /// Fails when a step cannot be done; the message names the step.
    pub async fn start_with(paths: Paths, health: &Health, launch: &Launch) -> Result<Self, Error> {
        launch.set(false);
        create_private_dir(&paths.socket_dir)
            .map_err(|e| err("socket directory", e).because(reason::DATA_DIRECTORY))?;
        if let Some(parent) = paths.data_dir.parent() {
            create_private_dir(parent)
                .map_err(|e| err("data directory", e).because(reason::DATA_DIRECTORY))?;
        }
        // First of all, before anything is removed from the data directory: a PostgreSQL of the
        // agent before may be running on it, or still shutting down (its shutdown checkpoint can
        // take long on a busy disk), and a start on top of it fails on its `postmaster.pid`.
        // That agent may be gone, or be one that an update has not stopped yet.
        let waited = postmaster::wait_for_previous(
            &postmaster::System,
            &paths.data_dir,
            (postmaster::STOP_LIMIT, postmaster::POLL),
            || health.wait(reason::PREVIOUS_STOPPING),
        )
        .await?;
        if waited {
            health.set(State::Starting);
        }
        discard_partial_setup(&paths)
            .map_err(|e| err("discard a partial first run", e).because(reason::DATA_DIRECTORY))?;
        let mut database = Self {
            postgres: ManuallyDrop::new(PostgreSQL::new(settings(&paths)?)),
            paths,
            pid: None,
        };
        let paths = &database.paths.clone();
        if let Err(e) = database.postgres.setup().await {
            discard_failed_unpack(paths);
            return Err(err("set up PostgreSQL", e).because(reason::UNPACK));
        }
        fs::write(paths.install_dir.join(INSTALL_DONE), "")
            .map_err(|e| err("mark install", e).because(reason::UNPACK))?;
        write_hba(&paths.data_dir)
            .map_err(|e| err("write pg_hba.conf", e).because(reason::DATA_DIRECTORY))?;
        let _ = fs::remove_file(paths.socket_dir.join("initdb.pw"));

        let installation = database.postgres.settings().installation_dir.clone();
        let release = installation
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        crate::pgvector::install(&installation, &release).map_err(|e| {
            let why = pgvector_reason(&e, reason::PGVECTOR_INSTALL);
            err("install pgvector", e).because(why)
        })?;

        launch.set(true);
        if let Err(e) = database.postgres.start().await {
            launch.set(false);
            return Err(err("start PostgreSQL", e));
        }
        database.pid = postmaster::pid_in_file(&paths.data_dir);
        if let Err(e) = database.finish_start().await {
            // A failed start leaves nothing running, so the next try begins clean.
            if let Err(stop) = database.stop().await {
                eprintln!("{stop}");
            }
            launch.set(false);
            return Err(e);
        }
        Ok(database)
    }

    /// What follows once PostgreSQL runs: the mark that it has started, and the pgvector check.
    async fn finish_start(&self) -> Result<(), Error> {
        fs::write(self.paths.data_dir.join(DATA_STARTED), "")
            .map_err(|e| err("mark data", e).because(reason::DATA_DIRECTORY))?;
        self.check_pgvector().await
    }

    #[must_use]
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Ask PostgreSQL, over the socket, for the pgvector it offers; it must be the
    /// version the agent carries.
    async fn check_pgvector(&self) -> Result<(), Error> {
        let want = crate::pgvector::version().map_err(|e| {
            let why = pgvector_reason(&e, reason::PGVECTOR_MISMATCH);
            err("pgvector", e).because(why)
        })?;
        let out = tokio::process::Command::new(self.postgres.settings().binary_dir().join("psql"))
            .arg("-h")
            .arg(&self.paths.socket_dir)
            .args(["-U", SUPERUSER, "-d", "postgres", "-Atc"])
            .arg("select default_version from pg_available_extensions where name = 'vector'")
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| err("run psql", e).because(reason::UNPACK))?;
        let got = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if out.status.success() && got == want {
            Ok(())
        } else {
            Err(Error {
                message: format!(
                    "pgvector check: wanted {want}, got '{got}' {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
                reason: reason::PGVECTOR_MISMATCH,
            })
        }
    }

    /// Create the database `name` unless it exists; the Construct host's graph storage
    /// does not create its own.
    ///
    /// # Errors
    /// Fails when PostgreSQL refuses the check or the creation.
    pub async fn ensure_database(&self, name: &str) -> Result<(), Error> {
        let exists = self
            .postgres
            .database_exists(name)
            .await
            .map_err(|e| err(&format!("check database {name}"), e))?;
        if exists {
            return Ok(());
        }
        self.postgres
            .create_database(name)
            .await
            .map_err(|e| err(&format!("create database {name}"), e))
    }

    /// Drops the database `name` if it exists, whoever is still connected to it, and creates it
    /// again, empty. The caller has stopped what uses it; a connection a stopped host left
    /// behind is closed by the drop.
    ///
    /// # Errors
    /// Fails when PostgreSQL refuses the drop or the create.
    pub async fn reset_database(&self, name: &str) -> Result<(), Error> {
        use sqlx::Connection;
        // `name` is one of the agent's own fixed names; it is quoted all the same.
        let quoted = format!("\"{}\"", name.replace('"', "\"\""));
        let options = sqlx::postgres::PgConnectOptions::new()
            .socket(&self.paths.socket_dir)
            .port(SOCKET_PORT)
            .username(SUPERUSER)
            .database("postgres");
        let mut connection = sqlx::PgConnection::connect_with(&options)
            .await
            .map_err(|e| err("connect to PostgreSQL", e))?;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS {quoted} WITH (FORCE)"
        )))
        .execute(&mut connection)
        .await
        .map_err(|e| err(&format!("drop database {name}"), e))?;
        let _ = connection.close().await;
        self.postgres
            .create_database(name)
            .await
            .map_err(|e| err(&format!("create database {name}"), e))
    }

    /// Whether PostgreSQL accepts connections on its socket.
    #[must_use]
    pub fn is_up(&self) -> bool {
        UnixStream::connect(self.paths.socket_file()).is_ok()
    }

    /// Returns once PostgreSQL has stopped accepting connections for several checks in a row.
    pub async fn watch(&self) {
        let mut failures = 0;
        while failures < WATCH_FAILURES {
            tokio::time::sleep(WATCH_INTERVAL).await;
            failures = if self.is_up() { 0 } else { failures + 1 };
        }
    }

    /// Stop PostgreSQL (fast shutdown) and wait for it. A PostgreSQL of another agent that has
    /// taken the data directory meanwhile (the agents of an update overlap for a moment) is left
    /// running: it is not this agent's to stop.
    ///
    /// # Errors
    /// Fails when `pg_ctl stop` fails.
    pub async fn stop(&self) -> Result<(), Error> {
        match stop_target(self.pid, postmaster::pid_in_file(&self.paths.data_dir)) {
            Stop::Gone => return Ok(()),
            Stop::Another(pid) => {
                eprintln!(
                    "database: the PostgreSQL of pid {pid} is not this agent's; left running"
                );
                return Ok(());
            }
            Stop::Ours => {}
        }
        self.postgres
            .stop()
            .await
            .map_err(|e| err("stop PostgreSQL", e))
    }
}

/// Stop the PostgreSQL this agent has begun to start, if one runs on `paths.data_dir`; used
/// when the agent is told to stop while it is still starting up. Before `launch` says the agent
/// has begun, a PostgreSQL there is another's (one that stops by itself, or of another agent)
/// and is left alone.
pub async fn stop_leftover(paths: &Paths, launch: &Launch) {
    if !launch.begun() {
        return;
    }
    let Some(pid) = running_postmaster(&paths.data_dir) else {
        return;
    };
    let result = match settings(paths) {
        Ok(s) => {
            let postgres = ManuallyDrop::new(PostgreSQL::new(s));
            postgres.stop().await.map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = result {
        eprintln!("could not stop PostgreSQL (pid {pid}): {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb-db-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_keep_postgresql_off_the_network() {
        let paths = Paths {
            data_dir: "/d".into(),
            install_dir: "/i".into(),
            socket_dir: "/s".into(),
        };
        let s = settings(&paths).unwrap();
        assert_eq!(s.configuration["listen_addresses"], "''");
        assert_eq!(s.configuration["unix_socket_permissions"], "0700");
        assert_eq!(s.configuration["fsync"], "on");
        assert_eq!(s.socket_dir, Some(PathBuf::from("/s")));
    }

    #[test]
    fn hba_allows_only_the_local_socket() {
        let dir = scratch("hba");
        write_hba(&dir).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("pg_hba.conf")).unwrap(),
            "local all all trust\n"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_pid_file_of_another_program_is_not_a_running_postmaster() {
        let dir = scratch("pid");
        // This very test process is alive, but it is not a postgres.
        fs::write(
            dir.join("postmaster.pid"),
            format!("{}\n{}\n", std::process::id(), dir.display()),
        )
        .unwrap();
        assert_eq!(running_postmaster(&dir), None);
        // No such process, no such file.
        fs::write(dir.join("postmaster.pid"), "4194300\n").unwrap();
        assert_eq!(running_postmaster(&dir), None);
        fs::remove_file(dir.join("postmaster.pid")).unwrap();
        assert_eq!(running_postmaster(&dir), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_first_run_that_never_finished_is_discarded() {
        let root = scratch("partial");
        let paths = Paths {
            data_dir: root.join("postgres"),
            install_dir: root.join("postgres-bin"),
            socket_dir: root.join("pg"),
        };
        for dir in [&paths.data_dir, &paths.install_dir] {
            fs::create_dir_all(dir).unwrap();
        }
        discard_partial_setup(&paths).unwrap();
        assert!(!paths.data_dir.exists());
        assert!(!paths.install_dir.exists());

        // With the completion marks the directories stay.
        for (dir, mark) in [
            (&paths.data_dir, DATA_STARTED),
            (&paths.install_dir, INSTALL_DONE),
        ] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join(mark), "").unwrap();
        }
        discard_partial_setup(&paths).unwrap();
        assert!(paths.data_dir.exists() && paths.install_dir.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_part_tells_its_state_and_reason_together() {
        let health = Health::default();
        health.wait(reason::WAITING_FOR_DATABASE);
        assert_eq!(
            health.to_json(),
            serde_json::json!({"state": "starting", "reason": reason::WAITING_FOR_DATABASE})
        );
        health.fail(reason::NO_DATABASE);
        assert_eq!(
            health.to_json(),
            serde_json::json!({"state": "failed", "reason": reason::NO_DATABASE})
        );
        health.set(State::Ready);
        assert_eq!(health.to_json(), serde_json::json!({"state": "ready"}));
    }

    #[test]
    fn a_failed_unpack_keeps_a_database_that_has_started() {
        let root = scratch("unpack");
        let paths = Paths {
            data_dir: root.join("postgres"),
            install_dir: root.join("postgres-bin"),
            socket_dir: root.join("pg"),
        };
        fs::create_dir_all(&paths.install_dir).unwrap();
        fs::create_dir_all(paths.data_dir.join("base")).unwrap();
        fs::write(paths.data_dir.join(DATA_STARTED), "").unwrap();

        discard_failed_unpack(&paths);
        assert!(!paths.install_dir.exists());
        assert!(paths.data_dir.join("base").exists());
        // The next start keeps it too.
        discard_partial_setup(&paths).unwrap();
        assert!(paths.data_dir.join("base").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn health_tells_the_reason_only_when_the_part_is_not_ready() {
        let health = Health::default();
        assert_eq!(health.to_json(), serde_json::json!({ "state": "starting" }));
        health.wait(reason::WAITING_FOR_DATABASE);
        assert_eq!(
            health.to_json(),
            serde_json::json!({ "state": "starting", "reason": "waiting for the database" })
        );
        health.fail(reason::PGVECTOR_MISSING);
        assert_eq!(health.get(), State::Failed);
        assert_eq!(
            health.to_json(),
            serde_json::json!({
                "state": "failed",
                "reason": "pgvector is not built for this platform yet"
            })
        );
        // A new state drops the reason of the old one.
        health.set(State::Ready);
        assert_eq!(health.to_json(), serde_json::json!({ "state": "ready" }));
    }

    #[test]
    fn an_error_tells_its_fixed_reason_and_logs_the_whole_message() {
        let e = err("set up PostgreSQL", "/home/someone/secret: denied");
        assert_eq!(e.reason(), reason::START);
        let e = e.because(reason::UNPACK);
        assert_eq!(e.reason(), "PostgreSQL cannot be unpacked");
        assert_eq!(
            e.to_string(),
            "set up PostgreSQL: /home/someone/secret: denied"
        );
        let missing = io::Error::new(io::ErrorKind::Unsupported, "no build");
        assert_eq!(
            pgvector_reason(&missing, reason::PGVECTOR_INSTALL),
            reason::PGVECTOR_MISSING
        );
        let built_for_another_release = io::Error::new(io::ErrorKind::InvalidData, "other release");
        assert_eq!(
            pgvector_reason(&built_for_another_release, reason::PGVECTOR_INSTALL),
            reason::PGVECTOR_MISMATCH
        );
        let other = io::Error::other("disk full");
        assert_eq!(
            pgvector_reason(&other, reason::PGVECTOR_INSTALL),
            reason::PGVECTOR_INSTALL
        );
    }

    #[test]
    fn no_reason_holds_a_path_or_a_line_break() {
        for text in [
            reason::PGVECTOR_MISSING,
            reason::PGVECTOR_MISMATCH,
            reason::PGVECTOR_INSTALL,
            reason::DATA_DIRECTORY,
            reason::UNPACK,
            reason::OLD_POSTGRES,
            reason::START,
            reason::PREVIOUS_STOPPING,
            reason::TRYING_AGAIN,
            reason::STOPPED_ANSWERING,
            reason::WAITING_FOR_DATABASE,
            reason::NO_DATABASE,
            reason::GRAPH_DATABASE,
            reason::GEAR_START,
            reason::GEAR_STOPPED,
        ] {
            assert!(!text.is_empty() && text.len() <= 80, "{text}");
            assert!(!text.contains(['/', '\\', '\n']), "{text}");
        }
    }

    #[test]
    fn the_pauses_between_starts_grow_to_a_minute() {
        let pauses: Vec<u64> = (1..=8).map(|n| retry_pause(n).as_secs()).collect();
        assert_eq!(pauses, [2, 5, 15, 30, 60, 60, 60, 60]);
        assert_eq!(retry_pause(0).as_secs(), 2);
        assert_eq!(retry_pause(u32::MAX).as_secs(), 60);
    }

    fn tiny_pause(_failures: u32) -> Duration {
        Duration::from_millis(1)
    }

    #[tokio::test]
    async fn a_start_that_fails_is_tried_again_until_the_database_is_up() {
        let health = Health::default();
        let marked_failed = std::cell::Cell::new(0_u32);
        let seen = std::cell::RefCell::new(Vec::new());
        let calls = std::cell::Cell::new(0_u32);
        let database = retry_start(
            &health,
            || marked_failed.set(marked_failed.get() + 1),
            tiny_pause,
            || {
                // What `status` tells when this try begins.
                seen.borrow_mut().push(health.to_json());
                calls.set(calls.get() + 1);
                let n = calls.get();
                async move {
                    if n < 6 {
                        Err(err(
                            "start PostgreSQL",
                            "lock file \"postmaster.pid\" already exists",
                        ))
                    } else {
                        Ok("up")
                    }
                }
            },
        )
        .await;
        assert_eq!(database, "up");
        assert_eq!(calls.get(), 6);
        let starting = serde_json::json!({"state": "starting"});
        let again = serde_json::json!({"state": "starting", "reason": reason::TRYING_AGAIN});
        let failed = serde_json::json!({"state": "failed", "reason": reason::START});
        // `failed` only after the first tries have failed, and it stays until the database is up.
        assert_eq!(
            *seen.borrow(),
            [
                starting,
                again.clone(),
                again,
                failed.clone(),
                failed.clone(),
                failed
            ]
        );
        // The part that needs the database is marked each time the database is failed.
        assert_eq!(marked_failed.get(), 3);
        health.set(State::Ready);
        assert_eq!(health.to_json(), serde_json::json!({"state": "ready"}));
    }

    #[tokio::test]
    async fn a_start_that_works_the_first_time_is_not_marked_failed() {
        let health = Health::default();
        let done = retry_start(
            &health,
            || panic!("nothing failed"),
            tiny_pause,
            || async { Ok::<_, Error>(7) },
        )
        .await;
        assert_eq!(done, 7);
        assert_eq!(health.get(), State::Starting);
    }

    #[tokio::test]
    async fn the_pause_between_tries_is_waited_and_grows() {
        let health = Health::default();
        let asked = std::cell::RefCell::new(Vec::new());
        let calls = std::cell::Cell::new(0_u32);
        let began = std::time::Instant::now();
        retry_start(
            &health,
            || {},
            |failures| {
                asked.borrow_mut().push(failures);
                Duration::from_millis(30 * u64::from(failures))
            },
            || {
                calls.set(calls.get() + 1);
                let n = calls.get();
                async move {
                    if n < 4 {
                        Err(err("start PostgreSQL", "no"))
                    } else {
                        Ok(())
                    }
                }
            },
        )
        .await;
        assert_eq!(*asked.borrow(), [1, 2, 3]);
        assert!(began.elapsed() >= Duration::from_millis(30 + 60 + 90));
    }

    #[test]
    fn a_stop_leaves_the_postgresql_of_another_agent_running() {
        assert_eq!(stop_target(Some(10), Some(10)), Stop::Ours);
        assert_eq!(stop_target(Some(10), None), Stop::Gone);
        assert_eq!(stop_target(Some(10), Some(11)), Stop::Another(11));
        // The agent did not learn which one it started: it stops what is there, as it always did.
        assert_eq!(stop_target(None, Some(11)), Stop::Ours);
        assert_eq!(stop_target(None, None), Stop::Gone);
    }

    #[test]
    fn health_starts_as_starting_and_is_shared() {
        let health = Health::default();
        let other = health.clone();
        assert_eq!(health.get(), State::Starting);
        other.set(State::Ready);
        assert_eq!(health.get().as_str(), "ready");
    }
}
