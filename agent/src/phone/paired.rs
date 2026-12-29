//! The phones that have paired: one file, `phones.json`, in the config directory.
//!
//! The file keeps a hash of each phone's token, never the token itself, so a copy of the file
//! cannot be used to talk to the agent. A file with a newer version or a field this agent does not
//! know is refused, not read as version 1 and rewritten without the field. It is user-only and
//! replaced in one step by `host::write_private`.
//!
//! **The reset marker.** While a phone is paired the file also keeps `reset`, a text that
//! changes each time everything about the person is erased (see `sync`). It is made with the
//! first phone and dropped with the last, and the erasure changes it instead of removing it. A
//! file from before it existed is read as before and gets one; a file with no phones has no
//! `reset`, so an older agent still reads it, but it refuses one that has the field.
//!
//! **The unpaired phones.** `unpaired-phones.json`, next to it, keeps the token hashes of the
//! phones that were removed, so that one that was away at that moment is still told when it comes
//! back (see the module above). It is a file of its own, which an older agent does not read. It
//! holds the newest [`MAX_UNPAIRED`] hashes, each for [`UNPAIRED_KEEP`] from its removal; one
//! that cannot be read counts as empty, since it must not stop the phones that are paired.
//!
//! The phones live in this file, next to the certificate, and not in `settings.json`: the settings
//! file is read and rewritten by the app's settings commands and holds the model key, while this
//! one holds what proves a phone, and only the pairing code writes it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use super::Error;
use crate::host::write_private;

/// File name inside the config directory.
pub const FILE_NAME: &str = "phones.json";
const VERSION: u32 = 1;
/// File of the removed phones, inside the config directory.
pub const UNPAIRED_FILE_NAME: &str = "unpaired-phones.json";
const UNPAIRED_VERSION: u32 = 2;
/// How many removed phones are remembered.
const MAX_UNPAIRED: usize = 64;
/// How long a removed phone is still told that it was unpaired, from its removal.
pub const UNPAIRED_KEEP: Duration = Duration::from_hours(30 * 24);
/// The longest phone name that is kept, in characters.
const MAX_NAME: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Phone {
    /// Names the phone to the app, for Unpair. It is random and has nothing to do with the token.
    id: String,
    name: String,
    token_hash: String,
    paired_at: u64,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Content {
    version: u32,
    phones: Vec<Phone>,
    reset: Option<String>,
}

impl Default for Content {
    fn default() -> Self {
        Self {
            version: VERSION,
            phones: Vec::new(),
            reset: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Removed {
    token_hash: String,
    removed_at: u64,
}

impl Removed {
    fn until(&self) -> u64 {
        self.removed_at.saturating_add(UNPAIRED_KEEP.as_secs())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Unpaired {
    version: u32,
    phones: Vec<Removed>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnpairedHashes {
    version: u32,
    token_hashes: Vec<String>,
}

/// What the app may know of a paired phone: never the token or its hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PhoneInfo {
    pub id: String,
    pub name: String,
    /// Seconds since the Unix epoch.
    pub paired_at: u64,
}

impl From<&Phone> for PhoneInfo {
    fn from(phone: &Phone) -> Self {
        Self {
            id: phone.id.clone(),
            name: phone.name.clone(),
            paired_at: phone.paired_at,
        }
    }
}

/// The paired phones, in memory and in the file.
pub struct Paired {
    path: PathBuf,
    unpaired_path: PathBuf,
    phones: Mutex<Kept>,
    /// The id of each phone that was unpaired, for the channels it has open.
    revoked: broadcast::Sender<String>,
}

/// What the file holds.
#[derive(Clone, Default)]
struct Kept {
    phones: Vec<Phone>,
    reset: Option<String>,
    /// The removed phones, oldest first.
    unpaired: Vec<Removed>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn read_unpaired(path: &Path) -> Vec<Removed> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    if let Ok(content) = serde_json::from_slice::<Unpaired>(&bytes) {
        return if content.version == UNPAIRED_VERSION {
            content.phones
        } else {
            Vec::new()
        };
    }
    serde_json::from_slice::<UnpairedHashes>(&bytes)
        .ok()
        .filter(|content| content.version == VERSION)
        .map_or_else(Vec::new, |content| {
            let removed_at = now_secs();
            content
                .token_hashes
                .into_iter()
                .map(|token_hash| Removed {
                    token_hash,
                    removed_at,
                })
                .collect()
        })
}

fn write_unpaired(path: &Path, phones: &[Removed]) -> Result<(), Error> {
    let content = Unpaired {
        version: UNPAIRED_VERSION,
        phones: phones.to_vec(),
    };
    let data = serde_json::to_vec(&content).map_err(|_| Error::Storage)?;
    write_private(path, &data).map_err(|_| Error::Storage)
}

fn new_marker() -> Result<String, Error> {
    crate::host::generate_token().map_err(|_| Error::Random)
}

fn new_id() -> Result<String, Error> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(hex::encode(bytes))
}

fn write_phones(path: &Path, kept: &Kept) -> Result<(), Error> {
    let mut content = serde_json::json!({"version": VERSION, "phones": kept.phones});
    // With no phone there is no marker, and the file stays as an older agent writes it.
    if let (Some(reset), false) = (&kept.reset, kept.phones.is_empty()) {
        content["reset"] = serde_json::Value::String(reset.clone());
    }
    let data = serde_json::to_vec(&content).map_err(|_| Error::Storage)?;
    write_private(path, &data).map_err(|_| Error::Storage)
}

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// The name a phone gave itself, or a plain one when it is empty or has a control character.
fn clean_name(name: &str) -> String {
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() || name.chars().any(char::is_control) {
        "Phone".to_owned()
    } else {
        name
    }
}

impl Paired {
    /// Read the file in `dir`; a missing file is an empty list.
    ///
    /// # Errors
    /// Fails when the file exists and cannot be read or understood: the agent does not start
    /// with an empty list over a file it could not read, nor over one of a newer format.
    pub fn load(dir: &Path) -> Result<Self, Error> {
        let path = dir.join(FILE_NAME);
        let mut kept = match fs::read(&path) {
            Ok(bytes) => {
                let content =
                    serde_json::from_slice::<Content>(&bytes).map_err(|_| Error::Storage)?;
                // A file of a newer format is not read and rewritten as this one: fields would be lost.
                if content.version != VERSION {
                    return Err(Error::Storage);
                }
                Kept {
                    phones: content.phones,
                    reset: content.reset,
                    unpaired: Vec::new(),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Kept::default(),
            Err(_) => return Err(Error::Storage),
        };
        let unpaired_path = dir.join(UNPAIRED_FILE_NAME);
        let now = now_secs();
        kept.unpaired = read_unpaired(&unpaired_path);
        kept.unpaired.retain(|removed| removed.until() > now);
        if kept.phones.is_empty() {
            kept.reset = None;
        } else if kept.reset.is_none() {
            // A file from before the marker: the phones get one now, and the same one after a
            // restart. When it cannot be written the phones simply see a new one at the next start.
            kept.reset = Some(new_marker()?);
            let _ = write_phones(&path, &kept);
        }
        Ok(Self {
            path,
            unpaired_path,
            phones: Mutex::new(kept),
            revoked: broadcast::channel(16).0,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.phones.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Add a phone and give back its token, which is shown to the phone once.
    ///
    /// # Errors
    /// Fails when the token cannot be made or the file cannot be written.
    pub fn add(&self, name: &str) -> Result<String, Error> {
        let token = crate::host::generate_token().map_err(|_| Error::Random)?;
        let phone = Phone {
            id: new_id()?,
            name: clean_name(name),
            token_hash: hash_token(&token),
            paired_at: now_secs(),
        };
        let mut kept = self.lock();
        let mut next = kept.clone();
        next.phones.push(phone);
        if next.reset.is_none() {
            next.reset = Some(new_marker()?);
        }
        write_phones(&self.path, &next)?;
        *kept = next;
        Ok(token)
    }

    /// The paired phones, oldest first.
    #[must_use]
    pub fn list(&self) -> Vec<PhoneInfo> {
        self.lock().phones.iter().map(PhoneInfo::from).collect()
    }

    /// A page in stable id order. Deleting a phone cannot change the cursor for the next page.
    pub(super) fn page(&self, after: Option<&str>, limit: usize) -> Vec<PhoneInfo> {
        let kept = self.lock();
        let mut matching: Vec<_> = kept
            .phones
            .iter()
            .filter(|phone| after.is_none_or(|id| phone.id.as_str() > id))
            .collect();
        matching.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        matching
            .into_iter()
            .take(limit)
            .map(PhoneInfo::from)
            .collect()
    }

    /// The id of the phone that owns `token`.
    #[must_use]
    pub fn id_of(&self, token: &str) -> Option<String> {
        let hash = hash_token(token);
        self.lock()
            .phones
            .iter()
            .find(|p| p.token_hash == hash)
            .map(|p| p.id.clone())
    }

    /// Whether the phone with this id is still paired.
    #[must_use]
    pub fn has_id(&self, id: &str) -> bool {
        self.lock().phones.iter().any(|p| p.id == id)
    }

    /// Whether `token` is the one of a phone that was removed and is still told so.
    #[must_use]
    pub fn was_unpaired(&self, token: &str) -> bool {
        let hash = hash_token(token);
        let now = now_secs();
        self.lock()
            .unpaired
            .iter()
            .any(|removed| removed.token_hash == hash && removed.until() > now)
    }

    /// Whether any removed phone may still have to be told.
    #[must_use]
    pub fn has_unpaired(&self) -> bool {
        self.unpaired_until().is_some()
    }

    /// When the last removed phone stops being told; `None` when none is told any more.
    #[must_use]
    pub fn unpaired_until(&self) -> Option<SystemTime> {
        let now = now_secs();
        self.lock()
            .unpaired
            .iter()
            .map(Removed::until)
            .filter(|until| *until > now)
            .max()
            .map(|until| UNIX_EPOCH + Duration::from_secs(until))
    }

    /// Hear the id of every phone that is unpaired from now on.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.revoked.subscribe()
    }

    /// Unpair the phone with this id; `false` when there is none. Its channels are told at once.
    ///
    /// # Errors
    /// Fails when the file cannot be written; then the phone stays paired.
    pub fn remove(&self, id: &str) -> Result<bool, Error> {
        let mut kept = self.lock();
        let Some(at) = kept.phones.iter().position(|p| p.id == id) else {
            return Ok(false);
        };
        let mut next = kept.clone();
        let phone = next.phones.remove(at);
        if next.phones.is_empty() {
            next.reset = None;
        }
        let now = now_secs();
        next.unpaired.retain(|removed| removed.until() > now);
        next.unpaired.push(Removed {
            token_hash: phone.token_hash,
            removed_at: now,
        });
        let excess = next.unpaired.len().saturating_sub(MAX_UNPAIRED);
        next.unpaired.drain(..excess);
        // Remembered first: a phone that is removed and not remembered would never learn of it.
        write_unpaired(&self.unpaired_path, &next.unpaired)?;
        write_phones(&self.path, &next)?;
        *kept = next;
        // No receiver is fine: the phone has no channel open.
        let _ = self.revoked.send(id.to_owned());
        Ok(true)
    }

    /// The reset marker the phones see; `None` when no phone is paired.
    #[must_use]
    pub fn reset_marker(&self) -> Option<String> {
        self.lock().reset.clone()
    }

    /// Give the phones a new reset marker, which tells each of them to empty itself. With no
    /// phone paired there is nothing to tell and nothing changes.
    ///
    /// # Errors
    /// Fails when the marker cannot be made or the file cannot be written; then the marker stays.
    pub fn renew_reset(&self) -> Result<(), Error> {
        let mut kept = self.lock();
        if kept.phones.is_empty() {
            return Ok(());
        }
        let mut next = kept.clone();
        next.reset = Some(new_marker()?);
        write_phones(&self.path, &next)?;
        *kept = next;
        Ok(())
    }

    /// How many phones are paired.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().phones.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
