//! The PostgreSQL that may already run on the agent's data directory when the agent starts: the
//! one of the agent before, still doing its shutdown checkpoint (on a busy disk that takes
//! seconds, even a minute), or left running by an agent that was killed.
//!
//! PostgreSQL refuses to start while `postmaster.pid` names a live process, so a start made at
//! that moment fails with `lock file "postmaster.pid" already exists`. The start waits for the
//! old process to be gone instead.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process, test_kill_process};

use super::{Error, err, reason};

/// How long the start waits for the PostgreSQL of the agent before to stop. A shutdown
/// checkpoint of a big, busy database is the longest thing it does.
pub(super) const STOP_LIMIT: Duration = Duration::from_secs(90);
/// How often the wait looks at the old process.
pub(super) const POLL: Duration = Duration::from_millis(250);

const PID_FILE: &str = "postmaster.pid";

/// What the start asks the system about processes. A test gives its own answers.
pub(super) trait Processes {
    /// Whether a process with this id exists.
    fn alive(&self, pid: u32) -> bool;
    /// Whether the process is a `postgres` that runs on `data_dir`.
    fn is_postgres_of(&self, pid: u32, data_dir: &Path) -> bool;
    /// Asks a postmaster for a fast shutdown (`SIGINT`, what `pg_ctl stop -m fast` sends). A
    /// postmaster that is stopping already takes no notice of it.
    fn interrupt(&self, pid: u32);
}

/// The real processes of this system.
pub(super) struct System;

fn pid_of(pid: u32) -> Option<Pid> {
    i32::try_from(pid).ok().and_then(Pid::from_raw)
}

impl Processes for System {
    fn alive(&self, pid: u32) -> bool {
        // A process of another user answers "not permitted", and it exists.
        pid_of(pid).is_some_and(|pid| match test_kill_process(pid) {
            Ok(()) => true,
            Err(e) => e == Errno::PERM,
        })
    }

    fn is_postgres_of(&self, pid: u32, data_dir: &Path) -> bool {
        command_line(pid).is_some_and(|line| is_postgres_command(&line, data_dir))
    }

    fn interrupt(&self, pid: u32) {
        if let Some(pid) = pid_of(pid)
            && let Err(e) = kill_process(pid, Signal::INT)
        {
            eprintln!("database: the previous PostgreSQL could not be asked to stop: {e}");
        }
    }
}

/// The command line of a process, its arguments joined by spaces.
#[cfg(target_os = "linux")]
fn command_line(pid: u32) -> Option<String> {
    let bytes = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<_> = bytes
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    (!args.is_empty()).then(|| args.join(" "))
}

/// The command line of a process, its arguments joined by spaces. Where there is no `/proc`
/// (macOS) `ps` tells it.
#[cfg(not(target_os = "linux"))]
fn command_line(pid: u32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-ww", "-o", "command=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let line = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !line.is_empty()).then_some(line)
}

/// Whether the command line is that of a `postgres` started on `data_dir`
/// (`/…/bin/postgres -D <data_dir> …`, as `pg_ctl` starts it). A program that has taken the
/// number of a dead postgres does not match, so it is never stopped nor waited for.
fn is_postgres_command(line: &str, data_dir: &Path) -> bool {
    // The program ends where the first option begins; its path may hold spaces.
    let (program, options) = line.split_once(" -").unwrap_or((line, ""));
    if Path::new(program).file_name() != Some("postgres".as_ref()) {
        return false;
    }
    let wanted = format!(" -D {} ", data_dir.display());
    format!(" -{options} ").contains(&wanted)
}

/// The id on the first line of `postmaster.pid`.
pub(super) fn pid_in_file(data_dir: &Path) -> Option<u32> {
    let text = fs::read_to_string(data_dir.join(PID_FILE)).ok()?;
    text.lines().next()?.trim().parse().ok()
}

/// The PID in `postmaster.pid`, when it belongs to a running `postgres` that was started on
/// this data directory. A stale file whose PID the system has given to another program
/// does not match, so that program is never stopped.
#[must_use]
pub fn running_postmaster(data_dir: &Path) -> Option<u32> {
    let pid = pid_in_file(data_dir)?;
    (System.alive(pid) && System.is_postgres_of(pid, data_dir)).then_some(pid)
}

/// Gets the data directory free of a PostgreSQL that is still running on it, and tells whether
/// it had to wait (`true`).
///
/// * No `postmaster.pid`, or its process is dead: nothing to wait for. PostgreSQL itself takes
///   a dead process's file for stale, and checks the shared memory it left too.
/// * Its process is another program (the system reused the number): the file is removed, since
///   PostgreSQL would refuse to start because of it.
/// * Its process is a `postgres` of this data directory: it is asked to stop (a no-op for one
///   that is stopping already) and waited for, for `limit` at most. `waiting` is called once,
///   before the wait.
///
/// # Errors
/// Fails when the old PostgreSQL is still there after `limit`, or the stale file cannot be
/// removed.
pub(super) async fn wait_for_previous(
    system: &impl Processes,
    data_dir: &Path,
    (limit, poll): (Duration, Duration),
    waiting: impl FnOnce(),
) -> Result<bool, Error> {
    let Some(pid) = pid_in_file(data_dir) else {
        return Ok(false);
    };
    if !system.alive(pid) {
        return Ok(false);
    }
    if !system.is_postgres_of(pid, data_dir) {
        eprintln!("database: removing postmaster.pid of pid {pid}, which is not a PostgreSQL");
        fs::remove_file(data_dir.join(PID_FILE))
            .map_err(|e| err("remove a stale postmaster.pid", e).because(reason::DATA_DIRECTORY))?;
        return Ok(false);
    }
    waiting();
    eprintln!("database: the previous PostgreSQL (pid {pid}) is still running; waiting for it");
    system.interrupt(pid);
    let begun = Instant::now();
    // The old postmaster removes its file as the last thing it does, a moment before it exits.
    while system.alive(pid) && pid_in_file(data_dir) == Some(pid) {
        if begun.elapsed() >= limit {
            return Err(err(
                "wait for the old PostgreSQL",
                format!("pid {pid} is still running after {} s", limit.as_secs()),
            )
            .because(reason::OLD_POSTGRES));
        }
        tokio::time::sleep(poll).await;
    }
    eprintln!(
        "database: the previous PostgreSQL stopped after {:.1} s",
        begun.elapsed().as_secs_f32()
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb-pm-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The system, as a test scripts it: the process is there for `polls` looks, then it is gone.
    struct Scripted {
        looks_left: Cell<u32>,
        postgres: bool,
        interrupted: Cell<u32>,
        /// Removes `postmaster.pid` when the last look is made, as PostgreSQL does at its end.
        remove_file: Option<PathBuf>,
    }

    impl Scripted {
        fn alive_for(polls: u32) -> Self {
            Self {
                looks_left: Cell::new(polls),
                postgres: true,
                interrupted: Cell::new(0),
                remove_file: None,
            }
        }
    }

    impl Processes for Scripted {
        fn alive(&self, _pid: u32) -> bool {
            let left = self.looks_left.get();
            if left == 0 {
                return false;
            }
            self.looks_left.set(left - 1);
            if left == 1
                && let Some(file) = &self.remove_file
            {
                let _ = fs::remove_file(file);
            }
            true
        }

        fn is_postgres_of(&self, _pid: u32, _data_dir: &Path) -> bool {
            self.postgres
        }

        fn interrupt(&self, _pid: u32) {
            self.interrupted.set(self.interrupted.get() + 1);
        }
    }

    const FAST: (Duration, Duration) = (Duration::from_secs(5), Duration::from_millis(2));

    fn write_pid(dir: &Path, pid: u32) {
        fs::write(
            dir.join(PID_FILE),
            format!("{pid}\n{}\n1700000000\n5432\n", dir.display()),
        )
        .unwrap();
    }

    #[tokio::test]
    async fn without_a_pid_file_there_is_nothing_to_wait_for() {
        let dir = scratch("none");
        let system = Scripted::alive_for(100);
        let waited = wait_for_previous(&system, &dir, FAST, || panic!("no wait expected"))
            .await
            .unwrap();
        assert!(!waited);
        assert_eq!(system.interrupted.get(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_dead_process_is_left_to_postgresql_to_clean_up() {
        let dir = scratch("dead");
        write_pid(&dir, 4_194_300);
        let system = Scripted::alive_for(0);
        let waited = wait_for_previous(&system, &dir, FAST, || panic!("no wait expected"))
            .await
            .unwrap();
        assert!(!waited);
        // PostgreSQL removes it itself, after it has looked at the shared memory.
        assert!(dir.join(PID_FILE).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_program_that_took_the_number_loses_the_stale_file_and_is_left_alone() {
        let dir = scratch("reused");
        write_pid(&dir, 4242);
        let mut system = Scripted::alive_for(100);
        system.postgres = false;
        let waited = wait_for_previous(&system, &dir, FAST, || panic!("no wait expected"))
            .await
            .unwrap();
        assert!(!waited);
        assert!(!dir.join(PID_FILE).exists());
        assert_eq!(system.interrupted.get(), 0, "that program is not stopped");
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_start_waits_while_the_previous_postgresql_is_still_stopping() {
        let dir = scratch("wait");
        write_pid(&dir, 4242);
        let system = Scripted::alive_for(20);
        let announced = Cell::new(0);
        let waited = wait_for_previous(&system, &dir, FAST, || {
            announced.set(announced.get() + 1);
        })
        .await
        .unwrap();
        assert!(waited);
        assert_eq!(
            announced.get(),
            1,
            "the status is told once, before the wait"
        );
        assert_eq!(system.interrupted.get(), 1, "it is asked to stop, once");
        assert_eq!(
            system.looks_left.get(),
            0,
            "it waited until the process was gone"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_wait_ends_when_the_old_postgresql_removes_its_file() {
        let dir = scratch("file");
        write_pid(&dir, 4242);
        let mut system = Scripted::alive_for(1_000_000);
        system.remove_file = Some(dir.join(PID_FILE));
        system.looks_left.set(5);
        let waited = wait_for_previous(&system, &dir, FAST, || {}).await.unwrap();
        assert!(waited);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_postgresql_that_does_not_stop_in_time_fails_the_wait_with_its_reason() {
        let dir = scratch("stuck");
        write_pid(&dir, 4242);
        let system = Scripted::alive_for(u32::MAX);
        let limit = (Duration::from_millis(60), Duration::from_millis(5));
        let e = wait_for_previous(&system, &dir, limit, || {})
            .await
            .unwrap_err();
        assert_eq!(e.reason(), reason::OLD_POSTGRES);
        assert!(e.to_string().contains("4242"), "{e}");
        let _ = fs::remove_dir_all(dir);
    }

    /// The system with a real process table, and a stand-in for the check that a process is a
    /// `postgres` (the fake one below is a shell script).
    struct RealProcesses;

    impl Processes for RealProcesses {
        fn alive(&self, pid: u32) -> bool {
            System.alive(pid)
        }

        fn is_postgres_of(&self, _pid: u32, _data_dir: &Path) -> bool {
            true
        }

        fn interrupt(&self, pid: u32) {
            System.interrupt(pid);
        }
    }

    /// A fake postgres: after `SIGINT` it spends a second on its "shutdown checkpoint", then
    /// removes `postmaster.pid` and exits, as the real one does.
    const FAKE_POSTGRES: &str = r#"
trap 'sleep 1; rm -f "$1/postmaster.pid"; exit 0' INT
touch "$1/ready"
while :; do sleep 0.05; done
"#;

    #[tokio::test]
    async fn a_real_process_that_takes_a_second_to_stop_is_waited_for() {
        let dir = scratch("fake");
        let script = dir.join("postgres.sh");
        fs::write(&script, FAKE_POSTGRES).unwrap();
        let mut child = Command::new("sh")
            .arg(&script)
            .arg(&dir)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        write_pid(&dir, pid);
        // A signal before the script has set its trap would end it at once.
        while !dir.join("ready").exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Reaps the child as soon as it exits; the real old postgres belongs to launchd.
        let reaper = std::thread::spawn(move || child.wait().unwrap());

        let began = Instant::now();
        let announced = Cell::new(false);
        let limit = (Duration::from_secs(20), Duration::from_millis(20));
        let waited = wait_for_previous(&RealProcesses, &dir, limit, || announced.set(true))
            .await
            .unwrap();
        assert!(waited && announced.get());
        assert!(
            began.elapsed() >= Duration::from_millis(900),
            "{:?}",
            began.elapsed()
        );
        assert!(!dir.join(PID_FILE).exists());
        assert!(reaper.join().unwrap().success());
        assert!(!System.alive(pid));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_command_line_is_a_postgres_of_the_data_directory_or_it_is_not() {
        let data = Path::new("/home/me/.local/share/construct/postgres");
        let bin = "/home/me/.local/share/construct/postgres-bin/18.0.0/bin/postgres";
        assert!(is_postgres_command(
            &format!("{bin} -D {} -F -p 5432", data.display()),
            data
        ));
        assert!(is_postgres_command(
            &format!("{bin} -D {}", data.display()),
            data
        ));
        // Another data directory, even one that begins the same.
        assert!(!is_postgres_command(
            &format!("{bin} -D {}-2 -F", data.display()),
            data
        ));
        assert!(!is_postgres_command(&format!("{bin} -F -p 5432"), data));
        // Another program that has taken the number.
        assert!(!is_postgres_command(
            &format!("/usr/bin/vim -D {}", data.display()),
            data
        ));
        assert!(!is_postgres_command(
            &format!("/usr/bin/postgres-exporter -D {}", data.display()),
            data
        ));
        assert!(!is_postgres_command("", data));
        // Spaces in the path of the program and of the data directory.
        let spaced = Path::new("/Users/Jo Smith/.local/share/construct/postgres");
        assert!(is_postgres_command(
            &format!(
                "/Users/Jo Smith/.local/share/construct/postgres-bin/18/bin/postgres -D {} -F",
                spaced.display()
            ),
            spaced
        ));
    }

    #[test]
    fn the_system_tells_this_process_is_alive_and_not_a_postgres() {
        let me = std::process::id();
        assert!(System.alive(me));
        assert!(!System.alive(4_194_300));
        let line = command_line(me).expect("the command line of this process");
        assert!(line.contains("construct_agent"), "{line}");
        assert!(!System.is_postgres_of(me, Path::new("/d")));
        assert!(command_line(4_194_300).is_none());
    }
}
