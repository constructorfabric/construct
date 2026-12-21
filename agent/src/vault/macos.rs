//! Attach one encrypted APFS sparse bundle. A native helper watches the lease,
//! performs authentication and supplies the secret directly to hdiutil.
use super::{Mount, Storage};
use crate::sync::lock;
use std::fs::{self, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct MacStorage(Mutex<Option<Child>>);

/// A stale directory, a symlink and an actual mount are different states.
/// Never detach an arbitrary path or start the worker on the underlying disk.
fn mounted(root: &Path, mount: &Path) -> io::Result<bool> {
    let parent = root.symlink_metadata()?;
    if !parent.is_dir() || parent.mode() & 0o077 != 0 {
        return Err(io::Error::other("memory directory is not private"));
    }
    match mount.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Ok(metadata) if metadata.is_dir() && metadata.dev() != parent.dev() => Ok(true),
        Ok(_) => Err(io::Error::other("unexpected memory mount point")),
        Err(error) => Err(error),
    }
}

fn helper(root: &Path, target: &str) -> io::Result<Command> {
    let path = std::env::current_exe()?
        .with_file_name("Construct.app")
        .join("Contents/MacOS/Construct");
    let mut helper = Command::new(path);
    // Keep the watcher out of the launch agent's process group so that it
    // can still eject the disk after an abrupt supervisor termination.
    helper
        .arg(root)
        .arg(target)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(helper)
}

fn authenticate(
    root: &Path,
    require_authentication: bool,
    current: &dyn Fn() -> bool,
) -> io::Result<(Child, bool)> {
    if !current() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let child = helper(root, "memory")?
        .arg(if require_authentication {
            "open"
        } else {
            "open-automatic"
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    wait_for_ready(child, Duration::from_secs(90), current)
}

fn wait_for_ready(
    mut child: Child,
    timeout: Duration,
    current: &dyn Fn() -> bool,
) -> io::Result<(Child, bool)> {
    let mut ready = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut byte = [0];
        if ready.read_exact(&mut byte).is_ok() {
            let _ = tx.send(byte[0]);
        }
    });
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let reply = rx.recv_timeout(remaining.min(Duration::from_millis(50)));
        let interrupted = !current();
        if interrupted || Instant::now() >= deadline {
            // An in-flight hdiutil attach can outlive its parent. Close the
            // lease pipe and let the watcher hold the lock through detach.
            wait_for_eject(child)?;
            return Err(if interrupted {
                io::ErrorKind::Interrupted
            } else {
                io::ErrorKind::TimedOut
            }
            .into());
        }
        match reply {
            Ok(1) => return Ok((child, true)),
            Ok(2) => return Ok((child, false)),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            _ => break,
        }
    }
    drop(child.stdin.take());
    if child.wait()?.code() == Some(77) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "memory authentication did not succeed",
        ));
    }
    Err(io::Error::other("could not open encrypted memory"))
}

fn wait_for_eject(mut child: Child) -> io::Result<()> {
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other("could not confirm ejection"))
            };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Do not kill an ongoing detach. The image lock prevents reuse, and a
    // subsequent close can retry when outstanding file handles go away.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Err(io::ErrorKind::TimedOut.into())
}

// Policy changes can wait on a system dialog. A screen lock or shutdown
// must be able to interrupt it so the mounted space can be closed.
fn policy(root: &Path, action: &str, current: &dyn Fn() -> bool) -> io::Result<Option<bool>> {
    let mut child = helper(root, "policy")?
        .arg(action)
        .stdout(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(90);
    while child.try_wait()?.is_none() {
        if !current() || Instant::now() >= deadline {
            let _ = child.kill();
            child.wait()?;
            return Err(io::ErrorKind::Interrupted.into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    match output.stdout.trim_ascii() {
        b"enabled" => Ok(Some(true)),
        b"disabled" => Ok(Some(false)),
        b"unset" => Ok(None),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

impl Storage for MacStorage {
    fn privacy(&self, root: &Path) -> io::Result<Option<bool>> {
        policy(root, "status", &|| true)
    }

    fn set_privacy(
        &self,
        root: &Path,
        enabled: bool,
        current: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        let action = if enabled { "enable" } else { "disable" };
        if policy(root, action, current)? != Some(enabled) {
            return Err(io::Error::other("privacy policy was not saved"));
        }
        Ok(())
    }

    fn exists(&self, root: &Path) -> bool {
        root.join("memory.sparsebundle")
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir())
    }

    fn healthy(&self, root: &Path) -> bool {
        mounted(root, &root.join("memory")).unwrap_or(false)
            && lock(&self.0)
                .as_mut()
                .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    fn open(
        &self,
        root: &Path,
        require_authentication: bool,
        current: &dyn Fn() -> bool,
    ) -> io::Result<Mount> {
        let mount = root.join("memory");
        if mounted(root, &mount)? {
            return Err(io::Error::other("memory already mounted"));
        }
        let image = root.join("memory.sparsebundle");
        match image.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(io::Error::other("unexpected memory image")),
        }
        let mut watcher = lock(&self.0);
        if watcher.is_some() {
            return Err(io::Error::other("memory is already open"));
        }
        let (child, protection_enabled) = authenticate(root, require_authentication, current)?;
        *watcher = Some(child);
        if !mounted(root, &mount)? {
            return Err(io::Error::other("encrypted memory did not mount"));
        }
        fs::set_permissions(&mount, Permissions::from_mode(0o700))?;
        // Keep Spotlight from copying information out to its own index.
        let marker = mount.join(".metadata_never_index");
        if !marker.try_exists()? {
            fs::File::create_new(marker)?;
        }
        Ok(Mount {
            path: mount,
            protection_enabled,
        })
    }

    fn close(&self, root: &Path) -> io::Result<()> {
        let mount = root.join("memory");
        let mut watcher = lock(&self.0);
        if let Some(child) = watcher.take() {
            wait_for_eject(child)?;
        } else if mounted(root, &mount)?
            || root.join("memory.sparsebundle").try_exists()?
            // A timed-out helper may still be creating its first image.
            || root.join("memory.lock").try_exists()?
        {
            wait_for_eject(helper(root, "memory")?.arg("close").spawn()?)?;
        }
        if mounted(root, &mount)? {
            return Err(io::Error::other("encrypted memory remains mounted"));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn interrupted_attach(timeout: Duration, current: &dyn Fn() -> bool) -> io::ErrorKind {
        // The watcher finishes a delayed operation and observes EOF before
        // writing the marker. Killing it on timeout would skip that cleanup.
        let marker = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let child = Command::new("/bin/sh")
            .args([
                "-c",
                r#"sleep 0.1; read -r input || echo detached > "$1""#,
                "watcher",
            ])
            .arg(&marker)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let error = wait_for_ready(child, timeout, current).unwrap_err();
        assert_eq!(fs::read_to_string(&marker).unwrap(), "detached\n");
        fs::remove_file(marker).unwrap();
        error.kind()
    }

    #[test]
    fn timeout_releases_lease_and_waits_for_late_attach_cleanup() {
        assert_eq!(
            interrupted_attach(Duration::ZERO, &|| true),
            io::ErrorKind::TimedOut
        );
    }

    #[test]
    fn lock_during_attach_releases_the_lease_before_readiness() {
        let first = std::cell::Cell::new(true);
        assert_eq!(
            interrupted_attach(Duration::from_secs(2), &|| first.replace(false)),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn close_is_idempotent_and_does_not_accept_a_plain_directory_or_link() {
        let root = std::env::temp_dir().join(format!("memory-close-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, Permissions::from_mode(0o700)).unwrap();
        let mount = root.join("memory");
        let storage = MacStorage::default();
        for _ in 0..2 {
            storage.close(&root).unwrap();
        }
        fs::create_dir(&mount).unwrap();
        assert!(storage.open(&root, true, &|| true).is_err());
        assert!(storage.close(&root).is_err());
        fs::remove_dir(&mount).unwrap();
        std::os::unix::fs::symlink(&root, &mount).unwrap();
        assert!(storage.open(&root, true, &|| true).is_err());
        assert!(storage.close(&root).is_err());
        fs::remove_file(&mount).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
