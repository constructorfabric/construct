//! Temporary state for a clean handoff between workers of one running supervisor.
//! The directory is inside the mounted volume, outside the record and workspace trees.
//! Each component consumes its own file once. Nothing here goes over the logging channel.
use crate::{erase::OwnStore, host, ipc, sync::lock};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

const DIRECTORY: &str = ".worker-state-v1";
static STORE: OnceLock<Arc<Store>> = OnceLock::new();

#[derive(Default)]
struct Hooks {
    save: Option<Box<dyn FnOnce() -> io::Result<()> + Send>>,
    clear: Option<Box<dyn Fn() + Send + Sync>>,
    model: bool,
}

#[derive(Default)]
struct Registry {
    entries: BTreeMap<&'static str, Hooks>,
    erase_epoch: u64,
    model_epoch: u64,
}

pub(crate) struct Store {
    dir: PathBuf,
    hooks: Mutex<Registry>,
}

fn remove(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Do not carry account availability, retry suppression or cached responses through
/// a full agent restart. Refuse links rather than writing outside the mounted volume.
pub(super) fn prepare(mount: &Path, resume: bool) -> io::Result<()> {
    let dir = mount.join(DIRECTORY);
    if dir.is_symlink() || dir.join("model").is_symlink() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if !resume {
        remove(&dir)?;
    }
    ipc::create_private_dir(&dir.join("model"))
}

pub(super) fn initialize(mount: &Path) -> io::Result<()> {
    STORE
        .set(Store::new(mount.join(DIRECTORY)))
        .map_err(|_| io::Error::other("worker state already initialized"))
}

impl Store {
    fn new(dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            dir,
            hooks: Mutex::default(),
        })
    }

    fn flush(&self) -> io::Result<()> {
        let mut result = Ok(());
        // Serialize the handoff with erasure, including the final renames.
        for hooks in lock(&self.hooks).entries.values_mut() {
            if let Some(save) = hooks.save.take() {
                result = result.and(save());
            }
        }
        result
    }

    fn clear(&self, model_only: bool) -> io::Result<()> {
        let mut hooks = lock(&self.hooks);
        hooks.model_epoch += 1;
        if !model_only {
            hooks.erase_epoch += 1;
        }
        for hook in hooks.entries.values().filter(|h| !model_only || h.model) {
            if let Some(clear) = &hook.clear {
                clear();
            }
        }
        let dir = if model_only {
            self.dir.join("model")
        } else {
            self.dir.clone()
        };
        remove(&dir)?;
        ipc::create_private_dir(&self.dir.join("model"))
    }
}

impl OwnStore for Store {
    fn name(&self) -> &'static str {
        "pending work and cached answers"
    }

    fn erase(&self) -> Result<(), String> {
        self.clear(false)
            .map_err(|_| "could not remove worker state".to_owned())
    }
}

pub(crate) fn own_store() -> Option<Arc<dyn OwnStore>> {
    STORE.get().map(|store| store.clone() as Arc<dyn OwnStore>)
}

pub(crate) fn model_changed() {
    if let Some(store) = STORE.get()
        && store.clear(true).is_err()
    {
        eprintln!("could not clear cached model responses");
    }
}

/// Called before stopping services so the handoff does not depend on destructors
/// running on background threads. The supervisor still enforces its shutdown deadline.
pub(super) fn flush() {
    if let Some(store) = STORE.get()
        && store.flush().is_err()
    {
        crate::diagnostics::Event::CheckpointFailed.emit();
    }
}

pub(crate) struct Slot {
    store: Option<Arc<Store>>,
    name: &'static str,
    model: bool,
    epoch: u64,
}

impl Slot {
    fn open(store: Option<Arc<Store>>, name: &'static str, model: bool) -> Self {
        let epoch = store.as_ref().map_or(0, |s| {
            let hooks = lock(&s.hooks);
            if model {
                hooks.model_epoch
            } else {
                hooks.erase_epoch
            }
        });
        Self {
            store,
            name,
            model,
            epoch,
        }
    }

    pub(crate) fn new(name: &'static str) -> Self {
        Self::open(STORE.get().cloned(), name, false)
    }

    pub(crate) fn for_model(name: &'static str) -> Self {
        Self::open(STORE.get().cloned(), name, true)
    }

    fn path(&self, store: &Store) -> PathBuf {
        let dir = if self.model {
            store.dir.join("model")
        } else {
            store.dir.clone()
        };
        dir.join(self.name).with_extension("json")
    }

    pub(crate) fn take<T: DeserializeOwned>(&self) -> Option<T> {
        let store = self.store.as_ref()?;
        let _guard = lock(&store.hooks);
        let path = self.path(store);
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let data = fs::read(&path);
        fs::remove_file(path).ok()?;
        serde_json::from_slice(&data.ok()?).ok()
    }

    pub(crate) fn on_erase(&self, clear: impl Fn() + Send + Sync + 'static) {
        if let Some(store) = &self.store {
            let mut hooks = lock(&store.hooks);
            // Activity starts asynchronously. A wipe or settings change can land
            // between loading its history and registering the reset callback.
            let epoch = if self.model {
                hooks.model_epoch
            } else {
                hooks.erase_epoch
            };
            if epoch != self.epoch {
                clear();
            }
            let entry = hooks.entries.entry(self.name).or_default();
            entry.model = self.model;
            entry.clear = Some(Box::new(clear));
        }
    }

    pub(crate) fn on_lock<T: Serialize + 'static>(
        self,
        snapshot: impl FnOnce() -> Option<T> + Send + 'static,
    ) {
        if let Some(store) = &self.store {
            let path = self.path(store);
            let mut hooks = lock(&store.hooks);
            let entry = hooks.entries.entry(self.name).or_default();
            entry.model = self.model;
            entry.save = Some(Box::new(move || {
                if let Some(data) = snapshot() {
                    host::write_private(&path, &serde_json::to_vec(&data)?)?;
                }
                Ok(())
            }));
        }
    }

    #[cfg(test)]
    pub(crate) fn test(root: &Path, name: &'static str) -> Self {
        Self::open(Some(test_store(root)), name, false)
    }
}

#[cfg(test)]
static TESTS: std::sync::LazyLock<Mutex<BTreeMap<PathBuf, Arc<Store>>>> =
    std::sync::LazyLock::new(Mutex::default);

#[cfg(test)]
fn test_store(root: &Path) -> Arc<Store> {
    lock(&TESTS)
        .entry(root.to_owned())
        .or_insert_with(|| {
            prepare(root, true).expect("private test directory");
            Store::new(root.join(DIRECTORY))
        })
        .clone()
}

#[cfg(test)]
pub(crate) fn flush_for_test(root: &Path) {
    let store = lock(&TESTS).remove(root).expect("registered test state");
    store.flush().expect("write test state");
}

#[cfg(test)]
pub(crate) fn erase_for_test(root: &Path) {
    test_store(root).erase().expect("erase test state");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn root() -> PathBuf {
        std::env::temp_dir().join(uuid::Uuid::new_v4().to_string())
    }

    #[test]
    fn files_are_private_consumed_once_and_scoped_to_one_supervisor() -> io::Result<()> {
        let root = root();
        let name = "pending";
        Slot::test(&root, name).on_lock(|| Some("private"));
        flush_for_test(&root);
        let file = root.join(DIRECTORY).join("pending.json");
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o600);
        prepare(&root, true)?;
        let slot = Slot::test(&root, name);
        assert_eq!(slot.take::<String>().as_deref(), Some("private"));
        assert!(!file.exists());
        assert_eq!(slot.take::<String>(), None);
        fs::write(&file, b"partial")?;
        assert_eq!(slot.take::<String>(), None);
        assert!(!file.exists());
        slot.on_lock(|| Some("stale"));
        flush_for_test(&root);
        prepare(&root, false)?;
        assert!(!file.exists());
        fs::remove_dir_all(root)
    }

    #[test]
    fn a_model_change_during_loading_clears_the_cache_but_keeps_pending_work() -> io::Result<()> {
        let root = root();
        let store = test_store(&root);
        let model = Slot::open(Some(store.clone()), "answers", true);
        let queue = Slot::test(&root, "pending");
        let cleared = Arc::new(AtomicBool::new(false));
        store.clear(true)?;
        let flag = cleared.clone();
        model.on_erase(move || flag.store(true, Ordering::SeqCst));
        assert!(cleared.load(Ordering::SeqCst));
        queue.on_erase(|| panic!("pending work cleared on a model change"));
        queue.on_lock(|| Some(42));
        flush_for_test(&root);
        assert_eq!(Slot::test(&root, "pending").take::<u32>(), Some(42));
        flush_for_test(&root);
        fs::remove_dir_all(root)
    }

    #[test]
    fn handoff_refuses_an_external_directory() -> io::Result<()> {
        let root = root();
        fs::create_dir(&root)?;
        symlink(std::env::temp_dir(), root.join(DIRECTORY))?;
        assert!(prepare(&root, true).is_err());
        assert!(prepare(&root, false).is_err());
        fs::remove_dir_all(root)
    }
}
