//! The control socket is always available. Only one serialized operation owns
//! the worker and mounts. Status and cancellation never wait on a system prompt.
use super::{
    Space, Storage, Vault,
    migration::Legacy,
    queue,
    routes::{Map, Routes},
    worker::Worker,
};
use crate::{ipc, sync::lock};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, Permissions},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

#[path = "privacy.rs"]
mod privacy;
use privacy::{Privacy, Update};

const POLL: Duration = Duration::from_millis(250);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unlock {
    space: Space,
}

#[derive(Debug, PartialEq)]
enum Action {
    Lock,
    Unlock(Space),
    Routes(Map),
    Privacy(Update),
    Migrate,
    Review,
}

fn parse(line: &str) -> Option<Action> {
    if line == "memory-migrate" {
        return Some(Action::Migrate);
    }
    if line == "memory-review" {
        return Some(Action::Review);
    }
    if line == "memory-lock" {
        return Some(Action::Lock);
    }
    if let Some(body) = line.strip_prefix("memory-privacy ") {
        return Update::parse(body).map(Action::Privacy);
    }
    if let Some(body) = line.strip_prefix("memory-routes ") {
        return serde_json::from_str(body).ok().map(Action::Routes);
    }
    let body = line.strip_prefix("memory-unlock ")?;
    let request = serde_json::from_str::<Unlock>(body).ok()?;
    (request.space != Space::Review).then_some(Action::Unlock(request.space))
}

#[derive(Default)]
struct Control {
    status: Mutex<Value>,
    privacy: Mutex<Privacy>,
    epoch: AtomicU64,
    stopping: AtomicBool,
    // Captured on clean lock. Never infer permission from a route alone.
    pending: Mutex<Vec<(Space, Vec<String>)>>,
}

impl Control {
    fn cancel(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
    fn current(&self, epoch: u64) -> bool {
        self.epoch.load(Ordering::SeqCst) == epoch && !self.stopping.load(Ordering::SeqCst)
    }
}

struct Service<S: Storage> {
    legacy: Legacy,
    worker: Option<Worker>,
    vault: Vault<S>,
    control: Arc<Control>,
}

impl<S: Storage> Service<S> {
    fn publish(&self, state: &str, error: Option<&str>) {
        let space = self.vault.active.filter(|_| state == "unlocked");
        let migration = self.legacy.needed().unwrap_or(true);
        let archive = self.vault.storage.exists(&self.vault.root, Space::Review);
        let mut status = json!({"state":state, "space":space, "migration":migration,"archive":archive, "routes":{}});
        let privacy = *lock(&self.control.privacy);
        if !privacy.asked {
            status["existing"] = json!(
                Space::ALL
                    .into_iter()
                    .any(|space| self.vault.storage.exists(&self.vault.root, space))
            );
        }
        status["privacy"] = json!(privacy);
        if space == Some(Space::Review) {
            status["archivePath"] = json!(self.vault.root.join("review/earlier"));
        }
        if space.is_some_and(|s| s != Space::Review)
            && let Ok(routes) = Routes::read(&self.vault.root)
        {
            status["routes"] = json!(routes.routes);
            status["owners"] = json!(routes.owners);
        }
        if let Some(message) = error {
            status["error"] = json!(message);
        }
        *lock(&self.control.status) = status;
    }

    fn close(&mut self) -> io::Result<()> {
        self.publish("locking", None);
        if let Some(worker) = self.worker.take() {
            drop(worker);
            if let Some(space) = self.vault.active
                && self.vault.storage.healthy(&self.vault.root, space)
            {
                let root = &self.vault.root;
                let mount = root.join(space.name());
                if let Ok(sources) = Routes::read(root).and_then(|r| r.enabled(space, &mount))
                    && !sources.is_empty()
                    && queue::begin(root, space, &mount).is_ok()
                {
                    lock(&self.control.pending).push((space, sources));
                }
            }
        }
        if let Err(e) = self.vault.recover() {
            self.publish(
                "error",
                Some("Encrypted memory could not be ejected. Close open files and retry."),
            );
            return Err(e);
        }
        self.publish("locked", None);
        Ok(())
    }

    fn open_space(&mut self, space: Space) -> io::Result<std::path::PathBuf> {
        let mount = self.vault.open(space)?;
        // Creating the first vault with authentication also answers the
        // first-run question. Do not ask for a second fingerprint.
        lock(&self.control.privacy).asked = true;
        Ok(mount)
    }

    fn open(&mut self, action: &Action, epoch: u64) -> io::Result<()> {
        let needed = self.legacy.needed()?;
        if *action == Action::Migrate && needed {
            self.publish("unlocking", None);
            let mount = self.open_space(Space::Review)?;
            self.legacy
                .transfer(&mount, || self.control.current(epoch))?;
            return self.close();
        }
        if needed {
            return Err(io::Error::other("migration required"));
        }
        if *action == Action::Review && self.vault.storage.exists(&self.vault.root, Space::Review) {
            self.publish("unlocking", None);
            let mount = self.open_space(Space::Review)?;
            if !self.control.current(epoch) || !mount.join("earlier").is_dir() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.publish("unlocked", None);
            return Ok(());
        }
        let Action::Unlock(space) = *action else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        self.publish("unlocking", None);
        let mount = self.open_space(space)?;
        if !self.control.current(epoch) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let root = &self.vault.root;
        lock(&self.control.pending).retain(|(s, _)| *s != space);
        let sources = Routes::read(root)?.enabled(space, &mount)?;
        queue::prepare(root, space, &mount, &sources)?;
        if !self.control.current(epoch) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.worker = Some(Worker::start(&self.vault.root, space, || {
            self.control.current(epoch)
        })?);
        if !self.control.current(epoch) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.publish("unlocked", None);
        Ok(())
    }

    fn change_privacy(&mut self, update: Update, epoch: u64) {
        if self.unhealthy() {
            let _ = self.close();
            return;
        }
        let policy = *lock(&self.control.privacy);
        let current = || self.control.current(epoch);
        if !current() {
            return;
        }
        let root = &self.vault.root;
        let storage = &self.vault.storage;
        let locked = lock(&self.control.status)["state"] == "locked";
        let state = if self.worker.is_some() {
            "unlocked"
        } else if self.vault.active.is_none()
            && locked
            && policy.first_choice(update)
            && Privacy::load(storage, root).first_choice(update)
        {
            // Let the watchdog interrupt first-run authentication as well.
            self.publish("unlocking", None);
            "locked"
        } else {
            return;
        };
        // Never hold either control mutex during a native prompt. Both status
        // polling and lock requests must remain responsive.
        let result = policy.change(root, update, &current, |enabled, active| {
            storage.set_privacy(root, enabled, active)
        });
        if !current() {
            // The last write may have completed immediately before cancellation.
            let saved = Privacy::load(storage, root);
            *lock(&self.control.privacy) = saved;
            let _ = self.close();
            return;
        }
        match result {
            Ok(next) => {
                *lock(&self.control.privacy) = next;
                self.publish(state, None);
            }
            Err(e) => {
                // A save may have failed after the platform changed policy.
                let saved = Privacy::load(storage, root);
                *lock(&self.control.privacy) = saved;
                let message = match e.kind() {
                    io::ErrorKind::PermissionDenied | io::ErrorKind::Interrupted => {
                        "Authentication was cancelled or denied."
                    }
                    _ => "Could not change the privacy settings.",
                };
                self.publish(state, Some(message));
            }
        }
    }

    fn apply(&mut self, action: Action, epoch: u64) {
        if let Action::Privacy(update) = action {
            self.change_privacy(update, epoch);
            return;
        }
        if let Action::Routes(routes) = action {
            if self.worker.is_some() && self.control.current(epoch) {
                let root = &self.vault.root;
                let result = Routes::read(root).and_then(|r| r.save(root, routes));
                self.publish(
                    "unlocked",
                    result.err().map(|_| "Could not assign these sources."),
                );
            }
            return;
        }
        if self.close().is_err() {
            return;
        }
        if action != Action::Lock
            && self.control.current(epoch)
            && let Err(e) = self.open(&action, epoch)
            && self.close().is_ok()
        {
            let message = match e.kind() {
                io::ErrorKind::PermissionDenied | io::ErrorKind::Interrupted => {
                    "Authentication was cancelled or denied."
                }
                _ => "Could not open encrypted memory.",
            };
            self.publish("locked", Some(message));
        }
    }

    fn unhealthy(&mut self) -> bool {
        self.worker.as_mut().is_some_and(|w| !w.alive())
            || self
                .vault
                .active
                .is_some_and(|s| !self.vault.storage.healthy(&self.vault.root, s))
    }
}

fn start_collection(root: &Path, control: Arc<Control>) {
    let root = root.to_owned();
    thread::spawn(move || {
        while !control.stopping.load(Ordering::SeqCst) {
            thread::sleep(crate::follow::POLL_INTERVAL);
            // No model calls or database access. The collector owns only a
            // public key and hashed offsets for each previously opened space.
            let pending = lock(&control.pending).clone();
            for (space, mut sources) in pending {
                let Ok(routes) = Routes::read(&root) else {
                    continue;
                };
                sources.retain(|source| routes.routes.get(source) == Some(&space));
                if queue::collect(&root, space, &sources).is_err() {
                    eprintln!("a locked memory source could not be collected");
                }
            }
        }
    });
}

fn listen(path: &Path) -> io::Result<UnixListener> {
    if let Ok(meta) = path.symlink_metadata() {
        if !meta.file_type().is_socket() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        match UnixStream::connect(path) {
            Ok(_) => return Err(io::ErrorKind::AddrInUse.into()),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(path)?,
            Err(e) => return Err(e),
        }
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(listener)
}

fn handle<S: Storage>(
    mut stream: UnixStream,
    service: &Mutex<Service<S>>,
    control: &Control,
) -> io::Result<()> {
    let timeout = Some(Duration::from_secs(2));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut line = String::new();
    BufReader::new((&stream).take(4096)).read_line(&mut line)?;
    let line = line.strip_suffix('\n').ok_or(io::ErrorKind::InvalidData)?;
    if line == "status" {
        let status = lock(&control.status);
        return writeln!(
            stream,
            "{}",
            json!({"status":"running","pid":std::process::id(),"memory":status["state"], "privacy":status["privacy"]})
        );
    }
    if line == "memory-lock-status" {
        return writeln!(stream, "{}", lock(&control.status));
    }
    let action = parse(line).ok_or(io::ErrorKind::InvalidInput)?;
    let epoch = control.epoch.load(Ordering::SeqCst);
    let mut service = if action == Action::Lock {
        control.cancel();
        lock(service)
    } else {
        service.try_lock().map_err(|_| io::ErrorKind::WouldBlock)?
    };
    service.apply(action, epoch);
    let result = writeln!(stream, "{}", lock(&control.status));
    if result.is_err() {
        service.close()?;
    }
    result
}

/// # Errors
/// Refuses a second agent, unsafe paths, or an unavailable signal handler.
pub fn run<S: Storage + 'static>(
    storage: S,
    sample: fn() -> (bool, Option<u64>),
) -> io::Result<()> {
    let runtime = ipc::runtime_dir()?;
    ipc::create_private_dir(&runtime)?;
    let root = crate::records::data_dir()?.with_file_name("construct-vaults");
    if root.is_symlink() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    ipc::create_private_dir(&root)?;
    let guard = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("service.lock"))?;
    guard.try_lock().map_err(|_| io::ErrorKind::AddrInUse)?;
    let socket = runtime.join("vault.sock");
    let listener = listen(&socket)?;
    let public = ipc::socket_path()?;
    if UnixStream::connect(&public).is_ok() {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    if public.is_symlink()
        || public
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
    {
        fs::remove_file(public)?;
    }
    let control = Arc::new(Control {
        privacy: Mutex::new(Privacy::load(&storage, &root)),
        ..Control::default()
    });
    let mut service = Service {
        legacy: Legacy::current()?,
        worker: None,
        vault: Vault::new(root, storage),
        control: control.clone(),
    };
    let _ = service.close();
    start_collection(&service.vault.root, control.clone());
    let service = Arc::new(Mutex::new(service));
    let (requests, view) = (service.clone(), control.clone());
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (requests, view) = (requests.clone(), view.clone());
            thread::spawn(move || {
                let _ = handle(stream, &requests, &view);
            });
        }
    });
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        let mut int = signal(SignalKind::interrupt())?;
        loop {
            tokio::select! {
                _=term.recv()=>break,
                _=int.recv()=>break,
                ()=tokio::time::sleep(POLL)=>{}
            }
            let state = lock(&control.status)["state"].clone();
            if state == "locked" || state == "locking" {
                continue;
            }
            let (screen_locked, idle_seconds) = sample();
            let expire = lock(&control.privacy).expired(screen_locked, idle_seconds);
            if expire {
                control.cancel();
            }
            if let Ok(mut s) = service.try_lock()
                && (expire || s.unhealthy())
            {
                let _ = s.close();
            }
        }
        control.stopping.store(true, Ordering::SeqCst);
        control.cancel();
        let _ = fs::remove_file(socket);
        lock(&service).close()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_cannot_start_a_worker_and_unknown_commands_are_rejected() {
        for line in [
            "memory-unlock {}",
            "memory-unlock {\"space\":\"review\"}",
            "memory-unlock {\"space\":\"personal\",\"path\":\"/tmp\"}",
            "memory-lock extra",
        ] {
            assert!(parse(line).is_none());
        }
        assert_eq!(
            parse("memory-unlock {\"space\":\"work\"}"),
            Some(Action::Unlock(Space::Work))
        );
    }
    #[test]
    fn privacy_command_validates_duration_and_cannot_forge_first_run() {
        for body in [
            r#"{"enabled":true,"minutes":0}"#,
            r#"{"enabled":true,"minutes":15}"#,
            r#"{"enabled":false,"minutes":10,"asked":false}"#,
            r#"{"enabled":"false","minutes":1}"#,
        ] {
            assert!(parse(&format!("memory-privacy {body}")).is_none());
        }
        for n in [1, 5, 10, 30, 60] {
            assert!(matches!(
                parse(&format!(
                    r#"memory-privacy {{"enabled":true,"minutes":{n}}}"#
                )),
                Some(Action::Privacy(_))
            ));
        }
    }

    #[test]
    fn lock_supersedes_an_outstanding_authentication() {
        let c = Control::default();
        assert!(c.current(0));
        c.cancel();
        assert!(!c.current(0));
    }
}
