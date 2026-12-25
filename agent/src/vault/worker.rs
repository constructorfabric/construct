//! One memory service process per unlock. No worker exists when locked. Socket
//! targets are unique per lease, so a long-running MCP conversation cannot
//! reuse an expired connection after a subsequent unlock.
use super::WORKER;
use crate::{diagnostics, ipc, spend::Spend};
use rustix::process::{Pid, Signal, kill_process};
use std::fs;
use std::io::{self, Read};
use std::os::unix::{
    fs::{MetadataExt, symlink},
    process::CommandExt,
};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

static SPEND: OnceLock<Spend> = OnceLock::new();

/// The current worker's rolling spend. Standalone agents start with an empty hour.
#[must_use]
pub fn spend() -> Spend {
    SPEND.get().cloned().unwrap_or_default()
}

/// Snapshot the pending work while this worker still owns its mounted profile.
pub fn checkpoint() {
    super::checkpoint::flush();
}

pub(super) struct Worker {
    relay: Option<thread::JoinHandle<()>>,
    child: Child,
    target: PathBuf,
    public: PathBuf,
}

fn mounted(root: &Path) -> bool {
    let Ok(base) = root.symlink_metadata() else {
        return false;
    };
    root.join("memory")
        .symlink_metadata()
        .is_ok_and(|m| base.is_dir() && m.is_dir() && m.dev() != base.dev())
}

impl Worker {
    /// A crash or a forced stop can leave the worker's separate PostgreSQL
    /// process holding the volume open. Only signal a postmaster whose command
    /// line and PID file agree on this mounted profile's data directory.
    pub(super) fn stop_leftover_database(root: &Path) {
        if !mounted(root) {
            return;
        }
        let data = root.join("memory/data/construct/postgres");
        let Some(pid) = crate::database::running_postmaster(&data) else {
            return;
        };
        if let Some(process) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
            let _ = kill_process(process, Signal::INT);
            // Leave time for normal detach and its retries. A longer shutdown
            // will keep the supervisor in the error state until a retry succeeds.
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline
                && crate::database::running_postmaster(&data) == Some(pid)
            {
                thread::sleep(Duration::from_millis(100));
            }
        }
    }

    pub(super) fn start(root: &Path, spend: Spend, current: impl Fn() -> bool) -> io::Result<Self> {
        let mount = root.join("memory");
        if !mounted(root) {
            return Err(io::Error::other("a mounted memory volume is required"));
        }
        let public = ipc::socket_path()?;
        let runtime = ipc::runtime_dir()?;
        let temp = mount.join("tmp");
        ipc::create_private_dir(&temp)?;
        ipc::create_private_dir(&mount.join("data/construct"))?;
        let name = format!("w{:.16}", uuid::Uuid::new_v4().simple().to_string());
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("memory-worker")
            .arg(root)
            .env("CONSTRUCT_WORKER_SOCKET", &name)
            .env("XDG_DATA_HOME", mount.join("data"))
            .env("XDG_CONFIG_HOME", mount.join("config"))
            .env("XDG_CACHE_HOME", mount.join("cache"))
            .env("CONSTRUCT_RUNTIME", &runtime)
            .env("TMPDIR", temp)
            .current_dir(&mount)
            .process_group(0);
        // The logger drains independently. Locking must never wait on a log sink.
        let (child, relay, _logger) = diagnostics::spawn(command, spend, io::stderr())?;
        let target = runtime.join(name);
        let mut service = Self {
            relay: Some(relay),
            child,
            target,
            public,
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        while current() && service.alive() && Instant::now() < deadline {
            if ipc::query_status(&service.target).is_ok() && current() {
                symlink(&service.target, &service.public)?;
                return Ok(service);
            }
            thread::sleep(Duration::from_millis(50));
        }
        Err(io::Error::other("the memory worker did not start"))
    }

    pub(super) fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if fs::read_link(&self.public).as_ref().ok() == Some(&self.target) {
            let _ = fs::remove_file(&self.public);
        }
        let _ = fs::remove_file(&self.target);
        if self.alive() {
            if let Some(pid) = i32::try_from(self.child.id()).ok().and_then(Pid::from_raw) {
                let _ = kill_process(pid, Signal::TERM);
            }
            let deadline = Instant::now() + Duration::from_secs(6);
            while self.alive() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(50));
            }
            if self.alive() {
                crate::claude_chat::kill_group(Some(self.child.id()));
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
        // The worker is gone. Drain its final charges before a new worker can take
        // its snapshot, including when the child exited unexpectedly.
        if let Some(relay) = self.relay.take() {
            let _ = relay.join();
        }
    }
}

/// Bind this process to its mounted root before constructing any store.
/// # Errors
/// Refuse an ordinary directory, bad arguments and a second initialization.
pub fn initialize() -> io::Result<()> {
    let mut args = std::env::args_os().skip(2);
    let root = args
        .next()
        .map(PathBuf::from)
        .ok_or(io::ErrorKind::InvalidInput)?;
    if args.next().is_some() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mount = root.join("memory");
    if !root.is_absolute()
        || !mounted(&root)
        || ipc::absolute_env_path("XDG_DATA_HOME") != Some(mount.join("data"))
        || ipc::absolute_env_path("TMPDIR") != Some(mount.join("tmp"))
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let (mut supervisor, spend) = diagnostics::connect()?;
    diagnostics::note_panics();
    super::checkpoint::initialize(&mount)?;
    SPEND
        .set(spend)
        .map_err(|_| io::Error::other("worker already started"))?;
    WORKER
        .set(root)
        .map_err(|_| io::Error::other("worker already started"))?;
    // Only the supervisor holds the peer socket. An abrupt exit closes it too.
    thread::spawn(move || {
        let _ = supervisor.read_exact(&mut [0]);
        let _ = kill_process(rustix::process::getpid(), Signal::TERM);
        thread::sleep(Duration::from_secs(6));
        std::process::exit(1);
    });
    Ok(())
}
