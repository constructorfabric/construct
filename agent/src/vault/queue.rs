//! Locked collection for the line-oriented connectors. The supervisor keeps an
//! in-memory recipient public key, never one read from an untrusted sidecar.
//! It retains only hashed paths and offsets between passes. On supervisor restart
//! the ordinary follower catches up at unlock, including any existing boxes.
//! Snapshot sources require scratch space and wait for the encrypted mount.
use crate::host::{generate_token, write_private};
use crate::records::{FileSink, Sink, sync_dir};
use crate::settings::Settings;
use connectors::{Line, Parsed, Record, Registry, Tool, for_each_line};
use crypto_box::{PublicKey, SecretKey, aead::OsRng};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

const KEY: &str = ".queue-key";
const PENDING: &str = "queue-pending";
const REVIEW: &str = "queue-review";
const MAX_BATCH: u64 = 128 << 20;

pub(super) struct Collector {
    sources: Vec<&'static str>,
    recipient: PublicKey,
    offsets: BTreeMap<[u8; 32], u64>,
}

fn inbox(root: &Path) -> PathBuf {
    root.join("memory-inbox")
}

pub(crate) fn excluded_folders(root: &Path) -> Vec<PathBuf> {
    // Claude's project logs outlive the working folders. Skip sessions from
    // before encryption and from previous development mounts as well.
    let vaults = root.parent().unwrap_or(root);
    [
        vaults.with_file_name("construct"),
        vaults.join("work/data/construct"),
        vaults.join("personal/data/construct"),
        vaults.join("review/data/construct"),
        vaults.join("memory/data/construct"),
        root.join("memory/data/construct"),
    ]
    .into_iter()
    .flat_map(|data| crate::workspace::agent_session_folders(&data))
    .collect()
}

fn sources(mount: &Path) -> io::Result<Vec<&'static str>> {
    let settings = Settings::open(&mount.join("config/construct"))?;
    Ok(Registry::builtin()
        .iter()
        .map(Tool::name)
        .filter(|name| settings.collects(name))
        .collect())
}

fn private_dir(path: &Path) -> io::Result<()> {
    if !path.try_exists()? {
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    if !path.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("unsafe queue directory"));
    }
    Ok(())
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("invalid queue file"));
    }
    let mut bytes = Vec::new();
    if file.take(limit + 1).read_to_end(&mut bytes)? as u64 > limit {
        return Err(io::Error::other("queue file too large"));
    }
    Ok(bytes)
}

fn secret(mount: &Path) -> io::Result<SecretKey> {
    let bytes = Zeroizing::new(read(&mount.join(KEY), 32)?);
    SecretKey::from_slice(&bytes).map_err(|_| io::Error::other("invalid queue key"))
}

fn batches(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|ext| ext == "box")
        {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

fn hash(path: &str) -> [u8; 32] {
    Sha256::digest(path.as_bytes()).into()
}

impl Collector {
    /// Capture consent after the worker stops. Do not retain the settings
    /// object, profile or secret key after the volume is unmounted.
    pub(super) fn begin(mount: &Path) -> io::Result<Option<Self>> {
        let sources = sources(mount)?;
        if sources.is_empty() {
            return Ok(None);
        }
        let recipient = secret(mount)?.public_key();
        let progress = FileSink::new(&mount.join("data/construct")).load_progress()?;
        let offsets = progress
            .files
            .into_iter()
            .map(|(path, at)| (hash(&path), at.offset))
            .collect();
        Ok(Some(Self {
            sources,
            recipient,
            offsets,
        }))
    }

    pub(super) fn collect(&mut self, root: &Path) -> io::Result<()> {
        let dir = inbox(root);
        let home = crate::ipc::absolute_env_path("HOME").ok_or(io::ErrorKind::NotFound)?;
        let registry = Registry::builtin_apart(&excluded_folders(root));
        let mut result = Ok(());
        for tool in registry.iter() {
            if !self.sources.contains(&tool.name()) {
                continue;
            }
            let files = match tool.find_files(&tool.root(&home)) {
                Ok(listing) => listing.files,
                Err(error) => {
                    result = Err(error);
                    continue;
                }
            };
            for file in files {
                if let Err(e) = self.scan(&dir, tool, &file) {
                    result = Err(e);
                }
            }
        }
        result
    }

    fn write(&self, dir: &Path, records: &[Record]) -> io::Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let plain = Zeroizing::new(serde_json::to_vec(records)?);
        let sealed = self
            .recipient
            .seal(&mut OsRng, &plain)
            .map_err(|_| io::Error::other("cannot seal records"))?;
        if sealed.len() as u64 > MAX_BATCH {
            return Err(io::Error::other("oversized encrypted batch"));
        }
        let time = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let name = format!("{time:032x}-{}.box", generate_token()?);
        write_private(&dir.join(name), &sealed)?;
        sync_dir(dir)
    }

    fn scan(&mut self, dir: &Path, tool: &dyn Tool, path: &Path) -> io::Result<()> {
        let id = hash(&path.to_string_lossy());
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Ok(());
        }
        let offset = match self.offsets.get(&id) {
            Some(&at) if at == meta.len() => return Ok(()),
            Some(&at) if at < meta.len() => at,
            None if meta
                .modified()?
                .elapsed()
                .is_ok_and(|age| age > Duration::from_hours(30 * 24)) =>
            {
                return Ok(());
            }
            _ => 0,
        };
        // Reconstruct context from the source when it grows. Never retain a
        // session name or project folder in a persistent locked checkpoint.
        let mut state = tool.open_file(path);
        let mut records = Vec::new();
        let mut size = 0;
        let mut failure = None;
        let end = for_each_line(path, 0, |line, pos| {
            if let Line::Text(text) = line
                && let Parsed::Record(record) = tool.parse_line(&mut state, &text)
                && pos > offset
            {
                if let Record::Turn(turn) = &record {
                    records.push(Record::Mark(turn.mark()));
                }
                records.push(record);
                size += text.len();
                if size >= 1024 * 1024 || records.len() >= 256 {
                    if let Err(error) = self.write(dir, &records) {
                        failure = Some(error);
                        return false;
                    }
                    records.clear();
                    size = 0;
                }
            }
            true
        })?;
        if let Some(e) = failure {
            return Err(e);
        }
        self.write(dir, &records)?;
        self.offsets.insert(id, end);
        Ok(())
    }
}

fn permitted(records: &[Record], enabled: impl Fn(&str) -> bool) -> bool {
    records.iter().all(|r| {
        matches!(r, Record::Mark(_) | Record::Turn(_))
            && matches!(r.tool(), "claude-code" | "codex" | "chatgpt")
            && enabled(r.tool())
    })
}

/// After authentication, transfer each envelope onto the encrypted volume.
/// Never overwrite a key for a nonempty inbox. Corrupt or disabled data
/// stays inside the vault for review, never entering the profile.
/// # Errors
/// A failed write or missing key preserves the external envelopes for retry.
pub(super) fn prepare(root: &Path, mount: &Path, current: impl Fn() -> bool) -> io::Result<()> {
    let dir = inbox(root);
    let sources = sources(mount)?;
    private_dir(&dir)?;
    let data = mount.join("data/construct");
    private_dir(&mount.join("data"))?;
    private_dir(&data)?;
    private_dir(&data.join(PENDING))?;
    private_dir(&data.join(REVIEW))?;
    let files = batches(&dir)?;
    if files.is_empty() && !mount.join(KEY).try_exists()? {
        rotate(mount)?;
    }
    let key = secret(mount)?;
    for file in files {
        if !current() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let bytes = read(&file, MAX_BATCH)?;
        let unlocked = key.unseal(&bytes).ok().map(Zeroizing::new);
        let allowed = unlocked
            .as_ref()
            .and_then(|plain| serde_json::from_slice::<Vec<Record>>(plain).ok())
            .is_some_and(|records| permitted(&records, |source| sources.contains(&source)));
        let (to, body) = match &unlocked {
            Some(plain) if allowed => (data.join(PENDING), plain.as_slice()),
            _ => (data.join(REVIEW), bytes.as_slice()),
        };
        let name = file.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        write_private(&to.join(name), body)?;
        sync_dir(&to)?;
        fs::remove_file(&file)?;
    }
    sync_dir(&dir)
}

/// The worker's regular sink notifies the profile and activity observers.
/// Its duplicate checks cover both a crash before unlink and the log being
/// read again by the ordinary follower. Never advance a source's cursor here.
pub(crate) fn replay(
    data: &Path,
    sink: &mut FileSink,
    enabled: impl Fn(&str) -> bool,
) -> io::Result<()> {
    let pending = data.join(PENDING);
    let progress = sink.load_progress()?;
    for file in batches(&pending)? {
        let records: Vec<Record> = serde_json::from_slice(&read(&file, MAX_BATCH)?)?;
        if !permitted(&records, &enabled) {
            let review = data.join(REVIEW);
            fs::rename(
                &file,
                review.join(file.file_name().ok_or(io::ErrorKind::InvalidInput)?),
            )?;
            sync_dir(&review)?;
            continue;
        }
        for record in &records {
            sink.append(record)?;
        }
        sink.save_progress(&progress)?;
        fs::remove_file(file)?;
    }
    sync_dir(&pending)
}

fn rotate(mount: &Path) -> io::Result<()> {
    let key = SecretKey::generate(&mut OsRng);
    write_private(&mount.join(KEY), &*Zeroizing::new(key.to_bytes()))?;
    sync_dir(mount)
}

/// The follower holds its erasure lock throughout. Invalidate any ciphertext
/// recovered from a stale inbox before acknowledging the erasure.
pub(crate) fn erase(data: &Path) -> io::Result<()> {
    let mount = data
        .parent()
        .and_then(Path::parent)
        .ok_or(io::ErrorKind::InvalidInput)?;
    if data != mount.join("data/construct") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    rotate(mount)?;
    for dir in [data.join(PENDING), data.join(REVIEW)] {
        // Include temporary files left behind if a write was interrupted
        // before the rename.
        private_dir(&dir)?;
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|ext| ext == "box" || ext == "tmp")
            {
                fs::remove_file(path)?;
            }
        }
        sync_dir(&dir)?;
    }
    Ok(())
}
