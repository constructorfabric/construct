#![allow(clippy::unwrap_used)]
use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Fake {
    mounted: Mutex<Option<Space>>,
    deny: bool,
    busy: bool,
}
impl Storage for Fake {
    fn exists(&self, _: &Path, _: Space) -> bool {
        true
    }
    fn healthy(&self, _: &Path, space: Space) -> bool {
        *self.mounted.lock().unwrap() == Some(space)
    }

    fn open(&self, root: &Path, space: Space) -> io::Result<PathBuf> {
        if self.deny {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        assert!(self.mounted.lock().unwrap().replace(space).is_none());
        Ok(root.join(space.name()))
    }
    fn close(&self, _: &Path, space: Space) -> io::Result<()> {
        if self.busy {
            return Err(io::Error::other("busy"));
        }
        let mut current = self.mounted.lock().unwrap();
        if *current == Some(space) {
            *current = None;
        }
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
    assert!(vault.open(Space::Work).is_err());
    assert!(vault.active.is_none());
}

#[test]
fn unmount_failure_blocks_switch_until_cleanup() {
    let mut vault = Vault::new("test".into(), Fake::default());
    vault.open(Space::Work).unwrap();
    vault.storage.busy = true;
    assert!(vault.close().is_err());
    assert!(vault.open(Space::Personal).is_err());
    vault.storage.busy = false;
    vault.close().unwrap();
    assert_eq!(
        vault.open(Space::Personal).unwrap(),
        Path::new("test/personal")
    );
}

#[test]
fn invalid_and_missing_spaces_never_default_to_work() {
    for input in ["null", r#""Work""#, r#""../work""#] {
        assert!(serde_json::from_str::<Space>(input).is_err());
    }
}
