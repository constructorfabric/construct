//! The platform controls authentication. Only the idle interval can be read
//! from or changed by editing an ordinary preferences file.
use super::Storage;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const FILE: &str = "idle-minutes";
const DEFAULT: u8 = 10;

fn valid(minutes: u8) -> bool {
    matches!(minutes, 1 | 5 | 10 | 30 | 60)
}

fn read_minutes(root: &Path) -> u8 {
    let mut text = String::new();
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(FILE))
        .ok()
        .filter(|file| file.metadata().is_ok_and(|m| m.is_file() && m.len() <= 2))
        .and_then(|file| file.take(3).read_to_string(&mut text).ok())
        .and_then(|_| text.parse::<u8>().ok())
        .filter(|&minutes| valid(minutes))
        .unwrap_or(DEFAULT)
}

fn write_minutes(root: &Path, minutes: u8) -> io::Result<()> {
    crate::host::write_private(&root.join(FILE), minutes.to_string().as_bytes())
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    enabled: bool,
    minutes: u8,
}

impl Update {
    pub(super) fn parse(body: &str) -> Option<Self> {
        serde_json::from_str::<Self>(body)
            .ok()
            .filter(|change| valid(change.minutes))
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub(super) struct Privacy {
    pub(super) enabled: bool,
    minutes: u8,
    pub(super) asked: bool,
}

impl Default for Privacy {
    fn default() -> Self {
        Self::initial(Ok(None), DEFAULT)
    }
}

impl Privacy {
    fn initial(policy: io::Result<Option<bool>>, minutes: u8) -> Self {
        // A policy read error must never offer a first-run opt-out.
        let policy = policy.unwrap_or(Some(true));
        let asked = policy.is_some();
        Self {
            enabled: policy.unwrap_or(true),
            minutes: if asked { minutes } else { DEFAULT },
            asked,
        }
    }

    pub(super) fn load(storage: &impl Storage, root: &Path) -> Self {
        Self::initial(storage.privacy(root), read_minutes(root))
    }

    pub(super) fn first_choice(self, update: Update) -> bool {
        !self.asked && update.minutes == DEFAULT
    }

    /// Whether the session has to end. A first start has no choice of the person yet, so no idle
    /// interval either: a computer nobody has touched for a while must not stop it.
    pub(super) fn expired(self, screen_locked: bool, idle_seconds: Option<u64>) -> bool {
        screen_locked
            || self.asked
                && self.enabled
                && idle_seconds.is_some_and(|elapsed| elapsed >= u64::from(self.minutes) * 60)
    }

    pub(super) fn change(
        self,
        root: &Path,
        update: Update,
        current: &dyn Fn() -> bool,
        authorize: impl FnOnce(bool, &dyn Fn() -> bool) -> io::Result<()>,
    ) -> io::Result<Self> {
        if !current() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if !self.asked || self.enabled != update.enabled {
            authorize(update.enabled, current)?;
        }
        if !current() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if self.minutes != update.minutes {
            write_minutes(root, update.minutes)?;
        }
        Ok(Self {
            enabled: update.enabled,
            minutes: update.minutes,
            asked: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unanswered_policy_can_be_set_before_unlock() {
        let first = Privacy::initial(Ok(None), 60);
        assert!(first.enabled && !first.asked);
        assert_eq!(first.minutes, 10);
        let not_now = Update {
            enabled: false,
            minutes: 10,
        };
        assert!(first.first_choice(not_now));
        assert!(!first.first_choice(Update {
            minutes: 5,
            ..not_now
        }));
        for protected in [
            Privacy::initial(Ok(Some(true)), 10),
            Privacy::initial(Err(io::ErrorKind::PermissionDenied.into()), 10),
        ] {
            assert!(protected.asked && protected.enabled);
            assert!(!protected.first_choice(not_now));
        }
        let off = Privacy::initial(Ok(Some(false)), 10);
        assert!(off.asked && !off.enabled);
        assert!(!off.first_choice(not_now));
    }

    #[test]
    fn timeout_is_inclusive_and_screen_lock_is_unconditional() {
        for minutes in [1, 5, 10, 30, 60] {
            let seconds = u64::from(minutes) * 60;
            let mut policy = Privacy::initial(Ok(Some(true)), minutes);
            assert!(!policy.expired(false, Some(seconds - 1)));
            assert!(policy.expired(false, Some(seconds)));
            assert!(policy.expired(true, None));
            policy.enabled = false;
            assert!(!policy.expired(false, Some(u64::MAX)));
            assert!(policy.expired(true, None));
        }
        let first = Privacy::initial(Ok(None), 10);
        assert!(!first.expired(false, Some(u64::MAX)));
        assert!(first.expired(true, None));
    }

    #[test]
    fn first_confirmation_and_toggles_are_authorized_but_idle_updates_are_local() -> io::Result<()>
    {
        let root = std::env::temp_dir().join(crate::host::generate_token()?);
        fs::create_dir(&root)?;
        let choice = Update {
            enabled: true,
            minutes: 10,
        };
        let denied = |_: bool, _: &dyn Fn() -> bool| Err(io::ErrorKind::PermissionDenied.into());
        assert!(
            Privacy::default()
                .change(&root, choice, &|| true, denied)
                .is_err()
        );
        let enabled = Privacy::default().change(&root, choice, &|| true, |on, _| {
            assert!(on);
            Ok(())
        })?;
        assert!(enabled.asked && enabled.enabled);
        let later = enabled.change(
            &root,
            Update {
                minutes: 5,
                ..choice
            },
            &|| true,
            denied,
        )?;
        assert_eq!(read_minutes(&root), 5);
        let disable = Update {
            enabled: false,
            minutes: 30,
        };
        assert!(later.change(&root, disable, &|| true, denied).is_err());
        assert_eq!(read_minutes(&root), 5);
        let lock = std::cell::Cell::new(false);
        let result = later.change(&root, disable, &|| !lock.get(), |on, active| {
            assert!(!on && active());
            lock.set(true);
            assert!(!active());
            Ok(())
        });
        assert!(result.is_err_and(|e| e.kind() == io::ErrorKind::Interrupted));
        assert_eq!(read_minutes(&root), 5);
        fs::remove_dir_all(root)
    }

    #[test]
    fn a_plain_file_can_only_choose_a_bounded_idle_interval() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::host::generate_token()?);
        fs::create_dir(&root)?;
        assert_eq!(read_minutes(&root), 10);
        for invalid in ["0", "61", "-1", r#"{"enabled":false,"minutes":60}"#] {
            fs::write(root.join(FILE), invalid)?;
            assert_eq!(read_minutes(&root), 10);
        }
        write_minutes(&root, 30)?;
        assert_eq!(read_minutes(&root), 30);
        fs::remove_dir_all(root)
    }
}
