//! The numbers of the dashboard: what a widget, or a period with a kind, a filter and a grouping,
//! is worth in minutes.
//!
//! [`numbers`] is a plain function of its input and is the one place that applies the settings of
//! the page to the time rules of [`crate::activity::rules`]: it never counts a minute itself. The
//! socket command `dashboard-numbers` ([`Numbers`]) calls it through [`respond`]; a chat tool that
//! answers the same question calls [`count`], which calls `numbers` for AI sessions and
//! [`crate::dashboard_screen`] for the time on screen, so the two cannot differ.
//!
//! The answer holds groups with minutes, shares and session counts (`session_count`), the total,
//! the minutes of each day, and `hidden_project_count`: the hidden folders that have time in the
//! days, of any kind of session. It holds no text of a message. For the time on screen the same
//! names hold: `session_count` counts blocks of time on screen, and the answer also has
//! `"source": "on_screen"`, which the answer for AI sessions does not have.
//!
//! * Sessions of a hidden project, and sessions the filter does not keep, are left out before the
//!   rules run, as if they were not there: a minute they shared goes whole to the sessions that
//!   stay. A project is named by its folder, by the name a report gives it, or by the name the
//!   page shows for it. A project keeps the name it has among all the sessions, so hiding one of
//!   two folders called `api` does not rename the other one: the page's names do not move with
//!   what is hidden. (The time rules alone name the projects they are given.)
//! * Projects the page shows under one name are one group, and share a minute as one.
//! * The caller sends the start and the end of each day in UTC, as the page counts days in its
//!   own time zone. A day starts and ends on a whole minute.
//!
//! A request is a JSON object: `days` (needed), and either `widget` (the id of a widget of the
//! document; its own sessions, filter and grouping count) or `sessions` (`own`, `unattended`,
//! `all`; `own` when left out), `source` (`ai_sessions` when left out), `filter` and `group_by`.
//! The sessions nobody typed in are not counted, so `all` counts what `own` does and `unattended`
//! counts nothing.
//! The settings of the page (hidden projects and names) come from the document, so a request is
//! refused while there is none that is usable. The only things of a request an error repeats are a short widget id and the label of a day.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::activity::Feed;
use crate::activity::assign::{self, NO_TICKET};
use crate::activity::rules::{
    self, Day, DaysError, Group, Grouping, Kind, LINE_SEPARATOR, PARTS_PER_MINUTE, REACH,
    SessionMinutes, calculate_named, check_days, minute_number,
};
use crate::activity::screen_time::Block;
use crate::activity::tasks::NO_PRODUCT;
use crate::dashboard::{
    ActivityDashboardV5, DashboardV1, Filter, GroupBy, Sessions, Source, Widget, WidgetKind,
};
use crate::dashboard_document::Dashboard;
use crate::dashboard_screen::{self, ScreenGrouping};

/// The most days one request may ask for: a month and a half is more than any period of a page.
pub const MAX_DAYS: usize = 62;
/// The longest a widget id in a request may be before it is not repeated in an error.
const MAX_ECHO: usize = 64;

/// What the numbers are counted from: the sessions of the AI tools and the time on screen. The
/// time rules take the first and [`crate::dashboard_screen`] the second; a request counts the
/// one its [`Spec::source`] names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {
    pub sessions: Vec<SessionMinutes>,
    pub blocks: Arc<[Block]>,
}

impl From<Vec<SessionMinutes>> for Data {
    fn from(sessions: Vec<SessionMinutes>) -> Self {
        Self {
            sessions,
            blocks: Arc::default(),
        }
    }
}

/// What to count, apart from the days.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    /// What the time is of; the sessions of the AI tools when left out.
    pub source: Source,
    pub kind: Option<Kind>,
    /// What to split by, for the AI sessions; none gives the total and the days only.
    pub grouping: Option<Grouping>,
    /// What to split by, for the time on screen.
    pub screen_grouping: Option<ScreenGrouping>,
    pub filter: Filter,
    /// The projects the page leaves out.
    pub hidden_projects: Vec<String>,
    /// The name the page shows for a project, by the project's folder or by the name a report
    /// gives it.
    pub project_names: BTreeMap<String, String>,
}

/// One group of the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
    /// What a row of tasks is made of, when the answer lists tasks.
    pub task: Option<TaskRow>,
    pub minutes: f64,
    pub share: f64,
    pub sessions: usize,
}

/// A task of the Time tracker: what the rows of a list of tasks show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRow {
    pub name: String,
    /// Empty for a task with no product.
    pub product: String,
    pub project: String,
    pub activity: String,
    /// Empty for a task with no ticket.
    pub ticket: String,
    /// Where the ticket opens in its tracker; empty when no address is known.
    pub ticket_url: String,
    /// Empty for a task with no epic.
    pub epic: String,
    /// Empty for a task with no story.
    pub story: String,
    /// True when the model could not tell which activity the work is.
    pub unclear: bool,
}

/// The nine parts of a key of [`Grouping::Line`]: name, product, activity, ticket, project, epic,
/// story, whether the activity is unclear (`1`, else empty) and the address of the ticket.
fn line_parts(key: &str) -> Option<[&str; 9]> {
    let mut parts = key.split(LINE_SEPARATOR);
    let line = [
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    ];
    parts.next().is_none().then_some(line)
}

impl TaskRow {
    /// The task a key of [`Grouping::Line`] stands for.
    fn of(key: &str) -> Option<Self> {
        let [
            name,
            product,
            activity,
            ticket,
            project,
            epic,
            story,
            unclear,
            ticket_url,
        ] = line_parts(key)?;
        Some(Self {
            name: name.to_owned(),
            // A task with no product has an empty one, as with the ticket.
            product: if product == NO_PRODUCT {
                String::new()
            } else {
                product.to_owned()
            },
            project: project.to_owned(),
            activity: activity.to_owned(),
            // The key names a task with no ticket; the row leaves it empty.
            ticket: if ticket == NO_TICKET {
                String::new()
            } else {
                ticket.to_owned()
            },
            epic: epic.to_owned(),
            story: story.to_owned(),
            unclear: unclear == "1",
            ticket_url: ticket_url.to_owned(),
        })
    }
}

/// The answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub groups: Vec<Row>,
    pub total_minutes: f64,
    pub sessions: usize,
    /// The minutes of each of the days, in the order of the days.
    pub days: Vec<(String, f64)>,
    /// The hidden projects that have time in the days.
    pub hidden_projects: usize,
}

#[allow(clippy::cast_precision_loss)] // a total never nears 2^52 parts
fn minutes(parts: u64) -> f64 {
    parts as f64 / PARTS_PER_MINUTE as f64
}

fn row(group: Group, tasks: bool) -> Row {
    Row {
        minutes: minutes(group.parts),
        task: if tasks { TaskRow::of(&group.key) } else { None },
        key: group.key,
        share: group.share,
        sessions: group.sessions,
    }
}

impl Answer {
    /// The JSON line the socket sends.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "total_minutes": self.total_minutes,
            "session_count": self.sessions,
            "hidden_project_count": self.hidden_projects,
            "groups": self.groups.iter().map(|g| {
                let mut group = json!({
                    "key": g.key,
                    "minutes": g.minutes,
                    "share": g.share,
                    "session_count": g.sessions,
                });
                if let Some(task) = &g.task {
                    group["task"] = json!({
                        "name": task.name,
                        "product": task.product,
                        "project": task.project,
                        "activity": task.activity,
                        "ticket": task.ticket,
                        "ticket_url": task.ticket_url,
                        "epic": task.epic,
                        "story": task.story,
                        "unclear": task.unclear,
                    });
                }
                group
            }).collect::<Vec<_>>(),
            "days": self.days.iter().map(|(label, minutes)| json!({
                "label": label,
                "minutes": minutes,
            })).collect::<Vec<_>>(),
            // The common list, for the page to show an activity that has no work: with the rows
            // of tasks only.
            "activities": if self.groups.iter().any(|g| g.task.is_some()) {
                crate::activity::common::to_json()
            } else {
                Value::Array(Vec::new())
            },
        })
    }
}

/// The sessions a page counts, and what it calls their projects.
pub(crate) struct Selection {
    /// The sessions that stay, cut to the minutes near the days.
    pub kept: Vec<SessionMinutes>,
    /// The name the page shows for each project the store keeps.
    pub shown: BTreeMap<String, String>,
    /// How many hidden projects have time in the days.
    pub hidden_projects: usize,
}

/// What the projects are called: the folder's own name, the one the setup findings give and the
/// one the page shows.
pub(crate) struct Names {
    /// The name from the folder alone.
    pub plain: BTreeMap<String, String>,
    /// The one the setup findings give where they tie the folder to a project.
    pub labels: BTreeMap<String, String>,
    /// The name the page shows for each project the store keeps.
    pub shown: BTreeMap<String, String>,
}

impl Names {
    /// Whether `list` names `project` (a folder): by the folder, by any of its two names or by
    /// the name the page shows. A name the user gave, or a folder they hid, may use any of the
    /// spellings, so a correction made before the findings came still holds.
    pub(crate) fn named(&self, list: &[String], project: &str) -> bool {
        list.iter().any(|n| {
            n == project
                || *n == self.labels[project]
                || *n == self.plain[project]
                || *n == self.shown[project]
        })
    }
}

/// Names the projects of `sessions` as the page does. Projects are named over all the sessions,
/// so that a name does not depend on what is left.
pub(crate) fn names_of(sessions: &[SessionMinutes], spec: &Spec) -> Names {
    let plain = assign::project_labels(sessions.iter().map(|s| s.project.as_str()));
    let labels = rules::with_areas(plain.clone(), sessions);
    let shown: BTreeMap<String, String> = labels
        .iter()
        .map(|(project, label)| {
            let name = spec
                .project_names
                .get(project)
                .or_else(|| spec.project_names.get(label))
                .or_else(|| spec.project_names.get(&plain[project]))
                .unwrap_or(label);
            (project.clone(), name.clone())
        })
        .collect();
    Names {
        plain,
        labels,
        shown,
    }
}

/// Leaves out the sessions of hidden projects and those the filter of `spec` does not keep.
pub(crate) fn select(sessions: &[SessionMinutes], days: &[Day], spec: &Spec) -> Selection {
    let projects = names_of(sessions, spec);
    let named = |list: &[String], project: &str| projects.named(list, project);
    let (low, high) = (
        days.iter().map(|d| d.start).min().unwrap_or(0) - REACH,
        days.iter().map(|d| d.end).max().unwrap_or(0) + REACH,
    );
    // Only the minutes near the days can change the answer; a long history is not walked.
    let near_days = |session: &SessionMinutes| SessionMinutes {
        minutes: session
            .minutes
            .iter()
            .copied()
            .filter(|m| (low..high).contains(m))
            .collect(),
        ..session.clone()
    };
    let mut hidden_sessions: Vec<SessionMinutes> = Vec::new();
    let mut kept: Vec<SessionMinutes> = Vec::new();
    for session in sessions {
        if named(&spec.hidden_projects, &session.project) {
            hidden_sessions.push(near_days(session));
            continue;
        }
        let ticket = if session.ticket.is_empty() {
            NO_TICKET
        } else {
            &session.ticket
        };
        let keeps = |wanted: &Option<Vec<String>>, value: &str| {
            wanted.as_ref().is_none_or(|w| w.iter().any(|v| v == value))
        };
        if !keeps(&spec.filter.tools, &session.tool)
            || !keeps(&spec.filter.tickets, ticket)
            || spec
                .filter
                .projects
                .as_deref()
                .is_some_and(|list| !named(list, &session.project))
        {
            continue;
        }
        kept.push(near_days(session));
    }
    kept.retain(|s| !s.minutes.is_empty());

    // A hidden folder counts when the time rules give it time in the days, whatever the kind of
    // session: each folder is asked on its own, so the count does not depend on which other
    // folders are hidden.
    let folders: BTreeMap<String, String> = projects
        .labels
        .keys()
        .map(|p| (p.clone(), p.clone()))
        .collect();
    let hidden = hidden_sessions
        .iter()
        .map(|s| s.project.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|project| {
            let own: Vec<SessionMinutes> = hidden_sessions
                .iter()
                .filter(|s| s.project == *project)
                .cloned()
                .collect();
            // The days were checked by the caller; a set that cannot be used counts none here.
            calculate_named(&own, days, Kind::Both, Grouping::Project, &folders)
                .is_ok_and(|report| report.total_parts > 0)
        })
        .count();

    Selection {
        kept,
        shown: projects.shown,
        hidden_projects: hidden,
    }
}

/// The time of `sessions` in `days` as the page shows it: by the time rules, after the hidden
/// projects and the filter of `spec` have left sessions out.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn numbers(
    sessions: &[SessionMinutes],
    days: &[Day],
    spec: &Spec,
) -> Result<Answer, DaysError> {
    let Selection {
        kept,
        shown,
        hidden_projects,
    } = select(sessions, days, spec);
    let kind = spec.kind.unwrap_or(Kind::Person);
    let report = |grouping| calculate_named(&kept, days, kind, grouping, &shown);
    let per_day = report(Grouping::Day)?;
    let groups = match spec.grouping {
        None => Vec::new(),
        Some(Grouping::Day) => per_day.groups.clone(),
        Some(grouping) => report(grouping)?.groups,
    };
    Ok(Answer {
        groups: groups
            .into_iter()
            .map(|group| row(group, spec.grouping == Some(Grouping::Line)))
            .collect(),
        total_minutes: minutes(per_day.total_parts),
        sessions: per_day.sessions,
        days: per_day
            .groups
            .into_iter()
            .map(|g| (g.key, minutes(g.parts)))
            .collect(),
        hidden_projects,
    })
}

/// The time of `data` in `days` as the page shows it, of the source `spec` names. The page's
/// command and the chat's tool both count through this one function.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn count(data: &Data, days: &[Day], spec: &Spec) -> Result<Answer, DaysError> {
    match spec.source {
        Source::AiSessions => numbers(&data.sessions, days, spec),
        Source::OnScreen => dashboard_screen::numbers(&data.sessions, &data.blocks, days, spec),
    }
}

/// A request line, read.
pub(crate) struct Request {
    pub spec: Spec,
    pub days: Vec<Day>,
    /// What the widget draws, when the request names one.
    pub widget: Option<(String, WidgetKind)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDay {
    pub(crate) label: String,
    pub(crate) start: String,
    pub(crate) end: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRequest {
    days: Vec<RawDay>,
    widget: Option<String>,
    source: Option<Source>,
    sessions: Option<Sessions>,
    filter: Option<Filter>,
    group_by: Option<GroupBy>,
}

pub(crate) fn kind_of(sessions: Sessions) -> Kind {
    match sessions {
        Sessions::Own => Kind::Person,
        Sessions::Unattended => Kind::Unattended,
        Sessions::All => Kind::Both,
    }
}

/// The grouping of the time rules for `group_by`; none for one that only the time on screen has.
pub(crate) fn grouping_of(group_by: GroupBy) -> Option<Grouping> {
    match group_by {
        GroupBy::Project => Some(Grouping::Project),
        GroupBy::Ticket => Some(Grouping::Ticket),
        GroupBy::Tool => Some(Grouping::Tool),
        GroupBy::Collection => Some(Grouping::Collection),
        GroupBy::Activity => Some(Grouping::Activity),
        GroupBy::Product => Some(Grouping::Product),
        GroupBy::Task => Some(Grouping::Task),
        GroupBy::Incoming => Some(Grouping::Incoming),
        GroupBy::Meeting => Some(Grouping::Meeting),
        GroupBy::Epic => Some(Grouping::Epic),
        GroupBy::Story => Some(Grouping::Story),
        GroupBy::Day => Some(Grouping::Day),
        GroupBy::App | GroupBy::Site => None,
    }
}

/// The grouping of the time on screen for `group_by`; none for one that only the AI sessions have.
pub(crate) fn screen_grouping_of(group_by: GroupBy) -> Option<ScreenGrouping> {
    match group_by {
        GroupBy::Project => Some(ScreenGrouping::Project),
        GroupBy::Ticket => Some(ScreenGrouping::Ticket),
        GroupBy::App => Some(ScreenGrouping::App),
        GroupBy::Site => Some(ScreenGrouping::Site),
        GroupBy::Day => Some(ScreenGrouping::Day),
        GroupBy::Tool
        | GroupBy::Collection
        | GroupBy::Activity
        | GroupBy::Product
        | GroupBy::Task
        | GroupBy::Incoming
        | GroupBy::Meeting
        | GroupBy::Epic
        | GroupBy::Story => None,
    }
}

/// Refuses what the source cannot answer, in plain words: a grouping it does not have, and for
/// the time on screen the sessions and the tools of a filter, which it has no use for.
pub(crate) fn check_counting(
    source: Source,
    group_by: Option<GroupBy>,
    filter: &Filter,
    sessions_given: bool,
) -> Result<(), String> {
    if let Some(group_by) = group_by.filter(|g| !g.fits(source)) {
        return Err(match (source, group_by) {
            (Source::OnScreen, _) => {
                "the time on screen is grouped by project, ticket, app, site or day".to_owned()
            }
            (_, _) => {
                "AI sessions are grouped by project, ticket, tool, collection, activity, product, task, incoming task, meeting, epic, story or day".to_owned()
            }
        });
    }
    if source == Source::OnScreen {
        if sessions_given {
            return Err("sessions is of AI sessions: the time on screen has none".to_owned());
        }
        if filter.tools.is_some() {
            return Err("tools is of AI sessions: the time on screen has no tools".to_owned());
        }
    }
    Ok(())
}

/// Sets what `spec` splits by, in the way its source has.
fn group(spec: &mut Spec, group_by: Option<GroupBy>) {
    match spec.source {
        Source::AiSessions => spec.grouping = group_by.and_then(grouping_of),
        Source::OnScreen => spec.screen_grouping = group_by.and_then(screen_grouping_of),
    }
}

/// A UTC time that is a whole minute: `2026-11-11T00:00:00Z`, or `2026-11-11T00:00Z`.
pub(crate) fn whole_minute(time: &str) -> Option<i64> {
    let seconds = time.get(16..)?;
    if !matches!(seconds, "Z" | ":00Z") {
        return None;
    }
    minute_number(time)
}

pub(crate) fn read_days(raw: Vec<RawDay>) -> Result<Vec<Day>, String> {
    if raw.is_empty() {
        return Err("days is empty".to_owned());
    }
    if raw.len() > MAX_DAYS {
        return Err(format!("at most {MAX_DAYS} days can be asked for at once"));
    }
    raw.into_iter()
        .map(|day| {
            let bad = || {
                "a day starts and ends on a whole minute in UTC, like 2026-11-11T00:00:00Z"
                    .to_owned()
            };
            let (start, end) = (
                whole_minute(&day.start).ok_or_else(bad)?,
                whole_minute(&day.end).ok_or_else(bad)?,
            );
            Ok(Day {
                label: day.label,
                start,
                end,
            })
        })
        .collect()
}

/// The payload of the dashboard document, read once and typed. The document passed its type, so
/// a payload that does not read is a fault of the agent, and the request is refused.
pub(crate) type Payload = ActivityDashboardV5;

pub(crate) fn payload_of(document: Option<&Value>) -> Result<Payload, String> {
    let mut document = document
        .ok_or("the dashboard document is not available")?
        .clone();
    // A document written before the source was added leaves it out, and reads as AI sessions.
    if let Some(payload) = document.get_mut("payload").and_then(Value::as_object_mut) {
        payload.entry("source").or_insert(Value::Null);
    }
    serde_json::from_value::<DashboardV1<Payload>>(document)
        .map(|typed| typed.payload)
        .map_err(|_| "the settings of the dashboard cannot be read".to_owned())
}

/// What a widget of the document counts: its own source, sessions or the page's, its filter and,
/// for a table, what it groups by; the summary of the day groups by project.
pub(crate) fn spec_of(widget: &Widget, payload: &Payload) -> Spec {
    let by = match widget.kind {
        WidgetKind::Table => widget.group_by,
        WidgetKind::DaySummary => Some(GroupBy::Project),
        WidgetKind::Total
        | WidgetKind::BarsPerDay
        | WidgetKind::TimeSpent
        | WidgetKind::TaskList => None,
    };
    let mut spec = Spec {
        source: widget.source.or(payload.source).unwrap_or_default(),
        kind: Some(kind_of(widget.sessions.unwrap_or(payload.sessions))),
        filter: widget.filter.clone().unwrap_or_default(),
        hidden_projects: payload.hidden_projects.clone(),
        project_names: payload.project_names.clone(),
        ..Spec::default()
    };
    group(&mut spec, by);
    // The Time tracker's blocks are counted by task, and the page adds the tasks up by project,
    // activity or ticket, so that the rows of each way add up to the one total.
    if matches!(widget.kind, WidgetKind::TaskList | WidgetKind::TimeSpent)
        && spec.source == Source::AiSessions
    {
        spec.grouping = Some(Grouping::Line);
    }
    spec
}

/// One task of the Time tracker over some days: what it is and its time.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackerLine {
    pub name: String,
    pub product: String,
    pub activity: String,
    pub ticket: String,
    pub project: String,
    pub minutes: f64,
    pub sessions: usize,
    /// True when the model could not tell which activity the work is.
    pub unclear: bool,
    /// The link of the ticket in its tracker, or empty.
    pub ticket_url: String,
}

/// One session behind the Time tracker of some days, as the phone lists it: the tool, the first
/// characters of its id, its project as the page names it, and its ticket.
pub struct TrackerSession {
    pub tool: String,
    pub id: String,
    pub project: String,
    pub ticket: String,
}

/// A session's time in one group of the Time tracker: the index of the session, the first and last
/// minute it counted in the group (since the epoch), and its share of the group in whole minutes.
pub type TrackerSpan = (usize, i64, i64, u64);

/// The groups of one kind of the Time tracker, each with the sessions in it.
pub type TrackerGroups = Vec<(String, Vec<TrackerSpan>)>;

/// The sessions behind the Time tracker over `days`, and for each project, activity, ticket and
/// task (by the parts a [`TrackerLine`] has) the sessions in it: what the page lists when a row is
/// opened. The groups of a kind are the rows of the tracker, under the same names.
///
/// # Errors
/// Fails when the days are not usable.
pub fn tracker_sessions(
    sessions: &[SessionMinutes],
    days: &[Day],
    hidden_projects: &[String],
    project_names: &BTreeMap<String, String>,
) -> Result<(Vec<TrackerSession>, BTreeMap<&'static str, TrackerGroups>), DaysError> {
    let spec = Spec {
        kind: Some(Kind::Person),
        hidden_projects: hidden_projects.to_vec(),
        project_names: project_names.clone(),
        ..Spec::default()
    };
    let selection = select(sessions, days, &spec);
    let mut index: BTreeMap<usize, usize> = BTreeMap::new();
    let mut listed: Vec<TrackerSession> = Vec::new();
    let mut groups = BTreeMap::new();
    for (label, grouping) in [
        ("project", Grouping::Project),
        ("activity", Grouping::Activity),
        ("ticket", Grouping::Ticket),
        ("task", Grouping::Line),
    ] {
        let (_, spans) = rules::calculate_spans(
            &selection.kept,
            days,
            Kind::Person,
            grouping,
            &selection.shown,
        )?;
        let mut rows = Vec::new();
        for (group, list) in spans {
            let rows_of: Vec<TrackerSpan> = list
                .iter()
                .map(|span| {
                    let at = *index.entry(span.session).or_insert_with(|| {
                        let session = &selection.kept[span.session];
                        listed.push(TrackerSession {
                            tool: session.tool.clone(),
                            id: session.session.chars().take(8).collect(),
                            project: selection
                                .shown
                                .get(&session.project)
                                .unwrap_or(&session.project)
                                .clone(),
                            ticket: if session.ticket.is_empty() {
                                NO_TICKET.to_owned()
                            } else {
                                session.ticket.clone()
                            },
                        });
                        listed.len() - 1
                    });
                    let minutes = (span.parts + PARTS_PER_MINUTE / 2) / PARTS_PER_MINUTE;
                    (at, span.first, span.last, minutes)
                })
                .collect();
            // A task is named by its name, product, activity, ticket and project, as its line.
            let name = if grouping == Grouping::Line {
                line_parts(&group).map_or(
                    group.clone(),
                    |[name, product, activity, ticket, project, ..]| {
                        [name, product, activity, ticket, project].join("\u{1f}")
                    },
                )
            } else {
                group
            };
            rows.push((name, rows_of));
        }
        groups.insert(label, rows);
    }
    Ok((listed, groups))
}

/// The Time tracker over `days`: the tasks of the person's own sessions, each with its time, and the
/// total and the minutes of each day. The hidden projects and the names are the page's, so the numbers
/// are those of the computer; the lines add up to the total.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn tracker(
    sessions: &[SessionMinutes],
    days: &[Day],
    hidden_projects: &[String],
    project_names: &BTreeMap<String, String>,
) -> Result<(Answer, Vec<TrackerLine>), DaysError> {
    let spec = Spec {
        kind: Some(Kind::Person),
        grouping: Some(Grouping::Line),
        hidden_projects: hidden_projects.to_vec(),
        project_names: project_names.clone(),
        ..Spec::default()
    };
    let answer = numbers(sessions, days, &spec)?;
    let lines = answer
        .groups
        .iter()
        .filter_map(|group| {
            let [
                name,
                product,
                activity,
                ticket,
                project,
                _,
                _,
                unclear,
                ticket_url,
            ] = line_parts(&group.key)?;
            Some(TrackerLine {
                name: name.to_owned(),
                product: product.to_owned(),
                activity: activity.to_owned(),
                ticket: ticket.to_owned(),
                project: project.to_owned(),
                minutes: group.minutes,
                sessions: group.sessions,
                unclear: unclear == "1",
                ticket_url: ticket_url.to_owned(),
            })
        })
        .collect();
    Ok((answer, lines))
}

/// The days of a request's `days` member, read: each a label and its start and end in UTC.
pub(crate) fn days_of(days: &Value) -> Result<Vec<Day>, String> {
    let raw: Vec<RawDay> = serde_json::from_value(days.clone()).map_err(|_| "days unreadable")?;
    read_days(raw)
}

/// The counting the page applies to a period asked for without a widget: the hidden projects and
/// the names are the page's, whatever is counted.
pub(crate) fn spec_without_widget(
    payload: &Payload,
    source: Source,
    sessions: Sessions,
    grouping: Option<GroupBy>,
    filter: Filter,
) -> Spec {
    let mut spec = Spec {
        source,
        kind: Some(kind_of(sessions)),
        filter,
        hidden_projects: payload.hidden_projects.clone(),
        project_names: payload.project_names.clone(),
        ..Spec::default()
    };
    group(&mut spec, grouping);
    spec
}

fn widget_spec(payload: &Payload, id: &str) -> Result<(Spec, WidgetKind), String> {
    let Some(widget) = payload.widgets.iter().find(|w| w.id == id) else {
        let shown = if id.chars().count() <= MAX_ECHO {
            format!("there is no widget {id:?} in the dashboard")
        } else {
            "there is no such widget in the dashboard".to_owned()
        };
        return Err(shown);
    };
    Ok((spec_of(widget, payload), widget.kind))
}

pub(crate) fn read_request(argument: &str, document: Option<&Value>) -> Result<Request, String> {
    let raw: RawRequest = serde_json::from_str(argument)
        .map_err(|_| "the request is not a JSON object the command knows".to_owned())?;
    let days = read_days(raw.days)?;
    let payload = payload_of(document)?;
    if let Some(id) = raw.widget {
        if raw.source.is_some()
            || raw.sessions.is_some()
            || raw.filter.is_some()
            || raw.group_by.is_some()
        {
            return Err("a request names a widget or the counting, not both".to_owned());
        }
        let (spec, kind) = widget_spec(&payload, &id)?;
        return Ok(Request {
            spec,
            days,
            widget: Some((id, kind)),
        });
    }
    let source = raw.source.unwrap_or_default();
    let filter = raw.filter.unwrap_or_default();
    check_counting(source, raw.group_by, &filter, raw.sessions.is_some())?;
    let spec = spec_without_widget(
        &payload,
        source,
        raw.sessions.unwrap_or(Sessions::Own),
        raw.group_by,
        filter,
    );
    Ok(Request {
        spec,
        days,
        widget: None,
    })
}

/// Answers `dashboard-numbers` from the activity store and the dashboard document.
#[derive(Clone)]
pub struct Numbers {
    feed: Feed,
    dashboard: Dashboard,
    runtime: Handle,
}

impl Numbers {
    /// `runtime` runs the read of the store; the command is answered on a thread of its own.
    #[must_use]
    pub fn new(feed: Feed, dashboard: Dashboard, runtime: Handle) -> Self {
        Self {
            feed,
            dashboard,
            runtime,
        }
    }

    /// The JSON line to send for a request.
    #[must_use]
    pub fn answer(&self, argument: &str) -> String {
        let document = self.dashboard.to_json()["document"].clone();
        respond(
            argument,
            (!document.is_null()).then_some(&document),
            |source| self.read_data(source),
        )
    }

    /// What a request of `source` counts, read from the activity store.
    ///
    /// # Errors
    /// With a plain reason when the store is not ready or cannot be read.
    pub fn read_data(&self, source: Source) -> Result<Data, &'static str> {
        read_data(&self.feed, &self.runtime, source)
    }

    /// What the Time tracker counts with: the sessions of the person's own AI tools, and the
    /// projects the page hides and the names it shows for them, as the page and the phone count.
    /// Blocks on the runtime, so not from a task of it.
    ///
    /// # Errors
    /// With a plain reason when the store cannot be read or the page's settings are unreadable.
    pub fn tracker_input(&self) -> Result<TrackerInput, &'static str> {
        let document = self.dashboard.to_json()["document"].clone();
        let (hidden_projects, project_names) = if document.is_null() {
            Default::default()
        } else {
            let payload =
                payload_of(Some(&document)).map_err(|_| "the page settings are unreadable")?;
            (payload.hidden_projects, payload.project_names)
        };
        Ok(TrackerInput {
            sessions: self.read_data(Source::AiSessions)?.sessions,
            hidden_projects,
            project_names,
        })
    }
}

/// What [`tracker`] counts: the sessions, and the page's hidden projects and names.
pub struct TrackerInput {
    pub sessions: Vec<SessionMinutes>,
    pub hidden_projects: Vec<String>,
    pub project_names: BTreeMap<String, String>,
}

/// What a request of `source` counts, read from the store of `feed` on `runtime`: the sessions
/// (the time on screen needs them to name its projects) and, for the time on screen only, its
/// blocks, so a request of AI sessions never reads the screen. The one reader of the page's
/// numbers and of its details.
///
/// # Errors
/// With a plain reason when the store is not ready or cannot be read.
pub(crate) fn read_data(
    feed: &Feed,
    runtime: &Handle,
    source: Source,
) -> Result<Data, &'static str> {
    let store = feed.readable_store()?;
    runtime
        .block_on(async {
            Ok(Data {
                // The read of the store is shared by the asks that come together; each takes its copy.
                sessions: crate::activity::urgent::split(
                    store.session_minutes().await?.to_vec(),
                    &feed.urgent_requests(),
                ),
                blocks: match source {
                    Source::AiSessions => Arc::default(),
                    Source::OnScreen => store.screen_blocks().await?,
                },
            })
        })
        .map_err(|e: crate::database::Error| {
            // The reason stays in the agent's log, as the activity store's own failures do.
            eprintln!("dashboard numbers: {e}");
            "the activity time could not be read"
        })
}

/// The JSON line for a request `argument`, given the dashboard `document` (none when there is
/// no good one) and a way to read the data of the source the request counts, which runs only for
/// a request that is fine. The data is the sessions, or [`Data`] when the time on screen is wanted
/// too. [`Numbers::answer`] is this with the live store.
#[must_use]
pub fn respond<D: Into<Data>>(
    argument: &str,
    document: Option<&Value>,
    load: impl FnOnce(Source) -> Result<D, &'static str>,
) -> String {
    let request = match read_request(argument, document) {
        Ok(request) => request,
        Err(message) => return crate::ipc::error_response(&message),
    };
    // The days are checked before the store is read: a bad set costs nothing.
    if let Err(e) = check_days(&request.days) {
        return crate::ipc::error_response(&e.to_string());
    }
    let data = match load(request.spec.source) {
        Ok(data) => data.into(),
        Err(message) => return crate::ipc::error_response(message),
    };
    match count(&data, &request.days, &request.spec) {
        Ok(answer) => {
            let mut reply = answer.to_json();
            if request.spec.source == Source::OnScreen {
                reply["source"] = json!(Source::OnScreen);
            }
            if let Some((id, kind)) = request.widget {
                reply["widget"] = json!({ "id": id, "kind": kind });
            }
            reply.to_string()
        }
        Err(e) => crate::ipc::error_response(&e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(project: &str, minutes: &[i64]) -> SessionMinutes {
        SessionMinutes {
            tasks: Vec::new(),
            tool: "claude".to_owned(),
            session: project.to_owned(),
            project: project.to_owned(),
            ticket: String::new(),
            ticket_url: String::new(),
            unattended: false,
            area: String::new(),
            collection: String::new(),
            minutes: minutes.to_vec(),
        }
    }

    fn day(label: &str, start: i64, end: i64) -> Day {
        Day {
            label: label.to_owned(),
            start,
            end,
        }
    }

    #[test]
    fn a_row_is_read_from_a_whole_key_and_from_no_other() {
        let sep = LINE_SEPARATOR;
        let whole = format!(
            "Rivals{sep}No product{sep}Market analysis{sep}No ticket{sep}Learn{sep}{sep}{sep}1{sep}https://t.example/issue/X-1"
        );
        let row = TaskRow::of(&whole).unwrap();
        assert_eq!(
            (
                row.name.as_str(),
                row.product.as_str(),
                row.ticket.as_str(),
                row.unclear
            ),
            ("Rivals", "", "", true)
        );
        assert_eq!(row.ticket_url, "https://t.example/issue/X-1");
        assert!(TaskRow::of(&format!("a{sep}b{sep}c")).is_none());
        assert!(TaskRow::of(&format!("{whole}{sep}extra")).is_none());
    }

    #[test]
    fn a_task_carries_the_link_of_its_ticket_and_one_without_has_none() {
        let linked = SessionMinutes {
            ticket: "PLAT-12".to_owned(),
            ticket_url: "https://track.example/issue/PLAT-12".to_owned(),
            ..session("/w/shop", &[500, 501])
        };
        let plain = SessionMinutes {
            ticket: "BLOG-3".to_owned(),
            ..session("/w/blog", &[502, 503])
        };
        let days = [day("d", 500, 600)];
        let (answer, _) = tracker(&[linked, plain], &days, &[], &BTreeMap::new()).unwrap();
        let task = |ticket: &str| {
            answer
                .groups
                .iter()
                .filter_map(|g| g.task.as_ref())
                .find(|t| t.ticket == ticket)
                .unwrap()
        };
        assert_eq!(
            task("PLAT-12").ticket_url,
            "https://track.example/issue/PLAT-12"
        );
        assert_eq!(task("BLOG-3").ticket_url, "");
        let json = answer.to_json();
        assert!(
            json["groups"]
                .as_array()
                .unwrap()
                .iter()
                .any(|g| { g["task"]["ticket_url"] == "https://track.example/issue/PLAT-12" })
        );
    }

    /// The task, the ticket and the minutes of each line of a session with these labels, by ticket.
    fn lines_of(tasks: &Value, minutes: &[i64]) -> Vec<(String, String, f64)> {
        let labels = crate::activity::tasks::parse(&json!({ "tasks": tasks }));
        let mut one = SessionMinutes {
            tasks: labels[&("t".to_owned(), "s".to_owned())].clone(),
            ..session("/w/shop", minutes)
        };
        crate::activity::tidy::tidy(&mut one);
        let (answer, lines) =
            tracker(&[one], &[day("d", 0, 100_000)], &[], &BTreeMap::new()).unwrap();
        assert!((lines.iter().map(|l| l.minutes).sum::<f64>() - answer.total_minutes).abs() < 1e-3);
        let mut rows: Vec<_> = lines
            .into_iter()
            .map(|l| (l.name, l.ticket, (l.minutes * 100.0).round() / 100.0))
            .collect();
        rows.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        rows
    }

    fn row(name: &str, ticket: &str, minutes: f64) -> (String, String, f64) {
        (name.to_owned(), ticket.to_owned(), minutes)
    }

    #[test]
    fn a_task_of_several_tickets_has_a_line_for_each_and_no_more_time_than_another_task() {
        let rows = lines_of(
            &json!([
                { "tool": "t", "session": "s", "name": "File bugs", "activity": "Development",
                  "ticket": ["WEB-1", "WEB-2", "not an id", "WEB-2", "#3"] },
                { "tool": "t", "session": "s", "name": "Write notes", "activity": "Development" }
            ]),
            &(0..60).collect::<Vec<_>>(),
        );
        assert_eq!(
            rows,
            [
                row("File bugs", "#3", 10.0),
                row("File bugs", "WEB-1", 10.0),
                row("File bugs", "WEB-2", 10.0),
                row("Write notes", "No ticket", 30.0),
            ]
        );
    }

    #[test]
    fn a_task_that_goes_on_keeps_the_tickets_of_each_part_of_the_session() {
        let part = |ticket: Value, from: i64, to: i64| {
            json!({ "tool": "t", "session": "s", "name": "File bugs", "activity": "Development",
                    "ticket": ticket, "from": from, "to": to })
        };
        let rows = lines_of(
            &json!([
                part(json!(["WEB-1", "WEB-2"]), 0, 60),
                part(json!("WEB-3"), 60, 80),
                part(json!(""), 80, 100)
            ]),
            &(0..100).collect::<Vec<_>>(),
        );
        // The part that names none is of the tickets most of the task's time is for.
        assert_eq!(
            rows,
            [
                row("File bugs", "WEB-1", 40.0),
                row("File bugs", "WEB-2", 40.0),
                row("File bugs", "WEB-3", 20.0),
            ]
        );
    }

    #[test]
    fn a_minute_is_whole_only_in_utc() {
        assert_eq!(whole_minute("1970-01-01T00:01:00Z"), Some(1));
        assert_eq!(whole_minute("1970-01-01T00:01Z"), Some(1));
        assert_eq!(whole_minute("1970-01-01T00:01:30Z"), None);
        assert_eq!(whole_minute("1970-01-01T00:01:00+02:00"), None);
        assert_eq!(whole_minute("1970-01-01T00:01:00"), None);
    }

    #[test]
    fn the_minutes_far_from_the_days_change_nothing() {
        let sessions = vec![session("/w/a", &[1, 2, 500, 501, 502, 1000, 1001])];
        let days = [day("d", 500, 600)];
        let spec = Spec {
            grouping: Some(Grouping::Project),
            ..Spec::default()
        };
        let clipped = numbers(&sessions, &days, &spec).unwrap();
        let names = assign::project_labels(["/w/a"]);
        let whole =
            calculate_named(&sessions, &days, Kind::Person, Grouping::Project, &names).unwrap();
        assert!((clipped.total_minutes - minutes(whole.total_parts)).abs() < f64::EPSILON);
        assert_eq!(clipped.groups.len(), whole.groups.len());
    }

    #[test]
    fn a_block_that_starts_before_the_days_counts_from_their_start() {
        // Active at 98 and 103: the pause of 4 minutes joins them, and minute 100 and 101 are
        // inside the day that starts at 100.
        let sessions = vec![session("/w/a", &[98, 103])];
        let answer = numbers(&sessions, &[day("d", 100, 200)], &Spec::default()).unwrap();
        assert!((answer.total_minutes - 4.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_widget_that_is_not_in_the_document_is_refused_in_plain_words() {
        let document = crate::dashboard::default_activity();
        let reply = read_request(
            r#"{"widget":"nope","days":[{"label":"d","start":"2026-11-11T00:00:00Z","end":"2026-11-12T00:00:00Z"}]}"#,
            Some(&document),
        )
        .err()
        .unwrap();
        assert_eq!(reply, "there is no widget \"nope\" in the dashboard");
    }
}
