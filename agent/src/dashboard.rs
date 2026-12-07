//! The dashboard: a document, kept in the workspace, that is an instance of a registered type.
//!
//! `DashboardV1` is the base type and `ActivityDashboardV5` the type derived from it; a kind
//! for another audience is one more derived struct. `#[gts_type_schema]` submits each schema to
//! the link-time inventory, which the host's types registry reads when it starts.
//!
//! The document is plain data: no scripts, no expressions. A schema cannot say that a widget
//! stays inside the grid, that ids are unique or that a table names what it groups by, so
//! [`validate`] checks those after the schema.

use gts::{GtsSchema, GtsTypeId};
use jsonschema::{Draft, Validator};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use toolkit_gts::{gts_id, gts_type_schema};

use crate::workspace::{Error, Workspace};

/// The base type every dashboard derives from.
pub const BASE_TYPE: &str = gts_id!("cf.construct.core.dashboard.v1~");
/// The activity dashboard: a developer's time by project and ticket, and the time on screen.
///
/// The registry that holds a type refuses a new definition of it that it cannot prove accepts
/// every document the old one accepted, and a longer list of names in `group_by` is not provable
/// (see the tests of the schema). So the groupings of the time on screen came with a new major
/// version again: `activity`, `product` and `task` came with the third, the Time tracker's blocks
/// (`time_spent` and `task_list`) with the fourth, `incoming`, `meeting`, `epic` and `story` with
/// the fifth, and [`ACTIVITY_TYPE_V4`], [`ACTIVITY_TYPE_V3`], [`ACTIVITY_TYPE_V2`] and
/// [`ACTIVITY_TYPE_V1`] are the ones before it.
pub const ACTIVITY_TYPE: &str =
    gts_id!("cf.construct.core.dashboard.v1~cf.construct.dashboard.activity.v5~");
/// The activity dashboard as the builds with the Time tracker's blocks wrote it, before the
/// groupings by incoming task, meeting, epic and story. A document of this type is still read and
/// shown.
pub const ACTIVITY_TYPE_V4: &str =
    gts_id!("cf.construct.core.dashboard.v1~cf.construct.dashboard.activity.v4~");
/// The activity dashboard as the builds with the tasks wrote it, before the Time tracker's blocks.
/// A document of this type is still read and shown.
pub const ACTIVITY_TYPE_V3: &str =
    gts_id!("cf.construct.core.dashboard.v1~cf.construct.dashboard.activity.v3~");
/// The activity dashboard as the builds with the time on screen wrote it. A document of this type
/// is still read and shown.
pub const ACTIVITY_TYPE_V2: &str =
    gts_id!("cf.construct.core.dashboard.v1~cf.construct.dashboard.activity.v2~");
/// The activity dashboard as the first builds wrote it. A document of this type is still read and
/// shown.
pub const ACTIVITY_TYPE_V1: &str =
    gts_id!("cf.construct.core.dashboard.v1~cf.construct.dashboard.activity.v1~");
/// Where the activity dashboard is kept, relative to the workspace.
pub const ACTIVITY_FILE: &str = "dashboards/activity.json";
/// The number of columns of the grid.
pub const GRID_COLUMNS: u32 = 12;

/// The dashboard envelope. `P` is the payload a derived type defines.
#[derive(Debug, Clone, PartialEq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = true,
    gts_abstract = true,
    type_id = gts_id!("cf.construct.core.dashboard.v1~"),
    description = "Abstract base of a dashboard document: the type it is an instance of, a title and the payload a derived type defines. The top level is frozen: a derived type refines only the payload.",
    properties = "gts_type,title,payload"
)]
pub struct DashboardV1<P: GtsSchema> {
    /// The derived type this document is an instance of.
    #[serde(rename = "type")]
    #[schemars(extend(
        "x-gts-type-ref" = gts_id!("cf.construct.core.dashboard.v1~"),
        "maxLength" = 1024,
        "pattern" = r"^gts\.[a-z_][a-z0-9_]*(\.[a-z_][a-z0-9_]*){3}\.v[0-9]+(\.[0-9]+)?~([a-z_][a-z0-9_]*(\.[a-z_][a-z0-9_]*){3}\.v[0-9]+(\.[0-9]+)?~)+$"
    ))]
    pub gts_type: GtsTypeId,
    /// The title the page shows.
    #[schemars(length(min = 1, max = 200))]
    pub title: String,
    /// The content a derived type defines.
    pub payload: P,
}

/// The period a widget covers. Weeks start on Monday.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Period {
    Today,
    ThisWeek,
    LastWeek,
    ThisMonth,
    LastMonth,
    #[serde(rename = "last_7_days")]
    Last7Days,
    #[serde(rename = "last_30_days")]
    Last30Days,
}

/// Whose sessions a widget counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Sessions {
    /// Sessions the user wrote the prompts of.
    Own,
    /// Sessions of scripts and unattended runs.
    // No report counts them (see `rules::is_unattended`), so a widget with this id counts nothing.
    // It stays so that a saved widget keeps its meaning, and the model is not offered it. The
    // doc comments above are the text of the schema, which is a fixture: they are not changed.
    Unattended,
    /// Both.
    // The same as `Own`, as the sessions nobody typed in are not counted.
    All,
}

/// What a widget counts the time of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Source {
    /// The time of the sessions of the AI tools. What a document with no source reads as.
    #[default]
    AiSessions,
    /// The time each application and site was in front on this computer.
    OnScreen,
}

/// What a widget draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum WidgetKind {
    /// One number: the time of the period.
    Total,
    /// The time of each day of the period as a bar.
    BarsPerDay,
    /// A table of time, grouped by what `group_by` names.
    Table,
    /// The summary of the end of the day.
    DaySummary,
    /// The Time tracker's "Time spent": the total of the period and its rows by project,
    /// activity type or ticket, `group_by` naming the first the page shows. AI sessions only.
    TimeSpent,
    /// The Time tracker's list of tasks, each with its product, project, activity, ticket and time, with
    /// filters; a ticket opens the sessions behind its task. AI sessions only.
    TaskList,
}

/// What a table groups the time by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum GroupBy {
    Project,
    Ticket,
    /// AI sessions only: the tool that wrote the session.
    Tool,
    /// AI sessions only: the grouping the setup found for the user's work: clients, courses,
    /// topics.
    Collection,
    /// AI sessions only: the activity of the Time tracker's task, one of the common list or a
    /// type of the Time tracker.
    Activity,
    /// AI sessions only: the product of the task.
    Product,
    /// AI sessions only: the task, by its name, product and ticket.
    Task,
    /// AI sessions only: the incoming task, the urgent request the work is on.
    Incoming,
    /// AI sessions only: the meeting.
    Meeting,
    /// AI sessions only: the epic of the task.
    Epic,
    /// AI sessions only: the story of the task.
    Story,
    Day,
    /// On screen only: the application in front.
    App,
    /// On screen only: the site in front, the host of the address of the tab.
    Site,
}

impl GroupBy {
    /// Whether the time of `source` can be grouped this way.
    #[must_use]
    pub const fn fits(self, source: Source) -> bool {
        match self {
            Self::Project | Self::Ticket | Self::Day => true,
            Self::Tool
            | Self::Collection
            | Self::Activity
            | Self::Product
            | Self::Task
            | Self::Incoming
            | Self::Meeting
            | Self::Epic
            | Self::Story => {
                matches!(source, Source::AiSessions)
            }
            Self::App | Self::Site => matches!(source, Source::OnScreen),
        }
    }
}

/// What a widget keeps: a name left out means no limit on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Filter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tickets: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
}

/// Where a widget sits on the grid. Columns and rows count from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Position {
    #[schemars(range(min = 0, max = 11))]
    pub column: u32,
    #[schemars(range(min = 0, max = 10000))]
    pub row: u32,
    #[schemars(range(min = 1, max = 12))]
    pub width: u32,
    #[schemars(range(min = 1, max = 100))]
    pub height: u32,
}

/// One widget of the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Widget {
    /// Names the widget in the document; unique in it.
    #[schemars(length(min = 1, max = 64), regex(pattern = r"^[a-z0-9_-]+$"))]
    pub id: String,
    pub kind: WidgetKind,
    /// What a table groups by; a table has it, and the time spent may name the grouping it opens on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_by: Option<GroupBy>,
    /// The widget's own period; the dashboard's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
    /// The widget's own sessions; the dashboard's when left out. Only AI sessions have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions: Option<Sessions>,
    /// What the widget counts the time of; the dashboard's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    pub position: Position,
}

/// The payload of the activity dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
#[gts_type_schema(
    dir_path = "schemas",
    base = DashboardV1,
    type_id = gts_id!("cf.construct.core.dashboard.v1~cf.construct.dashboard.activity.v5~"),
    description = "The activity dashboard: a developer's time by project and ticket. It lists the widgets of the page, each with a kind, a place on a grid of 12 columns and optionally its own period, sessions, source and filter, and holds the projects the page hides and the names it shows for projects. The source of time is AI sessions or On screen, and a document with none reads as AI sessions.",
    properties = "period,sessions,source,widgets,hidden_projects,project_names"
)]
pub struct ActivityDashboardV5 {
    /// The period of every widget that has none of its own.
    pub period: Period,
    /// The sessions of every widget that has none of its own.
    pub sessions: Sessions,
    /// The source of every widget that has none of its own; AI sessions when left out.
    // The type reads every member as present, so a reader of a document that leaves this one out
    // puts a `null` there first (see `payload_of` in the numbers).
    pub source: Option<Source>,
    /// The widgets, in no order: the grid places them.
    pub widgets: Vec<Widget>,
    /// Projects the page leaves out.
    pub hidden_projects: Vec<String>,
    /// The name the page shows for a project, by the project's own name.
    pub project_names: std::collections::BTreeMap<String, String>,
}

/// Why a document was refused: where, as a JSON pointer, and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub place: String,
    pub message: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let place = if self.place.is_empty() {
            "the document"
        } else {
            &self.place
        };
        write!(f, "{place}: {}", self.message)
    }
}

impl std::error::Error for Violation {}

/// The schema of the dashboard base type.
#[must_use]
pub fn base_schema() -> Value {
    DashboardV1::<()>::gts_schema_with_refs()
}

/// The schema of the activity dashboard type.
#[must_use]
pub fn activity_schema() -> Value {
    ActivityDashboardV5::gts_schema_with_refs()
}

/// The schema a document of the activity type must pass, in one piece: the base type's schema and
/// the activity type's own, both of them, with no reference to follow.
#[must_use]
pub fn document_schema() -> Value {
    effective(&activity_schema(), &base_schema())
}

/// The schema a document of a derived type must pass: the schema of every type of its chain,
/// all of them. `schema` is the derived type's own, which refers to its base by `$ref`.
fn effective(schema: &Value, base: &Value) -> Value {
    json!({ "allOf": [base, schema_without_ref(schema)] })
}

/// The derived schema without its `$ref` to the base (the base is in the `allOf` beside it).
fn schema_without_ref(schema: &Value) -> Value {
    let mut own = schema.clone();
    if let Some(parts) = own.get_mut("allOf").and_then(Value::as_array_mut) {
        parts.retain(|part| part.get("$ref").is_none());
    }
    if let Some(object) = own.as_object_mut() {
        object.remove("$id");
        object.remove("$schema");
    }
    own
}

fn validator(schema: &Value, base: &Value) -> Result<Validator, Violation> {
    jsonschema::options()
        .with_draft(Draft::Draft7)
        .build(&effective(schema, base))
        .map_err(|e| Violation {
            place: String::new(),
            message: format!("the dashboard schema does not compile: {}", e.masked()),
        })
}

/// Checks `document` against the type `schema` of its kind, then against the rules a schema
/// cannot carry. Returns the first thing wrong.
///
/// # Errors
/// The document breaks the schema or one of the rules; the violation names the place.
pub fn validate(schema: &Value, document: &Value) -> Result<(), Violation> {
    // The base only checks that `type` is some derived type: the document must name this one.
    let own = schema["$id"]
        .as_str()
        .and_then(|id| id.strip_prefix("gts://"));
    if document["type"].as_str() != own {
        return Err(Violation {
            place: "/type".to_owned(),
            message: format!(
                "the document is not of the type {}",
                own.unwrap_or_default()
            ),
        });
    }
    if let Some(error) = validator(schema, &base_schema())?
        .iter_errors(document)
        .next()
    {
        return Err(Violation {
            place: error.instance_path().to_string(),
            message: error.masked().to_string(),
        });
    }
    check_rules(document)
}

/// Whether `type_id` is a type of the activity dashboard before the current one.
fn is_earlier_type(type_id: &Value) -> bool {
    *type_id == ACTIVITY_TYPE_V1
        || *type_id == ACTIVITY_TYPE_V2
        || *type_id == ACTIVITY_TYPE_V3
        || *type_id == ACTIVITY_TYPE_V4
}

/// [`validate`] for the activity dashboard.
///
/// # Errors
/// The document breaks the schema or one of the rules; the violation names the place.
pub fn validate_activity(document: &Value) -> Result<(), Violation> {
    // An older document is checked as the current type: its groupings are among the current ones.
    if is_earlier_type(&document["type"]) {
        let mut upgraded = document.clone();
        upgraded["type"] = json!(ACTIVITY_TYPE);
        return validate(&activity_schema(), &upgraded);
    }
    validate(&activity_schema(), document)
}

/// The rules of the widgets that a schema cannot carry: a widget stays inside the grid, ids are
/// unique, only a table and the time spent name what they group by, and a widget asks only what its source can
/// answer.
// One check after another on one widget: cutting it up would only pass the widget around.
#[allow(clippy::too_many_lines)]
fn check_rules(document: &Value) -> Result<(), Violation> {
    let Some(widgets) = document
        .pointer("/payload/widgets")
        .and_then(Value::as_array)
    else {
        return Ok(());
    };
    let page_source = document
        .pointer("/payload/source")
        .and_then(|v| serde_json::from_value::<Source>(v.clone()).ok());
    let mut seen = std::collections::BTreeSet::new();
    for (index, widget) in widgets.iter().enumerate() {
        let place = |member: &str| format!("/payload/widgets/{index}{member}");
        let violation = |member: &str, message: &str| Violation {
            place: place(member),
            message: message.to_owned(),
        };
        let number = |name: &str| {
            widget
                .pointer(&format!("/position/{name}"))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        if let Some(id) = widget.get("id").and_then(Value::as_str)
            && !seen.insert(id)
        {
            return Err(violation("/id", "the id is used by another widget"));
        }
        if number("column") + number("width") > u64::from(GRID_COLUMNS) {
            return Err(violation(
                "/position",
                "the widget does not fit in the 12 columns of the grid",
            ));
        }
        let kind = widget.get("kind").and_then(Value::as_str);
        let is_table = kind == Some("table");
        let is_tracker = matches!(kind, Some("time_spent" | "task_list"));
        let grouped = widget
            .get("group_by")
            .is_some_and(|group_by| !group_by.is_null());
        if is_table && !grouped {
            return Err(violation("/group_by", "a table needs group_by"));
        }
        if grouped && !is_table && kind != Some("time_spent") {
            return Err(violation(
                "/group_by",
                "only a table and the time spent have group_by",
            ));
        }
        if kind == Some("time_spent")
            && widget
                .get("group_by")
                .and_then(Value::as_str)
                .is_some_and(|by| {
                    !matches!(
                        by,
                        "project"
                            | "ticket"
                            | "activity"
                            | "task"
                            | "incoming"
                            | "meeting"
                            | "epic"
                            | "story"
                    )
                })
        {
            return Err(violation(
                "/group_by",
                "the time spent is grouped by project, activity, ticket, task, incoming task, meeting, epic or story",
            ));
        }
        let source = widget
            .get("source")
            .and_then(|v| serde_json::from_value::<Source>(v.clone()).ok())
            .or(page_source)
            .unwrap_or_default();
        let group_by = widget
            .get("group_by")
            .and_then(|v| serde_json::from_value::<GroupBy>(v.clone()).ok());
        if group_by.is_some_and(|group_by| !group_by.fits(source)) {
            return Err(violation(
                "/group_by",
                match source {
                    Source::AiSessions => "AI sessions are not grouped by app or site",
                    Source::OnScreen => "the time on screen is not grouped by tool or collection",
                },
            ));
        }
        if source == Source::OnScreen {
            if is_tracker {
                return Err(violation(
                    "/kind",
                    "the Time tracker's blocks are of AI sessions only",
                ));
            }
            if widget.get("kind").and_then(Value::as_str) == Some("day_summary") {
                return Err(violation(
                    "/kind",
                    "the summary of the day is of AI sessions only",
                ));
            }
            if widget.get("sessions").is_some_and(|v| !v.is_null()) {
                return Err(violation(
                    "/sessions",
                    "the time on screen has no sessions to choose between",
                ));
            }
            if widget
                .pointer("/filter/tools")
                .is_some_and(|tools| !tools.is_null())
            {
                return Err(violation(
                    "/filter/tools",
                    "the time on screen has no tools to filter by",
                ));
            }
        }
    }
    Ok(())
}

fn default_widget(id: &str, kind: &str, group_by: Option<&str>, at: [u32; 4]) -> Value {
    let mut widget = json!({
        "id": id,
        "kind": kind,
        "position": { "column": at[0], "row": at[1], "width": at[2], "height": at[3] },
    });
    if let (Some(group_by), Some(object)) = (group_by, widget.as_object_mut()) {
        object.insert("group_by".to_owned(), json!(group_by));
    }
    widget
}

/// The document written at the first start: the Time tracker. The page counts a week, or a day
/// when the person turns to Day, and shows the time spent (by project, activity type or ticket)
/// and the list of tasks.
#[must_use]
pub fn default_activity() -> Value {
    json!({
        "type": ACTIVITY_TYPE,
        "title": "Time tracker",
        "payload": {
            "period": "this_week",
            "sessions": "own",
            "widgets": [
                default_widget("time-spent", "time_spent", Some("project"), [0, 0, 12, 6]),
                default_widget("tasks", "task_list", None, [0, 6, 12, 11]),
            ],
            "hidden_projects": [],
            "project_names": {},
        },
    })
}

/// The document earlier builds wrote at the first start, in the current type: a total, bars per
/// day, a table by project, a table by ticket and the summary of the end of the day. A file that
/// is still this one is moved to the Time tracker ([`migrate_earlier_default`]).
#[must_use]
pub fn earlier_default_activity() -> Value {
    json!({
        "type": ACTIVITY_TYPE,
        "title": "Activity",
        "payload": {
            "period": "this_week",
            "sessions": "own",
            "widgets": [
                default_widget("total", "total", None, [0, 0, 12, 2]),
                default_widget("per-day", "bars_per_day", None, [0, 2, 12, 4]),
                default_widget("by-project", "table", Some("project"), [0, 6, 6, 5]),
                default_widget("by-ticket", "table", Some("ticket"), [6, 6, 6, 5]),
                default_widget("end-of-day", "day_summary", None, [0, 11, 12, 3]),
            ],
            "hidden_projects": [],
            "project_names": {},
        },
    })
}

/// `document` with the time on screen below its widgets, from `first_row`, as the Time tracker's
/// design has it: the apps and the sites Construct cannot read, side by side.
fn with_screen(mut document: Value, first_row: u32) -> Value {
    let screen = [
        default_widget("screen-by-app", "table", Some("app"), [0, first_row, 6, 5]),
        default_widget(
            "screen-by-site",
            "table",
            Some("site"),
            [6, first_row, 6, 5],
        ),
    ];
    push_screen(&mut document, screen);
    document
}

/// `document` with the time on screen below its widgets as builds before the design wrote it: a
/// total, bars per day and a table by application, by site and by ticket.
fn with_full_screen(mut document: Value, first_row: u32) -> Value {
    let screen = [
        default_widget("screen-total", "total", None, [0, first_row, 12, 2]),
        default_widget(
            "screen-per-day",
            "bars_per_day",
            None,
            [0, first_row + 2, 12, 4],
        ),
        default_widget(
            "screen-by-app",
            "table",
            Some("app"),
            [0, first_row + 6, 4, 5],
        ),
        default_widget(
            "screen-by-site",
            "table",
            Some("site"),
            [4, first_row + 6, 4, 5],
        ),
        default_widget(
            "screen-by-ticket",
            "table",
            Some("ticket"),
            [8, first_row + 6, 4, 5],
        ),
    ];
    push_screen(&mut document, screen);
    document
}

fn push_screen<const N: usize>(document: &mut Value, screen: [Value; N]) {
    if let Some(widgets) = document
        .pointer_mut("/payload/widgets")
        .and_then(Value::as_array_mut)
    {
        for mut widget in screen {
            widget["source"] = json!("on_screen");
            widgets.push(widget);
        }
    }
}

/// [`default_activity`] with the time on screen below it. The document of a computer that
/// collects the screen.
#[must_use]
pub fn default_activity_with_screen() -> Value {
    with_screen(default_activity(), 17)
}

/// The Time tracker with the time on screen as builds before the design wrote it. A file that is
/// still this one becomes [`default_activity_with_screen`] ([`migrate_earlier_default`]).
#[must_use]
pub fn earlier_tracker_with_screen() -> Value {
    with_full_screen(default_activity(), 17)
}

/// [`earlier_default_activity`] with the time on screen below it, as earlier builds wrote it.
#[must_use]
pub fn earlier_default_activity_with_screen() -> Value {
    with_full_screen(earlier_default_activity(), 14)
}

fn write_document(workspace: &Workspace, document: &Value) -> Result<(), Error> {
    let mut text = serde_json::to_string_pretty(document).map_err(|_| Error::NotText)?;
    text.push('\n');
    workspace.write(ACTIVITY_FILE, &text)
}

/// Writes the default activity dashboard into the workspace when there is none. A file that is
/// there is the user's (or the chat's) and is left as it is. Returns whether it was written.
///
/// # Errors
/// The workspace refuses to read or write the file.
pub fn ensure_default(workspace: &Workspace) -> Result<bool, Error> {
    ensure_default_for(workspace, false)
}

/// [`ensure_default`], with the time on screen in the default when `screen` is set: the person
/// collects it.
///
/// # Errors
/// The workspace refuses to read or write the file.
pub fn ensure_default_for(workspace: &Workspace, screen: bool) -> Result<bool, Error> {
    match workspace.read(ACTIVITY_FILE, None, Some(1)) {
        Ok(_) => return Ok(false),
        Err(Error::NotFound) => {}
        Err(e) => return Err(e),
    }
    write_document(
        workspace,
        &if screen {
            default_activity_with_screen()
        } else {
            default_activity()
        },
    )?;
    Ok(true)
}

/// Moves a dashboard that is still the default of earlier builds to the Time tracker: the page
/// with the screen's widgets below it becomes the Time tracker with them, and the one without them
/// the Time tracker, with the screen's widgets when `screen` is set. A document that differs in
/// anything, or that is not a document, is the person's (or the chat's) and is not touched.
/// Returns whether the file was written.
///
/// # Errors
/// The workspace refuses to read or write the file.
pub fn migrate_earlier_default(
    workspace: &Workspace,
    max_bytes: u64,
    screen: bool,
) -> Result<bool, Error> {
    let text = match workspace.read_whole(ACTIVITY_FILE, max_bytes) {
        Ok(text) => text,
        Err(Error::NotFound) => return Ok(false),
        Err(e) => return Err(e),
    };
    let Ok(mut document) = serde_json::from_str::<Value>(&text) else {
        return Ok(false);
    };
    if is_earlier_type(&document["type"]) {
        document["type"] = json!(ACTIVITY_TYPE);
    }
    let moved = if document == earlier_default_activity() {
        if screen {
            default_activity_with_screen()
        } else {
            default_activity()
        }
    } else if document == earlier_default_activity_with_screen()
        || document == earlier_tracker_with_screen()
    {
        default_activity_with_screen()
    } else {
        return Ok(false);
    };
    write_document(workspace, &moved)?;
    Ok(true)
}

/// Puts the time on screen into the dashboard when the file is still the default as it was
/// written without it. A document that differs in anything, or that is not a document, is the
/// person's (or the chat's) and is not touched. Returns whether the file was written.
///
/// # Errors
/// The workspace refuses to read or write the file.
pub fn offer_screen(workspace: &Workspace, max_bytes: u64) -> Result<bool, Error> {
    let text = match workspace.read_whole(ACTIVITY_FILE, max_bytes) {
        Ok(text) => text,
        Err(Error::NotFound) => return Ok(false),
        Err(e) => return Err(e),
    };
    // The default as an earlier build wrote it has an earlier type; it is the same document.
    let Ok(mut document) = serde_json::from_str::<Value>(&text) else {
        return Ok(false);
    };
    if is_earlier_type(&document["type"]) {
        document["type"] = json!(ACTIVITY_TYPE);
    }
    let screen = if document == default_activity() {
        default_activity_with_screen()
    } else if document == earlier_default_activity() {
        // The page of earlier builds, untouched, is moved to the Time tracker when the agent
        // starts ([`migrate_earlier_default`]). It is still seen here when that write failed or
        // the file became that page later; with the screen turned on it gets the screen below.
        default_activity_with_screen()
    } else {
        return Ok(false);
    };
    // A save that lands between the read above and the replacement below is written over: the
    // window is the time to parse a small document, and it cannot be closed without a lock on the
    // file, which the chat's file tools do not take, as for the edits of the dashboard.
    write_document(workspace, &screen)?;
    Ok(true)
}
