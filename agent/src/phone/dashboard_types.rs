//! The dashboard and the Time tracker as types of the sync (see [`super::objects`] and [`super::types`]).
//!
//! * [`NUMBERS_TYPE`]: the numbers of one widget over one day or week that has activity.
//! * [`PAGE_TYPE`]: the document of the page and the zone its days are in, one object.
//! * [`PERIOD_TYPE`]: the Time tracker over one such day or week.
//! * [`SESSIONS_TYPE`]: the sessions behind a period, with the id of the period.
//! * [`TASKS_TYPE`]: a share of the whole tasks of a period that folds some of them.
//!
//! The body of each is the item of `sync-dashboard`, or the answer of `sync-document`, without its `kind`: what is in it
//! is in [`super::sync`]. All of it has one token, which the check tells for the numbers; a phone that reads them reads the
//! rest at the same token. They are counted page by page, as they are asked.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use toolkit_gts::{gts_id, gts_type_schema};

use super::dashboard::{Counted, Dashboard, Part};
use super::objects::{Collection, Listed, Object, ObjectPage, wrapped};
use super::sync::Reason;
use super::types::SyncedV1;

/// The numbers of a widget over a day or a week.
pub const NUMBERS_TYPE: &str =
    gts_id!("cf.construct.core.synced.v1~cf.construct.dashboard.numbers.v1~");
/// The page the widgets are on.
pub const PAGE_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.dashboard.page.v1~");
/// The Time tracker over a day or a week.
pub const PERIOD_TYPE: &str =
    gts_id!("cf.construct.core.synced.v1~cf.construct.tracker.period.v1~");
/// The sessions behind a period.
pub const SESSIONS_TYPE: &str =
    gts_id!("cf.construct.core.synced.v1~cf.construct.tracker.sessions.v1~");
/// A share of the whole tasks of a period.
pub const TASKS_TYPE: &str = gts_id!("cf.construct.core.synced.v1~cf.construct.tracker.tasks.v1~");

/// The id of the one page.
const PAGE_ID: &str = "dashboard";

/// How long a period is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum PeriodSpan {
    Day,
    Week,
}

/// The body of the numbers of a widget.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.dashboard.numbers.v1~"),
    description = "The numbers of one widget of the dashboard over one day or one week, Monday to Sunday: the input they were counted for (the widget and the days, each with a label and its start and end in UTC) and the answer to it. The id is the widget, the period and the first day. Numbers too long for a line have lost the groups with the least time, and cut set.",
    properties = "widget,period,input,answer,cut"
)]
pub struct DashboardNumbersV1 {
    pub widget: Option<String>,
    pub period: Option<PeriodSpan>,
    pub input: Option<Value>,
    pub answer: Option<Value>,
    pub cut: Option<bool>,
}

/// The body of the page.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.dashboard.page.v1~"),
    description = "The dashboard page of the computer: its document, itself an object of a dashboard type and null when there is none, with the widgets a phone draws, and the name of the time zone its days are in.",
    properties = "document,zone"
)]
pub struct DashboardPageV1 {
    pub document: Option<Value>,
    pub zone: String,
}

/// The body of a period of the Time tracker.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.tracker.period.v1~"),
    description = "The Time tracker over one day or one week: the date it starts at, in the zone of the page, and the answer with the total, the days, the tasks and the time by activity. The id is the period and the first day. A period with more tasks than a line holds folds the last ones, one row for each project and ticket, and has cut set.",
    properties = "period,start,answer,cut"
)]
pub struct TrackerPeriodV1 {
    pub period: PeriodSpan,
    pub start: String,
    pub answer: Option<Value>,
    pub cut: Option<bool>,
}

/// The body of the sessions behind a period.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.tracker.sessions.v1~"),
    description = "The sessions behind a period of the Time tracker, and the time of each by project, activity, ticket and task, in minutes from base, the first minute of the period. The id is the id of the period. What does not fit a line is left out, the least time first, and cut is set.",
    properties = "period,start,base,sessions,groups,cut"
)]
pub struct TrackerSessionsV1 {
    pub period: PeriodSpan,
    pub start: String,
    pub base: Option<i64>,
    pub sessions: Option<Value>,
    pub groups: Option<Value>,
    pub cut: Option<bool>,
}

/// The body of a share of the tasks of a period.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = SyncedV1,
    type_id = gts_id!("cf.construct.core.synced.v1~cf.construct.tracker.tasks.v1~"),
    description = "A share of the whole tasks of a period of the Time tracker that folds some of them: part of parts, counted from 0. Together they are every task of the period. The id is the id of the period and the part.",
    properties = "period,start,part,parts,tasks"
)]
pub struct TrackerTasksV1 {
    pub period: PeriodSpan,
    pub start: String,
    pub part: u64,
    pub parts: u64,
    pub tasks: Value,
}

/// The page, one object.
pub(super) struct Page(pub(super) Arc<Dashboard>);

impl Collection for Page {
    fn type_id(&self) -> &str {
        PAGE_TYPE
    }

    fn token(&self) -> Option<Result<String, Reason>> {
        None
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        Some(self.0.settings().map(|(token, document, zone)| Listed {
            token,
            objects: vec![Object {
                id: PAGE_ID.to_owned(),
                body: json!({ "document": document, "zone": zone }),
            }],
        }))
    }
}

/// One part of what is counted: the numbers, or the periods of the Time tracker with what is behind them.
pub(super) struct Counts {
    part: Part,
    type_id: &'static str,
    dashboard: Arc<Dashboard>,
}

impl Counts {
    /// Every part, over one dashboard.
    pub(super) fn all(dashboard: &Arc<Dashboard>) -> [Self; 4] {
        [
            (Part::Numbers, NUMBERS_TYPE),
            (Part::Periods, PERIOD_TYPE),
            (Part::Sessions, SESSIONS_TYPE),
            (Part::Tasks, TASKS_TYPE),
        ]
        .map(|(part, type_id)| Self {
            part,
            type_id,
            dashboard: Arc::clone(dashboard),
        })
    }
}

impl Collection for Counts {
    fn type_id(&self) -> &str {
        self.type_id
    }

    /// The check tells the one token for the numbers.
    fn token(&self) -> Option<Result<String, Reason>> {
        (self.part == Part::Numbers)
            .then(|| self.dashboard.token().map_err(|_| "dashboard unavailable"))
    }

    fn list(&self) -> Option<Result<Listed, Reason>> {
        None
    }

    fn page(&self, after: usize, token: Option<&str>) -> Option<Result<ObjectPage, Reason>> {
        let make = |item: Value| {
            let object = Object {
                id: id_of(&item),
                body: without_kind(item),
            };
            let size = wrapped(self.type_id, object.clone()).to_string().len();
            (object, size)
        };
        let read = self.dashboard.read(Some(self.part), after, token, &make);
        Some(read.map(|Counted { token, made, next }| ObjectPage {
            token,
            objects: made.unwrap_or_default(),
            next,
        }))
    }
}

/// What tells an item from the others of its type: the widget, the period and its first day, and the part.
fn id_of(item: &Value) -> String {
    let start = match &item["start"] {
        Value::Null => &item["input"]["days"][0]["label"],
        start => start,
    };
    [&item["widget"], &item["period"], start, &item["part"]]
        .into_iter()
        .filter_map(|part| match part {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn without_kind(mut item: Value) -> Value {
    if let Some(item) = item.as_object_mut() {
        item.remove("kind");
    }
    item
}
