//! Attach one encrypted APFS sparse bundle. The short-lived native helper
//! performs authentication and supplies the secret directly to hdiutil.
use super::{Space, Storage};
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct MacStorage;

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

fn authenticate(root: &Path, space: Space) -> io::Result<()> {
    let helper = std::env::current_exe()?.with_file_name("construct-memory");
    let mut child = Command::new(helper)
        .arg(root)
        .arg(space.name())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return match status.code() {
                Some(0) => Ok(()),
                Some(77) => Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "memory authentication did not succeed",
                )),
                _ => Err(io::Error::other("could not open encrypted memory")),
            };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    child.wait()?;
    Err(io::ErrorKind::TimedOut.into())
}

impl Storage for MacStorage {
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
        authenticate(root, space)?;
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
        if !mounted(root, &mount)? {
            return Ok(());
        }
        let status = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet"])
            .arg(&mount)
            .stdin(Stdio::null())
            .status()?;
        if !status.success() || mounted(root, &mount)? {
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
        for _ in 0..2 {
            MacStorage.close(&root, Space::Work).unwrap();
        }
        fs::create_dir(&mount).unwrap();
        assert!(MacStorage.open(&root, Space::Work).is_err());
        assert!(MacStorage.close(&root, Space::Work).is_err());
        fs::remove_dir(&mount).unwrap();
        std::os::unix::fs::symlink(&root, &mount).unwrap();
        assert!(MacStorage.open(&root, Space::Work).is_err());
        assert!(MacStorage.close(&root, Space::Work).is_err());
        fs::remove_file(&mount).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
