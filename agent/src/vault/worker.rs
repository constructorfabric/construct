//! One memory service process per unlock. No worker exists when locked. Socket
//! targets are unique per lease, so a long-running MCP conversation cannot
//! follow the public link into a different space.
use super::{Space, WORKER};
use crate::ipc;
use rustix::process::{Pid, Signal, kill_process};
use std::fs;
use std::io::{self, Read};
use std::os::unix::{
    fs::{MetadataExt, symlink},
    process::CommandExt,
};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) struct Worker {
    child: Child,
    target: PathBuf,
    public: PathBuf,
}

fn mounted(root: &Path, space: Space) -> bool {
    let Ok(base) = root.symlink_metadata() else {
        return false;
    };
    root.join(space.name())
        .symlink_metadata()
        .is_ok_and(|m| base.is_dir() && m.is_dir() && m.dev() != base.dev())
}

impl Worker {
    pub(super) fn start(root: &Path, space: Space, current: impl Fn() -> bool) -> io::Result<Self> {
        let mount = root.join(space.name());
        if space == Space::Review || !mounted(root, space) {
            return Err(io::Error::other("a mounted memory space is required"));
        }
        let public = ipc::socket_path()?;
        let runtime = ipc::runtime_dir()?;
        let temp = mount.join("tmp");
        ipc::create_private_dir(&temp)?;
        ipc::create_private_dir(&mount.join("data/construct"))?;
        let name = format!("w{:.16}", uuid::Uuid::new_v4().simple().to_string());
        let child = Command::new(std::env::current_exe()?)
            .arg("memory-worker")
            .arg(root)
            .arg(space.name())
            .env("CONSTRUCT_WORKER_SOCKET", &name)
            .env("XDG_DATA_HOME", mount.join("data"))
            .env("XDG_CONFIG_HOME", mount.join("config"))
            .env("XDG_CACHE_HOME", mount.join("cache"))
            .env("CONSTRUCT_RUNTIME", &runtime)
            .env("TMPDIR", temp)
            .current_dir(&mount)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let target = runtime.join(name);
        let mut service = Self {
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
    let space = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("work") => Space::Work,
        Some("personal") => Space::Personal,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let mount = root.join(space.name());
    if !root.is_absolute()
        || !mounted(&root, space)
        || ipc::absolute_env_path("XDG_DATA_HOME") != Some(mount.join("data"))
        || ipc::absolute_env_path("TMPDIR") != Some(mount.join("tmp"))
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    WORKER
        .set((root, space))
        .map_err(|_| io::Error::other("worker already started"))?;
    // The supervisor holds the only writer. An abrupt exit closes it too.
    thread::spawn(move || {
        let _ = io::stdin().read_exact(&mut [0]);
        let _ = kill_process(rustix::process::getpid(), Signal::TERM);
        thread::sleep(Duration::from_secs(6));
        std::process::exit(1);
    });
    Ok(())
}
