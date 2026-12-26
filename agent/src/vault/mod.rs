//! A single authenticated storage lease at a time. The process that holds it owns
//! no records or database handles. All memory clients live in a disposable worker.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg(test)]
mod tests;

/// The policy the storage provider actually observed while opening this lease.
pub struct Mount {
    pub path: PathBuf,
    pub protection_enabled: bool,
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
    fn exists(&self, root: &Path) -> bool;
    /// Whether the authenticated lease, including its crash watcher, is still live.
    fn healthy(&self, root: &Path) -> bool;

    /// Require authentication if the supervisor or the current platform policy
    /// requires it. The latter can change while the profile is locked.
    /// Release the lease if a lock request supersedes this operation.
    /// # Errors
    /// Authentication was cancelled or the protected directory could not be opened.
    fn open(
        &self,
        root: &Path,
        require_authentication: bool,
        current: &dyn Fn() -> bool,
    ) -> io::Result<Mount>;
    /// Must be idempotent, including after a partial open or an earlier crash.
    /// # Errors
    /// The volume could not be proven closed.
    fn close(&self, root: &Path) -> io::Result<()>;
}

pub struct Vault<S: Storage> {
    root: PathBuf,
    storage: S,
    active: bool,
}

impl<S: Storage> Vault<S> {
    pub fn new(root: PathBuf, storage: S) -> Self {
        Self {
            root,
            storage,
            active: false,
        }
    }

    /// # Errors
    /// Refuses overlapping leases, including one whose cleanup failed.
    pub fn open(
        &mut self,
        require_authentication: bool,
        current: &dyn Fn() -> bool,
    ) -> io::Result<Mount> {
        if self.active {
            return Err(io::Error::other("memory is already open"));
        }
        self.active = true;
        match self
            .storage
            .open(&self.root, require_authentication, current)
        {
            Ok(mount) => Ok(mount),
            Err(error) => {
                self.close()?;
                Err(error)
            }
        }
    }

    /// # Errors
    /// A failure retains the lease to allow another lock attempt.
    pub fn close(&mut self) -> io::Result<()> {
        if self.active {
            self.storage.close(&self.root)?;
            self.active = false;
        }
        Ok(())
    }

    /// Eject a stale disk even if this supervisor did not open it.
    /// # Errors
    /// The platform could not confirm that memory is closed.
    pub fn recover(&mut self) -> io::Result<()> {
        self.storage.close(&self.root)?;
        self.active = false;
        Ok(())
    }
}

impl<S: Storage> Drop for Vault<S> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

// Set once during worker bootstrap, before the first settings or data store is opened.
static WORKER: OnceLock<PathBuf> = OnceLock::new();

#[must_use]
pub fn worker_root() -> Option<&'static Path> {
    WORKER.get().map(PathBuf::as_path)
}

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(unix)]
pub(crate) mod checkpoint;

#[cfg(unix)]
pub mod queue;

#[cfg(unix)]
pub mod service;
#[cfg(unix)]
pub mod worker;

#[cfg(unix)]
#[must_use]
pub(crate) fn worker_mount() -> Option<PathBuf> {
    worker_root().map(|root| root.join("memory"))
}
