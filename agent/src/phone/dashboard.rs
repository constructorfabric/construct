//! The dashboard and the Time tracker as the phone sync reads them: the plan of the days and weeks that have activity,
//! the token that stands for it, and the pages of what is counted for them. The format of the items is in
//! [`super::sync`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::sync::{
    BUDGET, Calendar, Data, FORMAT, ITEM_MAX, Reason, answer, changed, digest, failure, limited,
    token,
};
use crate::activity::rules::{REACH, SessionMinutes};
use crate::activity::screen_time;
use crate::dashboard::Source;
use crate::dashboard_numbers::{self, Data as Activity};

/// How long one page counts numbers before it answers what it has.
pub const PAGE_TIME: Duration = Duration::from_secs(5);
/// The most answers kept; past it the oldest are dropped by clearing the cache.
const CACHE_LIMIT: usize = 50_000;

/// The most `tracker-tasks` items of one period.
pub const TASK_PARTS: usize = 32;

/// The steps of an entry in the pages of `sync-dashboard`: its item, the sessions behind it, and
/// the parts of its whole tasks.
const ENTRY_STEPS: usize = 2 + TASK_PARTS;

/// The widget kinds the phone's app draws. The Time tracker's blocks (`time_spent` and `task_list`)
/// are left out of the document it is given: it drops a kind it does not know, and the agent need
/// not count numbers for them. The phone has the Time tracker's tasks in items of their own.
const PHONE_KINDS: [&str; 4] = ["total", "bars_per_day", "table", "day_summary"];

fn for_the_phone(mut document: Value) -> Value {
    if let Some(widgets) = document
        .pointer_mut("/payload/widgets")
        .and_then(Value::as_array_mut)
    {
        widgets.retain(|w| {
            w.get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| PHONE_KINDS.contains(&kind))
        });
    }
    document
}

/// One entry of the dashboard: a widget over a day or a week.
struct Entry {
    /// The id of the widget; empty for an entry of the Time tracker.
    widget: String,
    /// Whether the entry is the Time tracker's tasks over the days, and not a widget's numbers.
    tracker: bool,
    week: bool,
    start: NaiveDate,
    days: Vec<Value>,
    stamp: String,
}

struct Dash {
    document: Option<Value>,
    /// The projects the page hides and the names it shows, which the Time tracker counts with.
    hidden: Vec<String>,
    names: BTreeMap<String, String>,
    zone: String,
    entries: Vec<Entry>,
    data: Vec<(Source, Activity)>,
    token: String,
}

/// The days of one source that have activity, each with a stamp of what is in and beside it.
struct Buckets {
    stamps: BTreeMap<NaiveDate, String>,
    names: String,
}

fn session_meta(s: &SessionMinutes) -> [u8; 32] {
    let unattended = [u8::from(s.unattended)];
    // Every task of the session counts: a change of one changes the stamp.
    let unclear: Vec<[u8; 1]> = s.tasks.iter().map(|t| [u8::from(t.unclear)]).collect();
    let mut parts: Vec<&[u8]> = Vec::new();
    for (task, flag) in s.tasks.iter().zip(&unclear) {
        parts.extend([
            task.name.as_bytes(),
            task.product.as_bytes(),
            task.activity.as_bytes(),
            task.epic.as_bytes(),
            task.story.as_bytes(),
            flag.as_slice(),
        ]);
    }
    parts.extend([
        s.tool.as_bytes(),
        s.session.as_bytes(),
        s.project.as_bytes(),
        s.ticket.as_bytes(),
        s.area.as_bytes(),
        s.collection.as_bytes(),
        &unattended,
    ]);
    let hash = digest(&parts);
    let mut out = [0; 32];
    out.copy_from_slice(&hex::decode(hash).unwrap_or_default());
    out
}

struct Hashers {
    own: BTreeSet<NaiveDate>,
    by_date: HashMap<NaiveDate, (Sha256, Option<usize>)>,
    bounds: HashMap<NaiveDate, Option<(i64, i64)>>,
}

impl Hashers {
    fn bounds(&mut self, calendar: &dyn Calendar, date: NaiveDate) -> Option<(i64, i64)> {
        *self.bounds.entry(date).or_insert_with(|| {
            Some((
                calendar.start_of(date)?,
                calendar.start_of(date.succ_opt()?)?,
            ))
        })
    }

    fn feed(&mut self, date: NaiveDate, owner: usize, meta: &[u8], bytes: &[u8]) {
        let (hash, last) = self
            .by_date
            .entry(date)
            .or_insert_with(|| (Sha256::new(), None));
        if *last != Some(owner) {
            hash.update(meta);
            *last = Some(owner);
        }
        hash.update(bytes);
    }

    /// An event at `minute`: it belongs to its own date, and to a neighbour it is close to.
    fn event(
        &mut self,
        calendar: &dyn Calendar,
        minute: i64,
        owner: usize,
        meta: &[u8],
        bytes: &[u8],
    ) {
        let Some(date) = calendar.date_of(minute) else {
            return;
        };
        self.own.insert(date);
        self.feed(date, owner, meta, bytes);
        let Some((start, end)) = self.bounds(calendar, date) else {
            return;
        };
        if minute < start + REACH
            && let Some(before) = date.pred_opt()
        {
            self.feed(before, owner, meta, bytes);
        }
        if minute >= end - REACH
            && let Some(after) = date.succ_opt()
        {
            self.feed(after, owner, meta, bytes);
        }
    }
}

fn buckets(data: &Activity, source: Source, calendar: &dyn Calendar) -> Buckets {
    let mut hashers = Hashers {
        own: BTreeSet::new(),
        by_date: HashMap::new(),
        bounds: HashMap::new(),
    };
    // Projects are named over all the sessions, so the set of them is part of every day.
    let mut names = BTreeSet::new();
    for s in &data.sessions {
        names.insert((s.project.as_str(), s.area.as_str(), s.collection.as_str()));
    }
    let names = digest(
        &names
            .iter()
            .flat_map(|(a, b, c)| [a.as_bytes(), b.as_bytes(), c.as_bytes()])
            .collect::<Vec<_>>(),
    );
    match source {
        Source::AiSessions => {
            for (owner, s) in data.sessions.iter().enumerate() {
                let meta = session_meta(s);
                for minute in &s.minutes {
                    hashers.event(calendar, *minute, owner, &meta, &minute.to_le_bytes());
                }
            }
        }
        Source::OnScreen => {
            for (owner, block) in data.blocks.iter().enumerate() {
                let Some(start) = screen_time::epoch(&block.start) else {
                    continue;
                };
                let bytes = digest(&[
                    block.start.as_bytes(),
                    &block.seconds.to_le_bytes(),
                    block.app.as_bytes(),
                    block.site.as_bytes(),
                    block.project.as_bytes(),
                    block.ticket.as_bytes(),
                ]);
                let first = start.div_euclid(60);
                let seconds = i64::try_from(block.seconds).unwrap_or(0);
                let last = (start + seconds).div_euclid(60);
                hashers.event(calendar, first, owner, &[], bytes.as_bytes());
                if last != first {
                    hashers.event(calendar, last, owner, &[], bytes.as_bytes());
                }
            }
        }
    }
    let stamps = hashers
        .own
        .iter()
        .filter_map(|date| {
            let (hash, _) = hashers.by_date.remove(date)?;
            Some((*date, hex::encode(hash.finalize())))
        })
        .collect();
    Buckets { stamps, names }
}

fn utc_minute(minute: i64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(minute.checked_mul(60)?, 0)?;
    Some(at.format("%Y-%m-%dT%H:%M:00Z").to_string())
}

fn day_input(calendar: &dyn Calendar, date: NaiveDate) -> Option<Value> {
    let start = calendar.start_of(date)?;
    let end = calendar.start_of(date.succ_opt()?)?;
    Some(json!({
        "label": date.format("%Y-%m-%d").to_string(),
        "start": utc_minute(start)?,
        "end": utc_minute(end)?,
    }))
}

fn monday_of(date: NaiveDate) -> NaiveDate {
    date - chrono::Duration::days(i64::from(date.weekday().num_days_from_monday()))
}

/// What an entry of the dashboard has: the numbers of a widget, or a period of the Time tracker with what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Numbers,
    Periods,
    Sessions,
    Tasks,
}

impl Part {
    /// What the step `sub` of an entry is; a widget has only its numbers.
    fn of(entry: &Entry, sub: usize) -> Option<Self> {
        match (entry.tracker, sub) {
            (false, 0) => Some(Self::Numbers),
            (false, _) => None,
            (true, 0) => Some(Self::Periods),
            (true, 1) => Some(Self::Sessions),
            (true, _) => Some(Self::Tasks),
        }
    }
}

/// A page of what was counted, at the state of `token`: what was `made`, `None` when another state was asked for.
pub(super) struct Counted<T> {
    pub(super) token: String,
    pub(super) made: Option<Vec<T>>,
    pub(super) next: Option<usize>,
}

const UNAVAILABLE: Reason = "dashboard unavailable";

/// The dashboard over one [`Data`].
pub(super) struct Dashboard {
    data: Arc<dyn Data>,
    calendar: Arc<dyn Calendar>,
    cache: Mutex<HashMap<String, (String, Value)>>,
    counted: AtomicUsize,
    page_time: OnceLock<Duration>,
}

impl Dashboard {
    pub(super) fn new(data: Arc<dyn Data>, calendar: Arc<dyn Calendar>) -> Self {
        Self {
            data,
            calendar,
            cache: Mutex::new(HashMap::new()),
            counted: AtomicUsize::new(0),
            page_time: OnceLock::new(),
        }
    }

    /// Counts for `time` in one page instead of [`PAGE_TIME`]. Only the first call counts.
    pub(super) fn count_for(&self, time: Duration) {
        let _ = self.page_time.set(time);
    }

    /// How many answers of the numbers were counted, not taken from what was kept.
    pub(super) fn counted(&self) -> usize {
        self.counted.load(Ordering::Relaxed)
    }

    /// The token of the dashboard; nothing is counted for it.
    pub(super) fn token(&self) -> Result<String, Reason> {
        Ok(self.plan()?.token)
    }

    /// The entries of the dashboard, with the stamps of their activity and nothing counted.
    fn plan(&self) -> Result<Dash, Reason> {
        let calendar = self.calendar.as_ref();
        let zone = calendar.name();
        let document = self.data.document()?.map(for_the_phone);
        let payload = match &document {
            Some(document) => Some(
                dashboard_numbers::payload_of(Some(document))
                    .map_err(|_| "dashboard settings unreadable")?,
            ),
            None => None,
        };
        let (hidden, names) = payload.as_ref().map_or_else(Default::default, |p| {
            (p.hidden_projects.clone(), p.project_names.clone())
        });
        let salt = digest(&[
            document
                .as_ref()
                .map_or(String::new(), Value::to_string)
                .as_bytes(),
            zone.as_bytes(),
        ]);
        let widgets: Vec<(String, Source)> = payload.as_ref().map_or_else(Vec::new, |p| {
            p.widgets
                .iter()
                .map(|w| (w.id.clone(), dashboard_numbers::spec_of(w, p).source))
                .collect()
        });
        let mut data: Vec<(Source, Activity)> = Vec::new();
        let mut spread: Vec<(Source, Buckets)> = Vec::new();
        // The Time tracker counts the AI sessions, whatever the widgets count.
        for source in widgets
            .iter()
            .map(|(_, source)| *source)
            .chain([Source::AiSessions])
        {
            if data.iter().all(|(s, _)| *s != source) {
                let read = self.data.activity(source)?;
                spread.push((source, buckets(&read, source, calendar)));
                data.push((source, read));
            }
        }
        let mut entries = Vec::new();
        for (widget, source) in &widgets {
            if let Some((_, found)) = spread.iter().find(|(s, _)| s == source) {
                entries.extend(self.period_entries(widget, false, found, &salt));
            }
        }
        if let Some((_, found)) = spread.iter().find(|(s, _)| *s == Source::AiSessions) {
            let tracker_salt = digest(&[
                json!(hidden).to_string().as_bytes(),
                json!(names).to_string().as_bytes(),
                zone.as_bytes(),
                b"tracker",
            ]);
            entries.extend(self.period_entries("", true, found, &tracker_salt));
        }
        // The newest first; a week stands before its own first day.
        entries.sort_by(|a, b| (b.start, b.week, &a.widget).cmp(&(a.start, a.week, &b.widget)));
        let stamps: Vec<String> = entries
            .iter()
            .map(|e| format!("{}|{}|{}|{}", e.widget, e.tracker, e.week, e.stamp))
            .collect();
        let token = token(
            "dashboard",
            &digest(&stamps.iter().map(String::as_bytes).collect::<Vec<_>>()),
        );
        Ok(Dash {
            document,
            hidden,
            names,
            zone,
            entries,
            data,
            token,
        })
    }

    /// The entries of a widget, or of the Time tracker, for each day and week with activity.
    fn period_entries(
        &self,
        widget: &str,
        tracker: bool,
        found: &Buckets,
        salt: &str,
    ) -> Vec<Entry> {
        let calendar = self.calendar.as_ref();
        let mut entries = Vec::new();
        let mut mondays = BTreeSet::new();
        for (date, stamp) in &found.stamps {
            mondays.insert(monday_of(*date));
            let Some(input) = day_input(calendar, *date) else {
                continue;
            };
            entries.push(Entry {
                widget: widget.to_owned(),
                tracker,
                week: false,
                start: *date,
                days: vec![input],
                stamp: digest(&[
                    salt.as_bytes(),
                    widget.as_bytes(),
                    found.names.as_bytes(),
                    stamp.as_bytes(),
                ]),
            });
        }
        for monday in mondays {
            let dates: Vec<NaiveDate> =
                (0..7).map(|d| monday + chrono::Duration::days(d)).collect();
            let days: Option<Vec<Value>> = dates.iter().map(|d| day_input(calendar, *d)).collect();
            let Some(days) = days else { continue };
            let mut parts = vec![salt.as_bytes(), widget.as_bytes(), found.names.as_bytes()];
            for date in &dates {
                parts.push(found.stamps.get(date).map_or("", String::as_str).as_bytes());
            }
            entries.push(Entry {
                widget: widget.to_owned(),
                tracker,
                week: true,
                start: monday,
                days,
                stamp: digest(&parts),
            });
        }
        entries
    }

    fn tracker_answer(dash: &Dash, entry: &Entry) -> Value {
        let Some((_, data)) = dash.data.iter().find(|(s, _)| *s == Source::AiSessions) else {
            return failure("tracker unavailable");
        };
        let counted = dashboard_numbers::days_of(&Value::Array(entry.days.clone()))
            .ok()
            .and_then(|days| {
                dashboard_numbers::tracker(&data.sessions, &days, &dash.hidden, &dash.names).ok()
            });
        let Some((answer, lines)) = counted else {
            return failure("tracker unavailable");
        };
        // The time of each activity over all the tasks, so it stays whole when the item folds tasks.
        let mut by_activity: Vec<(&str, f64, usize, usize)> = Vec::new();
        for line in &lines {
            match by_activity
                .iter_mut()
                .find(|(name, ..)| *name == line.activity)
            {
                Some(entry) => {
                    entry.1 += line.minutes;
                    entry.2 += line.sessions;
                    entry.3 += 1;
                }
                None => by_activity.push((&line.activity, line.minutes, line.sessions, 1)),
            }
        }
        json!({
            "total_minutes": answer.total_minutes,
            "session_count": answer.sessions,
            "days": answer.days.iter().map(|(label, minutes)| json!({
                "label": label,
                "minutes": minutes,
            })).collect::<Vec<_>>(),
            "tasks": lines.iter().map(|line| {
                let mut task = json!({
                    "name": line.name,
                    "product": line.product,
                    "activity": line.activity,
                    "ticket": line.ticket,
                    "project": line.project,
                    "minutes": line.minutes,
                    "session_count": line.sessions,
                    "unclear": line.unclear,
                });
                // Only a ticket with a link carries it, to keep the item short.
                if !line.ticket_url.is_empty() {
                    task["ticket_url"] = json!(line.ticket_url);
                }
                task
            }).collect::<Vec<_>>(),
            // The common list, for the phone to group the tasks by activity as the computer's page does.
            "activities": crate::activity::common::to_json(),
            "by_activity": by_activity.iter().map(|(name, minutes, sessions, tasks)| json!({
                "activity": name,
                "minutes": minutes,
                "session_count": sessions,
                "task_count": tasks,
            })).collect::<Vec<_>>(),
        })
    }

    /// The sessions behind a period of the Time tracker, by project, activity, ticket and task, for
    /// the phone to list when a row is opened. The minutes are counted from `base`, the first
    /// minute of the period. An item over [`ITEM_MAX`] leaves out the tasks with the least time
    /// first, then the activities, and carries `"cut": true`; one whose sessions alone are over
    /// [`ITEM_MAX`] holds none of them.
    fn sessions_item(dash: &Dash, entry: &Entry) -> Value {
        let head = json!({
            "kind": "tracker-sessions",
            "period": if entry.week { "week" } else { "day" },
            "start": entry.start.format("%Y-%m-%d").to_string(),
        });
        let Some((_, data)) = dash.data.iter().find(|(s, _)| *s == Source::AiSessions) else {
            return head;
        };
        let Some(days) = dashboard_numbers::days_of(&Value::Array(entry.days.clone())).ok() else {
            return head;
        };
        let base = days.iter().map(|d| d.start).min().unwrap_or(0);
        let Ok((sessions, groups)) =
            dashboard_numbers::tracker_sessions(&data.sessions, &days, &dash.hidden, &dash.names)
        else {
            return head;
        };
        let mut groups: Vec<(&str, dashboard_numbers::TrackerGroups)> =
            groups.into_iter().collect();
        for (_, rows) in &mut groups {
            rows.sort_by_key(|(name, spans)| {
                (
                    std::cmp::Reverse(spans.iter().map(|s| s.3).sum::<u64>()),
                    name.clone(),
                )
            });
        }
        let build = |groups: &[(&str, dashboard_numbers::TrackerGroups)], cut: bool| {
            let mut item = head.clone();
            item["base"] = json!(base);
            item["sessions"] = json!(
                sessions
                    .iter()
                    .map(|s| json!([s.tool, s.id, s.project, s.ticket]))
                    .collect::<Vec<_>>()
            );
            item["groups"] = Value::Object(
                groups
                    .iter()
                    .map(|(kind, rows)| {
                        let rows: Vec<Value> = rows
                            .iter()
                            .map(|(name, spans)| {
                                let spans: Vec<Value> = spans
                                    .iter()
                                    .map(|(i, first, last, minutes)| {
                                        json!([i, first - base, last - base, minutes])
                                    })
                                    .collect();
                                json!([name, spans])
                            })
                            .collect();
                        ((*kind).to_owned(), Value::Array(rows))
                    })
                    .collect(),
            );
            if cut {
                item["cut"] = json!(true);
            }
            item
        };
        let without_groups: Vec<(&str, dashboard_numbers::TrackerGroups)> =
            groups.iter().map(|(kind, _)| (*kind, Vec::new())).collect();
        if build(&without_groups, true).to_string().len() > ITEM_MAX {
            // The sessions alone are more than a line, whatever groups are left out: the item keeps
            // its `base` and says it is cut, with no session and no group.
            let mut item = head.clone();
            item["base"] = json!(base);
            item["cut"] = json!(true);
            return item;
        }
        let mut item = build(&groups, false);
        // The rows go from the item itself, and its length goes down by what each took: the item
        // is not built and encoded again for each row.
        let mut length = item.to_string().len();
        for kind in ["task", "activity", "ticket", "project"] {
            while length > ITEM_MAX {
                let Some(rows) = item["groups"].get_mut(kind).and_then(Value::as_array_mut) else {
                    break;
                };
                let Some(row) = rows.pop() else {
                    break;
                };
                // In compact JSON a row that is not the only one takes one comma with it.
                length -= row.to_string().len() + usize::from(!rows.is_empty());
                if item.get("cut").is_none() {
                    item["cut"] = json!(true);
                    length = item.to_string().len();
                }
            }
        }
        item
    }

    /// The whole tasks of a period whose `tracker` item folds some of them, in `tracker-tasks`
    /// items that each fit a line, or none when the item holds them all or more than
    /// [`TASK_PARTS`] items would be needed.
    fn task_parts(&self, dash: &Dash, entry: &Entry) -> Vec<Value> {
        let answer = self.entry_answer(dash, entry);
        if Self::tracker_item(entry, &answer).to_string().len() <= ITEM_MAX {
            return Vec::new();
        }
        let Some(tasks) = answer["tasks"].as_array() else {
            return Vec::new();
        };
        let head = |part: usize, parts: usize, tasks: &[Value]| {
            json!({
                "kind": "tracker-tasks",
                "period": if entry.week { "week" } else { "day" },
                "start": entry.start.format("%Y-%m-%d").to_string(),
                "part": part,
                "parts": parts,
                "tasks": tasks,
            })
        };
        let base = head(TASK_PARTS, TASK_PARTS, &[]).to_string().len();
        let mut chunks: Vec<Vec<Value>> = vec![Vec::new()];
        let mut size = base;
        for task in tasks {
            let length = task.to_string().len() + 1;
            if size + length > ITEM_MAX && chunks.last().is_some_and(|c| !c.is_empty()) {
                chunks.push(Vec::new());
                size = base;
            }
            size += length;
            if let Some(chunk) = chunks.last_mut() {
                chunk.push(task.clone());
            }
        }
        if chunks.len() > TASK_PARTS {
            return Vec::new();
        }
        let parts = chunks.len();
        chunks
            .iter()
            .enumerate()
            .map(|(part, tasks)| head(part, parts, tasks))
            .collect()
    }

    fn tracker_item(entry: &Entry, answer: &Value) -> Value {
        json!({
            "kind": "tracker",
            "period": if entry.week { "week" } else { "day" },
            "start": entry.start.format("%Y-%m-%d").to_string(),
            "answer": answer,
        })
    }

    fn numbers_item(&self, dash: &Dash, entry: &Entry) -> Value {
        let answer = self.entry_answer(dash, entry);
        if entry.tracker {
            return Self::tracker_item(entry, &answer);
        }
        json!({
            "kind": "numbers",
            "period": if entry.week { "week" } else { "day" },
            "widget": entry.widget,
            "input": { "widget": entry.widget, "days": entry.days },
            "answer": answer,
        })
    }

    /// The answer of an entry, counted once and kept until the activity around it changes.
    fn entry_answer(&self, dash: &Dash, entry: &Entry) -> Value {
        let input = json!({ "widget": entry.widget, "days": entry.days });
        let key = format!(
            "{}{}|{}|{}",
            if entry.tracker { "tracker|" } else { "" },
            entry.widget,
            if entry.week { "week" } else { "day" },
            entry.start
        );
        let cached = {
            let cache = crate::sync::lock(&self.cache);
            cache
                .get(&key)
                .filter(|(stamp, _)| *stamp == entry.stamp)
                .map(|(_, answer)| answer.clone())
        };
        cached.unwrap_or_else(|| {
            self.counted.fetch_add(1, Ordering::Relaxed);
            if entry.tracker {
                let answer = Self::tracker_answer(dash, entry);
                self.keep(key, entry, &answer);
                return answer;
            }
            let line =
                dashboard_numbers::respond(&input.to_string(), dash.document.as_ref(), |source| {
                    dash.data
                        .iter()
                        .find(|(s, _)| *s == source)
                        .map(|(_, d)| d.clone())
                        .ok_or("the activity time could not be read")
                });
            let answer: Value =
                serde_json::from_str(&line).unwrap_or_else(|_| failure("numbers unavailable"));
            self.keep(key, entry, &answer);
            answer
        })
    }

    fn keep(&self, key: String, entry: &Entry, answer: &Value) {
        let mut cache = crate::sync::lock(&self.cache);
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, (entry.stamp.clone(), answer.clone()));
    }

    /// The dashboard document (`null` for none) and the zone, with the token.
    pub(super) fn settings(&self) -> Result<(String, Value, String), Reason> {
        let dash = self.plan().map_err(|_| UNAVAILABLE)?;
        let document = dash.document.unwrap_or(Value::Null);
        if document.to_string().len() > ITEM_MAX {
            return Err("dashboard document too large");
        }
        Ok((dash.token, document, dash.zone))
    }

    /// The answer of `sync-document`: the settings, on a page of their own, as the document is not counted in the budget of
    /// a page of items.
    pub(super) fn document(&self) -> Value {
        match self.settings() {
            Ok((token, document, zone)) => json!({
                "ok": true,
                "format": FORMAT,
                "token": token,
                "document": document,
                "zone": zone,
            }),
            Err(reason) => failure(reason),
        }
    }

    /// The answer of `sync-dashboard`: the page from the position `after`, for the state of `token`.
    pub(super) fn page(&self, after: usize, token: Option<&str>) -> Value {
        let whole = |item: Value| {
            let size = item.to_string().len();
            (item, size)
        };
        match self.read(None, after, token, &whole) {
            Ok(Counted { token, made, next }) => {
                made.map_or_else(|| changed(&token), |items| answer(&token, &items, next))
            }
            Err(reason) => failure(reason),
        }
    }

    /// A page of what is counted, from the position `after`: all of it, or one `part`. `make` says what an item becomes and
    /// how many bytes of the page it takes.
    ///
    /// The positions are the same whatever is asked for. A page ends when it is full or its time is over: it has at least
    /// one item then, unless one part is asked for, which the periods before may have nothing of.
    pub(super) fn read<T>(
        &self,
        part: Option<Part>,
        after: usize,
        token: Option<&str>,
        make: &dyn Fn(Value) -> (T, usize),
    ) -> Result<Counted<T>, Reason> {
        let dash = self.plan().map_err(|_| UNAVAILABLE)?;
        // Nothing is counted for a copy that is already out of date.
        if token.is_some_and(|t| t != dash.token) {
            return Ok(Counted {
                token: dash.token,
                made: None,
                next: None,
            });
        }
        let began = Instant::now();
        let page_time = *self.page_time.get().unwrap_or(&PAGE_TIME);
        let mut page = Vec::new();
        let mut size = 0;
        // Each entry is its item, then, for the Time tracker, the sessions behind it and the parts
        // of its whole tasks, one step each.
        let steps = dash.entries.len() * ENTRY_STEPS;
        let mut tasks: Option<(usize, Vec<Value>)> = None;
        let mut at = after;
        let mut looked = false;
        while at < steps {
            let (index, sub) = (at / ENTRY_STEPS, at % ENTRY_STEPS);
            let entry = &dash.entries[index];
            let Some(found) = Part::of(entry, sub).filter(|p| part.is_none_or(|part| part == *p))
            else {
                at += 1;
                continue;
            };
            let over = began.elapsed() >= page_time;
            if over && (!page.is_empty() || (part.is_some() && looked)) {
                break;
            }
            looked = true;
            let item = match found {
                Part::Numbers | Part::Periods => Some(limited(self.numbers_item(&dash, entry))),
                Part::Sessions => Some(Self::sessions_item(&dash, entry)),
                Part::Tasks => {
                    if tasks.as_ref().is_none_or(|(i, _)| *i != index) {
                        tasks = Some((index, self.task_parts(&dash, entry)));
                    }
                    tasks.as_ref().and_then(|(_, p)| p.get(sub - 2).cloned())
                }
            };
            if let Some(item) = item {
                let (one, bytes) = make(item);
                if !page.is_empty() && size + bytes > BUDGET {
                    break;
                }
                size += bytes;
                page.push(one);
            }
            at += 1;
        }
        Ok(Counted {
            token: dash.token,
            made: Some(page),
            next: (at < steps).then_some(at),
        })
    }
}
