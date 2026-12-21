//! Lease cleanup after authentication, ejection and recovery failures.

#![allow(clippy::unwrap_used)]
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
struct Fake {
    mounted: AtomicBool,
    deny: bool,
    busy: bool,
}
impl Storage for Fake {
    fn exists(&self, _: &Path) -> bool {
        true
    }
    fn healthy(&self, _: &Path) -> bool {
        self.mounted.load(Ordering::SeqCst)
    }

    fn open(
        &self,
        root: &Path,
        require_authentication: bool,
        _: &dyn Fn() -> bool,
    ) -> io::Result<Mount> {
        if self.deny {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        assert!(!self.mounted.swap(true, Ordering::SeqCst));
        Ok(Mount {
            path: root.join("memory"),
            protection_enabled: require_authentication,
        })
    }
    fn close(&self, _: &Path) -> io::Result<()> {
        if self.busy {
            return Err(io::Error::other("busy"));
        }
        self.mounted.store(false, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn failed_authentication_closes_any_partial_mount() {
    let mut vault = Vault::new(
        "test".into(),
        Fake {
            deny: true,
            ..Fake::default()
        },
    );
    assert!(vault.open(true, &|| true).is_err());
    assert!(!vault.active);
}

#[test]
fn unmount_failure_blocks_reopening_until_cleanup() {
    let mut vault = Vault::new("test".into(), Fake::default());
    vault.open(true, &|| true).unwrap();
    vault.storage.busy = true;
    assert!(vault.close().is_err());
    assert!(vault.open(true, &|| true).is_err());
    vault.storage.busy = false;
    vault.close().unwrap();
    assert_eq!(
        vault.open(true, &|| true).unwrap().path,
        Path::new("test/memory")
    );
}

#[test]
fn recovery_ejects_a_stale_volume_even_without_an_active_lease() {
    let storage = Fake::default();
    storage.mounted.store(true, Ordering::SeqCst);
    let mut vault = Vault::new("test".into(), storage);
    vault.recover().unwrap();
    assert!(!vault.storage.healthy(&vault.root));
    assert!(vault.open(true, &|| true).is_ok());
    assert!(vault.open(true, &|| true).is_err());
}
