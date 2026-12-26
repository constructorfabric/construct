//! The time rules: how many minutes of work a period holds, for a kind of session and a grouping.
//!
//! This is the only place with these rules; a page or the chat asks it and never counts on its
//! own. It is a plain function of its input, with no clock, no time zone, no model and no
//! network: the same sessions and days always give the same report.
//!
//! * A minute is active when a session has a turn or a mark in it.
//! * A pause of up to [`MAX_PAUSE`] silent minutes between two active minutes of a session is
//!   part of the work; a longer pause ends the block. A block counts from its first to its last
//!   active minute, so it is at least one minute.
//! * Sessions run on one timeline. A minute is counted once, however many sessions are active
//!   in it, and is shared equally between the groups of those sessions: two sessions of one project
//!   are one share, not two.
//! * In a shared minute the sessions of the user win over unattended ones: the unattended
//!   sessions get no part of it.
//! * When the person has the screen switched on, the minutes of a session come from what was in
//!   front of them, not from its log: see [`with_looks`]. Without looks, the log is the measure.
//! * The tasks of a session labelled by parts share a minute with the tasks of the part it is in
//!   (see [`part_at`]); a minute no part holds goes to the part nearest to it. The store tidies the
//!   tasks of a session before the rules see them ([`super::tidy`]).
//! * The caller says where each day starts and ends. A block that crosses the end of a day is
//!   cut there, and a minute outside every day is not counted.
//!
//! Minutes are whole numbers of minutes since the Unix epoch (UTC). Time is split into
//! millionths of a minute, so a shared minute adds up exactly: the remainder of a division goes
//! to the first groups in order, and the groups always add up to the total.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use connectors::minute_of;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{assign, findings};

/// The longest pause, in silent minutes, that still joins two active minutes into one block.
pub const MAX_PAUSE: i64 = 5;

/// How far, in minutes, a minute of a session can be from a day and still change what the day
/// holds: a pause of [`MAX_PAUSE`] silent minutes joins two active minutes into one block, so a
/// block that reaches into a day has an active minute within this distance of it. A caller that
/// keeps only the minutes near its days keeps every block whole where it matters.
pub const REACH: i64 = MAX_PAUSE + 1;

/// How many parts a minute is split into.
pub const PARTS_PER_MINUTE: u64 = 1_000_000;

/// Whose work a report counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The sessions of the user only.
    Person,
    /// The sessions that ran unattended, in the minutes the user had no session of their own.
    Unattended,
    /// Both: the minutes of [`Kind::Person`] and of [`Kind::Unattended`] together.
    Both,
}

/// What a report is split by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    /// The project of a session: its working folder without a worktree ending, named by its
    /// last parts (see [`assign::project_labels`]).
    Project,
    /// The ticket of a session, by the rules in [`assign`]; sessions without one are grouped
    /// as [`assign::NO_TICKET`].
    Ticket,
    /// The tool that wrote a session.
    Tool,
    /// The grouping the setup findings gave a session (a client, a course, a topic); sessions
    /// in none are grouped as [`findings::NO_GROUP`].
    Collection,
    /// The ticket of a session; a session without one is grouped by its project, as
    /// `No ticket (project)`. This is the grouping of the summary of a day.
    TicketOrProject,
    /// The activity of a session: one of the common list or a type of the Time tracker.
    Activity,
    /// The product of a session, as the setup findings name it.
    Product,
    /// The task of a session: its name, its product and its ticket, so two tasks of one name in
    /// different products or tickets are two rows.
    Task,
    /// The incoming task of a session: the urgent request its work is on; other work is
    /// [`super::tasks::UNASSIGNED`].
    Incoming,
    /// The meeting of a session's work; other work is [`super::tasks::UNASSIGNED`].
    Meeting,
    /// The epic the setup session gave the task; none is [`super::tasks::UNASSIGNED`].
    Epic,
    /// The story the setup session gave the task; none is [`super::tasks::UNASSIGNED`].
    Story,
    /// One line of the Time tracker: the task by its name, product, activity, ticket, project,
    /// epic and story, joined by [`LINE_SEPARATOR`]. The lines of a period add up to its total.
    Line,
    /// The days the caller gave, oldest first.
    Day,
}

/// What joins the parts of the key of a [`Grouping::Line`]. A task's name and product are cleaned
/// of control characters; the ticket and the project are kept from it ([`line_part`]).
pub const LINE_SEPARATOR: char = '\u{1f}';

/// A part of a [`Grouping::Line`] key with the separator replaced, so a ticket or a project that
/// holds one cannot split its line in two.
fn line_part(part: &str) -> String {
    part.replace(LINE_SEPARATOR, " ")
}

/// What one session weighs in a minute when it has a single key; a session of several keys shares
/// it. Every count of tasks up to 8, each of up to 8 tickets, divides it, and it is large enough that
/// no ticket of [`super::tasks::MAX_TASKS`] tasks of [`super::tasks::MAX_TICKETS`] weighs nothing.
const WEIGHT: u64 = 840 * 840;

/// The tasks of a session that share a minute, by their place in `tasks` (which is not empty): the
/// tasks of the part of the session the minute is in, and the tasks of the whole of it, which take
/// every minute. A minute that no part holds (a stretch the labels skipped, or one after the last
/// of them) goes to the tasks of the part nearest to it, the earlier one when two are as near:
/// the work there is most likely the work next to it, where spread over every task of a session
/// of weeks it would leave each a sliver of a minute. Parts that are not a real span of minutes
/// are no part, and a session of no real part shares the minute between all its tasks.
pub(crate) fn part_at(tasks: &[super::tasks::Task], minute: i64) -> Vec<usize> {
    let whole_or_here =
        |t: &super::tasks::Task| (t.from == 0 && t.to == 0) || (t.from <= minute && minute < t.to);
    let here: Vec<usize> = (0..tasks.len())
        .filter(|&i| whole_or_here(&tasks[i]))
        .collect();
    if !here.is_empty() {
        return here;
    }
    // How far the part is from the minute, in minutes; 1 for the minute next to it.
    let apart = |t: &super::tasks::Task| {
        if minute < t.from {
            t.from.saturating_sub(minute)
        } else {
            minute.saturating_sub(t.to).saturating_add(1)
        }
    };
    let real = |t: &&super::tasks::Task| t.from < t.to;
    let Some(nearest) = tasks
        .iter()
        .filter(real)
        .map(|t| (apart(t), t.from, t.to))
        .min()
    else {
        return (0..tasks.len()).collect();
    };
    (0..tasks.len())
        .filter(|&i| {
            let t = &tasks[i];
            real(&t) && (apart(t), t.from, t.to) == nearest
        })
        .collect()
}

/// The keys a session counts under in a grouping: one, except for the groupings that tell the
/// tasks of a session apart, which have one for each task. The keys of a task stand together: one,
/// except for the groupings that tell its tickets apart, which have one for each ticket.
fn group_keys(
    session: &SessionMinutes,
    grouping: Grouping,
    names: &BTreeMap<String, String>,
    day: &str,
    minute: i64,
) -> Vec<Vec<String>> {
    let project = || names[&session.project].clone();
    let default = super::tasks::Task::default();
    let tasks: Vec<&super::tasks::Task> = if session.tasks.is_empty() {
        vec![&default]
    } else {
        part_at(&session.tasks, minute)
            .into_iter()
            .map(|i| &session.tasks[i])
            .collect()
    };
    // A task's project is the one of the profile the labeller chose; the folder stands for it when
    // it chose none.
    let project_of = |task: &super::tasks::Task| {
        if task.project.is_empty() {
            project()
        } else {
            task.project.clone()
        }
    };
    let each_task = |key: &dyn Fn(&super::tasks::Task) -> String| -> Vec<Vec<String>> {
        tasks.iter().map(|t| vec![key(t)]).collect()
    };
    let each_ticket = |key: &dyn Fn(&super::tasks::Task, &str, &str) -> String| {
        let own = (session.ticket.as_str(), session.ticket_url.as_str());
        tasks
            .iter()
            .map(|t| {
                let tickets = t.tickets_or(own).into_iter();
                tickets.map(|(id, url)| key(t, id, url)).collect()
            })
            .collect()
    };
    match grouping {
        Grouping::Project => each_task(&|t| project_of(t)),
        Grouping::TicketOrProject => each_ticket(&|t, id, _| match id {
            "" => format!("{} ({})", assign::NO_TICKET, project_of(t)),
            id => id.to_owned(),
        }),
        Grouping::Ticket => each_ticket(&|_, id, _| match id {
            "" => assign::NO_TICKET.to_owned(),
            id => id.to_owned(),
        }),
        Grouping::Tool => vec![vec![session.tool.clone()]],
        Grouping::Collection if session.collection.is_empty() => {
            vec![vec![findings::NO_GROUP.to_owned()]]
        }
        Grouping::Collection => vec![vec![session.collection.clone()]],
        Grouping::Activity => each_task(&|t| t.activity_key().to_owned()),
        Grouping::Product => each_task(&|t| t.product_key().to_owned()),
        Grouping::Task => each_ticket(&|t, id, _| t.key(id)),
        Grouping::Incoming => each_task(&|t| t.incoming_key().to_owned()),
        Grouping::Meeting => each_task(&|t| t.meeting_key().to_owned()),
        Grouping::Epic => each_task(&|t| t.epic_key().to_owned()),
        Grouping::Story => each_task(&|t| t.story_key().to_owned()),
        Grouping::Line => each_ticket(&|task, id, url| {
            let ticket = if id.is_empty() { assign::NO_TICKET } else { id };
            [
                task.name_key(),
                task.product_key(),
                task.activity_key(),
                &line_part(ticket),
                &line_part(&project_of(task)),
                &line_part(&task.epic),
                &line_part(&task.story),
                if task.unclear { "1" } else { "" },
                &line_part(url),
            ]
            .join(&LINE_SEPARATOR.to_string())
        }),
        Grouping::Day => vec![vec![day.to_owned()]],
    }
}

/// One session, as the store keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionMinutes {
    pub tool: String,
    pub session: String,
    /// The project kept in the store: the working folder without a worktree ending. A task with a
    /// project of its own counts under that one instead.
    pub project: String,
    /// The ticket kept in the store, empty when the session has none.
    pub ticket: String,
    /// The address that opens the ticket in its tracker, empty when none is known.
    pub ticket_url: String,
    /// The project of a tracker the setup findings tie the folder to, empty when they tie it to
    /// none. A report names the project by it (see [`project_names`]).
    pub area: String,
    /// The grouping the setup findings give the session, empty when they give none.
    pub collection: String,
    /// The tasks the setup gave the session, one for each activity (and for each part of it, when it
    /// is labelled by parts); none when it gave none.
    pub tasks: Vec<super::tasks::Task>,
    /// True when every prompt of the session came from a script. A session with a prompt by a
    /// person, or by an author that is not known, counts as the user's own.
    pub unattended: bool,
    /// The active minutes, in any order, as returned by [`minute_number`].
    pub minutes: Vec<i64>,
}

/// One day of the period, as the caller sees it: it starts at `start` and ends before `end`.
/// A day of 23 or 25 hours, when the clocks change, is only a different `end - start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    /// What the day is called in a report grouped by day, for example `2026-11-11`.
    pub label: String,
    pub start: i64,
    pub end: i64,
}

/// What a report holds for one group.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// The project, the ticket, the tool or the label of the day.
    pub key: String,
    /// The time of the group, in [`PARTS_PER_MINUTE`]th of a minute.
    pub parts: u64,
    /// The share of the total, from 0 to 1; 0 when the total is 0.
    pub share: f64,
    /// The sessions that have time in the group.
    pub sessions: usize,
}

/// The time one session has in one group: the minutes in which it counted there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// The index of the session in the input.
    pub session: usize,
    /// The first minute it counted in, since the epoch.
    pub first: i64,
    /// The last minute it counted in.
    pub last: i64,
    /// The time it holds in the group, in [`PARTS_PER_MINUTE`]th of a minute: a minute of the
    /// group is shared equally between the sessions of the group that count in it, so the
    /// sessions of a group add up to the group.
    pub parts: u64,
}

/// The answer: the groups, their total and the sessions that have any time in the period.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// By time, the longest first, ties by key; for [`Grouping::Day`] in the order of the days,
    /// with a group for every day, also an empty one.
    pub groups: Vec<Group>,
    /// The clock time counted, in [`PARTS_PER_MINUTE`]th of a minute. It equals the sum of the
    /// groups.
    pub total_parts: u64,
    pub sessions: usize,
}

/// The days are not usable.
#[derive(Debug, PartialEq, Eq)]
pub struct DaysError(String);

impl fmt::Display for DaysError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DaysError {}

/// The minute a UTC time (`2026-11-11T10:15:30Z`, or a minute as `2026-11-11T10:15`) falls in,
/// counted in minutes since the Unix epoch. `None` when it is not a real date and time.
#[must_use]
pub fn minute_number(time: &str) -> Option<i64> {
    let minute = minute_of(time);
    // A time with an offset (`+02:00`) is not UTC and is not read as if it were.
    if minute.len() != 16
        || (time.len() > 16 && !time.ends_with('Z'))
        || minute.as_bytes().get(10) != Some(&b'T')
    {
        return None;
    }
    let parsed = OffsetDateTime::parse(&format!("{minute}:00Z"), &Rfc3339).ok()?;
    Some(parsed.unix_timestamp().div_euclid(60))
}

/// Whether a session counts as unattended (see [`crate::records::is_unattended`], where the one rule
/// of what is kept is written): the sessions it holds are left out of Memory, of the Time tracker and
/// of the suggestions. It lives with the record store, which every platform builds.
pub use crate::records::is_unattended;

/// Two looks of one chat this many seconds apart, or fewer, with no look of anything else between
/// them, are one stretch with the chat in front: every minute between them is its.
pub const LOOK_JOIN_SECONDS: i64 = 120;

/// Two looks this many seconds apart, or fewer, are part of one run of looking. Between two looks
/// further apart nobody was looking (the computer slept, the agent was not running), so the logs
/// are what there is for that time.
pub const LOOK_GAP_SECONDS: i64 = 300;

/// One look at the front window: the moment, and the chat it showed. Nothing else of it is kept:
/// never an image and never a word of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// The moment of the look, in seconds since the Unix epoch (UTC).
    pub second: i64,
    /// The `(tool, session)` of the chat the window showed. `None` when it showed none: another
    /// application, a text no stored chat has, or nobody at the computer.
    pub chat: Option<(String, String)>,
}

/// The sessions with their minutes as the looks at the screen tell them.
///
/// Where looks were taken, a session of the user is active only in the minutes in which a look
/// found its chat in front: a chat that works alone while another is in front, or while the person
/// is away, gets none of those minutes, whatever its log holds. Where no look was taken, nothing
/// changes: the minutes of the log stand, so with no looks at all the sessions come back as they
/// were. Unattended sessions are not looked at by anyone, and keep the minutes of their log.
///
/// A look puts the minute it falls in to its chat; two looks of one chat [`LOOK_JOIN_SECONDS`]
/// apart, with no look of another thing between, put all the minutes between them to it. Looks
/// at most [`LOOK_GAP_SECONDS`] apart cover the time between them. A session left with no minute is
/// not listed.
#[must_use]
pub fn with_looks(sessions: &[SessionMinutes], looks: &[Look]) -> Vec<SessionMinutes> {
    if looks.is_empty() {
        return sessions.to_vec();
    }
    let mut looks = looks.to_vec();
    looks.sort_by_key(|look| look.second);
    let minute = |second: i64| second.div_euclid(60);
    let mut covered: BTreeSet<i64> = BTreeSet::new();
    let mut seen: BTreeMap<(String, String), BTreeSet<i64>> = BTreeMap::new();
    for (index, look) in looks.iter().enumerate() {
        let next = looks.get(index + 1);
        covered.insert(minute(look.second));
        if let Some(chat) = &look.chat {
            seen.entry(chat.clone())
                .or_default()
                .insert(minute(look.second));
        }
        let Some(next) = next else { continue };
        let apart = next.second - look.second;
        if apart <= LOOK_GAP_SECONDS {
            covered.extend(minute(look.second)..=minute(next.second));
        }
        if let Some(chat) = &look.chat
            && next.chat.as_ref() == Some(chat)
            && apart <= LOOK_JOIN_SECONDS
        {
            seen.entry(chat.clone())
                .or_default()
                .extend(minute(look.second)..=minute(next.second));
        }
    }
    sessions
        .iter()
        .filter_map(|session| {
            if session.unattended {
                return Some(session.clone());
            }
            let mut minutes: Vec<i64> = session
                .minutes
                .iter()
                .copied()
                .filter(|m| !covered.contains(m))
                .collect();
            if let Some(looked) = seen.get(&(session.tool.clone(), session.session.clone())) {
                minutes.extend(looked);
            }
            (!minutes.is_empty()).then(|| SessionMinutes {
                minutes,
                ..session.clone()
            })
        })
        .collect()
}

/// The blocks of one session, as `(first, last)` minutes, both counted.
#[must_use]
pub fn blocks(minutes: &[i64]) -> Vec<(i64, i64)> {
    let mut sorted = minutes.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut blocks: Vec<(i64, i64)> = Vec::new();
    for minute in sorted {
        match blocks.last_mut() {
            Some((_, last)) if minute - *last - 1 <= MAX_PAUSE => *last = minute,
            _ => blocks.push((minute, minute)),
        }
    }
    blocks
}

/// Whether the days can be used: each ends after it starts, and none repeats a label or overlaps
/// another. [`calculate`] checks them too; a caller that reads its sessions first checks before.
///
/// # Errors
/// Fails when a day is empty, a label is given twice, or two days overlap.
pub fn check_days(days: &[Day]) -> Result<(), DaysError> {
    let mut days = days.to_vec();
    days.sort_by_key(|d| d.start);
    check_sorted(&days)
}

fn check_sorted(days: &[Day]) -> Result<(), DaysError> {
    if let Some(day) = days.iter().find(|d| d.start >= d.end) {
        return Err(DaysError(format!(
            "the day {} ends before it starts",
            day.label
        )));
    }
    let mut labels = BTreeSet::new();
    if let Some(day) = days.iter().find(|d| !labels.insert(d.label.as_str())) {
        return Err(DaysError(format!("the day {} is given twice", day.label)));
    }
    if let Some(pair) = days.windows(2).find(|w| w[0].end > w[1].start) {
        return Err(DaysError(format!(
            "the days {} and {} overlap",
            pair[0].label, pair[1].label
        )));
    }
    Ok(())
}

/// The time of the sessions in the days, of one kind and split by one grouping.
///
/// The days may come in any order but must not overlap, and each must end after it starts.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn calculate(
    sessions: &[SessionMinutes],
    days: &[Day],
    kind: Kind,
    grouping: Grouping,
) -> Result<Report, DaysError> {
    // Named over all the sessions given, so that a project keeps its name whatever the period.
    let names = project_names(sessions);
    calculate_named(sessions, days, kind, grouping, &names)
}

/// What to call each project the store keeps: the project of its tracker when the setup findings
/// tie the folder to one, else the plain label of [`assign::project_labels`]. Folders tied to one
/// project have one name, so a report groups them together.
#[must_use]
pub fn project_names(sessions: &[SessionMinutes]) -> BTreeMap<String, String> {
    with_areas(
        assign::project_labels(sessions.iter().map(|s| s.project.as_str())),
        sessions,
    )
}

/// `labels`, the plain label of each project, with the project of its tracker in place of the
/// label wherever the setup findings tie the folder to one.
#[must_use]
pub fn with_areas(
    mut labels: BTreeMap<String, String>,
    sessions: &[SessionMinutes],
) -> BTreeMap<String, String> {
    for session in sessions.iter().filter(|s| !s.area.is_empty()) {
        labels.insert(session.project.clone(), session.area.clone());
    }
    labels
}

/// [`calculate`] with the name of each project given by the caller, by the project the store
/// keeps: a report grouped by project has one group for each name, so projects given one name are
/// one group and share a minute as one. `names` must hold every project of `sessions`.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn calculate_named(
    sessions: &[SessionMinutes],
    days: &[Day],
    kind: Kind,
    grouping: Grouping,
    names: &BTreeMap<String, String>,
) -> Result<Report, DaysError> {
    calculate_spans(sessions, days, kind, grouping, names).map(|(report, _)| report)
}

/// [`calculate_named`] with, for each group, the sessions that have time in it and when: the
/// sessions of a group are as many as `Group::sessions` says.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
// The pass is one loop over the timeline, and its steps share the running state of the open
// sessions, so cutting it up would only pass that state around.
#[allow(clippy::too_many_lines)]
pub fn calculate_spans(
    sessions: &[SessionMinutes],
    days: &[Day],
    kind: Kind,
    grouping: Grouping,
    names: &BTreeMap<String, String>,
) -> Result<(Report, BTreeMap<String, Vec<Span>>), DaysError> {
    let mut days = days.to_vec();
    days.sort_by_key(|d| d.start);
    check_sorted(&days)?;

    // The minutes of every session on one timeline, each with the sessions active in it, in the
    // order of the input.
    let mut timeline: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (index, session) in sessions.iter().enumerate() {
        for (first, last) in blocks(&session.minutes) {
            for minute in first..=last {
                timeline.entry(minute).or_default().push(index);
            }
        }
    }

    // group -> (position, parts, sessions with time in it)
    let mut groups: BTreeMap<String, (usize, u64, BTreeMap<usize, Span>)> = BTreeMap::new();
    if grouping == Grouping::Day {
        for (position, day) in days.iter().enumerate() {
            groups.insert(day.label.clone(), (position, 0, BTreeMap::new()));
        }
    }
    let mut total_parts = 0;
    let mut counted_sessions = BTreeSet::new();
    for (minute, active) in &timeline {
        let after = days.partition_point(|d| d.start <= *minute);
        let Some(day) = after
            .checked_sub(1)
            .map(|i| &days[i])
            .filter(|d| *minute < d.end)
        else {
            continue;
        };
        let own: Vec<usize> = active
            .iter()
            .copied()
            .filter(|&i| !sessions[i].unattended)
            .collect();
        let winners = match (kind, own.is_empty()) {
            (Kind::Person | Kind::Both, false) => own,
            (Kind::Unattended | Kind::Both, true) => active.clone(),
            _ => continue,
        };
        // The sessions that count in this minute, by the group each belongs to.
        let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        // How much of the minute each key of a session takes: a session of one key weighs the
        // whole of `WEIGHT`, a session of several (one for each task) shares it between its
        // distinct keys, so the groupings that tell the tasks apart split a session's share and
        // the others do not give it more than another session has. A task of several tickets has
        // the share of one task, split between them.
        let mut weights: BTreeMap<String, u64> = BTreeMap::new();
        for index in winners {
            let of_tasks: BTreeSet<Vec<String>> =
                group_keys(&sessions[index], grouping, names, &day.label, *minute)
                    .into_iter()
                    .collect();
            let each = WEIGHT / of_tasks.len().max(1) as u64;
            for keys in of_tasks {
                let part = each / keys.len().max(1) as u64;
                for key in keys {
                    let members = by_key.entry(key.clone()).or_default();
                    // Two tasks of a session can share a ticket: the session counts once in it.
                    if members.last() != Some(&index) {
                        members.push(index);
                    }
                    *weights.entry(key).or_default() += part;
                }
            }
        }
        // The minute is shared between the groups by their weights, which are equal when every
        // session has one key, so a group with more sessions in it does not get more.
        for weight in weights.values_mut() {
            *weight = (*weight).min(WEIGHT);
        }
        let total_weight: u64 = weights.values().sum();
        let mut left = PARTS_PER_MINUTE;
        let mut shares: Vec<(String, u64)> = weights
            .iter()
            .map(|(key, weight)| {
                let parts = PARTS_PER_MINUTE * weight / total_weight;
                left -= parts;
                (key.clone(), parts)
            })
            .collect();
        for (_, parts) in shares
            .iter_mut()
            .take(usize::try_from(left).unwrap_or_default())
        {
            *parts += 1;
        }
        for (key, parts) in shares {
            let members = by_key.remove(&key).unwrap_or_default();
            let entry = groups.entry(key).or_insert((0, 0, BTreeMap::new()));
            entry.1 += parts;
            total_parts += parts;
            counted_sessions.extend(members.iter().copied());
            let size = members.len() as u64;
            for (place, session) in members.into_iter().enumerate() {
                let span = entry.2.entry(session).or_insert(Span {
                    session,
                    first: *minute,
                    last: *minute,
                    parts: 0,
                });
                span.last = *minute;
                span.parts += parts / size + u64::from((place as u64) < parts % size);
            }
        }
    }

    let mut spans: BTreeMap<String, Vec<Span>> = BTreeMap::new();
    let mut groups: Vec<(usize, Group)> = groups
        .into_iter()
        .map(|(key, (position, parts, members))| {
            spans.insert(key.clone(), members.values().copied().collect());
            #[allow(clippy::cast_precision_loss)] // a total never nears 2^52 parts
            let share = if total_parts == 0 {
                0.0
            } else {
                parts as f64 / total_parts as f64
            };
            (
                position,
                Group {
                    key,
                    parts,
                    share,
                    sessions: members.len(),
                },
            )
        })
        .collect();
    if grouping == Grouping::Day {
        groups.sort_by_key(|(position, _)| *position);
    } else {
        groups.sort_by(|(_, a), (_, b)| b.parts.cmp(&a.parts).then_with(|| a.key.cmp(&b.key)));
    }
    let report = Report {
        groups: groups.into_iter().map(|(_, group)| group).collect(),
        total_parts,
        sessions: counted_sessions.len(),
    };
    Ok((report, spans))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_are_counted_from_the_epoch() {
        assert_eq!(minute_number("1970-01-01T00:01:59Z"), Some(1));
        assert_eq!(minute_number("1969-12-31T23:59"), Some(-1));
        assert_eq!(
            minute_number("2026-11-11T10:15:30.5Z"),
            minute_number("2026-11-11T10:15")
        );
        assert_eq!(minute_number("2026-11-11T10:15:30+02:00"), None);
        assert_eq!(minute_number("2026-13-11T10:15"), None);
        assert_eq!(minute_number("2026-11-11 10:15"), None);
        assert_eq!(minute_number("soon"), None);
    }

    fn task_of(name: &str, ticket: &str) -> super::super::tasks::Task {
        super::super::tasks::Task {
            name: name.to_owned(),
            tickets: Some(ticket)
                .filter(|id| !id.is_empty())
                .map(|id| super::super::tasks::TaskTicket {
                    id: id.to_owned(),
                    url: String::new(),
                })
                .into_iter()
                .collect(),
            ..Default::default()
        }
    }

    fn two_tasks_session(first: &str, second: &str) -> SessionMinutes {
        SessionMinutes {
            tool: "claude".to_owned(),
            session: "s".to_owned(),
            project: "/w/shop".to_owned(),
            ticket: "OLD-1".to_owned(),
            ticket_url: String::new(),
            area: String::new(),
            collection: String::new(),
            tasks: vec![task_of("a", first), task_of("b", second)],
            unattended: false,
            minutes: (0..10).collect(),
        }
    }

    fn by_ticket(session: &SessionMinutes, grouping: Grouping) -> Vec<(String, u64)> {
        let day = Day {
            label: "d".to_owned(),
            start: 0,
            end: 100,
        };
        let report = calculate(
            std::slice::from_ref(session),
            &[day],
            Kind::Person,
            grouping,
        )
        .unwrap();
        assert_eq!(
            report.groups.iter().map(|g| g.parts).sum::<u64>(),
            report.total_parts
        );
        assert_eq!(report.total_parts, 10 * PARTS_PER_MINUTE);
        report
            .groups
            .into_iter()
            .map(|g| (g.key, g.parts))
            .collect()
    }

    #[test]
    fn each_task_of_a_session_gives_its_ticket_its_share() {
        let half = 5 * PARTS_PER_MINUTE;
        let both = two_tasks_session("NEW-1", "NEW-2");
        for grouping in [Grouping::Ticket, Grouping::TicketOrProject] {
            assert_eq!(
                by_ticket(&both, grouping),
                [("NEW-1".to_owned(), half), ("NEW-2".to_owned(), half)]
            );
        }
        // A task without a ticket takes the one of its session.
        let one = two_tasks_session("NEW-1", "");
        assert_eq!(
            by_ticket(&one, Grouping::Ticket),
            [("NEW-1".to_owned(), half), ("OLD-1".to_owned(), half)]
        );
        // With no ticket at all, the work is counted as having none.
        let mut none = two_tasks_session("", "");
        none.ticket.clear();
        assert_eq!(
            by_ticket(&none, Grouping::Ticket),
            [(assign::NO_TICKET.to_owned(), 10 * PARTS_PER_MINUTE)]
        );
        assert_eq!(
            by_ticket(&none, Grouping::TicketOrProject),
            [("No ticket (shop)".to_owned(), 10 * PARTS_PER_MINUTE)]
        );
    }

    #[test]
    fn tasks_that_share_a_ticket_add_up_in_it_and_every_ticket_of_many_tasks_has_time() {
        let ticket = |id: String| super::super::tasks::TaskTicket {
            id,
            url: String::new(),
        };
        let mut both = two_tasks_session("NEW-1", "NEW-1");
        both.tasks[0].tickets.push(ticket("NEW-2".to_owned()));
        let quarter = 5 * PARTS_PER_MINUTE / 2;
        assert_eq!(
            by_ticket(&both, Grouping::Ticket),
            [
                ("NEW-1".to_owned(), 3 * quarter),
                ("NEW-2".to_owned(), quarter)
            ]
        );
        let (most_tasks, most) = (
            super::super::tasks::MAX_TASKS,
            super::super::tasks::MAX_TICKETS,
        );
        both.tasks = (0..most_tasks)
            .map(|task| super::super::tasks::Task {
                name: format!("task {task}"),
                tickets: (0..most).map(|n| ticket(format!("T{task}-{n}"))).collect(),
                ..Default::default()
            })
            .collect();
        let rows = by_ticket(&both, Grouping::Line);
        assert_eq!(rows.len(), most_tasks * most);
        assert!(rows.iter().all(|(_, parts)| *parts > 0));
    }

    #[test]
    fn the_number_of_an_issue_is_a_ticket_to_group_by_as_an_id_is() {
        let half = 5 * PARTS_PER_MINUTE;
        let issues = two_tasks_session("owner/repo#148", "#7");
        for grouping in [Grouping::Ticket, Grouping::TicketOrProject] {
            assert_eq!(
                by_ticket(&issues, grouping),
                [("#7".to_owned(), half), ("owner/repo#148".to_owned(), half)]
            );
        }
    }

    #[test]
    fn a_line_and_a_task_carry_the_ticket_of_the_task() {
        let mut session = two_tasks_session("NEW-1", "");
        session.tasks[0].tickets[0].url = "https://t.example/NEW-1".to_owned();
        session.ticket_url = "https://t.example/OLD-1".to_owned();
        let names = project_names(std::slice::from_ref(&session));
        let keys = group_keys(&session, Grouping::Line, &names, "d", 0).concat();
        let part = |key: &str, at: usize| key.split(LINE_SEPARATOR).nth(at).unwrap().to_owned();
        assert_eq!(part(&keys[0], 3), "NEW-1");
        assert_eq!(part(&keys[0], 8), "https://t.example/NEW-1");
        assert_eq!(part(&keys[1], 3), "OLD-1");
        assert_eq!(part(&keys[1], 8), "https://t.example/OLD-1");
        let tasks = group_keys(&session, Grouping::Task, &names, "d", 0).concat();
        assert_eq!(tasks, ["a · No product · NEW-1", "b · No product · OLD-1"]);
    }

    #[test]
    fn only_scripts_make_a_session_unattended() {
        assert!(is_unattended(0, 3, 0));
        assert!(!is_unattended(1, 3, 0));
        assert!(!is_unattended(0, 3, 1));
        assert!(!is_unattended(0, 0, 0));
    }
}
