//! Log my time: the time the Time tracker holds on tickets, put in the person's own tracker.
//!
//! A suggestion like the others, with its own way to be made: a plain check of the Time tracker's
//! numbers, with no model and no reading of chats. When the time tracked on tickets since a date
//! adds up to [`MIN_TICKET_MINUTES`] and no such suggestion is open, the check makes "Log your
//! time since 5 Dec 10:15". The date is frozen in the suggestion, and the suggestion says nothing
//! of the time: the run counts it when it starts, so nothing on the page can be out of date.
//!
//! * The date of a new suggestion is where the last one ended: the moment the last run that put
//!   everything in the tracker counted up to, or the moment the person dismissed one, whichever is
//!   later; with neither, the start of today. It never goes back more than [`MAX_BACK_DAYS`] days.
//! * Log it starts a normal run. The run is given the numbers up to the moment it starts: for each
//!   ticket and day, the day's total in the Time tracker, which is what the tracker is to hold for
//!   it, and the part of it tracked since the date. It reads what is logged and adds only the
//!   minutes that are missing, so another press never doubles anything, and what the person logged
//!   by hand counts. Time with no ticket is not logged, and is listed as left out.
//! * The run ends its report with `Logged: all` when everything is in the tracker. Only then does
//!   the moment it counted up to become where the next suggestion starts.
//!
//! What goes in the tracker is done by the person's coding agent with the time tool of its own
//! tracker connector. Construct itself sends nothing to a tracker.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, TimeZone};
use serde_json::json;

use super::store::{
    Choice, DISMISS, Kind, LOG_TIME, Put, RunStatus, State, Suggestion, TIME_TRACKER, TimeLog,
};
use super::{Job, Suggester, run};
use crate::activity::assign::NO_TICKET;
use crate::activity::rules::Day;
use crate::activity::tasks::UNNAMED;
use crate::dashboard_numbers::{self, TrackerInput};
use crate::ipc::error_response;
use crate::phone::sync::Calendar;
use crate::records::fnv;
use crate::sync::lock;

/// The least time on tickets, in minutes, that makes the suggestion on its own. The button of the
/// Time tracker makes it for any time that rounds to a whole minute.
pub const MIN_TICKET_MINUTES: u32 = 30;
/// How far back a suggestion may reach, in days: a person who has not logged for months is not
/// offered every day of them.
pub const MAX_BACK_DAYS: i64 = 31;
/// How long the check rests between two looks at the Time tracker.
pub const CHECK_EVERY: Duration = Duration::from_secs(300);
/// How many Log my time suggestions that are done or out of sight the file keeps.
const KEEP_SETTLED: usize = 20;
/// The most characters of the comment of one work item.
const MAX_COMMENT: usize = 200;
/// The most task names of the time that has no ticket.
const MAX_LEFT_OUT_TASKS: usize = 8;

/// What Log it does, as the suggestion says it.
const LINE: &str = "Adds the time tracked on tickets since then to your own tracker: one work item \
                    per ticket and day, and only the minutes that are not logged there yet. Time \
                    with no ticket is left out.";

/// One task of the Time tracker on one day: what the page lists as a row.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackedLine {
    pub name: String,
    /// Empty for a task with no ticket.
    pub ticket: String,
    /// Where the ticket opens in its tracker; empty when it is not known.
    pub ticket_url: String,
    /// The tracked time, as the agent counts it: a fraction of a minute.
    pub minutes: f64,
}

/// The tasks of each day, as [`Tracked::lines`] gives them.
pub type Days = Vec<(NaiveDate, Vec<TrackedLine>)>;

/// Where the tracked time comes from: the Time tracker of the host.
pub trait Tracked: Send + Sync {
    /// The tasks of the person's own sessions for each day, in the person's zone, from the day of
    /// `since` to the day of `until`. With `whole_days` false, only the time from `since` to
    /// `until` counts; with it true, each day counts from its own start, up to `until`. A day with
    /// nothing may be left out.
    ///
    /// # Errors
    /// With a fixed reason when the time cannot be read now.
    fn lines(
        &self,
        since: DateTime<FixedOffset>,
        until: DateTime<FixedOffset>,
        whole_days: bool,
    ) -> Result<Days, &'static str>;
}

/// The time of one ticket on one day that a run logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TicketTime {
    /// The ticket as the Time tracker names it (`PRJ-12`).
    pub ticket: String,
    /// Where the ticket opens in its tracker; empty when it is not known.
    pub link: String,
    /// The minutes tracked on it since the date, in whole minutes.
    pub minutes: u32,
    /// The minutes the Time tracker holds for it on the whole day, in whole minutes: what the
    /// tracker is to hold for it. Never less than `minutes`.
    pub day_minutes: u32,
    /// A short comment for the work item, made from the names of the tasks tracked since the date;
    /// empty when none of them has a name.
    pub comment: String,
}

/// One day of a run: what is logged, and the time that has no ticket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayTime {
    pub day: NaiveDate,
    pub tickets: Vec<TicketTime>,
    /// The time tracked since the date that belongs to no ticket, in whole minutes.
    pub left_out: u32,
    /// The names of the tasks of that time.
    pub left_out_tasks: Vec<String>,
}

/// `text` cut to `max` characters, with an ellipsis when something was left.
fn clipped(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// Whole minutes of a tracked time: rounded, never negative.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 0..=u32::MAX
fn whole(minutes: f64) -> u32 {
    minutes.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// Whether a line belongs to a ticket.
fn has_ticket(line: &TrackedLine) -> bool {
    let ticket = line.ticket.trim();
    !ticket.is_empty() && ticket != NO_TICKET
}

/// The names of the tasks of `lines`, the one with the most time first, each once, without the
/// name a report gives to a task that has none.
fn names_of(lines: &[&TrackedLine]) -> Vec<String> {
    let mut by_name: BTreeMap<&str, f64> = BTreeMap::new();
    for line in lines {
        let name = line.name.trim();
        if !name.is_empty() && name != UNNAMED {
            *by_name.entry(name).or_default() += line.minutes;
        }
    }
    let mut names: Vec<(&str, f64)> = by_name.into_iter().collect();
    names.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    names.into_iter().map(|(name, _)| name.to_owned()).collect()
}

/// What one day of a run logs: its tickets with their minutes, and the time with no ticket.
/// `lines` is what was tracked since the date; `whole_day` the whole day's lines.
fn day_time(day: NaiveDate, lines: &[TrackedLine], whole_day: &[TrackedLine]) -> DayTime {
    let (own, without): (Vec<&TrackedLine>, Vec<&TrackedLine>) = lines
        .iter()
        .filter(|l| l.minutes > 0.0)
        .partition(|l| has_ticket(l));
    let mut by_ticket: BTreeMap<&str, Vec<&TrackedLine>> = BTreeMap::new();
    for line in own {
        by_ticket.entry(line.ticket.trim()).or_default().push(line);
    }
    let day_total = |ticket: &str| -> f64 {
        whole_day
            .iter()
            .filter(|l| l.ticket.trim() == ticket)
            .map(|l| l.minutes)
            .sum()
    };
    let mut tickets: Vec<TicketTime> = by_ticket
        .into_iter()
        .map(|(ticket, own)| {
            let minutes = whole(own.iter().map(|l| l.minutes).sum());
            TicketTime {
                ticket: ticket.to_owned(),
                link: own
                    .iter()
                    .map(|l| l.ticket_url.trim())
                    .find(|u| !u.is_empty())
                    .unwrap_or_default()
                    .to_owned(),
                minutes,
                day_minutes: whole(day_total(ticket)).max(minutes),
                comment: clipped(&names_of(&own).join("; "), MAX_COMMENT),
            }
        })
        // Under half a minute is nothing to log.
        .filter(|t| t.minutes > 0)
        .collect();
    tickets.sort_by(|a, b| {
        b.minutes
            .cmp(&a.minutes)
            .then_with(|| a.ticket.cmp(&b.ticket))
    });
    let mut left_out_tasks = names_of(&without);
    left_out_tasks.truncate(MAX_LEFT_OUT_TASKS);
    DayTime {
        day,
        tickets,
        left_out: whole(without.iter().map(|l| l.minutes).sum()),
        left_out_tasks,
    }
}

/// What a run logs: for each day with time since the date, its tickets and the time with no
/// ticket. `since` is the time tracked from the date, `whole_days` the days as a whole.
#[must_use]
pub fn plan(since: &Days, whole_days: &Days) -> Vec<DayTime> {
    since
        .iter()
        .map(|(day, lines)| {
            let whole_day: Vec<TrackedLine> = whole_days
                .iter()
                .filter(|(d, _)| d == day)
                .flat_map(|(_, lines)| lines.iter().cloned())
                .collect();
            day_time(*day, lines, &whole_day)
        })
        .filter(|d| !d.tickets.is_empty() || d.left_out > 0)
        .collect()
}

/// The minutes of all the tickets of a plan since the date.
#[must_use]
pub fn planned_minutes(plan: &[DayTime]) -> u32 {
    plan.iter()
        .flat_map(|d| &d.tickets)
        .map(|t| t.minutes)
        .sum()
}

/// `45 min`, `1 h 30 min`, `2 h`: whole minutes as the page shows them.
#[must_use]
pub fn minutes_text(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// A moment as the suggestion names it: `5 Dec 10:15`.
#[must_use]
pub fn moment_text(at: DateTime<FixedOffset>) -> String {
    at.format("%-d %b %H:%M").to_string()
}

/// A moment kept in a suggestion, read.
#[must_use]
pub fn read_moment(text: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(text.trim()).ok()
}

/// What the suggestion is called: the name the person finds it by in the Suggestions page.
#[must_use]
pub fn what(since: DateTime<FixedOffset>) -> String {
    format!("Log your time since {}", moment_text(since))
}

/// The plan as the run is given it, day by day.
#[must_use]
pub fn table(plan: &[DayTime], since: DateTime<FixedOffset>) -> String {
    let mut out = String::new();
    for day in plan {
        let _ = writeln!(
            out,
            "{} {}",
            day.day.format("%A"),
            day.day.format("%Y-%m-%d")
        );
        for ticket in &day.tickets {
            let _ = write!(
                out,
                "- {}: {} in all on this day",
                ticket.ticket,
                minutes_text(ticket.day_minutes)
            );
            if ticket.day_minutes > ticket.minutes {
                let _ = write!(
                    out,
                    ", {} of it tracked since {}",
                    minutes_text(ticket.minutes),
                    moment_text(since)
                );
            }
            out.push('.');
            if !ticket.comment.is_empty() {
                let _ = write!(out, " Comment: {}.", ticket.comment.trim_end_matches('.'));
            }
            if !ticket.link.is_empty() {
                let _ = write!(out, " Link: {}", ticket.link);
            }
            out.push('\n');
        }
        if day.left_out > 0 {
            let _ = write!(
                out,
                "- No ticket, not logged: {}",
                minutes_text(day.left_out)
            );
            if !day.left_out_tasks.is_empty() {
                let _ = write!(out, " ({})", day.left_out_tasks.join("; "));
            }
            out.push('\n');
        }
        out.push('\n');
    }
    out.trim_end().to_owned()
}

/// What Log it asks of the agent. The press is the person's go-ahead for what is listed, and the
/// first thing the run does is say what it is about to log, so the steps show it.
#[must_use]
pub fn instruction(
    plan: &[DayTime],
    since: DateTime<FixedOffset>,
    until: DateTime<FixedOffset>,
) -> String {
    format!(
        "Log my time. The Time tracker recorded work on tickets from {} to {}. Put it in my own \
         time tracking, as one work item per ticket and day, and add only the minutes that are \
         not logged there yet.\n\n\
         First, before you call any tool, say in one short message what you are about to log: \
         the period, then every ticket and day with its minutes. Then do it.\n\n\
         What the Time tracker shows, by day (whole minutes):\n\n{}\n\n\
         How to log it:\n\n\
         1. Use the tool that the tracker connector of my Claude Code already gives you for time \
         spent (a work item, a worklog or a time entry, depending on the tracker). Look at the \
         tools you have and use that one. Do not reach the tracker any other way: no raw requests, \
         scripts or browser. If there is no such tool, or the connection does not work, log \
         nothing and say so in your report.\n\
         2. For each ticket and day above, the total of the day is what the tracker is to hold \
         for that ticket on that day. First read what is already logged on that ticket for that \
         day by me. Add one work item for the minutes that are missing: the total of the day \
         minus the minutes already logged. When what is logged covers the total, add nothing. \
         Never edit or delete anything that is logged, and never log a ticket or a day that is \
         not listed above. Running this twice in a row must never double the time.\n\
         3. Date each work item with the day it is for, not with today. Use the comment above as \
         its description when there is one, and leave the description empty when there is none. \
         Leave the type of work to the tracker's default; where the project needs one, take the \
         type that fits the work best.\n\
         4. A ticket that cannot be logged (not found, no permission, the tool fails) is skipped: \
         say why, and go on with the others.\n\
         5. Time that has no ticket is not logged. List it as left out.",
        moment_text(since),
        moment_text(until),
        table(plan, since),
    )
}

/// What the report of a run of Log it ends with, which the prompt asks for.
pub const END_LINE: &str = "End your final report with a last line that is exactly `Logged: all` when every ticket and \
     day listed is now in the tracker (added now, or found there already), `Logged: partly` when \
     some is not, or `Logged: nothing` when none is.";

/// What is added to the reply of the person to a report of Log it.
pub const REPLY_END: &str = "Keep the last line of your report: exactly `Logged: all` when every ticket and day of the \
     list is now in the tracker, `Logged: partly` when some is not, or `Logged: nothing` when \
     none is.";

/// The last line of a report of Log it says whether everything is in the tracker. Returns whether
/// it says `all`, and the report without that line; a report with no such line is returned whole.
#[must_use]
pub fn split_logged(message: &str) -> (bool, String) {
    let lines: Vec<&str> = message.lines().collect();
    let Some(last) = lines.iter().rposition(|l| !l.trim().is_empty()) else {
        return (false, message.to_owned());
    };
    let plain: String = lines[last]
        .chars()
        .filter(|c| !matches!(c, '*' | '`'))
        .collect();
    let plain = plain.trim();
    let Some(head) = plain.get(..7) else {
        return (false, message.to_owned());
    };
    if !head.eq_ignore_ascii_case("logged:") {
        return (false, message.to_owned());
    }
    let all = plain[7..]
        .trim()
        .trim_end_matches('.')
        .eq_ignore_ascii_case("all");
    let rest = lines[..last].join("\n").trim_end().to_owned();
    (
        all,
        if rest.is_empty() {
            message.to_owned()
        } else {
            rest
        },
    )
}

/// The Time tracker of the host, as [`Tracked`]: the tasks of each day counted as the page counts
/// them, in the days of the person's own time zone.
pub struct HostTracked {
    /// Reads the sessions of the person's own AI tools, the projects the page hides and the names
    /// it shows for them.
    pub read: Box<dyn Fn() -> Result<TrackerInput, &'static str> + Send + Sync>,
    pub calendar: Arc<dyn Calendar>,
}

fn minute_of(at: DateTime<FixedOffset>) -> i64 {
    at.timestamp().div_euclid(60)
}

impl Tracked for HostTracked {
    fn lines(
        &self,
        since: DateTime<FixedOffset>,
        until: DateTime<FixedOffset>,
        whole_days: bool,
    ) -> Result<Days, &'static str> {
        const UNCOUNTABLE: &str = "the days of the Time tracker cannot be counted";
        let (from, to) = (minute_of(since), minute_of(until));
        if to <= from {
            return Ok(Vec::new());
        }
        let input = (self.read)()?;
        let first = self.calendar.date_of(from).ok_or(UNCOUNTABLE)?;
        let last = self.calendar.date_of(to - 1).ok_or(UNCOUNTABLE)?;
        let mut out = Days::new();
        let mut date = first;
        while date <= last {
            let next = date.succ_opt().ok_or(UNCOUNTABLE)?;
            let begins = self.calendar.start_of(date).ok_or(UNCOUNTABLE)?;
            let ends = self.calendar.start_of(next).ok_or(UNCOUNTABLE)?;
            let start = if whole_days { begins } else { begins.max(from) };
            let end = ends.min(to);
            if start < end {
                let days = [Day {
                    label: date.format("%Y-%m-%d").to_string(),
                    start,
                    end,
                }];
                let (_, lines) = dashboard_numbers::tracker(
                    &input.sessions,
                    &days,
                    &input.hidden_projects,
                    &input.project_names,
                )
                .map_err(|_| UNCOUNTABLE)?;
                let lines = lines
                    .into_iter()
                    .map(|l| TrackedLine {
                        name: l.name,
                        ticket: l.ticket,
                        ticket_url: l.ticket_url,
                        minutes: l.minutes,
                    })
                    .collect();
                out.push((date, lines));
            }
            date = next;
        }
        Ok(out)
    }
}

/// What a look at the Time tracker found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// A Log my time suggestion is open or in progress already: its id.
    Open(String),
    /// A suggestion was made: its id.
    Made(String),
    /// Not enough time on tickets since the date of the next suggestion.
    Nothing(DateTime<FixedOffset>),
}

/// A Log my time suggestion that is open or in progress: one whose run finished waits for the
/// person to close it, and the next one does not wait for that.
fn is_active(s: &Suggestion) -> bool {
    s.state == State::Open
        && s.time_log.is_some()
        && s.run.as_ref().is_none_or(|r| r.status != RunStatus::Done)
}

impl Suggester {
    /// Gives the suggester the Time tracker, so that it can make the suggestion Log my time and
    /// run it. Set once; a second call does nothing.
    pub fn set_tracked(&self, tracked: Arc<dyn Tracked>) {
        let _ = self.inner.tracked.set(tracked);
    }

    /// The date of the next suggestion: where the last one ended, or the start of today, and never
    /// before [`MAX_BACK_DAYS`] days ago.
    fn time_log_since(&self, now: DateTime<FixedOffset>) -> DateTime<FixedOffset> {
        let midnight = now
            .offset()
            .from_local_datetime(&now.date_naive().and_time(NaiveTime::MIN))
            .single()
            .unwrap_or(now);
        self.inner
            .store
            .time_next()
            .unwrap_or(midnight)
            .max(now - chrono::Duration::days(MAX_BACK_DAYS))
    }

    /// One look at the Time tracker, which makes the suggestion when there is time to log and no
    /// such suggestion is open or in progress. `any` makes it for any time that rounds to a whole
    /// minute: the button of the Time tracker asks for that; the look that comes on its own waits
    /// for [`MIN_TICKET_MINUTES`]. Blocks while the numbers are read, so not from a task of the
    /// runtime.
    ///
    /// # Errors
    /// One line of why nothing was looked at: no Time tracker, collection switched off, the time
    /// could not be read, or the suggestion could not be kept.
    pub fn time_log_check(&self, any: bool) -> Result<Check, String> {
        let inner = &self.inner;
        // One look at a time: two suggestions would put the same time in the tracker twice.
        let _one = lock(&inner.time_gate);
        let tracked = inner
            .tracked
            .get()
            .cloned()
            .ok_or("the Time tracker is not available")?;
        if !inner.settings.collection_on() {
            return Err("collection is switched off".into());
        }
        if let Some(open) = inner.store.all().into_iter().find(is_active) {
            return Ok(Check::Open(open.id));
        }
        let epoch = inner.store.epoch();
        let now = self.now();
        let since = self.time_log_since(now);
        let lines = tracked.lines(since, now, false).map_err(str::to_owned)?;
        let minutes = planned_minutes(&plan(&lines, &lines));
        if minutes < if any { 1 } else { MIN_TICKET_MINUTES } {
            return Ok(Check::Nothing(since));
        }
        let card = Self::time_log_card(since, now);
        let id = card.id.clone();
        inner
            .store
            .forget_old_time_logs(KEEP_SETTLED)
            .map_err(|_| "the suggestions file could not be written".to_owned())?;
        match inner.store.put(epoch, card) {
            Ok(Put::Added) => Ok(Check::Made(id)),
            Ok(Put::Known) => Ok(Check::Open(id)),
            Ok(Put::Erased) => Err("the data was erased meanwhile".into()),
            Ok(Put::Full) => Err("the suggestions file is full".into()),
            Err(_) => Err("the suggestions file could not be written".into()),
        }
    }

    /// The suggestion Log my time, made at `now` for the time since `since`.
    fn time_log_card(since: DateTime<FixedOffset>, now: DateTime<FixedOffset>) -> Suggestion {
        Suggestion {
            id: format!(
                "{:016x}",
                fnv(&[
                    TIME_TRACKER,
                    &since.to_rfc3339(),
                    &now.timestamp_millis().to_string()
                ])
            ),
            kind: Kind::Idea,
            from: "you".to_owned(),
            what: what(since),
            line: LINE.to_owned(),
            source: TIME_TRACKER.to_owned(),
            session: String::new(),
            time: now.to_rfc3339(),
            quote: String::new(),
            also: Vec::new(),
            choices: vec![
                Choice {
                    id: LOG_TIME.to_owned(),
                    label: "Log it".to_owned(),
                    does: LINE.to_owned(),
                },
                Choice {
                    id: DISMISS.to_owned(),
                    label: "Dismiss".to_owned(),
                    does: "Forget this suggestion.".to_owned(),
                },
            ],
            links: Vec::new(),
            facts: Vec::new(),
            task: None,
            time_log: Some(TimeLog {
                since: since.to_rfc3339(),
                until: String::new(),
                next: String::new(),
            }),
            state: State::Open,
            run: None,
            earlier: Vec::new(),
        }
    }

    /// The look that comes on its own, whenever the agent's loop wakes: at most once in
    /// [`CHECK_EVERY`], on a thread of the pool that blocks, and not waited for.
    pub(super) fn time_log_tick(&self) {
        let inner = &self.inner;
        if inner.tracked.get().is_none() {
            return;
        }
        {
            let mut last = lock(&inner.time_checked);
            if last.is_some_and(|at| at.elapsed() < CHECK_EVERY) {
                return;
            }
            *last = Some(std::time::Instant::now());
        }
        let me = self.clone();
        drop(tokio::task::spawn_blocking(move || {
            let _ = me.time_log_check(false);
        }));
    }

    /// The `suggestion-time-card` command: makes the suggestion now when there is time on tickets
    /// to log and none is open (the button of the Time tracker), and answers the suggestion that
    /// is open, or "Nothing to log since 5 Dec 10:15", as one JSON line. It runs nothing.
    #[must_use]
    pub fn time_card_line(&self) -> String {
        match self.time_log_check(true) {
            Ok(Check::Open(id) | Check::Made(id)) => self.inner.store.get(&id).map_or_else(
                || error_response("no suggestion has this id"),
                |s| json!({ "suggestion": s }).to_string(),
            ),
            Ok(Check::Nothing(since)) => {
                error_response(&format!("Nothing to log since {}", moment_text(since)))
            }
            Err(reason) => error_response(&reason),
        }
    }

    /// What a run of Log it on `suggestion` is given: the instruction made from the numbers up to
    /// now, and that moment.
    fn time_log_instruction(&self, suggestion: &Suggestion) -> Result<(String, String), String> {
        let log = suggestion
            .time_log
            .as_ref()
            .ok_or("this option does not run the agent")?;
        let since = read_moment(&log.since).ok_or("the date of the suggestion cannot be read")?;
        let tracked = self
            .inner
            .tracked
            .get()
            .cloned()
            .ok_or("the Time tracker is not available")?;
        let until = self.now();
        let new = tracked.lines(since, until, false).map_err(str::to_owned)?;
        let day = tracked.lines(since, until, true).map_err(str::to_owned)?;
        let plan = plan(&new, &day);
        if planned_minutes(&plan) == 0 {
            return Err(format!(
                "Nothing to log since {}: no time is tracked on a ticket",
                moment_text(since)
            ));
        }
        Ok((instruction(&plan, since, until), until.to_rfc3339()))
    }

    /// Runs the person's coding agent to log the time of the suggestion `suggestion`, and returns
    /// when it ends: the run of its option Log it.
    pub(super) async fn run_log_time(
        &self,
        suggestion: &Suggestion,
        context: &run::Context,
        agent: &dyn run::Agent,
    ) -> Result<super::store::Run, String> {
        let folder =
            run::choose_folder(suggestion, LOG_TIME, context).ok_or("no folder to work in")?;
        let (me, card) = (self.clone(), suggestion.clone());
        let (instruction, until) =
            tokio::task::spawn_blocking(move || me.time_log_instruction(&card))
                .await
                .map_err(|_| "the Time tracker could not be read".to_owned())??;
        let job = Job {
            option: LOG_TIME,
            folder,
            instruction,
            work: run::Work::LogTime,
            counted: Some(until),
        };
        self.start(suggestion, &job, context, agent).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, ticket: &str, minutes: f64) -> TrackedLine {
        TrackedLine {
            name: name.to_owned(),
            ticket: ticket.to_owned(),
            ticket_url: String::new(),
            minutes,
        }
    }

    fn day(n: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, n).unwrap()
    }

    fn at(text: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    #[test]
    fn the_minutes_of_a_ticket_are_added_up_and_then_rounded_to_whole_minutes() {
        // 29.6 + 30.6 is 60.2: rounded once, after the sum, not 30 + 31 for each line.
        let new = vec![(
            day(7),
            vec![
                line("Fix the export", "PRJ-12", 29.6),
                line("Review the notes", "PRJ-12", 30.6),
                line("Write the plan", "PRJ-13", 0.4),
            ],
        )];
        let plan = plan(&new, &new);
        assert_eq!(plan.len(), 1);
        // Under half a minute is nothing to log.
        assert_eq!(plan[0].tickets.len(), 1);
        assert_eq!(plan[0].tickets[0].ticket, "PRJ-12");
        assert_eq!(plan[0].tickets[0].minutes, 60);
    }

    #[test]
    fn the_day_total_of_a_ticket_is_the_target_and_is_never_below_what_is_new() {
        let new = vec![(
            day(5),
            vec![line("A", "PRJ-1", 40.0), line("B", "PRJ-2", 20.0)],
        )];
        let whole = vec![(
            day(5),
            vec![
                line("A", "PRJ-1", 140.0),
                // Counted less than the new part, which cannot be: the new part stands.
                line("B", "PRJ-2", 5.0),
                line("C", "PRJ-3", 90.0),
            ],
        )];
        let plan = plan(&new, &whole);
        let ticket = |name: &str| {
            plan[0]
                .tickets
                .iter()
                .find(|t| t.ticket == name)
                .map(|t| (t.minutes, t.day_minutes))
                .unwrap()
        };
        assert_eq!(ticket("PRJ-1"), (40, 140));
        assert_eq!(ticket("PRJ-2"), (20, 20));
        // A ticket with no new time is not logged at all.
        assert!(plan[0].tickets.iter().all(|t| t.ticket != "PRJ-3"));
    }

    #[test]
    fn the_comment_is_the_task_names_the_longest_first_each_once() {
        let new = vec![(
            day(7),
            vec![
                line("Short one", "PRJ-12", 10.0),
                line("Long one", "PRJ-12", 50.0),
                line("Long one", "PRJ-12", 5.0),
                line(UNNAMED, "PRJ-12", 90.0),
            ],
        )];
        let plan = plan(&new, &new);
        assert_eq!(plan[0].tickets[0].comment, "Long one; Short one");
        assert_eq!(plan[0].tickets[0].minutes, 155);
        // A ticket whose tasks have no name has no comment.
        let bare = vec![(day(7), vec![line(UNNAMED, "PRJ-12", 20.0)])];
        assert_eq!(super::plan(&bare, &bare)[0].tickets[0].comment, "");
    }

    #[test]
    fn a_long_comment_is_cut_with_an_ellipsis() {
        let names: Vec<TrackedLine> = (0..40)
            .map(|n| line(&format!("A task of some length {n}"), "PRJ-12", 5.0))
            .collect();
        let new = vec![(day(7), names)];
        let plan = plan(&new, &new);
        let comment = &plan[0].tickets[0].comment;
        assert!(comment.chars().count() <= MAX_COMMENT, "{comment}");
        assert!(comment.ends_with('…'));
    }

    #[test]
    fn time_with_no_ticket_is_left_out_not_logged() {
        let new = vec![(
            day(7),
            vec![
                line("Look at the feed", "", 44.6),
                line("Read the thread", NO_TICKET, 10.0),
                line("Fix the export", "PRJ-12", 90.0),
            ],
        )];
        let plan = plan(&new, &new);
        assert_eq!(plan[0].left_out, 55);
        assert_eq!(
            plan[0].left_out_tasks,
            ["Look at the feed", "Read the thread"]
        );
        assert_eq!(plan[0].tickets.len(), 1);
        assert_eq!(planned_minutes(&plan), 90);
    }

    #[test]
    fn a_day_with_nothing_new_is_not_in_the_plan() {
        let new = vec![
            (day(7), vec![line("Fix the export", "PRJ-12", 30.0)]),
            (day(8), Vec::new()),
            (day(9), vec![line("Look", "", 5.0)]),
        ];
        let days: Vec<NaiveDate> = plan(&new, &new).iter().map(|d| d.day).collect();
        assert_eq!(days, [day(7), day(9)]);
    }

    #[test]
    fn minutes_and_moments_read_as_a_person_writes_them() {
        assert_eq!(minutes_text(45), "45 min");
        assert_eq!(minutes_text(90), "1 h 30 min");
        assert_eq!(minutes_text(120), "2 h");
        assert_eq!(
            what(at("2026-12-05T10:15:00+01:00")),
            "Log your time since 5 Dec 10:15"
        );
    }

    #[test]
    fn the_instruction_gives_the_numbers_and_the_rules() {
        let new = vec![(
            day(5),
            vec![
                line("Fix the export", "PRJ-12", 40.0),
                line("Look at the feed", "", 45.0),
            ],
        )];
        let whole = vec![(day(5), vec![line("Fix the export", "PRJ-12", 140.0)])];
        let (since, until) = (
            at("2026-12-05T10:15:00+01:00"),
            at("2026-12-06T09:00:00+01:00"),
        );
        let text = instruction(&plan(&new, &whole), since, until);
        assert!(text.contains("from 5 Dec 10:15 to 6 Dec 09:00"), "{text}");
        assert!(text.contains("Saturday 2026-12-05"), "{text}");
        assert!(
            text.contains(
                "- PRJ-12: 2 h 20 min in all on this day, 40 min of it tracked since 5 Dec 10:15."
            ),
            "{text}"
        );
        assert!(
            text.contains("No ticket, not logged: 45 min (Look at the feed)"),
            "{text}"
        );
        // Says what it is about to log before it calls a tool, reads before it adds, never doubles.
        assert!(
            text.contains("before you call any tool, say in one short message"),
            "{text}"
        );
        assert!(text.contains("First read what is already logged"), "{text}");
        assert!(text.contains("must never double the time"), "{text}");
    }

    #[test]
    fn the_last_line_says_whether_everything_is_in_the_tracker() {
        let (all, rest) = split_logged("Added 2 h on PRJ-12.\n\nLogged: all\n");
        assert!(all);
        assert_eq!(rest, "Added 2 h on PRJ-12.");
        let (all, rest) = split_logged("Added 2 h on PRJ-12.\n**Logged: partly**");
        assert!(!all);
        assert_eq!(rest, "Added 2 h on PRJ-12.");
        let (all, rest) = split_logged("Nothing could be added.\nlogged: ALL.");
        assert!(all);
        assert_eq!(rest, "Nothing could be added.");
        // No such line: the report stays whole, and nothing is said to be logged.
        let (all, rest) = split_logged("Added 2 h on PRJ-12.");
        assert!(!all);
        assert_eq!(rest, "Added 2 h on PRJ-12.");
        // A report that is only that line stays whole.
        assert_eq!(
            split_logged("Logged: all"),
            (true, "Logged: all".to_owned())
        );
    }
}
