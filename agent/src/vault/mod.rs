//! A single authenticated storage lease at a time. The process that holds it owns
//! no records or database handles. All memory clients live in a disposable worker.
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Space {
    Work,
    Personal,
    /// Read-only in the agent. No worker, model, MCP or phone endpoint.
    Review,
}

impl Space {
    pub const ALL: [Self; 3] = [Self::Work, Self::Personal, Self::Review];
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Personal => "personal",
            Self::Review => "review",
        }
    }
}

/// Backends enforce authentication according to the protected policy and
/// never return an unencrypted root. Default to requiring authentication.
pub trait Storage: Send + Sync {
    /// None means the user has not chosen a policy on this device yet.
    /// # Errors
    /// The platform could not establish which policy applies.
    fn privacy(&self, _root: &Path) -> io::Result<Option<bool>> {
        Ok(Some(true))
    }

    /// # Errors
    /// The user cancelled authentication or the policy could not be updated.
    fn set_privacy(
        &self,
        _root: &Path,
        _enabled: bool,
        _current: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Whether the persistent encrypted container exists, independent of lock state.
    fn exists(&self, root: &Path, space: Space) -> bool;
    /// Whether the authenticated lease, including its crash watcher, is still live.
    fn healthy(&self, root: &Path, space: Space) -> bool;

    /// # Errors
    /// Authentication was cancelled or the protected directory could not be opened.
    fn open(&self, root: &Path, space: Space) -> io::Result<PathBuf>;
    /// Must be idempotent, including after a partial open or an earlier crash.
    /// # Errors
    /// The volume could not be proven closed.
    fn close(&self, root: &Path, space: Space) -> io::Result<()>;
}

pub struct Vault<S: Storage> {
    root: PathBuf,
    storage: S,
    active: Option<Space>,
}

impl<S: Storage> Vault<S> {
    pub fn new(root: PathBuf, storage: S) -> Self {
        Self {
            root,
            storage,
            active: None,
        }
    }

    /// # Errors
    /// Refuses overlapping leases, including one whose cleanup failed.
    pub fn open(&mut self, space: Space) -> io::Result<PathBuf> {
        if self.active.is_some() {
            return Err(io::Error::other("close the current space first"));
        }
        self.active = Some(space);
        match self.storage.open(&self.root, space) {
            Ok(path) => Ok(path),
            Err(error) => {
                self.close()?;
                Err(error)
            }
        }
    }

    /// # Errors
    /// A failure retains the lease to allow another lock attempt.
    pub fn close(&mut self) -> io::Result<()> {
        if let Some(space) = self.active {
            self.storage.close(&self.root, space)?;
            self.active = None;
        }
        Ok(())
    }

    /// Recover stale mounts before accepting any unlock.
    /// # Errors
    /// One or more volumes remained accessible.
    pub fn recover(&mut self) -> io::Result<()> {
        let active = self.active;
        let mut result = self.close();
        for space in Space::ALL {
            if Some(space) != active {
                result = result.and(self.storage.close(&self.root, space));
            }
        }
        result
    }
}

impl<S: Storage> Drop for Vault<S> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

// Set once during worker bootstrap, before the first settings or data store is opened.
static WORKER: OnceLock<(PathBuf, Space)> = OnceLock::new();

#[must_use]
pub fn worker_root() -> Option<&'static Path> {
    WORKER.get().map(|(root, _)| root.as_path())
}

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(unix)]
pub mod queue;

#[cfg(unix)]
pub mod service;
#[cfg(unix)]
pub mod worker;

#[must_use]
pub(crate) fn worker_mount() -> Option<PathBuf> {
    WORKER.get().map(|(root, space)| root.join(space.name()))
}

#[cfg(unix)]
mod routes;
#[cfg(unix)]
pub(crate) use routes::allows;

#[cfg(unix)]
mod migration;
