//! Attach one encrypted APFS sparse bundle. A native helper watches the lease,
//! performs authentication and supplies the secret directly to hdiutil.
use super::{Space, Storage};
use crate::sync::lock;
use std::fs::{self, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct MacStorage(Mutex<Option<(Space, Child)>>);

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

fn authenticate(root: &Path, space: Space) -> io::Result<Child> {
    let mut child = helper(root, space.name())?
        .arg("open")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut ready = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut byte = [0];
        if ready.read_exact(&mut byte).is_ok() {
            let _ = tx.send(byte[0]);
        }
    });
    match rx.recv_timeout(Duration::from_secs(90)) {
        Ok(1) => Ok(child),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let _ = child.kill();
            child.wait()?;
            Err(io::ErrorKind::TimedOut.into())
        }
        _ => {
            drop(child.stdin.take());
            if child.wait()?.code() == Some(77) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "memory authentication did not succeed",
                ));
            }
            Err(io::Error::other("could not open encrypted memory"))
        }
    }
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

    fn exists(&self, root: &Path, space: Space) -> bool {
        root.join(format!("{}.sparsebundle", space.name()))
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir())
    }

    fn healthy(&self, root: &Path, space: Space) -> bool {
        mounted(root, &root.join(space.name())).unwrap_or(false)
            && lock(&self.0).as_mut().is_some_and(|(current, child)| {
                *current == space && matches!(child.try_wait(), Ok(None))
            })
    }

    fn open(&self, root: &Path, space: Space) -> io::Result<PathBuf> {
        let mount = root.join(space.name());
        if mounted(root, &mount)? {
            return Err(io::Error::other("memory already mounted"));
        }
        let image = root.join(format!("{}.sparsebundle", space.name()));
        match image.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(io::Error::other("unexpected memory image")),
        }
        let mut watcher = lock(&self.0);
        if watcher.is_some() {
            return Err(io::Error::other("another memory space is open"));
        }
        *watcher = Some((space, authenticate(root, space)?));
        if !mounted(root, &mount)? {
            return Err(io::Error::other("encrypted memory did not mount"));
        }
        fs::set_permissions(&mount, Permissions::from_mode(0o700))?;
        // Keep Spotlight from copying information out to its own index.
        let marker = mount.join(".metadata_never_index");
        if !marker.try_exists()? {
            fs::File::create_new(marker)?;
        }
        Ok(mount)
    }

    fn close(&self, root: &Path, space: Space) -> io::Result<()> {
        let mount = root.join(space.name());
        let mut watcher = lock(&self.0);
        if let Some((_, child)) = watcher.take_if(|(active, _)| *active == space) {
            wait_for_eject(child)?;
        } else if mounted(root, &mount)?
            || root
                .join(format!("{}.sparsebundle", space.name()))
                .try_exists()?
        {
            wait_for_eject(helper(root, space.name())?.arg("close").spawn()?)?;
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

    #[test]
    fn close_is_idempotent_and_does_not_accept_a_plain_directory_or_link() {
        let root = std::env::temp_dir().join(format!("memory-close-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, Permissions::from_mode(0o700)).unwrap();
        let mount = root.join("work");
        let storage = MacStorage::default();
        for _ in 0..2 {
            storage.close(&root, Space::Work).unwrap();
        }
        fs::create_dir(&mount).unwrap();
        assert!(storage.open(&root, Space::Work).is_err());
        assert!(storage.close(&root, Space::Work).is_err());
        fs::remove_dir(&mount).unwrap();
        std::os::unix::fs::symlink(&root, &mount).unwrap();
        assert!(storage.open(&root, Space::Work).is_err());
        assert!(storage.close(&root, Space::Work).is_err());
        fs::remove_file(&mount).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
