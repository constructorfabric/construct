//! The old graph, raw prompts, settings and chats can mix work and personal
//! material. Preserve them in their own authenticated archive. Never attach
//! the legacy database to a new profile or infer ownership from UI labels.

use cap_std::{
    ambient_authority,
    fs::{Dir, Permissions, PermissionsExt},
};
use cap_tempfile::TempFile;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub(super) struct Legacy {
    data: PathBuf,
    config: PathBuf,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Pass {
    Copy,
    Remove,
}

fn directory(path: &Path) -> io::Result<Option<Dir>> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => Dir::open_ambient_dir(path, ambient_authority()).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Err(io::Error::other("unsafe legacy directory")),
    }
}

fn sync(dir: &Dir) -> io::Result<()> {
    dir.try_clone()?.into_std_file().sync_all()
}

fn subdir(parent: &Dir, name: &Path, pass: Pass) -> io::Result<Dir> {
    if pass == Pass::Copy && !parent.try_exists(name)? {
        parent.create_dir(name)?;
        sync(parent)?;
    }
    if !parent.symlink_metadata(name)?.is_dir() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    parent.open_dir(name)
}

fn stream(
    mut from: impl Read,
    mut to: impl Write,
    active: &mut impl FnMut() -> bool,
) -> io::Result<[u8; 32]> {
    let mut buffer = vec![0; 256 * 1024];
    let mut digest = Sha256::new();
    loop {
        if !active() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = from.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        to.write_all(&buffer[..n])?;
        digest.update(&buffer[..n]);
    }
    Ok(digest.finalize().into())
}

// Operate relative to pinned directories. Never follow a link or recreate a
// missing destination during cleanup. On retry a verified prefix can be reused.
fn visit(
    source: &Dir,
    dest: &Dir,
    pass: Pass,
    data_root: bool,
    active: &mut impl FnMut() -> bool,
) -> io::Result<()> {
    let entries = source.entries()?.collect::<io::Result<Vec<_>>>()?;
    for entry in entries {
        if !active() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let name = PathBuf::from(entry.file_name());
        let kind = entry.file_type()?;
        if data_root && name == Path::new("postgres-bin") && kind.is_dir() {
            continue;
        }
        if kind.is_dir() {
            let next = subdir(dest, &name, pass)?;
            visit(&source.open_dir(&name)?, &next, pass, false, active)?;
            if pass == Pass::Remove {
                source.remove_dir(&name)?;
            }
            continue;
        }
        if !kind.is_file() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let input = source.open(&name)?;
        let hash = if pass == Pass::Copy && !dest.try_exists(&name)? {
            let mut temp = TempFile::new(dest)?;
            let file = temp.as_file_mut();
            file.set_permissions(Permissions::from_mode(0o600))?;
            let hash = stream(input, &mut *file, active)?;
            file.sync_all()?;
            temp.replace(&name)?;
            hash
        } else {
            stream(input, io::sink(), active)?
        };
        if !dest.symlink_metadata(&name)?.is_file()
            || hash != stream(dest.open(&name)?, io::sink(), active)?
        {
            return Err(io::Error::other("archive verification failed"));
        }
        if pass == Pass::Remove {
            source.remove_file(&name)?;
        }
    }
    sync(if pass == Pass::Copy { dest } else { source })
}

impl Legacy {
    pub fn current() -> io::Result<Self> {
        Ok(Self {
            data: crate::records::data_dir()?,
            config: crate::settings::config_dir()?,
        })
    }

    pub fn needed(&self) -> io::Result<bool> {
        for path in [&self.data, &self.config] {
            if let Some(dir) = directory(path)? {
                for entry in dir.entries()? {
                    let entry = entry?;
                    if path != &self.data
                        || entry.file_name() != "postgres-bin"
                        || !entry.file_type()?.is_dir()
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    pub fn transfer(&self, mount: &Path, mut active: impl FnMut() -> bool) -> io::Result<()> {
        // The previous service must have stopped. Do not copy a live PostgreSQL cluster.
        if let Ok(pid) = fs::read_to_string(self.data.join("postgres/postmaster.pid"))
            && let Some(pid) = pid
                .lines()
                .next()
                .and_then(|s| s.parse().ok())
                .and_then(rustix::process::Pid::from_raw)
            && rustix::process::test_kill_process(pid).is_ok()
        {
            return Err(io::Error::other("previous database is running"));
        }
        let base = directory(mount)?.ok_or(io::ErrorKind::NotFound)?;
        let archive = subdir(&base, Path::new("earlier"), Pass::Copy)?;
        for pass in [Pass::Copy, Pass::Remove] {
            for (path, name) in [(&self.data, "data"), (&self.config, "config")] {
                if let Some(dir) = directory(path)? {
                    let to = subdir(&archive, Path::new(name), pass)?;
                    visit(&dir, &to, pass, name == "data", &mut active)?;
                }
            }
        }
        if self.needed()? {
            return Err(io::Error::other("legacy data changed during upgrade"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_copy_can_resume_and_does_not_remove_an_unverified_original() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::host::generate_token()?);
        let old = root.join("data");
        let mount = root.join("review");
        fs::create_dir_all(old.join("records"))?;
        fs::create_dir_all(old.join("postgres-bin"))?;
        fs::create_dir(&mount)?;
        fs::write(old.join("records/x"), "old data")?;
        fs::write(old.join("postgres-bin/p"), "binary")?;
        let legacy = Legacy {
            data: old.clone(),
            config: root.join("config"),
        };
        assert!(legacy.needed()?);
        let mut passes = 0;
        assert!(
            legacy
                .transfer(&mount, || {
                    passes += 1;
                    passes < 2
                })
                .is_err()
        );
        assert_eq!(fs::read(old.join("records/x"))?, b"old data");
        legacy.transfer(&mount, || true)?;
        assert_eq!(fs::read(mount.join("earlier/data/records/x"))?, b"old data");
        assert!(!legacy.needed()?);
        assert!(old.join("postgres-bin/p").exists());
        fs::create_dir_all(old.join("records"))?;
        fs::write(old.join("records/x"), "different")?;
        assert!(legacy.transfer(&mount, || true).is_err());
        assert_eq!(fs::read(old.join("records/x"))?, b"different");
        fs::remove_dir_all(root)
    }

    #[test]
    fn refuses_symlinks_and_preserves_every_original_on_failed_validation() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::host::generate_token()?);
        let legacy = Legacy {
            data: root.join("data"),
            config: root.join("config"),
        };
        fs::create_dir_all(&legacy.data)?;
        fs::create_dir(&legacy.config)?;
        fs::create_dir(root.join("review"))?;
        fs::write(legacy.data.join("chat"), "original")?;
        std::os::unix::fs::symlink(&legacy.data, legacy.config.join("escape"))?;
        assert!(legacy.transfer(&root.join("review"), || true).is_err());
        assert!(legacy.data.join("chat").exists());
        fs::remove_dir_all(root)
    }
}
