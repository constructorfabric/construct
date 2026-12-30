//! The control socket is always available. Only one serialized operation owns
//! the worker and mount. Status and cancellation never wait on a system prompt.
use super::{Storage, Vault, queue, worker::Worker};
use crate::{ipc, sync::lock};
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
        Arc, Mutex, MutexGuard, TryLockError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[path = "privacy.rs"]
mod privacy;
use privacy::{Privacy, Update};

const POLL: Duration = Duration::from_millis(250);
/// How long a request waits for the service when something else has it: a look of the watchdog, or
/// the end of the request before. A longer operation refuses it.
const BUSY_WAIT: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Lock,
    Unlock,
    Privacy(Update),
}

fn parse(line: &str) -> Option<Action> {
    match line {
        "memory-lock" => Some(Action::Lock),
        "memory-unlock" => Some(Action::Unlock),
        _ => Update::parse(line.strip_prefix("memory-privacy ")?).map(Action::Privacy),
    }
}

#[derive(Default)]
struct Control {
    status: Mutex<Value>,
    privacy: Mutex<Privacy>,
    epoch: AtomicU64,
    stopping: AtomicBool,
    // Created only on a clean lock, with the last consented connector set.
    pending: Mutex<Option<queue::Collector>>,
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
    // One rolling hour per running agent, across all its unlocks.
    spend: crate::spend::Spend,
    resume_worker: bool,
    worker: Option<Worker>,
    vault: Vault<S>,
    control: Arc<Control>,
}

impl<S: Storage> Service<S> {
    fn publish(&self, state: &str, error: Option<&str>) {
        let privacy = *lock(&self.control.privacy);
        let mut status = json!({"state":state,"privacy":privacy});
        if !privacy.asked {
            status["existing"] = json!(self.vault.storage.exists(&self.vault.root));
        }
        if let Some(message) = error {
            status["error"] = json!(message);
        }
        *lock(&self.control.status) = status;
    }

    /// `why` goes to the agent's log when a session ends: fixed words, never a text of the person.
    fn close(&mut self, why: &str) -> io::Result<()> {
        self.publish("locking", None);
        if let Some(worker) = self.worker.take() {
            drop(worker);
            eprintln!("memory closed: {why}");
            if self.vault.active && self.vault.storage.healthy(&self.vault.root) {
                let mount = self.vault.root.join("memory");
                match queue::Collector::begin(&mount) {
                    Ok(collector) => *lock(&self.control.pending) = collector,
                    Err(_) => eprintln!("locked memory collection could not start"),
                }
            }
        }
        Worker::stop_leftover_database(&self.vault.root);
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

    fn open(&mut self, epoch: u64) -> io::Result<()> {
        self.publish("unlocking", None);
        let require_authentication = lock(&self.control.privacy).enabled;
        let opened = match self
            .vault
            .open(require_authentication, &|| self.control.current(epoch))
        {
            Ok(opened) => opened,
            Err(error) => {
                let saved = Privacy::load(&self.vault.storage, &self.vault.root);
                *lock(&self.control.privacy) = saved;
                return Err(error);
            }
        };
        // Use the policy observed during this very unlock. The Keychain may
        // have become available or locked since the supervisor started.
        {
            let mut privacy = lock(&self.control.privacy);
            privacy.enabled = opened.protection_enabled;
            privacy.asked = true;
        }
        let mount = opened.path;
        if !self.control.current(epoch) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // Stop the locked reader and wait for the last sealed write before
        // draining its inbox and starting the ordinary follower.
        *lock(&self.control.pending) = None;
        queue::prepare(&self.vault.root, &mount, || self.control.current(epoch))?;
        if !self.control.current(epoch) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        super::checkpoint::prepare(&mount, self.resume_worker)?;
        self.worker = Some(Worker::start(&self.vault.root, self.spend.clone(), || {
            self.control.current(epoch)
        })?);
        if !self.control.current(epoch) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.resume_worker = true;
        self.publish("unlocked", None);
        Ok(())
    }

    fn change_privacy(&mut self, update: Update, epoch: u64) {
        if let Some(why) = self.unhealthy() {
            let _ = self.close(why);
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
        } else if !self.vault.active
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
            let _ = self.close("a lock came while the privacy settings changed");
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
        let why = if action == Action::Lock {
            "the app asked for it"
        } else {
            "it is opened again"
        };
        if self.close(why).is_err() {
            return;
        }
        if action != Action::Lock
            && self.control.current(epoch)
            && let Err(e) = self.open(epoch)
            && self.close("it could not be opened").is_ok()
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

    /// Why the session cannot go on, when it cannot.
    fn unhealthy(&mut self) -> Option<&'static str> {
        if self.worker.as_mut().is_some_and(|w| !w.alive()) {
            Some("its worker stopped")
        } else if self.vault.active && !self.vault.storage.healthy(&self.vault.root) {
            Some("its disk went away")
        } else {
            None
        }
    }
}

fn start_collection(root: &Path, control: Arc<Control>) {
    let root = root.to_owned();
    thread::spawn(move || {
        while !control.stopping.load(Ordering::SeqCst) {
            thread::sleep(crate::follow::POLL_INTERVAL);
            if let Some(collector) = lock(&control.pending).as_mut()
                && collector.collect(&root).is_err()
            {
                eprintln!("a locked memory source could not be collected");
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

fn take<S: Storage>(service: &Mutex<Service<S>>) -> io::Result<MutexGuard<'_, Service<S>>> {
    let deadline = Instant::now() + BUSY_WAIT;
    loop {
        match service.try_lock() {
            Ok(service) => return Ok(service),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err(io::ErrorKind::WouldBlock.into()),
        }
    }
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
        take(service)?
    };
    service.apply(action, epoch);
    let result = writeln!(stream, "{}", lock(&control.status));
    if result.is_err() {
        service.close("the app did not take the answer")?;
    }
    result
}

/// One look at whether the session, or the opening of one, has to end: the screen is locked, nobody
/// is at the computer, or the worker or its disk is gone.
fn watch<S: Storage>(
    service: &Mutex<Service<S>>,
    control: &Control,
    (screen_locked, idle_seconds): (bool, Option<u64>),
) {
    let expire = lock(&control.privacy).expired(screen_locked, idle_seconds);
    if expire {
        control.cancel();
    }
    if let Ok(mut s) = service.try_lock() {
        let why = if screen_locked {
            Some("the screen is locked or off")
        } else if expire {
            Some("nobody was at the computer")
        } else {
            s.unhealthy()
        };
        if let Some(why) = why {
            let _ = s.close(why);
        }
    }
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
    // Keep the disk, inbox and credentials together. Earlier development
    // images under the parent directory have a different key format.
    let root = root.join("profile");
    if root.is_symlink() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    ipc::create_private_dir(&root)?;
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
        spend: crate::spend::Spend::default(),
        resume_worker: false,
        worker: None,
        vault: Vault::new(root, storage),
        control: control.clone(),
    };
    let _ = service.close("the agent starts");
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
            watch(&service, &control, sample());
        }
        control.stopping.store(true, Ordering::SeqCst);
        control.cancel();
        let _ = fs::remove_file(socket);
        lock(&service).close("the agent stops")
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn only_the_single_profile_can_be_unlocked() {
        assert_eq!(parse("memory-unlock"), Some(Action::Unlock));
        assert_eq!(parse("memory-lock"), Some(Action::Lock));
        for line in [
            "memory-unlock {}",
            r#"memory-unlock {"space":"work"}"#,
            "memory-migrate",
            "memory-review",
            "memory-routes {}",
            "memory-lock extra",
        ] {
            assert!(parse(line).is_none());
        }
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

    /// A computer with no profile yet. Saving the first choice takes as long as `during` does.
    struct NewComputer<F: Fn() + Send + Sync> {
        during: F,
    }
    impl<F: Fn() + Send + Sync> Storage for NewComputer<F> {
        fn privacy(&self, _: &Path) -> io::Result<Option<bool>> {
            Ok(None)
        }
        fn set_privacy(&self, _: &Path, _: bool, current: &dyn Fn() -> bool) -> io::Result<()> {
            (self.during)();
            if current() {
                Ok(())
            } else {
                Err(io::ErrorKind::Interrupted.into())
            }
        }
        fn exists(&self, _: &Path) -> bool {
            false
        }
        fn healthy(&self, _: &Path) -> bool {
            false
        }
        fn open(&self, _: &Path, _: bool, _: &dyn Fn() -> bool) -> io::Result<super::super::Mount> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn close(&self, _: &Path) -> io::Result<()> {
            Ok(())
        }
    }

    fn service_on<S: Storage>(storage: S, control: &Arc<Control>) -> Mutex<Service<S>> {
        let root = std::env::temp_dir().join(crate::host::generate_token().unwrap());
        *lock(&control.privacy) = Privacy::load(&storage, &root);
        let mut service = Service {
            spend: crate::spend::Spend::default(),
            resume_worker: false,
            worker: None,
            vault: Vault::new(root, storage),
            control: control.clone(),
        };
        service.close("the test starts").unwrap();
        Mutex::new(service)
    }

    /// Sends `line` as the app does and gives the answer, empty when the agent gave none.
    fn ask<S: Storage>(service: &Mutex<Service<S>>, control: &Control, line: &str) -> String {
        let (mut app, agent) = UnixStream::pair().unwrap();
        writeln!(app, "{line}").unwrap();
        let _ = handle(agent, service, control);
        let mut answer = String::new();
        app.read_to_string(&mut answer).unwrap();
        answer
    }

    const FIRST_CHOICE: &str = r#"memory-privacy {"enabled":false,"minutes":10}"#;

    /// The first start of the app on a new computer saves the choice of the person's privacy by
    /// itself. A look at the clock in the middle of it found a computer nobody had touched for ten
    /// minutes, dropped the choice, and the person was left with a button to open Construct.
    #[test]
    fn an_idle_computer_does_not_stop_the_first_start_but_a_locked_screen_does() {
        for (screen_locked, asked) in [(false, true), (true, false)] {
            let control = Arc::new(Control::default());
            let service = Arc::new_cyclic(|service: &std::sync::Weak<_>| {
                let (service, control) = (service.clone(), control.clone());
                let look: Box<dyn Fn() + Send + Sync> = Box::new({
                    let control = control.clone();
                    move || {
                        watch(
                            &service.upgrade().unwrap(),
                            &control,
                            (screen_locked, Some(3600)),
                        );
                    }
                });
                service_on(NewComputer { during: look }, &control)
            });
            let answer = ask(&service, &control, FIRST_CHOICE);
            let answer: Value = serde_json::from_str(&answer).unwrap();
            assert_eq!(answer["state"], "locked", "{answer}");
            assert_eq!(answer["privacy"]["asked"], asked, "{answer}");
        }
    }

    /// The watchdog, or the end of the request before, holds the service for a moment.
    #[test]
    fn a_request_waits_for_a_moment_when_the_service_is_taken() {
        let control = Arc::new(Control::default());
        let service = service_on(NewComputer { during: || {} }, &control);
        let (taken, wait) = std::sync::mpsc::channel();
        let answer = thread::scope(|scope| {
            scope.spawn(|| {
                let held = lock(&service);
                taken.send(()).unwrap();
                thread::sleep(Duration::from_millis(150));
                drop(held);
            });
            wait.recv().unwrap();
            ask(&service, &control, FIRST_CHOICE)
        });
        assert!(
            answer.contains(r#""asked":true"#),
            "no choice in `{answer}`"
        );
    }
}
