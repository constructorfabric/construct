//! Log my time: the suggestion that puts the time of the Time tracker in the person's own tracker.
//! The numbers are a stand-in Time tracker with made-up tasks, and the `claude` is a script that
//! records how it was started and what it was told: nothing here reaches a tracker.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod suggest_support;

use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, TimeZone};
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::activity::rules::SessionMinutes;
use construct_agent::claude_code::Search;
use construct_agent::dashboard_numbers::TrackerInput;
use construct_agent::phone::sync::Zone;
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::run::{ClaudeCode, Context, FolderInfo};
use construct_agent::suggest::store::{RunStatus, State, Suggestion, Suggestions};
use construct_agent::suggest::time_log::{Check, Days, HostTracked, Tracked, TrackedLine};
use construct_agent::suggest::{Config, Suggester};
use serde_json::{Value, json};
use suggest_support::name_the_person;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn at(text: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(text).unwrap()
}

/// What the stand-in Time tracker holds: a task that began at a moment and took some minutes.
#[derive(Clone)]
struct Task {
    began: DateTime<FixedOffset>,
    name: &'static str,
    ticket: &'static str,
    minutes: f64,
}

/// The Time tracker of the tests: it counts what began inside the period, as the real one counts
/// what its sessions spent in it.
#[derive(Default)]
struct Tracker(Mutex<Vec<Task>>);

impl Tracker {
    fn add(&self, began: &str, ticket: &'static str, name: &'static str, minutes: f64) {
        self.0.lock().unwrap().push(Task {
            began: at(began),
            name,
            ticket,
            minutes,
        });
    }
}

impl Tracked for Tracker {
    fn lines(
        &self,
        since: DateTime<FixedOffset>,
        until: DateTime<FixedOffset>,
        whole_days: bool,
    ) -> Result<Days, &'static str> {
        let from = if whole_days {
            since
                .offset()
                .from_local_datetime(&since.date_naive().and_time(NaiveTime::MIN))
                .single()
                .unwrap()
        } else {
            since
        };
        let mut days: Vec<(NaiveDate, Vec<TrackedLine>)> = Vec::new();
        for task in self.0.lock().unwrap().iter() {
            if task.began < from || task.began >= until {
                continue;
            }
            let day = task.began.date_naive();
            let line = TrackedLine {
                name: task.name.to_owned(),
                ticket: task.ticket.to_owned(),
                ticket_url: String::new(),
                minutes: task.minutes,
            };
            match days.iter_mut().find(|(d, _)| *d == day) {
                Some((_, lines)) => lines.push(line),
                None => days.push((day, vec![line])),
            }
        }
        days.sort_by_key(|(day, _)| *day);
        Ok(days)
    }
}

/// The finder: it keeps what it was asked and says what it was told to.
#[derive(Default)]
struct Finder {
    asked: Mutex<Vec<String>>,
    says: Mutex<String>,
}

#[async_trait]
impl Ask for Finder {
    async fn ask(&self, _system: &str, user: &str) -> Answer {
        self.asked.lock().unwrap().push(user.to_owned());
        let says = self.says.lock().unwrap().clone();
        Answer::Text(if says.is_empty() {
            json!({ "suggestions": [] }).to_string()
        } else {
            says
        })
    }
}

struct Rig {
    root: PathBuf,
    suggest: Suggester,
    tracker: Arc<Tracker>,
    finder: Arc<Finder>,
    clock: Arc<Mutex<DateTime<FixedOffset>>>,
    /// The folder where most of the person's sessions of the last days ended.
    work: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Rig {
    /// A Tuesday at ten in the morning, with nothing logged yet.
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "cb-time-log-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let work = root.join("work/atlas");
        std::fs::create_dir_all(&work).unwrap();
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let finder = Arc::new(Finder::default());
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings,
            finder.clone(),
            Config {
                every: Duration::from_millis(40),
            },
        );
        name_the_person(&suggest);
        let clock = Arc::new(Mutex::new(at("2026-12-08T10:00:00+01:00")));
        let now = clock.clone();
        suggest.set_clock(Arc::new(move || *now.lock().unwrap()));
        let tracker = Arc::new(Tracker::default());
        suggest.set_tracked(tracker.clone());
        Self {
            root,
            suggest,
            tracker,
            finder,
            clock,
            work,
        }
    }

    fn set_now(&self, now: &str) {
        *self.clock.lock().unwrap() = at(now);
    }

    fn context(&self) -> Context {
        Context {
            folders: vec![FolderInfo {
                folder: self.work.to_string_lossy().into_owned(),
                remotes: Vec::new(),
                recent: 3,
            }],
            memory: String::new(),
            patterns: vec!["Rounds the time it logs to 5 minutes.".into()],
            claude_dir: None,
            generic: None,
        }
    }

    /// A `claude` that answers the n-th call with the n-th of `results`, and keeps what it was
    /// told.
    fn claude(&self, results: &[&str]) -> ClaudeCode {
        let bin = self.root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = bin.join("claude");
        std::fs::write(
            &script,
            r#"#!/bin/sh
d="$FAKE_DIR"
printf '%s|%s\n' "$*" "$(pwd -P)" >> "$d/calls"
n=$(wc -l < "$d/calls" | tr -d ' ')
cat > "$d/stdin.$n"
if [ -f "$d/hang" ]; then sleep 30 & echo $! > "$d/child"; wait; fi
echo '{"type":"system","subtype":"init"}'
cat "$d/out.$n"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        for (n, result) in results.iter().enumerate() {
            let line = json!({ "type": "result", "is_error": false, "result": result });
            std::fs::write(self.root.join(format!("out.{}", n + 1)), line.to_string()).unwrap();
        }
        self.agent()
    }

    /// The agent over the script of [`Self::claude`].
    fn agent(&self) -> ClaudeCode {
        ClaudeCode::new(Search {
            path: None,
            home: Some(self.root.join("home")),
            system: false,
            env: vec![
                ("PATH".into(), "/usr/bin:/bin".into()),
                ("FAKE_DIR".into(), self.root.clone().into_os_string()),
            ],
        })
        .with_program(self.root.join("bin/claude"))
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// What the n-th run of the stand-in `claude` was told.
    fn told(&self, n: usize) -> String {
        std::fs::read_to_string(self.root.join(format!("stdin.{n}"))).unwrap()
    }

    /// The Log my time suggestions, newest first.
    fn cards(&self) -> Vec<Suggestion> {
        self.suggest
            .store()
            .all()
            .into_iter()
            .rev()
            .filter(|s| s.time_log.is_some())
            .collect()
    }

    fn card(&self) -> Suggestion {
        self.cards().remove(0)
    }

    fn made(check: Check) -> String {
        match check {
            Check::Made(id) => id,
            other => panic!("no suggestion was made: {other:?}"),
        }
    }

    async fn run(&self, id: &str, claude: &ClaudeCode) -> Result<RunStatus, String> {
        self.suggest
            .run_option(id, "log_time", &self.context(), claude)
            .await
            .map(|run| run.status)
    }
}

/// The check blocks while it reads the numbers, as the host's does, so it is not run on a task.
async fn check(suggest: &Suggester, any: bool) -> Result<Check, String> {
    let suggest = suggest.clone();
    tokio::task::spawn_blocking(move || suggest.time_log_check(any))
        .await
        .unwrap()
}

#[tokio::test]
async fn thirty_minutes_on_tickets_since_the_start_of_today_make_the_suggestion() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 20.0);
    // The time on a ticket is what counts: a long task with none is not.
    rig.tracker
        .add("2026-12-08T08:30:00+01:00", "", "Look at the feed", 90.0);
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(at("2026-12-08T00:00:00+01:00"))
    );
    assert!(rig.cards().is_empty());

    rig.tracker.add(
        "2026-12-08T09:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        15.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let card = rig.card();
    assert_eq!(card.id, id);
    // Named by its date alone: no counts, so nothing on it can be out of date.
    assert_eq!(card.what, "Log your time since 8 Dec 00:00");
    assert!(!card.what.contains("PRJ"));
    assert!(
        !card.line.chars().any(|c| c.is_ascii_digit()),
        "{}",
        card.line
    );
    // A suggestion of its own sort: open at once, with no record behind it.
    assert_eq!(card.state, State::Open);
    assert_eq!(card.source, "time-tracker");
    assert!(card.session.is_empty() && card.quote.is_empty() && card.also.is_empty());
    let options: Vec<&str> = card.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(options, ["log_time", "dismiss"]);
    // The lists the page and the phone read have it, with the date it was frozen at.
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert_eq!(listed["suggestions"][0]["id"], id.as_str());
    assert_eq!(
        listed["suggestions"][0]["time_log"]["since"],
        "2026-12-08T00:00:00+01:00"
    );
    let all: Value = serde_json::from_str(&rig.suggest.all_line()).unwrap();
    assert_eq!(all["suggestions"][0]["id"], id.as_str());
}

#[tokio::test]
async fn one_suggestion_at_a_time_open_or_in_progress() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 50.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // Looked at again, and more time tracked: still the one.
    rig.tracker.add(
        "2026-12-08T09:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        60.0,
    );
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Open(id.clone())
    );
    // The button asks the same of it.
    assert_eq!(check(&rig.suggest, true).await.unwrap(), Check::Open(id));
    assert_eq!(rig.cards().len(), 1);
}

#[tokio::test]
async fn the_button_makes_it_for_any_time_on_a_ticket_and_says_when_there_is_none() {
    let rig = Rig::new();
    let nothing: Value = serde_json::from_str(&rig.suggest.time_card_line()).unwrap();
    assert_eq!(nothing["error"], "Nothing to log since 8 Dec 00:00");
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 5.0);
    // Five minutes are too few for the check that comes on its own, and enough for the button.
    assert!(matches!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(_)
    ));
    let suggest = rig.suggest.clone();
    let line = tokio::task::spawn_blocking(move || suggest.time_card_line())
        .await
        .unwrap();
    let made: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        made["suggestion"]["what"],
        "Log your time since 8 Dec 00:00"
    );
    assert_eq!(rig.cards().len(), 1);
    // A second press gives the one that is there.
    let suggest = rig.suggest.clone();
    let again: Value = serde_json::from_str(
        &tokio::task::spawn_blocking(move || suggest.time_card_line())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(again["suggestion"]["id"], made["suggestion"]["id"]);
}

#[tokio::test]
async fn the_run_is_told_the_minutes_of_each_ticket_and_day_and_what_to_say_first() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker
        .add("2026-12-08T08:50:00+01:00", "PRJ-1", "Fix the export", 15.4);
    rig.tracker.add(
        "2026-12-08T09:30:00+01:00",
        "PRJ-2",
        "Review the notes",
        25.0,
    );
    rig.tracker
        .add("2026-12-08T09:40:00+01:00", "", "Look at the feed", 20.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&["Added 55 min to PRJ-1 and 25 min to PRJ-2.\n\nLogged: all"]);
    assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Done);

    let told = rig.told(1);
    // Per ticket and day, in whole minutes; the time with no ticket is listed as left out.
    assert!(told.contains("Tuesday 2026-12-08"), "{told}");
    assert!(
        told.contains("- PRJ-1: 55 min in all on this day."),
        "{told}"
    );
    assert!(told.contains("Comment: Fix the export."), "{told}");
    assert!(
        told.contains("- PRJ-2: 25 min in all on this day."),
        "{told}"
    );
    assert!(
        told.contains("- No ticket, not logged: 20 min (Look at the feed)"),
        "{told}"
    );
    // The period, from the date of the suggestion to the moment the run started.
    assert!(told.contains("from 8 Dec 00:00 to 8 Dec 10:00"), "{told}");
    // It says what it is about to log before it calls a tool, reads what is logged first and adds
    // only what is missing, with the time tool of the tracker's own connector and no other way.
    for part in [
        "before you call any tool, say in one short message what you are about to log",
        "First read what is already logged on that ticket for that day",
        "minus the minutes already logged",
        "Running this twice in a row must never double the time",
        "Never edit or delete anything that is logged",
        "Do not reach the tracker any other way",
        "Date each work item with the day it is for, not with today",
        "Time that has no ticket is not logged. List it as left out.",
        "that is their go-ahead",
        "what you skipped and why",
        "`Logged: all`",
        "Rounds the time it logs to 5 minutes.",
    ] {
        assert!(told.contains(part), "{part}\n{told}");
    }
    // It is no work in a repository, and no task is made: none of that is in the prompt.
    assert!(!told.contains("Work in a git repository"), "{told}");
    assert!(!told.contains("Task: <id>"), "{told}");
    // The tracker is none that Construct names: the run uses whatever its own connector gives.
    for tracker in ["YouTrack", "Jira", "Linear"] {
        assert!(!told.contains(tracker), "{tracker}\n{told}");
    }
    // The run goes where most of the person's sessions ended, with the person's own setup.
    let call = &rig.calls()[0];
    assert!(call.contains("--permission-mode auto"), "{call}");
    assert!(
        call.ends_with(&format!("|{}", rig.work.display())),
        "{call}"
    );
    // The report is kept without the line that only says whether it is all there.
    let card = rig.card();
    let run = card.run.unwrap();
    assert_eq!(run.message, "Added 55 min to PRJ-1 and 25 min to PRJ-2.");
    assert_eq!(run.option, "log_time");
}

#[tokio::test]
async fn the_next_suggestion_starts_where_a_run_that_logged_everything_counted_up_to() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        "Added 40 min.\n\nLogged: all",
        "Added 40 min more.\n\nLogged: all",
    ]);
    rig.run(&id, &claude).await.unwrap();
    assert_eq!(
        rig.card().time_log.unwrap().until,
        "2026-12-08T10:00:00+01:00"
    );

    // The run is done, and waits to be closed: the next suggestion does not wait for that.
    rig.tracker
        .add("2026-12-08T09:30:00+01:00", "PRJ-1", "Fix the export", 20.0);
    rig.set_now("2026-12-08T12:00:00+01:00");
    // Tracked before the moment the run counted up to: it was in that run.
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(at("2026-12-08T10:00:00+01:00"))
    );
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_ne!(second, id);
    assert_eq!(rig.card().what, "Log your time since 8 Dec 10:00");
    rig.run(&second, &claude).await.unwrap();
    let told = rig.told(2);
    // The day's whole total is what the tracker is to hold: 40 and 20 and 35 minutes in all, of
    // which 35 came since the date. What the first run logged is what the run reads there.
    assert!(
        told.contains(
            "- PRJ-1: 1 h 35 min in all on this day, 35 min of it tracked since 8 Dec 10:00."
        ),
        "{told}"
    );
}

#[tokio::test]
async fn a_run_that_did_not_log_everything_leaves_the_date_where_it_was() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        "Added 40 min to PRJ-1; PRJ-2 was not found.\n\nLogged: partly",
        "Could not reach the tracker.",
    ]);
    rig.run(&id, &claude).await.unwrap();
    assert_eq!(rig.card().time_log.unwrap().next, "");
    // The person closes it; the next one covers the same time, and the run reads what is logged.
    let _ = rig.suggest.settle_line(&id, State::Closed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Log your time since 8 Dec 00:00");
    // A report with no last line at all does not count as logged either.
    rig.run(&second, &claude).await.unwrap();
    assert_eq!(rig.card().time_log.unwrap().next, "");
}

#[tokio::test]
async fn a_reply_that_finishes_the_work_moves_the_date_on() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        "Added 40 min to PRJ-1.\n\nLogged: partly",
        "Added the rest.\n\nLogged: all",
    ]);
    rig.run(&id, &claude).await.unwrap();
    assert_eq!(rig.card().time_log.unwrap().next, "");
    let reply = rig
        .suggest
        .reply(&id, "Round it to 15 minutes.", &claude)
        .await
        .unwrap();
    assert_eq!(reply.message, "Added the rest.");
    let told = rig.told(2);
    assert!(told.contains("Round it to 15 minutes."), "{told}");
    assert!(told.contains("Keep the last line of your report"), "{told}");
    assert_eq!(
        rig.card().time_log.unwrap().next,
        "2026-12-08T10:00:00+01:00"
    );
}

#[tokio::test]
async fn a_dismissed_suggestion_moves_the_date_to_the_moment_it_was_dismissed() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    rig.set_now("2026-12-08T12:00:00+01:00");
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    // What was skipped is not offered again, however much of it there is.
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 90.0);
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(at("2026-12-08T12:00:00+01:00"))
    );
    rig.tracker
        .add("2026-12-08T12:10:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.set_now("2026-12-08T13:00:00+01:00");
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Log your time since 8 Dec 12:00");
}

#[tokio::test]
async fn a_suggestion_does_not_reach_back_more_than_a_month() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // A person dismisses it, and is away for two months.
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    rig.set_now("2027-02-15T09:00:00+01:00");
    rig.tracker
        .add("2027-02-14T09:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Log your time since 15 Jan 09:00");
}

#[tokio::test]
async fn nothing_is_made_while_a_run_is_going_and_a_stopped_run_leaves_it_to_run_again() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    std::fs::write(rig.root.join("hang"), "").unwrap();
    let claude = rig.claude(&["Added 40 min.\n\nLogged: all"]);
    let running = {
        let (suggest, id, context) = (rig.suggest.clone(), id.clone(), rig.context());
        tokio::spawn(async move {
            let claude = claude;
            suggest.run_option(&id, "log_time", &context, &claude).await
        })
    };
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        if rig.card().is_running() {
            break;
        }
    }
    assert!(rig.card().is_running());
    // In progress: no second suggestion, however much time is tracked meanwhile.
    rig.tracker.add(
        "2026-12-08T09:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        90.0,
    );
    assert_eq!(
        check(&rig.suggest, true).await.unwrap(),
        Check::Open(id.clone())
    );
    // Nor a second run on it.
    let counted = rig.card().time_log.unwrap().until;
    let again = rig
        .suggest
        .run_option(&id, "log_time", &rig.context(), &rig.agent())
        .await;
    assert_eq!(again.unwrap_err(), "a run is going on this suggestion");
    // What the refused press counted up to is not kept: the run that goes counted up to its own.
    assert_eq!(rig.card().time_log.unwrap().until, counted);
    assert!(rig.suggest.stop_run(&id));
    let ended = running.await.unwrap();
    assert!(ended.is_err() || ended.unwrap().status == RunStatus::Failed);
    // The run did not count as logged: the date stays, and the suggestion is there to press again.
    let card = rig.card();
    assert_eq!(card.state, State::Open);
    assert_eq!(card.time_log.unwrap().next, "");
    assert_eq!(rig.cards().len(), 1);
}

#[tokio::test]
async fn nothing_to_log_when_the_time_has_gone_by_the_time_of_the_run() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    rig.tracker.0.lock().unwrap().clear();
    let error = rig.run(&id, &rig.claude(&["x"])).await.unwrap_err();
    assert_eq!(
        error,
        "Nothing to log since 8 Dec 00:00: no time is tracked on a ticket"
    );
    // Nothing was started, so there is nothing to wait for: it is open as it was.
    assert!(rig.calls().is_empty());
    assert!(rig.card().run.is_none());
}

#[tokio::test]
async fn the_finder_never_sees_the_suggestion_and_no_record_settles_it() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    rig.set_now("2026-12-08T12:00:00+01:00");
    // The finder says the suggestion is done, by a message that came after it.
    *rig.finder.says.lock().unwrap() =
        json!({ "done": [{ "id": id, "by": 0, "verdict": "done" }] }).to_string();
    rig.suggest.offer(&Turn {
        tool: "claude-code".into(),
        session: "s1".into(),
        time: "2026-12-08T11:30:00+01:00".into(),
        folder: "/w".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: "I logged my time by hand, thanks".into(),
        tools: Vec::new(),
    });
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.asked, 1);
    let asked = rig.finder.asked.lock().unwrap().join("\n");
    assert!(!asked.contains("Log your time"), "{asked}");
    assert!(!asked.contains(&id), "{asked}");
    assert_eq!(outcome.closed, 0);
    assert_eq!(rig.card().state, State::Open);
    // Nor can it name the option: a suggestion it finds has no Log it.
    *rig.finder.says.lock().unwrap() = json!({ "suggestions": [{
        "record": 0, "kind": "idea", "from": "you",
        "what": "Log my time", "quote": "log my time", "line": "I would log it.",
        "options": [{ "id": "log_time", "does": "Logs it." }],
    }] })
    .to_string();
    rig.suggest.offer(&Turn {
        tool: "claude-code".into(),
        session: "s2".into(),
        time: "2026-12-08T11:40:00+01:00".into(),
        folder: "/w".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: "log my time".into(),
        tools: Vec::new(),
    });
    rig.suggest.pass().await;
    let found: Vec<Suggestion> = rig
        .suggest
        .store()
        .all()
        .into_iter()
        .filter(|s| s.time_log.is_none())
        .collect();
    assert_eq!(found.len(), 1);
    assert!(found[0].choices.iter().all(|c| c.id != "log_time"));
}

#[tokio::test]
async fn the_agents_own_loop_looks_at_the_time_tracker_and_makes_the_suggestion_once() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let looping = tokio::spawn(rig.suggest.clone().run());
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        if !rig.cards().is_empty() {
            break;
        }
    }
    // The loop wakes every 40 ms: it looks at most once in a while, and one suggestion stays one.
    tokio::time::sleep(Duration::from_millis(300)).await;
    looping.abort();
    assert_eq!(rig.cards().len(), 1);
    assert_eq!(rig.card().what, "Log your time since 8 Dec 00:00");
}

#[tokio::test]
async fn only_the_newest_settled_suggestions_are_kept_and_the_date_still_follows() {
    let rig = Rig::new();
    let first = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    // One suggestion for each of 25 days, each dismissed at ten in the morning.
    for k in 0..25_u64 {
        let day = first + chrono::Days::new(k);
        rig.tracker.add(
            &format!("{day}T08:00:00+01:00"),
            "PRJ-1",
            "Fix the export",
            40.0,
        );
        rig.set_now(&format!("{day}T10:00:00+01:00"));
        let id = Rig::made(check(&rig.suggest, false).await.unwrap());
        let _ = rig.suggest.settle_line(&id, State::Dismissed);
    }
    // The twenty before it, and the last one.
    assert_eq!(rig.cards().len(), 21);
    assert_eq!(rig.card().what, "Log your time since 24 Dec 10:00");
}

/// A session of the person's own with `ticket`, active in each minute from `from` to `to`.
fn session(ticket: &str, from: &str, to: &str) -> SessionMinutes {
    let minute = |text: &str| at(text).timestamp() / 60;
    SessionMinutes {
        tasks: Vec::new(),
        tool: "claude-code".to_owned(),
        session: format!("session-{ticket}-{from}"),
        project: "/work/atlas".to_owned(),
        ticket: ticket.to_owned(),
        ticket_url: String::new(),
        unattended: false,
        area: String::new(),
        collection: String::new(),
        minutes: (minute(from)..minute(to)).collect(),
    }
}

#[test]
fn the_host_counts_the_days_of_the_persons_zone_as_the_page_does() {
    let sessions = vec![
        // 23:40 to 00:20 over midnight, and the morning of the next day.
        session(
            "PRJ-1",
            "2026-12-07T23:40:00+01:00",
            "2026-12-08T00:20:00+01:00",
        ),
        session(
            "PRJ-2",
            "2026-12-08T08:00:00+01:00",
            "2026-12-08T08:30:00+01:00",
        ),
        session("", "2026-12-08T09:00:00+01:00", "2026-12-08T09:10:00+01:00"),
    ];
    let host = HostTracked {
        read: Box::new(move || {
            Ok(TrackerInput {
                sessions: sessions.clone(),
                hidden_projects: Vec::new(),
                project_names: std::collections::BTreeMap::new(),
            })
        }),
        calendar: Arc::new(Zone(
            FixedOffset::east_opt(3600).unwrap(),
            "Europe/Berlin".to_owned(),
        )),
    };
    let (since, until) = (
        at("2026-12-07T23:50:00+01:00"),
        at("2026-12-08T10:00:00+01:00"),
    );
    let minutes = |days: &Days, day: NaiveDate, ticket: &str| -> f64 {
        days.iter()
            .filter(|(d, _)| *d == day)
            .flat_map(|(_, lines)| lines)
            .filter(|l| l.ticket == ticket)
            .map(|l| l.minutes)
            .sum()
    };
    let (d7, d8) = (
        NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(),
        NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
    );
    // From 23:50 on: ten minutes before midnight and twenty after, each on its own day.
    let since_then = host.lines(since, until, false).unwrap();
    assert!((minutes(&since_then, d7, "PRJ-1") - 10.0).abs() < 1.5);
    assert!((minutes(&since_then, d8, "PRJ-1") - 20.0).abs() < 1.5);
    assert!((minutes(&since_then, d8, "PRJ-2") - 30.0).abs() < 1.5);
    // The time with no ticket is there, as the page lists it.
    assert!((minutes(&since_then, d8, "No ticket") - 10.0).abs() < 1.5);
    // The whole days: all forty minutes of the first session, from the start of its first day.
    let whole = host.lines(since, until, true).unwrap();
    assert!((minutes(&whole, d7, "PRJ-1") - 20.0).abs() < 1.5);
    assert!((minutes(&whole, d8, "PRJ-1") - 20.0).abs() < 1.5);
    // A period that ends before it starts has nothing.
    assert!(host.lines(until, since, false).unwrap().is_empty());
}
