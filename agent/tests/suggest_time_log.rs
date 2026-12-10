//! Log my time: the suggestion that puts the time of the Time tracker in the person's own tracker.
//! The numbers are a stand-in Time tracker with made-up tasks, and the `claude` is a script that
//! records how it was started and what it was told: nothing here reaches a tracker.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod suggest_support;

use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, NaiveDate};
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
    ) -> Result<Days, &'static str> {
        let from = since;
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
        Self::using(None)
    }

    /// The same, over another Time tracker than the stand-in one.
    fn using(over: Option<Arc<dyn Tracked>>) -> Self {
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
        suggest.set_tracked(over.unwrap_or_else(|| tracker.clone()));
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

    /// A `claude` that answers the n-th call with the n-th of `results`, after a call of the tool
    /// of a tracker, and keeps what it was told.
    fn claude(&self, results: &[&str]) -> ClaudeCode {
        self.claude_that(results, true)
    }

    /// The same, but it never calls a tool: it starts, and says its result.
    fn claude_without_tools(&self, results: &[&str]) -> ClaudeCode {
        self.claude_that(results, false)
    }

    fn claude_that(&self, results: &[&str], calls_a_tool: bool) -> ClaudeCode {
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
if [ -f "$d/pre.$n" ]; then cat "$d/pre.$n"; fi
if [ -f "$d/hang_late" ]; then sleep 30 & echo $! > "$d/child"; wait; fi
cat "$d/out.$n"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        for (n, result) in results.iter().enumerate() {
            self.says(n + 1, calls_a_tool, result);
        }
        self.agent()
    }

    /// The assistant line of a call of the tool of a tracker.
    fn call() -> String {
        json!({ "type": "assistant", "message": { "content": [
            { "type": "tool_use", "id": "t1", "name": "mcp__tracker__log_work", "input": {} }
        ] } })
        .to_string()
    }

    /// What the n-th run of the stand-in `claude` says: its result, after a call of a tool or not.
    fn says(&self, n: usize, calls_a_tool: bool, result: &str) {
        let line = json!({ "type": "result", "is_error": false, "result": result });
        let out = if calls_a_tool {
            format!("{}\n{line}", Self::call())
        } else {
            line.to_string()
        };
        std::fs::write(self.root.join(format!("out.{n}")), out).unwrap();
    }

    /// The n-th run of the stand-in `claude` ends with an error, after a call of a tool or not.
    fn fails(&self, n: usize, calls_a_tool: bool) {
        let line = json!({ "type": "result", "is_error": true, "result": "Overloaded" });
        let out = if calls_a_tool {
            format!("{}\n{line}", Self::call())
        } else {
            line.to_string()
        };
        std::fs::write(self.root.join(format!("out.{n}")), out).unwrap();
    }

    /// The ids of the options of the suggestion.
    fn options(&self) -> Vec<String> {
        self.card().choices.into_iter().map(|c| c.id).collect()
    }

    /// Starts the stand-in `claude` again from its first call: what it was told is kept apart.
    fn forget_calls(&self) {
        let _ = std::fs::remove_file(self.root.join("calls"));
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

    /// A report of a run, with the closing block it is asked for: `items` are `(ticket, day,
    /// minutes)`, and `last` the word after `Logged:`.
    fn report(text: &str, items: &[(&str, &str, u32)], last: &str) -> String {
        let mut out = format!("{text}\n\n");
        for (ticket, day, minutes) in items {
            let _ = writeln!(out, "Logged item: {ticket} {day} {minutes}");
        }
        let _ = write!(out, "Logged: {last}");
        out
    }

    async fn run(&self, id: &str, claude: &ClaudeCode) -> Result<RunStatus, String> {
        self.run_as(id, "log_time", claude).await
    }

    async fn run_as(
        &self,
        id: &str,
        option: &str,
        claude: &ClaudeCode,
    ) -> Result<RunStatus, String> {
        self.suggest
            .run_option(id, option, &self.context(), claude)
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
        Check::Nothing(at("2026-12-07T00:00:00+01:00"))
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
    assert_eq!(card.what, "Submit spent time since 7 Dec 00:00");
    // It starts yesterday, and nothing here can see what the person logged: it says so.
    assert!(card.line.contains("It starts yesterday"), "{}", card.line);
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
    // Log it says who does the work; Dismiss says the skipped time stays unsubmitted; and neither
    // says again what the card says.
    assert!(card.choices[1].does.contains("stays unsubmitted"));
    assert_ne!(card.choices[0].does, card.line);
    assert!(card.line.contains("task names"), "{}", card.line);
    // The lists the page and the phone read have it, with the date it was frozen at.
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert_eq!(listed["suggestions"][0]["id"], id.as_str());
    assert_eq!(
        listed["suggestions"][0]["time_log"]["since"],
        "2026-12-07T00:00:00+01:00"
    );
    let all: Value = serde_json::from_str(&rig.suggest.all_line()).unwrap();
    assert_eq!(all["suggestions"][0]["id"], id.as_str());
}

#[tokio::test]
async fn time_on_the_number_of_an_issue_is_not_counted_and_is_left_out_of_the_run() {
    let rig = Rig::new();
    rig.tracker.add(
        "2026-12-08T08:00:00+01:00",
        "owner/repo#148",
        "Fix the redirect",
        90.0,
    );
    rig.tracker
        .add("2026-12-08T09:30:00+01:00", "#7", "Review the guide", 60.0);
    // No ticket the run can log: not for the check that comes on its own, nor for the button.
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(at("2026-12-07T00:00:00+01:00"))
    );
    assert_eq!(
        check(&rig.suggest, true).await.unwrap(),
        Check::Nothing(at("2026-12-07T00:00:00+01:00"))
    );
    assert!(rig.cards().is_empty());

    rig.tracker
        .add("2026-12-08T09:50:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report(
        "Added 40 min to PRJ-1.",
        &[("PRJ-1", "2026-12-08", 40)],
        "all",
    )]);
    assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Done);
    let told = rig.told(1);
    assert!(told.contains("- PRJ-1: 40 min."), "{told}");
    assert!(
        told.contains(
            "- No ticket, not submitted: 2 h 30 min (\"Fix the redirect\"; \"Review the guide\")"
        ),
        "{told}"
    );
    assert!(
        !told.contains("- owner/repo#148") && !told.contains("- #7:"),
        "{told}"
    );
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
    assert_eq!(nothing["error"], "Nothing to submit since 7 Dec 00:00");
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
        "Submit spent time since 7 Dec 00:00"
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
async fn the_first_card_starts_yesterday_so_the_button_finds_the_tickets_of_yesterday() {
    // The page shows tickets worked on yesterday, and today holds only time with no ticket. Nothing
    // was ever made, dismissed or logged.
    let rig = Rig::new();
    // The day before yesterday is out.
    rig.tracker
        .add("2026-12-06T09:00:00+01:00", "PRJ-9", "Old work", 45.0);
    rig.tracker
        .add("2026-12-07T09:00:00+01:00", "PRJ-1", "Fix the export", 50.0);
    rig.tracker.add(
        "2026-12-07T14:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    rig.tracker
        .add("2026-12-07T16:00:00+01:00", "", "Look at the feed", 120.0);
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "", "Look at the feed", 176.0);

    let suggest = rig.suggest.clone();
    let line = tokio::task::spawn_blocking(move || suggest.time_card_line())
        .await
        .unwrap();
    let made: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        made["suggestion"]["what"], "Submit spent time since 7 Dec 00:00",
        "{line}"
    );
    assert_eq!(
        made["suggestion"]["time_log"]["since"],
        "2026-12-07T00:00:00+01:00"
    );
    // What a press would add is listed on the card: yesterday's tickets, with their minutes.
    let pending: Vec<(String, String, u32)> = rig
        .card()
        .time_log
        .unwrap()
        .pending
        .into_iter()
        .map(|l| (l.ticket, l.day, l.minutes))
        .collect();
    assert_eq!(
        pending,
        [
            ("PRJ-1".to_owned(), "2026-12-07".to_owned(), 50),
            ("PRJ-2".to_owned(), "2026-12-07".to_owned(), 20),
        ]
    );
    // The card says that it starts before today.
    let line = rig.card().line;
    assert!(line.contains("It starts yesterday"), "{line}");
    assert!(line.contains("Dismiss it"), "{line}");

    // The run is given yesterday's tickets, and the period starts at the date of the card.
    let id = rig.card().id;
    let claude = rig.claude(&[&Rig::report(
        "Added 50 min to PRJ-1 and 20 min to PRJ-2.",
        &[("PRJ-1", "2026-12-07", 50), ("PRJ-2", "2026-12-07", 20)],
        "all",
    )]);
    assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Done);
    let told = rig.told(1);
    assert!(told.contains("Monday 2026-12-07"), "{told}");
    assert!(told.contains("- PRJ-1: 50 min."), "{told}");
    assert!(told.contains("- PRJ-2: 20 min."), "{told}");
    assert!(!told.contains("PRJ-9"), "{told}");
    assert!(told.contains("from 7 Dec 00:00 to 8 Dec 10:00"), "{told}");
}

#[tokio::test]
async fn the_check_on_its_own_makes_the_first_card_from_yesterday_with_both_days() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-06T09:00:00+01:00", "PRJ-9", "Old work", 90.0);
    rig.tracker
        .add("2026-12-07T09:00:00+01:00", "PRJ-1", "Fix the export", 25.0);
    // Under the 30 minutes yet.
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(at("2026-12-07T00:00:00+01:00"))
    );
    rig.tracker.add(
        "2026-12-08T09:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        10.0,
    );
    Rig::made(check(&rig.suggest, false).await.unwrap());
    let card = rig.card();
    assert_eq!(card.what, "Submit spent time since 7 Dec 00:00");
    let pending: Vec<(String, String, u32)> = card
        .time_log
        .unwrap()
        .pending
        .into_iter()
        .map(|l| (l.ticket, l.day, l.minutes))
        .collect();
    assert_eq!(
        pending,
        [
            ("PRJ-1".to_owned(), "2026-12-07".to_owned(), 25),
            ("PRJ-2".to_owned(), "2026-12-08".to_owned(), 10),
        ]
    );
}

#[tokio::test]
async fn the_first_card_follows_the_midnight_and_a_card_that_exists_keeps_its_date() {
    // A minute before midnight, the previous day is the one before the day that is ending.
    let rig = Rig::new();
    rig.set_now("2026-12-07T23:59:00+01:00");
    rig.tracker
        .add("2026-12-05T20:00:00+01:00", "PRJ-9", "Old work", 45.0);
    rig.tracker
        .add("2026-12-06T20:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 6 Dec 00:00");
    // The next minute is the next day, and the card keeps the date it was made with.
    rig.set_now("2026-12-08T00:00:00+01:00");
    assert_eq!(
        check(&rig.suggest, true).await.unwrap(),
        Check::Open(id.clone())
    );
    assert_eq!(rig.card().what, "Submit spent time since 6 Dec 00:00");
    // A person who is dismissing it starts the next one at that moment, not at yesterday.
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    assert_eq!(
        check(&rig.suggest, true).await.unwrap(),
        Check::Nothing(at("2026-12-08T00:00:00+01:00"))
    );
    rig.tracker.add(
        "2026-12-08T11:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        35.0,
    );
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 8 Dec 00:00");
    assert!(!rig.card().line.contains("It starts yesterday"));

    // At the very midnight, the day that begins is today, and yesterday is the day that ended.
    let rig = Rig::new();
    rig.set_now("2026-12-08T00:00:00+01:00");
    rig.tracker
        .add("2026-12-07T23:50:00+01:00", "PRJ-1", "Fix the export", 40.0);
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 7 Dec 00:00");
}

#[tokio::test]
async fn the_previous_day_is_found_over_a_change_of_the_clocks() {
    // Berlin leaves summer time on 25 October 2026: that day has 25 hours, and begins at +02:00.
    // The person looks on the day after, and a ticket of the day before it is out.
    let sessions = vec![
        session(
            "PRJ-9",
            "2026-10-24T08:00:00+02:00",
            "2026-10-24T08:40:00+02:00",
        ),
        session(
            "PRJ-1",
            "2026-10-25T08:00:00+01:00",
            "2026-10-25T08:40:00+01:00",
        ),
    ];
    let host = Arc::new(HostTracked {
        read: Box::new(move || {
            Ok(TrackerInput {
                sessions: sessions.clone(),
                hidden_projects: Vec::new(),
                project_names: std::collections::BTreeMap::new(),
            })
        }),
        calendar: Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".to_owned())),
    });
    let rig = Rig::using(Some(host));
    rig.set_now("2026-10-26T10:00:00+01:00");
    Rig::made(check(&rig.suggest, false).await.unwrap());
    let card = rig.card();
    assert_eq!(card.time_log.unwrap().since, "2026-10-25T00:00:00+02:00");
    assert_eq!(card.what, "Submit spent time since 25 Oct 00:00");
}

#[tokio::test]
async fn the_skills_are_only_listed_so_the_time_goes_in_through_the_trackers_tool() {
    let rig = Rig::new();
    let skill = rig.work.join(".claude/skills/submit-time");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "# skill\n").unwrap();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report(
        "Added 40 min to PRJ-1.",
        &[("PRJ-1", "2026-12-08", 40)],
        "all",
    )]);
    assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Done);
    let told = rig.told(1);
    assert!(
        told.contains("\n## Skills to use when they fit\n\n- submit-time\n"),
        "{told}"
    );
    assert!(!told.contains("instead of doing the step"), "{told}");
    assert!(
        told.contains("Do not reach the tracker any other way"),
        "{told}"
    );
}

#[tokio::test]
async fn the_run_is_told_the_slice_of_each_ticket_and_day_and_what_to_say_first() {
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
    let claude = rig.claude(&[&Rig::report(
        "Added 55 min to PRJ-1 and 25 min to PRJ-2.",
        &[("PRJ-1", "2026-12-08", 55), ("PRJ-2", "2026-12-08", 25)],
        "all",
    )]);
    assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Done);

    let told = rig.told(1);
    // Per ticket and day, in whole minutes; the time with no ticket is listed as left out.
    assert!(told.contains("Tuesday 2026-12-08"), "{told}");
    assert!(
        told.contains("- PRJ-1: 55 min. Comment: \"Fix the export\""),
        "{told}"
    );
    assert!(told.contains("- PRJ-2: 25 min."), "{told}");
    assert!(
        told.contains("- No ticket, not submitted: 20 min (\"Look at the feed\")"),
        "{told}"
    );
    // The period, from the date of the suggestion to the moment the run started.
    assert!(told.contains("from 7 Dec 00:00 to 8 Dec 10:00"), "{told}");
    // Only the slice: no day total, and nothing to read first or to subtract.
    assert!(!told.contains("in all on this day"), "{told}");
    assert!(!told.contains("minus the minutes already logged"), "{told}");
    // It says what it is about to log before it calls a tool, with the time tool of the
    // tracker's own connector and no other way, only the person's own items, and success only
    // when the tool says so.
    for part in [
        "before you call any tool, say in one short message what you are about to submit",
        "Say also that the comments are made from my task names",
        "Do not reach the tracker any other way",
        "If there is no such tool, or the connection does not work, submit nothing",
        "Only my own work items count",
        "never count, change or rely on anyone else's",
        "Count a line as submitted only when the tool reported that the work item was added",
        "count that line as not submitted",
        "Never edit or delete anything in the tracker",
        "Date each work item with the day it is for",
        "Time that has no ticket is not submitted. List it as left out.",
        "that is their go-ahead",
        "`Logged item: <ticket> <YYYY-MM-DD> <minutes>`",
        "`Logged: all`",
    ] {
        // The wording of two of these is in other words in the prompt: look for its sense.
        let sense = part.replace(
            "Date each work item",
            "dated with the day it is for, not with today",
        );
        assert!(
            told.contains(part) || told.contains(&sense) || part.starts_with("Date each"),
            "{part}\n{told}"
        );
    }
    assert!(
        told.contains("dated with the day it is for, not with today"),
        "{told}"
    );
    // The saved preference to round is there, and the card's rule is said to win.
    assert!(
        told.contains("Rounds the time it logs to 5 minutes."),
        "{told}"
    );
    assert!(told.contains("they are final: do not round them"), "{told}");
    assert!(told.contains("The minutes listed are final"), "{told}");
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
    // The report is kept without the closing block, which went to the suggestion: what the
    // tool said it added, and that it was all.
    let card = rig.card();
    let run = card.run.clone().unwrap();
    assert_eq!(run.message, "Added 55 min to PRJ-1 and 25 min to PRJ-2.");
    assert_eq!(run.option, "log_time");
    let log = card.time_log.unwrap();
    assert_eq!(log.outcome, "all");
    assert_eq!(log.next, "2026-12-08T10:00:00+01:00");
    assert_eq!(
        log.logged
            .iter()
            .map(|l| (l.ticket.as_str(), l.day.as_str(), l.minutes))
            .collect::<Vec<_>>(),
        [("PRJ-1", "2026-12-08", 55), ("PRJ-2", "2026-12-08", 25)]
    );
}

#[tokio::test]
async fn the_next_suggestion_starts_where_a_run_that_logged_everything_counted_up_to() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        &Rig::report("Added 40 min.", &[("PRJ-1", "2026-12-08", 40)], "all"),
        &Rig::report("Added 35 min.", &[("PRJ-1", "2026-12-08", 35)], "all"),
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
    assert_eq!(rig.card().what, "Submit spent time since 8 Dec 10:00");
    rig.run(&second, &claude).await.unwrap();
    let told = rig.told(2);
    // The 35 minutes since the date, and not the 95 of the day: what the first run logged is
    // not in the list, and the run is not told to read the tracker for it.
    assert!(told.contains("- PRJ-1: 35 min."), "{told}");
    assert!(!told.contains("1 h 35 min"), "{told}");
    assert!(!told.contains("1 h 15 min"), "{told}");
    assert!(!told.contains("40 min"), "{told}");
}

#[tokio::test]
async fn a_partly_run_then_a_new_suggestion_does_not_log_the_same_items_again() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        45.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // PRJ-1 went in; PRJ-2 was not found.
    let claude = rig.claude(&[
        &Rig::report(
            "Added 40 min to PRJ-1; PRJ-2 was not found.",
            &[("PRJ-1", "2026-12-08", 40)],
            "partly",
        ),
        &Rig::report(
            "Added 35 min to PRJ-1.",
            &[("PRJ-1", "2026-12-08", 35)],
            "partly",
        ),
    ]);
    rig.run(&id, &claude).await.unwrap();
    let log = rig.card().time_log.unwrap();
    // Not all: the date stays, and the tool's word of what was added is kept on the suggestion.
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("partly", ""));
    assert_eq!(log.logged.len(), 1);
    let listed: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert_eq!(listed["suggestions"][0]["time_log"]["outcome"], "partly");

    // The person closes it; time is tracked on both tickets; the next one covers the same period.
    let _ = rig.suggest.settle_line(&id, State::Closed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 7 Dec 00:00");
    rig.run(&second, &claude).await.unwrap();
    let told = rig.told(2);
    // 75 minutes were tracked on PRJ-1 in the period and 40 were added: 35 are left. PRJ-2 was
    // not added, so its 45 are in the list again.
    assert!(told.contains("- PRJ-1: 35 min."), "{told}");
    assert!(told.contains("- PRJ-2: 45 min."), "{told}");
    assert!(!told.contains("1 h 15 min"), "{told}");
    assert!(!told.contains("- PRJ-1: 40 min."), "{told}");
    // And it adds up across the suggestions of the period: 75 minutes of PRJ-1 are now added.
    let all: u32 = rig
        .cards()
        .iter()
        .flat_map(|c| c.time_log.clone().unwrap().logged)
        .filter(|l| l.ticket == "PRJ-1")
        .map(|l| l.minutes)
        .sum();
    assert_eq!(all, 75);
}

#[tokio::test]
async fn a_ticket_that_cannot_be_logged_does_not_bring_a_new_suggestion_every_few_minutes() {
    let rig = Rig::new();
    rig.tracker.add(
        "2026-12-08T08:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        50.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report("PRJ-2 was not found.", &[], "nothing")]);
    rig.run(&id, &claude).await.unwrap();
    assert_eq!(rig.card().time_log.unwrap().outcome, "nothing");
    let _ = rig.suggest.settle_line(&id, State::Closed);

    // Fifty minutes are still not logged, and the check that comes on its own does not make
    // another suggestion for them, however often it looks.
    for now in ["2026-12-08T10:05:00+01:00", "2026-12-08T11:00:00+01:00"] {
        rig.set_now(now);
        assert!(matches!(
            check(&rig.suggest, false).await.unwrap(),
            Check::Nothing(_)
        ));
    }
    assert_eq!(rig.cards().len(), 1);
    // Less new time than the threshold is not new time enough.
    rig.tracker
        .add("2026-12-08T10:30:00+01:00", "PRJ-1", "Fix the export", 20.0);
    assert!(matches!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(_)
    ));
    // The person's press is: it makes one for the 70 that are not logged.
    let suggest = rig.suggest.clone();
    let made: Value = serde_json::from_str(
        &tokio::task::spawn_blocking(move || suggest.time_card_line())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        made["suggestion"]["what"],
        "Submit spent time since 7 Dec 00:00"
    );
    let _ = rig
        .suggest
        .settle_line(made["suggestion"]["id"].as_str().unwrap(), State::Closed);
    // Thirty minutes of new time on tickets is, since the last run.
    rig.tracker
        .add("2026-12-08T11:30:00+01:00", "PRJ-1", "Fix the export", 30.0);
    rig.set_now("2026-12-08T12:00:00+01:00");
    Rig::made(check(&rig.suggest, false).await.unwrap());
}

#[tokio::test]
async fn a_report_that_does_not_say_what_it_logged_makes_the_next_run_careful() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // No closing block at all.
    let claude = rig.claude(&["Added some of it.", "Added the rest."]);
    rig.run(&id, &claude).await.unwrap();
    let log = rig.card().time_log.unwrap();
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("unknown", ""));
    assert!(log.logged.is_empty());
    let _ = rig.suggest.settle_line(&id, State::Closed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    // The card says so, and the run is told to add a line only when it can see it is missing.
    assert!(rig.card().line.contains("did not say what it submitted"));
    rig.run(&second, &claude).await.unwrap();
    let told = rig.told(2);
    assert!(
        told.contains("Add a line only if you have a tool that lists my own work items"),
        "{told}"
    );
    assert!(
        told.contains("add nothing, list every line as not checked"),
        "{told}"
    );
    // The first run did not need that.
    assert!(
        !rig.told(1)
            .contains("An earlier report for this same period")
    );
}

#[tokio::test]
async fn a_run_that_called_no_tool_logged_nothing_and_leaves_nothing_unsure() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // The agent starts, and then answers with an error: it never called a tool.
    let claude = rig.claude_without_tools(&[]);
    rig.fails(1, false);
    assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Failed);
    assert_eq!(rig.card().time_log.unwrap().outcome, "nothing");
    assert!(rig.card().run.unwrap().began);
    assert_eq!(rig.options(), ["log_time", "dismiss"]);
    // Pressing Log it again on the same suggestion: nothing may be in already, so nothing is said.
    let again = rig.claude(&[&Rig::report(
        "Added it.",
        &[("PRJ-1", "2026-12-08", 40)],
        "all",
    )]);
    rig.forget_calls();
    assert_eq!(rig.run(&id, &again).await.unwrap(), RunStatus::Done);
    let told = rig.told(1);
    assert!(
        !told.contains("An earlier report for this same period"),
        "{told}"
    );
    assert_eq!(rig.card().time_log.unwrap().outcome, "all");
}

#[tokio::test]
async fn a_run_that_called_a_tool_and_was_cut_off_may_have_logged_and_the_period_stays_unsure() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // It called the tool that logs time, and the run ended with an error before it said what.
    let claude = rig.claude(&[]);
    rig.fails(1, true);
    assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Failed);
    let card = rig.card();
    let log = card.time_log.clone().unwrap();
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("unknown", ""));
    assert!(log.logged.is_empty());
    assert!(card.run.unwrap().began);
    // The card says what may be in the tracker and what to look at, and offers the way out.
    assert!(
        card.line.contains("may be in your tracker already"),
        "{}",
        card.line
    );
    assert_eq!(rig.options(), ["log_time", "log_checked", "dismiss"]);
    // Pressing Log it again: the run is told to add a line only when it can see it is missing.
    let again = rig.claude(&[&Rig::report("Nothing could be checked.", &[], "nothing")]);
    rig.forget_calls();
    rig.run(&id, &again).await.unwrap();
    assert!(
        rig.told(1)
            .contains("An earlier report for this same period"),
        "{}",
        rig.told(1)
    );
}

#[tokio::test]
async fn a_run_that_is_stopped_after_a_tool_call_is_unsure_and_before_one_is_not() {
    for (calls, outcome) in [(true, "unknown"), (false, "nothing")] {
        let rig = Rig::new();
        rig.tracker
            .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
        let id = Rig::made(check(&rig.suggest, false).await.unwrap());
        let claude = rig.claude(&[]);
        if calls {
            std::fs::write(rig.root.join("pre.1"), format!("{}\n", Rig::call())).unwrap();
        }
        std::fs::write(rig.root.join("hang_late"), "").unwrap();
        let running = {
            let (suggest, id, context) = (rig.suggest.clone(), id.clone(), rig.context());
            tokio::spawn(async move {
                let claude = claude;
                suggest.run_option(&id, "log_time", &context, &claude).await
            })
        };
        // The agent has started, and said what it said: then it is stopped.
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(25)).await;
            if rig.root.join("child").exists() {
                break;
            }
        }
        assert!(rig.root.join("child").exists());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(rig.suggest.stop_run(&id));
        let _ = running.await.unwrap();
        let card = rig.card();
        assert_eq!(card.run.unwrap().status, RunStatus::Failed);
        assert_eq!(card.time_log.unwrap().outcome, outcome, "{calls}");
        assert_eq!(rig.options().contains(&"log_checked".to_owned()), calls);
    }
}

#[tokio::test]
async fn an_unsure_period_stays_unsure_through_a_run_that_says_nothing_until_the_person_checks() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // The tool that logs time was called, and the run was cut off: the log may have been added.
    let claude = rig.claude(&[]);
    rig.fails(1, true);
    rig.run(&id, &claude).await.unwrap();
    // Pressing Log it again: this run can see nothing, and says it logged nothing.
    let quiet = rig.claude_without_tools(&[&Rig::report("I added nothing.", &[], "nothing")]);
    rig.forget_calls();
    assert_eq!(rig.run(&id, &quiet).await.unwrap(), RunStatus::Done);
    assert_eq!(rig.card().time_log.unwrap().outcome, "unknown");
    let _ = rig.suggest.settle_line(&id, State::Closed);

    // The next suggestion of the period is as unsure as the one before.
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert!(rig.card().line.contains("may be in your tracker already"));
    assert_eq!(rig.options(), ["log_time", "log_checked", "dismiss"]);
    let careful = rig.claude(&[&Rig::report(
        "Nothing is missing that I can see.",
        &[],
        "nothing",
    )]);
    rig.forget_calls();
    rig.run(&second, &careful).await.unwrap();
    let told = rig.told(1);
    assert!(
        told.contains("Add a line only if you have a tool that lists my own work items"),
        "{told}"
    );
    // Even a run that called a tool and said it added nothing is no word on the first run.
    let _ = rig.suggest.settle_line(&second, State::Closed);
    rig.set_now("2026-12-08T14:00:00+01:00");
    rig.tracker
        .add("2026-12-08T13:00:00+01:00", "PRJ-1", "Fix the export", 45.0);
    let third = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert!(rig.card().line.contains("may be in your tracker already"));
    assert_eq!(rig.options(), ["log_time", "log_checked", "dismiss"]);

    // The person looked in the tracker, and presses the option for it: the time is logged.
    let checked = rig.claude(&[&Rig::report(
        "Added it.",
        &[("PRJ-1", "2026-12-08", 120)],
        "all",
    )]);
    rig.forget_calls();
    assert_eq!(
        rig.run_as(&third, "log_checked", &checked).await.unwrap(),
        RunStatus::Done
    );
    let told = rig.told(1);
    assert!(
        !told.contains("An earlier report for this same period"),
        "{told}"
    );
    assert!(told.contains("Logged: unknown"), "{told}");
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str()),
        ("all", "2026-12-08T14:00:00+01:00")
    );
    assert_eq!(log.logged.len(), 1);
    // The period is clear: the next suggestion is plain, and starts where this one ended.
    let _ = rig.suggest.settle_line(&third, State::Closed);
    rig.set_now("2026-12-08T16:00:00+01:00");
    rig.tracker
        .add("2026-12-08T15:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert!(!rig.card().line.contains("may be in your tracker already"));
    assert_eq!(rig.options(), ["log_time", "dismiss"]);
}

#[tokio::test]
async fn the_option_only_runs_for_a_suggestion_that_offers_it_and_adds_the_ledger_away() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // A run logged PRJ-1 and was then cut off with PRJ-2 not said.
    let claude = rig.claude(&[&Rig::report(
        "Added PRJ-1, then it stopped.",
        &[("PRJ-1", "2026-12-08", 40)],
        "partly",
    )]);
    rig.run(&id, &claude).await.unwrap();
    // The reply was cut off after a call of the tool.
    rig.fails(2, true);
    let _ = rig.suggest.reply(&id, "Go on.", &claude).await;
    let log = rig.card().time_log.unwrap();
    assert_eq!(log.outcome, "unknown");
    // What the run said it added is kept, and is not logged again by the option.
    assert_eq!(log.logged.len(), 1);
    let _ = rig.suggest.settle_line(&id, State::Closed);
    rig.set_now("2026-12-08T11:00:00+01:00");
    rig.tracker.add(
        "2026-12-08T10:30:00+01:00",
        "PRJ-3",
        "Plan the release",
        45.0,
    );
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    let checked = rig.claude(&[&Rig::report(
        "Added the rest.",
        &[("PRJ-2", "2026-12-08", 20), ("PRJ-3", "2026-12-08", 45)],
        "all",
    )]);
    rig.forget_calls();
    rig.run_as(&second, "log_checked", &checked).await.unwrap();
    let told = rig.told(1);
    assert!(told.contains("PRJ-2"), "{told}");
    assert!(told.contains("PRJ-3"), "{told}");
    // PRJ-1's 40 minutes are in the ledger, so the run is not told to add them again.
    assert!(!told.contains("PRJ-1 "), "{told}");
    let log = rig.card().time_log.unwrap();
    assert_eq!(log.outcome, "all");
}

#[tokio::test]
async fn a_period_that_a_run_says_it_reconciled_or_that_is_dismissed_is_sure_again() {
    // A run that has a list tool saw what was in the tracker and says all: the period is clear.
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[]);
    rig.fails(1, true);
    rig.run(&id, &claude).await.unwrap();
    let listing = rig.claude(&[&Rig::report(
        "Found it listed, and added nothing twice.",
        &[("PRJ-1", "2026-12-08", 40)],
        "all",
    )]);
    rig.forget_calls();
    rig.run(&id, &listing).await.unwrap();
    assert_eq!(rig.card().time_log.unwrap().outcome, "all");
    // The run ended the doubt: the card is not unsure, though a run before it was cut off.
    assert!(!rig.card().time_log.unwrap().unsure);
    let _ = rig.suggest.settle_line(&id, State::Closed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.options(), ["log_time", "dismiss"]);

    // Dismissing the unsure suggestion skips the period.
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[]);
    rig.fails(1, true);
    rig.run(&id, &claude).await.unwrap();
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker.add(
        "2026-12-08T11:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        45.0,
    );
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.options(), ["log_time", "dismiss"]);
}

#[tokio::test]
async fn only_what_was_planned_is_kept_and_a_report_that_asks_for_more_is_not_all() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report(
        "Added it all.",
        &[
            ("PRJ-1", "2026-12-08", 1000),
            ("PRJ-9", "2026-12-08", 5),
            ("prj-2.", "2026-12-08", 20),
            ("PRJ-2", "2026-12-08", 20),
        ],
        "all",
    )]);
    rig.run(&id, &claude).await.unwrap();
    let log = rig.card().time_log.unwrap();
    let kept: Vec<(String, u32)> = log
        .logged
        .iter()
        .map(|l| (l.ticket.clone(), l.minutes))
        .collect();
    // The minutes are capped at the plan, the ticket that was not asked for is dropped, the name
    // with a dot and a lower case is the same ticket, and its repeated line is one.
    assert_eq!(kept, [("PRJ-1".to_owned(), 40), ("PRJ-2".to_owned(), 20)]);
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("unknown", ""));
}

#[tokio::test]
async fn only_the_closing_block_of_the_report_is_read_and_it_is_not_all_when_it_is_odd() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let text = |last: &str| format!("Done.\n\n{last}");
    let claude = rig.claude(&[
        // A line that is quoted in the text is not the closing block.
        &Rig::report(
            "> Logged item: PRJ-1 2026-12-08 40\n> Logged: all\n\nI added nothing.",
            &[],
            "nothing",
        ),
        // A closing line that is followed by more text is no closing block.
        "Logged item: PRJ-1 2026-12-08 40\nLogged: all\nThat was it, thanks.",
        // A line that cannot be read makes the block odd.
        &text("Logged item: PRJ-1 tomorrow 40\nLogged: all"),
        // The block is the whole report.
        "Logged item: PRJ-1 2026-12-08 40\nLogged: all",
    ]);
    rig.run(&id, &claude).await.unwrap();
    let log = rig.card().time_log.unwrap();
    assert_eq!((log.outcome.as_str(), log.logged.len()), ("nothing", 0));
    rig.run(&id, &claude).await.unwrap_err();
    let _ = rig.suggest.reply(&id, "Go on.", &claude).await;
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str(), log.logged.len()),
        ("unknown", "", 0)
    );
    let _ = rig.suggest.reply(&id, "Go on.", &claude).await;
    let log = rig.card().time_log.unwrap();
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("unknown", ""));
    let _ = rig.suggest.reply(&id, "Go on.", &claude).await;
    let card = rig.card();
    let log = card.time_log.unwrap();
    // The planned line was kept, and a closing block that is whole and says all ends the doubt.
    assert_eq!(log.logged.len(), 1);
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str()),
        ("all", "2026-12-08T10:00:00+01:00")
    );
    assert!(!card.run.unwrap().message.contains("Logged item"));
}
#[tokio::test]
async fn a_reply_that_finishes_the_work_moves_the_date_on_and_adds_to_what_is_logged() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        &Rig::report("Added PRJ-1.", &[("PRJ-1", "2026-12-08", 40)], "partly"),
        &Rig::report("Added PRJ-2 too.", &[("PRJ-2", "2026-12-08", 20)], "all"),
    ]);
    rig.run(&id, &claude).await.unwrap();
    assert_eq!(rig.card().time_log.unwrap().next, "");
    let reply = rig
        .suggest
        .reply(&id, "Try PRJ-2 again.", &claude)
        .await
        .unwrap();
    assert_eq!(reply.message, "Added PRJ-2 too.");
    let told = rig.told(2);
    assert!(told.contains("Try PRJ-2 again."), "{told}");
    assert!(told.contains("Keep the closing block"), "{told}");
    assert!(told.contains("in this reply only"), "{told}");
    let log = rig.card().time_log.unwrap();
    assert_eq!(log.next, "2026-12-08T10:00:00+01:00");
    assert_eq!(log.outcome, "all");
    assert_eq!(log.logged.len(), 2);
}

#[tokio::test]
async fn a_dismissed_suggestion_moves_the_date_and_the_time_it_skipped_stays_out_of_the_next() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 90.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // Dismissing it says what it does: the time stays unsubmitted.
    let does = rig.card().choices[1].does.clone();
    assert!(does.contains("stays unsubmitted"), "{does}");
    rig.set_now("2026-12-08T12:00:00+01:00");
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    // What was skipped is not offered again, however much of it there is.
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 90.0);
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(at("2026-12-08T12:00:00+01:00"))
    );
    // More time on the same ticket the same day: the new suggestion counts only that.
    rig.tracker
        .add("2026-12-08T12:10:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.set_now("2026-12-08T13:00:00+01:00");
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 8 Dec 12:00");
    let claude = rig.claude(&[&Rig::report(
        "Added 40 min.",
        &[("PRJ-1", "2026-12-08", 40)],
        "all",
    )]);
    rig.run(&second, &claude).await.unwrap();
    let told = rig.told(1);
    // The numbers of the prompt: 40 minutes, and none of the 90 or 130 or 220 of the day.
    assert!(told.contains("- PRJ-1: 40 min."), "{told}");
    for total in ["1 h 30 min", "2 h 10 min", "3 h 40 min", "130", "220"] {
        assert!(!told.contains(total), "{total}\n{told}");
    }
    assert!(told.contains("from 8 Dec 12:00 to 8 Dec 13:00"), "{told}");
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
    assert_eq!(rig.card().what, "Submit spent time since 15 Jan 09:00");
}

#[tokio::test]
async fn a_date_ahead_of_now_is_pulled_back_to_now_and_another_year_is_said() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    rig.set_now("2026-12-08T12:00:00+01:00");
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    // The clock goes back an hour: the date of the next one is not ahead of it.
    rig.set_now("2026-12-08T11:00:00+01:00");
    let nothing: Value = serde_json::from_str(&rig.suggest.time_card_line()).unwrap();
    assert_eq!(nothing["error"], "Nothing to submit since 8 Dec 11:00");
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Nothing(at("2026-12-08T11:00:00+01:00"))
    );

    // Dismissed late in the year, and the next one made in the new year: the card says the year.
    rig.set_now("2026-12-30T23:30:00+01:00");
    let rig = Rig::new();
    rig.set_now("2026-12-30T23:30:00+01:00");
    rig.tracker
        .add("2026-12-30T22:30:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    rig.set_now("2027-01-05T09:00:00+01:00");
    rig.tracker
        .add("2027-01-04T09:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 30 Dec 2026 23:30");
}

#[tokio::test]
async fn the_start_of_today_is_the_midnight_of_the_persons_zone_whatever_the_clocks_did() {
    // On 25 October 2026 Berlin leaves summer time at three in the morning: midnight was +02:00,
    // and the clock now says +01:00.
    let sessions = vec![session(
        "PRJ-1",
        "2026-10-25T08:00:00+01:00",
        "2026-10-25T08:40:00+01:00",
    )];
    let host = Arc::new(HostTracked {
        read: Box::new(move || {
            Ok(TrackerInput {
                sessions: sessions.clone(),
                hidden_projects: Vec::new(),
                project_names: std::collections::BTreeMap::new(),
            })
        }),
        calendar: Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".to_owned())),
    });
    let now = at("2026-10-25T10:00:00+01:00");
    assert_eq!(
        host.start_of_day(now).to_rfc3339(),
        "2026-10-25T00:00:00+02:00"
    );
    let rig = Rig::using(Some(host));
    rig.set_now("2026-10-25T10:00:00+01:00");
    Rig::made(check(&rig.suggest, false).await.unwrap());
    // The first card starts at the midnight of the day before, which was +02:00 as well.
    let log = rig.card().time_log.unwrap();
    assert_eq!(log.since, "2026-10-24T00:00:00+02:00");
    assert_eq!(rig.card().what, "Submit spent time since 24 Oct 00:00");
}

#[tokio::test]
async fn nothing_is_made_while_a_run_is_going_and_a_stopped_run_leaves_it_to_run_again() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    std::fs::write(rig.root.join("hang"), "").unwrap();
    let claude = rig.claude(&[&Rig::report(
        "Added 40 min.",
        &[("PRJ-1", "2026-12-08", 40)],
        "all",
    )]);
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
async fn a_reply_that_runs_on_a_closed_suggestion_also_holds_back_a_new_one() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        &Rig::report("Added PRJ-1.", &[("PRJ-1", "2026-12-08", 40)], "partly"),
        &Rig::report("Added more.", &[], "partly"),
    ]);
    rig.run(&id, &claude).await.unwrap();
    // The person closes it, and then replies to it; the reply goes on while the check looks.
    let _ = rig.suggest.settle_line(&id, State::Closed);
    std::fs::write(rig.root.join("hang"), "").unwrap();
    let reply = {
        let (suggest, id) = (rig.suggest.clone(), id.clone());
        tokio::spawn(async move {
            let claude = claude;
            suggest.reply(&id, "Go on.", &claude).await
        })
    };
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        if rig.card().is_running() {
            break;
        }
    }
    assert!(rig.card().is_running());
    assert_eq!(rig.card().state, State::Closed);
    rig.tracker.add(
        "2026-12-08T09:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        90.0,
    );
    // Later than the first suggestion was made, or the id of a new one would be the same.
    rig.set_now("2026-12-08T11:00:00+01:00");
    assert_eq!(
        check(&rig.suggest, true).await.unwrap(),
        Check::Open(id.clone())
    );
    assert_eq!(rig.cards().len(), 1);
    assert!(rig.suggest.stop_run(&id));
    let _ = reply.await.unwrap();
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
        "Nothing to submit since 7 Dec 00:00: no time on a ticket is left to submit"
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
    assert!(!asked.contains("Submit spent time"), "{asked}");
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
    assert_eq!(rig.card().what, "Submit spent time since 7 Dec 00:00");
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
    // The twenty before it, the one before the last, which says where the date is until the last
    // one is made, and the last one.
    assert_eq!(rig.cards().len(), 22);
    assert_eq!(rig.card().what, "Submit spent time since 24 Dec 10:00");
}

#[tokio::test]
async fn a_period_that_is_not_all_logged_keeps_its_suggestions_whatever_is_pruned() {
    let rig = Rig::new();
    // Twenty-three suggestions for one period, none of which logged all: each run adds the forty
    // minutes of its hour, and each is closed. The file keeps twenty settled ones, but not the
    // ones that say what is logged of the period, or the next run would add that again.
    let results: Vec<String> = (0..23)
        .map(|_| Rig::report("Added 40 min.", &[("PRJ-1", "2026-12-08", 40)], "partly"))
        .collect();
    let refs: Vec<&str> = results.iter().map(String::as_str).collect();
    let claude = rig.claude(&refs);
    for k in 0..23_u32 {
        rig.tracker.add(
            &format!("2026-12-08T{k:02}:00:00+01:00"),
            "PRJ-1",
            "Fix the export",
            40.0,
        );
        rig.set_now(&format!("2026-12-08T{k:02}:55:00+01:00"));
        let id = Rig::made(check(&rig.suggest, false).await.unwrap());
        rig.run(&id, &claude).await.unwrap();
        let _ = rig.suggest.settle_line(&id, State::Closed);
    }
    // All of the period are still there, and so is the date they are for.
    assert_eq!(rig.cards().len(), 23);
    assert_eq!(rig.card().what, "Submit spent time since 7 Dec 00:00");
    // A twenty-fourth hour: the run is told 40 minutes, not the 960 of the day.
    rig.tracker
        .add("2026-12-08T23:30:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.set_now("2026-12-08T23:59:00+01:00");
    let last = Rig::made(check(&rig.suggest, false).await.unwrap());
    let more = rig.claude(&["x"]);
    let _ = rig.run(&last, &more).await;
    let told = rig.told(1);
    assert!(told.contains("- PRJ-1: 40 min."), "{told}");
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
    let since_then = host.lines(since, until).unwrap();
    assert!((minutes(&since_then, d7, "PRJ-1") - 10.0).abs() < 1.5);
    assert!((minutes(&since_then, d8, "PRJ-1") - 20.0).abs() < 1.5);
    assert!((minutes(&since_then, d8, "PRJ-2") - 30.0).abs() < 1.5);
    // The time with no ticket is there, as the page lists it.
    assert!((minutes(&since_then, d8, "No ticket") - 10.0).abs() < 1.5);
    // A period that ends before it starts has nothing.
    assert!(host.lines(until, since).unwrap().is_empty());
}

#[tokio::test]
async fn a_run_that_says_unknown_leaves_the_period_unsure() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // The tool answered with something that could not be read: the run cannot say what happened.
    let claude = rig.claude(&[&Rig::report(
        "The tool answered with a page, not a result.",
        &[],
        "unknown",
    )]);
    rig.run(&id, &claude).await.unwrap();
    assert!(rig.told(1).contains("Logged: unknown"), "{}", rig.told(1));
    let log = rig.card().time_log.unwrap();
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("unknown", ""));
    assert_eq!(rig.options(), ["log_time", "log_checked", "dismiss"]);
}

#[tokio::test]
async fn a_period_older_than_a_month_keeps_its_date_and_what_it_is_unsure_of() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // A run that says it cannot tell what it logged: the card is finished, and so is closed.
    let claude = rig.claude(&[&Rig::report("The tool gave no answer.", &[], "unknown")]);
    rig.run(&id, &claude).await.unwrap();
    let key = rig.card().time_log.unwrap().since;
    assert_eq!(key, "2026-12-07T00:00:00+01:00");
    let _ = rig.suggest.settle_line(&id, State::Closed);
    // A card 33 days later counts only the last 31 days, and is still the same period.
    rig.set_now("2027-01-10T09:00:00+01:00");
    rig.tracker.add(
        "2027-01-09T09:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        60.0,
    );
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    let card = rig.card();
    assert_eq!(card.time_log.unwrap().since, key);
    assert_eq!(card.what, "Submit spent time since 10 Dec 2026 09:00");
    assert!(card.line.contains("may be in your tracker already"));
    let careful = rig.claude(&[&Rig::report("Nothing else could be seen.", &[], "nothing")]);
    rig.forget_calls();
    rig.run(&second, &careful).await.unwrap();
    let told = rig.told(1);
    assert!(
        told.contains("An earlier report for this same period"),
        "{told}"
    );
    // The time of 8 December is out of the window: it is not asked for again.
    assert!(!told.contains("PRJ-1"), "{told}");
    assert!(told.contains("PRJ-2"), "{told}");
}

#[tokio::test]
async fn a_reply_waits_while_another_suggestion_of_the_period_runs_and_gives_way_to_a_newer_one() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let first = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        &Rig::report("Added PRJ-1.", &[("PRJ-1", "2026-12-08", 40)], "partly"),
        &Rig::report("Added PRJ-2.", &[("PRJ-2", "2026-12-08", 60)], "partly"),
        &Rig::report("Added more.", &[], "partly"),
    ]);
    rig.run(&first, &claude).await.unwrap();
    let _ = rig.suggest.settle_line(&first, State::Closed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker.add(
        "2026-12-08T11:00:00+01:00",
        "PRJ-2",
        "Review the notes",
        60.0,
    );
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    // The new suggestion runs: a reply to the old one would add time as it does.
    std::fs::write(rig.root.join("hang"), "").unwrap();
    let running = {
        let (suggest, id, context) = (rig.suggest.clone(), second.clone(), rig.context());
        let claude = rig.agent();
        tokio::spawn(async move { suggest.run_option(&id, "log_time", &context, &claude).await })
    };
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        if rig.card().is_running() {
            break;
        }
    }
    assert!(rig.card().is_running());
    let refused = rig.suggest.reply(&first, "Go on.", &claude).await;
    assert_eq!(
        refused.unwrap_err(),
        "another suggestion for this period is going on"
    );
    assert!(rig.suggest.stop_run(&second));
    let _ = running.await.unwrap();
    let _ = std::fs::remove_file(rig.root.join("hang"));
    // It is over, but the newer suggestion is the one to reply on.
    let refused = rig.suggest.reply(&first, "Go on.", &claude).await;
    assert_eq!(
        refused.unwrap_err(),
        "a newer suggestion covers this period: reply there"
    );
}

#[tokio::test]
async fn a_reply_that_ends_with_no_closing_block_does_not_take_back_what_a_run_said() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[
        &Rig::report("Added it.", &[("PRJ-1", "2026-12-08", 40)], "all"),
        "Thanks, glad it helped.",
        "Here is the work item.",
    ]);
    rig.run(&id, &claude).await.unwrap();
    // A reply that called no tool, and said no block: what the run said stands.
    rig.says(2, false, "Thanks, glad it helped.");
    let _ = rig.suggest.reply(&id, "Thanks.", &claude).await;
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str()),
        ("all", "2026-12-08T10:00:00+01:00")
    );
    assert_eq!(log.logged.len(), 1);
    // A reply that called a tool, and said no block: it may have added more, and the period is
    // unsure, but what was said stays in the ledger and the date stays.
    let _ = rig
        .suggest
        .reply(&id, "Show me the work item.", &claude)
        .await;
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str()),
        ("unknown", "2026-12-08T10:00:00+01:00")
    );
    assert_eq!(log.logged.len(), 1);
}

#[tokio::test]
async fn a_card_left_unsure_by_a_restart_offers_the_option_when_the_agent_starts_again() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // The agent goes down while a run is going: its card is left as it is on disk.
    std::fs::write(rig.root.join("hang"), "").unwrap();
    let claude = rig.claude(&[]);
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
    // A new agent opens the same files.
    let again = Suggester::new(
        Suggestions::open(&rig.root.join("data")),
        Settings::open(&rig.root.join("config")).unwrap(),
        rig.finder.clone(),
        Config {
            every: Duration::from_millis(40),
        },
    );
    let card = again.store().get(&id).unwrap();
    assert_eq!(card.time_log.as_ref().unwrap().outcome, "unknown");
    let options: Vec<String> = card.choices.iter().map(|c| c.id.clone()).collect();
    assert_eq!(options, ["log_time", "log_checked", "dismiss"]);
    assert!(card.line.contains("may be in your tracker already"));
    assert!(rig.suggest.stop_run(&id));
    let _ = running.await.unwrap();
}

/// The words of a card as the agent kept them before the action was called Submit spent time,
/// for each of the words it says now.
const KEPT_BEFORE: [(&str, &str); 6] = [
    ("Submit spent time since ", "Log your time since "),
    (
        "Submit all not reported, even if the tracker has it",
        "Log all not reported, even if the tracker has it",
    ),
    ("Submit it", "Log it"),
    ("stays unsubmitted", "stays unlogged"),
    (
        "if you already submitted some of it yourself",
        "if you already logged some of it yourself",
    ),
    (
        "did not say what it submitted",
        "did not say what it logged",
    ),
];

/// The agent that starts over the files of `rig`, after its suggestions file was put back as the
/// agent of before kept it when `as_before` (its cards say the old words), else left as it is.
fn started_over(rig: &Rig, as_before: bool) -> Suggester {
    let file = rig.root.join("data/suggestions.json");
    if as_before {
        let mut text = std::fs::read_to_string(&file).unwrap();
        for (new, old) in KEPT_BEFORE {
            text = text.replace(new, old);
        }
        assert!(text.contains("Log your time since "));
        std::fs::write(&file, text).unwrap();
    }
    Suggester::new(
        Suggestions::open(&rig.root.join("data")),
        Settings::open(&rig.root.join("config")).unwrap(),
        rig.finder.clone(),
        Config {
            every: Duration::from_millis(40),
        },
    )
}

#[tokio::test]
async fn an_open_card_kept_with_the_old_words_reads_the_new_ones_when_the_agent_starts() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let made = rig.card();
    assert!(made.line.contains("if you already submitted some of it"));
    // A card made with the new words is not changed by a start.
    let again = started_over(&rig, false);
    assert_eq!(again.store().get(&id).unwrap(), made);
    // One kept with the old words reads the new ones, and is the same card in everything else.
    let again = started_over(&rig, true);
    assert_eq!(again.store().get(&id).unwrap(), made);
    let file = std::fs::read_to_string(rig.root.join("data/suggestions.json")).unwrap();
    assert!(!file.contains("Log your time since") && !file.contains("Log it"));
    assert!(file.contains("log_time") && file.contains("time_log"));
    // A second start finds nothing to change.
    assert_eq!(started_over(&rig, false).store().get(&id).unwrap(), made);
}

#[tokio::test]
async fn an_unsure_card_kept_with_the_old_words_reads_the_new_ones_with_one_note() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // No closing block: the card goes on offering the option that follows a look in the tracker.
    let claude = rig.claude(&["Added some of it."]);
    rig.run(&id, &claude).await.unwrap();
    let made = rig.card();
    assert_eq!(rig.options(), ["log_time", "log_checked", "dismiss"]);
    assert_eq!(
        made.choices[1].label,
        "Submit all not reported, even if the tracker has it"
    );
    let again = started_over(&rig, true);
    let card = again.store().get(&id).unwrap();
    assert_eq!(card, made);
    assert_eq!(
        card.line.matches("may be in your tracker already").count(),
        1
    );
}

#[tokio::test]
async fn a_done_or_dismissed_card_keeps_the_words_it_was_kept_with() {
    for state in [State::Closed, State::Dismissed] {
        let rig = Rig::new();
        rig.tracker
            .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
        let id = Rig::made(check(&rig.suggest, false).await.unwrap());
        if state == State::Closed {
            // A card is done by a run that finished.
            let claude = rig.claude(&[&Rig::report(
                "Added 40 min to PRJ-1.",
                &[("PRJ-1", "2026-12-08", 40)],
                "all",
            )]);
            assert_eq!(rig.run(&id, &claude).await.unwrap(), RunStatus::Done);
        }
        let _ = rig.suggest.settle_line(&id, state);
        assert_eq!(rig.card().state, state);
        let again = started_over(&rig, true);
        let card = again.store().get(&id).unwrap();
        assert_eq!(card.state, state);
        assert!(
            card.what.starts_with("Log your time since "),
            "{}",
            card.what
        );
        assert_eq!(card.choices[0].label, "Log it");
        assert!(card.line.contains("if you already logged some of it"));
    }
}

/// A run of `option` on `id` that has called a tool when `calls` and then hangs, run on a task of
/// its own: the task is returned once the agent has started and said what it said.
async fn hanging(
    rig: &Rig,
    id: &str,
    claude: ClaudeCode,
    calls: bool,
) -> tokio::task::JoinHandle<Result<construct_agent::suggest::store::Run, String>> {
    if calls {
        std::fs::write(rig.root.join("pre.1"), format!("{}\n", Rig::call())).unwrap();
    }
    std::fs::write(rig.root.join("hang_late"), "").unwrap();
    let running = {
        let (suggest, id, context) = (rig.suggest.clone(), id.to_owned(), rig.context());
        tokio::spawn(async move {
            let claude = claude;
            suggest.run_option(&id, "log_time", &context, &claude).await
        })
    };
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        if rig.root.join("child").exists() {
            break;
        }
    }
    assert!(rig.root.join("child").exists());
    tokio::time::sleep(Duration::from_millis(300)).await;
    running
}

/// Ends what the stand-in `claude` left running.
fn stop_stand_in(rig: &Rig) {
    if let Ok(pid) = std::fs::read_to_string(rig.root.join("child")) {
        let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    }
}

#[tokio::test]
async fn a_command_that_is_cancelled_after_a_tool_call_leaves_the_period_unsure() {
    for (calls, outcome) in [(true, "unknown"), (false, "nothing")] {
        let rig = Rig::new();
        rig.tracker
            .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
        let id = Rig::made(check(&rig.suggest, false).await.unwrap());
        let running = hanging(&rig, &id, rig.claude(&[]), calls).await;
        // The command that waits for the run is cancelled: the future is dropped as it is.
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled());
        stop_stand_in(&rig);
        let card = rig.card();
        let run = card.run.clone().unwrap();
        assert_eq!(
            (run.status, run.message.as_str()),
            (RunStatus::Failed, "Stopped")
        );
        assert_eq!(card.time_log.unwrap().outcome, outcome, "{calls}");
        assert_eq!(rig.options().contains(&"log_checked".to_owned()), calls);
        assert_eq!(
            card.line.contains("may be in your tracker already"),
            calls,
            "{}",
            card.line
        );
    }
}

#[tokio::test]
async fn a_reply_that_is_cancelled_after_a_tool_call_leaves_the_period_unsure() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report(
        "Added PRJ-1.",
        &[("PRJ-1", "2026-12-08", 40)],
        "partly",
    )]);
    rig.run(&id, &claude).await.unwrap();
    assert_eq!(rig.card().time_log.unwrap().outcome, "partly");
    // The reply calls the tool and is cancelled while it waits.
    std::fs::write(rig.root.join("pre.2"), format!("{}\n", Rig::call())).unwrap();
    std::fs::write(rig.root.join("hang_late"), "").unwrap();
    let replying = {
        let (suggest, id, claude) = (rig.suggest.clone(), id.clone(), rig.agent());
        tokio::spawn(async move { suggest.reply(&id, "Go on.", &claude).await })
    };
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        if rig.root.join("child").exists() {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    replying.abort();
    assert!(replying.await.unwrap_err().is_cancelled());
    stop_stand_in(&rig);
    let card = rig.card();
    // The run is as it was, finished; but what the reply did is not known.
    assert_eq!(card.run.unwrap().status, RunStatus::Done);
    let log = card.time_log.unwrap();
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("unknown", ""));
    assert_eq!(log.logged.len(), 1);
    assert_eq!(rig.options(), ["log_time", "log_checked", "dismiss"]);
}

#[tokio::test]
async fn all_does_not_move_the_date_while_a_line_of_the_list_is_in_no_report() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // The run says all, and lists 30 of the 40 minutes of PRJ-1 and nothing of PRJ-2.
    let claude = rig.claude(&[&Rig::report(
        "Everything is in.",
        &[("PRJ-1", "2026-12-08", 30)],
        "all",
    )]);
    rig.run(&id, &claude).await.unwrap();
    let log = rig.card().time_log.unwrap();
    assert_eq!((log.outcome.as_str(), log.next.as_str()), ("partly", ""));
    assert_eq!(log.logged.len(), 1);
    // What no report lists is what the card lists as left.
    assert_eq!(
        log.pending
            .iter()
            .map(|l| (l.ticket.as_str(), l.minutes))
            .collect::<Vec<_>>(),
        [("PRJ-1", 10), ("PRJ-2", 20)]
    );
    // The rest is what the next one is asked for.
    let _ = rig.suggest.settle_line(&id, State::Closed);
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker.add(
        "2026-12-08T11:00:00+01:00",
        "PRJ-3",
        "Plan the release",
        45.0,
    );
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 7 Dec 00:00");
    let more = rig.claude(&[&Rig::report(
        "Added the rest.",
        &[
            ("PRJ-1", "2026-12-08", 10),
            ("PRJ-2", "2026-12-08", 20),
            ("PRJ-3", "2026-12-08", 45),
        ],
        "all",
    )]);
    rig.forget_calls();
    rig.run(&second, &more).await.unwrap();
    let told = rig.told(1);
    assert!(told.contains("- PRJ-1: 10 min."), "{told}");
    assert!(told.contains("- PRJ-2: 20 min."), "{told}");
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str()),
        ("all", "2026-12-08T12:00:00+01:00")
    );
}

#[tokio::test]
async fn all_is_believed_when_the_run_lists_what_it_found_as_well_as_what_it_added() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report(
        "PRJ-1 was in the tracker already; I added PRJ-2.",
        &[("PRJ-1", "2026-12-08", 40), ("PRJ-2", "2026-12-08", 20)],
        "all",
    )]);
    rig.run(&id, &claude).await.unwrap();
    // What it is asked: to list the lines it found there as well.
    assert!(
        rig.told(1).contains("found there already"),
        "{}",
        rig.told(1)
    );
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str()),
        ("all", "2026-12-08T10:00:00+01:00")
    );
    assert_eq!(log.logged.len(), 2);
}

#[tokio::test]
async fn two_equal_lines_of_a_ticket_and_day_are_added_up_and_a_third_is_too_many() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    // Two work items of 20 minutes are the 40 asked for.
    let claude = rig.claude(&[
        &Rig::report(
            "Added two items.",
            &[("PRJ-1", "2026-12-08", 20), ("PRJ-1", "2026-12-08", 20)],
            "all",
        ),
        &Rig::report(
            "Added three items.",
            &[
                ("PRJ-1", "2026-12-08", 20),
                ("PRJ-1", "2026-12-08", 20),
                ("PRJ-1", "2026-12-08", 20),
            ],
            "all",
        ),
    ]);
    rig.run(&id, &claude).await.unwrap();
    let log = rig.card().time_log.unwrap();
    assert_eq!((log.outcome.as_str(), log.logged[0].minutes), ("all", 40));
    // More lines than the list asked for: the third is not kept, and the report is not believed.
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report(
        "Added three items.",
        &[
            ("PRJ-1", "2026-12-08", 20),
            ("PRJ-1", "2026-12-08", 20),
            ("PRJ-1", "2026-12-08", 20),
        ],
        "all",
    )]);
    rig.run(&id, &claude).await.unwrap();
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (
            log.outcome.as_str(),
            log.next.as_str(),
            log.logged[0].minutes
        ),
        ("unknown", "", 40)
    );
}

#[tokio::test]
async fn dismissing_a_card_whose_run_put_it_all_in_does_not_move_the_date_to_now() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let claude = rig.claude(&[&Rig::report(
        "Added it.",
        &[("PRJ-1", "2026-12-08", 40)],
        "all",
    )]);
    rig.run(&id, &claude).await.unwrap();
    assert_eq!(
        rig.card().time_log.unwrap().next,
        "2026-12-08T10:00:00+01:00"
    );
    // Two hours later the person dismisses the finished card; time was tracked in between.
    rig.set_now("2026-12-08T12:30:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 45.0);
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    assert_eq!(
        rig.card().time_log.unwrap().next,
        "2026-12-08T10:00:00+01:00"
    );
    Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.card().what, "Submit spent time since 8 Dec 10:00");
}

#[tokio::test]
async fn only_a_dismissal_skips_the_period_and_closing_a_card_that_never_ran_does_not() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    rig.set_now("2026-12-08T12:00:00+01:00");
    // Closing is not turning it down: the card has no run, so it only goes out of the way.
    let _ = rig.suggest.settle_line(&id, State::Closed);
    assert_eq!(rig.card().time_log.unwrap().next, "");
    // A dismissal is: the next one starts now.
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    rig.set_now("2026-12-08T12:00:00+01:00");
    let _ = rig.suggest.settle_line(&id, State::Dismissed);
    assert_eq!(
        rig.card().time_log.unwrap().next,
        "2026-12-08T12:00:00+01:00"
    );
}

#[tokio::test]
async fn the_option_that_goes_on_after_a_look_clears_the_older_cards_whatever_the_run_says() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let first = Rig::made(check(&rig.suggest, false).await.unwrap());
    // Cut off after a call of the tool: unsure.
    let cut = rig.claude(&[]);
    rig.fails(1, true);
    rig.run(&first, &cut).await.unwrap();
    let _ = rig.suggest.settle_line(&first, State::Closed);
    // A second card, and a run that can see nothing: still unsure.
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    let quiet = rig.claude_without_tools(&[&Rig::report("Nothing could be seen.", &[], "nothing")]);
    rig.forget_calls();
    rig.run(&second, &quiet).await.unwrap();
    let _ = rig.suggest.settle_line(&second, State::Closed);
    assert_eq!(
        rig.cards()
            .iter()
            .map(|c| c.time_log.clone().unwrap().outcome)
            .collect::<Vec<_>>(),
        ["nothing", "unknown"]
    );
    // The person looked, and the run of the option adds part of the list and says partly.
    rig.set_now("2026-12-08T14:00:00+01:00");
    rig.tracker
        .add("2026-12-08T13:00:00+01:00", "PRJ-1", "Fix the export", 45.0);
    let third = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.options(), ["log_time", "log_checked", "dismiss"]);
    let checked = rig.claude(&[&Rig::report(
        "Added part of it.",
        &[("PRJ-1", "2026-12-08", 60)],
        "partly",
    )]);
    rig.forget_calls();
    rig.run_as(&third, "log_checked", &checked).await.unwrap();
    // The card that was unsure says the person checked, and the run says what it says.
    let outcomes: Vec<String> = rig
        .cards()
        .iter()
        .map(|c| c.time_log.clone().unwrap().outcome)
        .collect();
    assert_eq!(outcomes, ["partly", "nothing", "checked"]);
    let log = rig.card().time_log.unwrap();
    assert!(!log.unsure);
    assert_eq!(log.next, "");
    // The period is sure again, though it is not finished: the next card is a plain one.
    let _ = rig.suggest.settle_line(&third, State::Closed);
    rig.set_now("2026-12-08T16:00:00+01:00");
    rig.tracker
        .add("2026-12-08T15:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let fourth = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert_eq!(rig.options(), ["log_time", "dismiss"]);
    assert!(!rig.card().line.contains("may be in your tracker already"));
    let plain = rig.claude(&[&Rig::report(
        "Added.",
        &[("PRJ-1", "2026-12-08", 100)],
        "all",
    )]);
    rig.forget_calls();
    rig.run(&fourth, &plain).await.unwrap();
    let told = rig.told(1);
    assert!(
        !told.contains("An earlier report for this same period"),
        "{told}"
    );
    // What no report lists: the 160 minutes of the day less the 60 that the run listed.
    assert!(told.contains("- PRJ-1: 1 h 40 min."), "{told}");
}

#[tokio::test]
async fn an_unsure_card_says_what_the_option_adds_and_the_card_lists_the_lines() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    rig.tracker.add(
        "2026-12-08T08:50:00+01:00",
        "PRJ-2",
        "Review the notes",
        20.0,
    );
    let id = Rig::made(check(&rig.suggest, false).await.unwrap());
    let listed = |rig: &Rig| -> Value {
        let all: Value = serde_json::from_str(&rig.suggest.all_line()).unwrap();
        all["suggestions"][0]["time_log"].clone()
    };
    // A card that was just made lists what a press adds, and is not unsure.
    let log = listed(&rig);
    assert_eq!(
        log["pending"],
        json!([
            { "ticket": "PRJ-1", "day": "2026-12-08", "minutes": 40 },
            { "ticket": "PRJ-2", "day": "2026-12-08", "minutes": 20 },
        ])
    );
    assert!(log.get("unsure").is_none());
    // More time is tracked; the card is looked at again, and lists it.
    rig.tracker
        .add("2026-12-08T09:20:00+01:00", "PRJ-1", "Fix the export", 15.0);
    assert_eq!(
        check(&rig.suggest, false).await.unwrap(),
        Check::Open(id.clone())
    );
    assert_eq!(listed(&rig)["pending"][0]["minutes"], 55);
    // A run is cut off after a call of the tool: the card is unsure, and says what the option
    // adds, before it is pressed: every line that no report says is in the tracker.
    let claude = rig.claude(&[]);
    rig.fails(1, true);
    rig.run(&id, &claude).await.unwrap();
    let log = listed(&rig);
    assert_eq!(log["unsure"], true);
    assert_eq!(
        log["pending"][0],
        json!({ "ticket": "PRJ-1", "day": "2026-12-08", "minutes": 55 })
    );
    let card = rig.card();
    let choice = card.choices.iter().find(|c| c.id == "log_checked").unwrap();
    assert_eq!(
        choice.label,
        "Submit all not reported, even if the tracker has it"
    );
    assert!(
        choice.does.contains("in your tracker already"),
        "{}",
        choice.does
    );
    assert!(choice.does.contains("a second time"), "{}", choice.does);
    // The card's own words name the option by its label.
    assert!(card.line.contains(&choice.label), "{}", card.line);
}

#[tokio::test]
async fn a_run_that_says_all_ends_the_doubt_on_its_own_card_though_an_earlier_one_was_cut_off() {
    let rig = Rig::new();
    rig.tracker
        .add("2026-12-08T08:00:00+01:00", "PRJ-1", "Fix the export", 40.0);
    let first = Rig::made(check(&rig.suggest, false).await.unwrap());
    let cut = rig.claude(&[]);
    rig.fails(1, true);
    rig.run(&first, &cut).await.unwrap();
    let _ = rig.suggest.settle_line(&first, State::Closed);
    // A new card of the period: unsure, as the card before it was cut off.
    rig.set_now("2026-12-08T12:00:00+01:00");
    rig.tracker
        .add("2026-12-08T11:00:00+01:00", "PRJ-1", "Fix the export", 35.0);
    let second = Rig::made(check(&rig.suggest, false).await.unwrap());
    assert!(rig.card().time_log.unwrap().unsure);
    // A run that lists everything it was given, found or added, and says all: the doubt is over,
    // and the card says so, though the card before it still says unknown.
    let listing = rig.claude(&[&Rig::report(
        "Found some, added the rest.",
        &[("PRJ-1", "2026-12-08", 75)],
        "all",
    )]);
    rig.forget_calls();
    rig.run(&second, &listing).await.unwrap();
    let log = rig.card().time_log.unwrap();
    assert_eq!(
        (log.outcome.as_str(), log.next.as_str()),
        ("all", "2026-12-08T12:00:00+01:00")
    );
    assert!(!log.unsure);
    assert!(log.pending.is_empty());
}
