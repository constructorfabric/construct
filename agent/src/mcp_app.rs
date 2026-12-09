//! The tools of the person's MCP server (see `mcp`) that give out what the app shows beside the
//! memory: the Time tracker, the suggestions and the chats. Each only reads, through read commands
//! of the running agent, so it gives the same facts as the page; no command that changes something
//! is ever built here.
//!
//! The Time tracker tools take a period or a day as `render_dashboard` does, and the server works
//! out the days in the time zone of this computer, as the chat's tool does. A list is answered a
//! page at a time, each text of it cut, and a page shrinks until it fits [`MAX_ANSWER`]. A plain
//! text longer than that is cut; any other answer that does not fit is refused, as a cut would
//! leave no JSON. The memory's own answers are held by `memory_tools`.

use serde_json::{Map, Value, json};

use crate::chat::dashboard_view::Calendar;
use crate::dashboard::Period;
use crate::dashboard_details::MAX_PAGE;
use crate::mcp::{DEFAULT_LIMIT, MAX_ANSWER, MAX_LIMIT, RENDER};
use crate::memory_tools::{VALUE_CUT, VALUE_LIMIT, cut_at};

const SESSIONS: &str = "list_time_sessions";
const SUMMARY: &str = "summarize_day";
const RECOMMENDATIONS: &str = "time_recommendations";
const SUGGESTIONS: &str = "list_suggestions";
const SUGGESTION: &str = "read_suggestion";
const CHATS: &str = "list_chats";
const CHAT: &str = "read_chat";

/// Most characters of one message of a chat: an answer of the chat is often longer than a fact.
const MESSAGE_LIMIT: usize = 8192;
/// Why a JSON answer longer than [`MAX_ANSWER`] is not given.
const TOO_LONG: &str = "the answer is longer than a tool may give: ask for a smaller limit, or a \
shorter period or a filter";

/// What a call asks the agent, and how its reply becomes the answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// The `text` of the reply.
    Text(String),
    /// The reply as the agent gives it: the memory's commands hold their own answers to a count
    /// of entries and cut each text (see `memory_tools`).
    Memory(String),
    /// The reply, each text cut.
    Whole(String),
    /// One page of the list `key` of the reply.
    Page {
        line: String,
        key: &'static str,
        offset: usize,
        limit: usize,
    },
    /// One page of the messages of a `chat-get` reply.
    Chat {
        line: String,
        offset: usize,
        limit: usize,
    },
    /// The suggestion `id` of `suggestions-all`, and the reply of `preview` when there is one.
    Suggestion { id: String, preview: Option<String> },
}

/// The schema of `render_dashboard` in the chat's tool file: the other tools of the Time tracker
/// take its arguments, so they take the same names and values.
fn render_schema() -> Option<(String, Value)> {
    let config = crate::chat::tool::desktop_config().ok()?;
    let (description, schema) = config.text(RENDER)?;
    Some((description.to_owned(), serde_json::from_str(schema).ok()?))
}

fn read_only(name: &str, title: &str, description: &str, schema: Value) -> Value {
    let mut tool = json!({
        "name": name,
        "title": title,
        "description": description,
        "annotations": { "readOnlyHint": true, "openWorldHint": false }
    });
    tool["inputSchema"] = schema;
    tool
}

fn paging(max: usize, default: usize) -> Value {
    json!({
        "offset": { "type": "integer", "minimum": 0, "description": "Where the page starts (0 when left out): the next_offset of the page before." },
        "limit": {
            "type": "integer", "minimum": 1, "maximum": max,
            "description": format!("The most items on the page ({default} when left out).")
        }
    })
}

/// The schema of a tool that takes some of the arguments of `render_dashboard` and its own.
fn render_like(render: &Value, taken: &[&str], own: Value, required: &[&str]) -> Value {
    let mut properties: Map<String, Value> = taken
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), render["properties"].get(*name)?.clone())))
        .collect();
    if let Value::Object(own) = own {
        properties.extend(own);
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

/// Where the tool file's description of `render_dashboard` turns to the dashboard file, which only
/// the app's chat has in its workspace.
const FILE_PART: &str = " When the dashboard file";

/// The description of `render_dashboard` for the person's own tool: the tool file's, up to the
/// dashboard file.
fn person_description(file: &str) -> &str {
    file.split_once(FILE_PART).map_or(file, |(own, _)| own)
}

const RENDER_TITLE: &str = "Look at my Time tracker";

/// `render_dashboard` and the tools of this module. Without the chat's tool file there are none of
/// the Time tracker.
#[must_use]
pub fn tools() -> Vec<Value> {
    let mut tools = Vec::new();
    if let Some((description, render)) = render_schema() {
        tools.push(read_only(
            RENDER,
            RENDER_TITLE,
            person_description(&description),
            render.clone(),
        ));
        let mut own = paging(MAX_PAGE, crate::dashboard_details::DEFAULT_PAGE);
        own["group"] = json!({ "type": "string", "description": "The group to open, as the table of render_dashboard names it." });
        tools.push(read_only(
            SESSIONS,
            "List the sessions of a Time tracker group",
            "Lists the sessions behind one group of a Time tracker table, as the page does when a \
             row is opened: when each first and last counted in the group, its share of the group \
             in whole minutes, the tool, the project, the ticket and the first characters of its \
             id. Give period, group_by and the rest as to render_dashboard, and the group as its \
             table names it. It answers a page at a time; next_offset is where the next one starts.",
            render_like(
                &render,
                &["period", "source", "sessions", "group_by", "filter"],
                own,
                &["period", "group_by", "group"],
            ),
        ));
        tools.push(read_only(
            SUMMARY,
            "Summarize a day of the Time tracker",
            "Gives the summary of one day as the Time tracker shows it: one line for each ticket \
             and, for the time with no ticket, one for each project.",
            render_like(
                &render,
                &["sessions", "filter"],
                json!({ "day": { "type": "string", "description": "today, or a date such as 2026-11-18 from the first of last month (or 30 days ago, when that is earlier) to the end of this month or of this week, when that is later." } }),
                &["day"],
            ),
        ));
        let mut recommendations = read_only(
            RECOMMENDATIONS,
            "Read the Time tracker's recommendations",
            "Gives the recommendations of the Time tracker, counted from the last 30 days: at \
             most three cards, each with a category, the activity, a title, the time a week it \
             would save and why. state working means Construct is still wording them, and the \
             cards are its plain ones until a later call.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        );
        // Wording the cards may ask a model, so the tool does not say its world is closed.
        if let Some(annotations) = recommendations["annotations"].as_object_mut() {
            annotations.remove("openWorldHint");
        }
        tools.push(recommendations);
    }
    tools.push(read_only(
        SUGGESTIONS,
        "List my suggestions",
        "Lists the suggestions Construct found in the person's chats and tools, the newest first, \
         as the Suggestions page lists them: what was asked and by whom, what Construct would do, \
         where it was seen, the options, the state and the runs. It answers a page at a time.",
        json!({ "type": "object", "properties": paging(MAX_LIMIT, DEFAULT_LIMIT), "additionalProperties": false }),
    ));
    tools.push(read_only(
        SUGGESTION,
        "Read a suggestion",
        "Reads one suggestion by its id (from list_suggestions). With option, the id of one of its \
         options that runs the person's coding agent, it also gives what that run would use: the \
         skills and preferences, and the folder it would work in. Nothing runs.",
        json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "The id of the suggestion." },
                "option": { "type": "string", "description": "The id of one of its options." }
            },
            "required": ["id"],
            "additionalProperties": false
        }),
    ));
    tools.push(read_only(
        CHATS,
        "List my Construct chats",
        "Lists the conversations of Construct's own chat, the newest first: the id, the title (the \
         start of the first message) and the time of the last message. It answers a page at a time.",
        json!({ "type": "object", "properties": paging(MAX_LIMIT, DEFAULT_LIMIT), "additionalProperties": false }),
    ));
    let mut chat = paging(MAX_LIMIT, DEFAULT_LIMIT);
    chat["conversation"] =
        json!({ "type": "string", "description": "The id of the conversation (from list_chats)." });
    tools.push(read_only(
        CHAT,
        "Read a Construct chat",
        "Reads the messages of one conversation of Construct's chat, the oldest first: who wrote \
         each (user, assistant, or tool for what a tool did), its time and its text. It answers a \
         page at a time.",
        json!({ "type": "object", "properties": chat, "required": ["conversation"], "additionalProperties": false }),
    ));
    tools
}

fn object(arguments: &Value, tool: &str) -> Result<Map<String, Value>, String> {
    match arguments {
        Value::Null => Ok(Map::new()),
        Value::Object(map) => Ok(map.clone()),
        _ => Err(format!("{tool} takes its arguments as an object")),
    }
}

fn text<'a>(arguments: &'a Map<String, Value>, key: &str, tool: &str) -> Result<&'a str, String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("{tool} needs {key}"))
}

fn number(arguments: &Map<String, Value>, key: &str, default: usize) -> Result<usize, String> {
    match arguments.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("{key} is a whole number")),
    }
}

/// The `limit` of a call, [`DEFAULT_LIMIT`] when left out.
///
/// # Errors
///
/// A limit that is not a whole number from 1 to `max`, as the agent refuses one for the sessions
/// of a group.
pub fn limit(arguments: &Map<String, Value>, max: usize) -> Result<usize, String> {
    let limit = number(arguments, "limit", DEFAULT_LIMIT)?;
    if (1..=max).contains(&limit) {
        Ok(limit)
    } else {
        Err(format!("limit is from 1 to {max}"))
    }
}

/// The `offset` and `limit` of a list.
fn window(arguments: &Map<String, Value>, max: usize) -> Result<(usize, usize), String> {
    let limit = limit(arguments, max)?;
    Ok((number(arguments, "offset", 0)?, limit))
}

/// An id that is one word, so it cannot end the request line or start another.
fn word(id: &str, what: &str) -> Result<String, String> {
    if id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
    {
        Ok(id.to_owned())
    } else {
        Err(format!("{what} is not an id"))
    }
}

/// The plan of a call of `name`, or `None` when the tool is not one of this module. Nothing is
/// asked here, so a call that is not valid is refused before the agent is.
#[must_use]
pub fn plan(name: &str, arguments: &Value, calendar: &Calendar) -> Option<Result<Plan, String>> {
    let plan = match name {
        RENDER => object(arguments, name)
            .map(|a| Plan::Text(format!("dashboard-render {}", Value::Object(a)))),
        SESSIONS => sessions_plan(arguments, calendar),
        SUMMARY => summary_plan(arguments, calendar),
        RECOMMENDATIONS => calendar
            .request_days(Period::Last30Days)
            .map(|days| Plan::Whole(format!("recommendations {}", json!({ "days": days })))),
        SUGGESTIONS => object(arguments, name).and_then(|a| {
            let (offset, limit) = window(&a, MAX_LIMIT)?;
            Ok(Plan::Page {
                line: "suggestions-all".to_owned(),
                key: "suggestions",
                offset,
                limit,
            })
        }),
        SUGGESTION => object(arguments, name).and_then(|a| {
            let id = word(text(&a, "id", name)?, "id")?;
            let preview = a
                .get("option")
                .map(|_| {
                    text(&a, "option", name).map(|option| {
                        format!(
                            "suggestion-preview {}",
                            json!({ "id": id, "option": option })
                        )
                    })
                })
                .transpose()?;
            Ok(Plan::Suggestion { id, preview })
        }),
        CHATS => object(arguments, name).and_then(|a| {
            let (offset, limit) = window(&a, MAX_LIMIT)?;
            Ok(Plan::Page {
                line: "chat-list".to_owned(),
                key: "conversations",
                offset,
                limit,
            })
        }),
        CHAT => object(arguments, name).and_then(|a| {
            let conversation = word(text(&a, "conversation", name)?, "conversation")?;
            let (offset, limit) = window(&a, MAX_LIMIT)?;
            Ok(Plan::Chat {
                line: format!("chat-get {conversation}"),
                offset,
                limit,
            })
        }),
        _ => return None,
    };
    Some(plan)
}

fn period_of(arguments: &Map<String, Value>, tool: &str) -> Result<Period, String> {
    arguments
        .get("period")
        .cloned()
        .and_then(|p| serde_json::from_value(p).ok())
        .ok_or_else(|| format!("{tool} needs a period, as render_dashboard takes it"))
}

fn sessions_plan(arguments: &Value, calendar: &Calendar) -> Result<Plan, String> {
    let mut request = object(arguments, SESSIONS)?;
    let period = period_of(&request, SESSIONS)?;
    text(&request, "group", SESSIONS)?;
    request.remove("period");
    request.insert("days".to_owned(), json!(calendar.request_days(period)?));
    request.insert(
        "utc_offset_minutes".to_owned(),
        json!(calendar.utc_offset_minutes()?),
    );
    Ok(Plan::Whole(format!(
        "dashboard-sessions {}",
        Value::Object(request)
    )))
}

fn summary_plan(arguments: &Value, calendar: &Calendar) -> Result<Plan, String> {
    let mut request = object(arguments, SUMMARY)?;
    let day = calendar.request_day(text(&request, "day", SUMMARY)?)?;
    request.insert("day".to_owned(), day);
    Ok(Plan::Whole(format!(
        "dashboard-summary {}",
        Value::Object(request)
    )))
}

/// The reply line read as JSON, or the reason it is not an answer.
fn json_of(reply: &str) -> Result<Value, String> {
    let value: Value =
        serde_json::from_str(reply).map_err(|_| crate::mcp::UNREADABLE.to_owned())?;
    match value["error"].as_str() {
        Some(reason) => Err(reason.to_owned()),
        None => Ok(value),
    }
}

/// `value` as the answer, or [`TOO_LONG`] when it does not fit [`MAX_ANSWER`].
fn fitted(value: &Value) -> Result<String, String> {
    let text = value.to_string();
    if text.chars().count() > MAX_ANSWER {
        Err(TOO_LONG.to_owned())
    } else {
        Ok(text)
    }
}

/// `text` cut to fit [`MAX_ANSWER`], the cut marked.
fn cut_text(text: &str) -> String {
    if text.chars().count() > MAX_ANSWER {
        text.chars()
            .take(MAX_ANSWER - VALUE_CUT.len())
            .collect::<String>()
            + VALUE_CUT
    } else {
        text.to_owned()
    }
}

/// One page of `items`, each text cut at `text_limit`, with one item fewer until the page fits
/// [`MAX_ANSWER`] or holds one item.
fn page(items: Vec<Value>, key: &str, offset: usize, limit: usize, text_limit: usize) -> Value {
    let total = items.len();
    let mut shown: Vec<Value> = items.into_iter().skip(offset).take(limit).collect();
    for item in &mut shown {
        cut_at(item, text_limit);
    }
    loop {
        let end = offset.saturating_add(shown.len());
        let answer = json!({ key: &shown, "total": total, "offset": offset, "next_offset": (end < total).then_some(end) });
        if shown.len() <= 1 || fitted(&answer).is_ok() {
            return answer;
        }
        shown.pop();
    }
}

/// The answer of `plan`: the text the model reads, or the reason it gets none.
///
/// # Errors
/// The reason: the agent refused, is not running, its reply could not be read, or the answer is
/// JSON longer than [`MAX_ANSWER`].
pub fn run(plan: Plan, ask: &dyn Fn(&str) -> Result<String, String>) -> Result<String, String> {
    match plan {
        Plan::Text(line) => json_of(&ask(&line)?)?["text"]
            .as_str()
            .map(cut_text)
            .ok_or_else(|| crate::mcp::UNREADABLE.to_owned()),
        Plan::Memory(line) => {
            let reply = ask(&line)?;
            json_of(&reply)?;
            Ok(reply)
        }
        Plan::Whole(line) => {
            let mut value = json_of(&ask(&line)?)?;
            cut_at(&mut value, VALUE_LIMIT);
            fitted(&value)
        }
        Plan::Page {
            line,
            key,
            offset,
            limit,
        } => {
            let mut value = json_of(&ask(&line)?)?;
            let Value::Array(items) = value[key].take() else {
                return Err(crate::mcp::UNREADABLE.to_owned());
            };
            fitted(&page(items, key, offset, limit, VALUE_LIMIT))
        }
        Plan::Chat {
            line,
            offset,
            limit,
        } => {
            let reply = ask(&line)?;
            let mut messages = Vec::new();
            for record in reply.lines() {
                let record = json_of(record)?;
                // The calls of the tools are stored for the model; the chat shows their lines.
                if record["kind"] == "turn" {
                    messages.push(record);
                }
            }
            fitted(&page(messages, "messages", offset, limit, MESSAGE_LIMIT))
        }
        Plan::Suggestion { id, preview } => {
            let mut all = json_of(&ask("suggestions-all")?)?;
            let Value::Array(suggestions) = all["suggestions"].take() else {
                return Err(crate::mcp::UNREADABLE.to_owned());
            };
            let mut suggestion = suggestions
                .into_iter()
                .find(|s| s["id"] == id.as_str())
                .ok_or("there is no suggestion with this id")?;
            cut_at(&mut suggestion, VALUE_LIMIT);
            let mut answer = json!({ "suggestion": suggestion });
            if let Some(line) = preview {
                answer["run_would_use"] = json_of(&ask(&line)?)?;
            }
            fitted(&answer)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn calendar() -> Calendar {
        use chrono::TimeZone;
        // 2026-11-18 is a Wednesday; +01:00 puts each midnight at 23:00Z the evening before.
        let zone = chrono::FixedOffset::east_opt(3600).unwrap();
        Calendar::at(&zone.with_ymd_and_hms(2026, 11, 18, 10, 0, 0).unwrap())
    }

    fn planned(name: &str, arguments: &Value) -> Result<Plan, String> {
        plan(name, arguments, &calendar()).unwrap()
    }

    fn answered(plan: Plan, replies: &[(&str, &str)]) -> (Result<String, String>, Vec<String>) {
        let asked = Mutex::new(Vec::new());
        let ask = |line: &str| {
            asked.lock().unwrap().push(line.to_owned());
            replies
                .iter()
                .find(|(command, _)| line.starts_with(command))
                .map(|(_, reply)| (*reply).to_owned())
                .ok_or_else(|| format!("nothing answers {line}"))
        };
        let answer = run(plan, &ask);
        (answer, asked.into_inner().unwrap())
    }

    #[test]
    fn the_sessions_of_a_group_are_asked_for_the_days_of_the_period_in_the_zone_of_the_clock() {
        let Plan::Whole(line) = planned(
            SESSIONS,
            &json!({ "period": "today", "group_by": "project", "group": "construct", "limit": 5 }),
        )
        .unwrap() else {
            panic!("the sessions are one reply")
        };
        let (command, request) = line.split_once(' ').unwrap();
        assert_eq!(command, "dashboard-sessions");
        assert_eq!(
            serde_json::from_str::<Value>(request).unwrap(),
            json!({
                "group_by": "project",
                "group": "construct",
                "limit": 5,
                "days": [{ "label": "2026-11-18", "start": "2026-11-17T23:00:00Z", "end": "2026-11-18T23:00:00Z" }],
                "utc_offset_minutes": 60
            })
        );
        let Plan::Whole(week) = planned(
            SESSIONS,
            &json!({ "period": "last_week", "group_by": "ticket", "group": "T-1" }),
        )
        .unwrap() else {
            panic!("the sessions are one reply")
        };
        let request: Value = serde_json::from_str(week.split_once(' ').unwrap().1).unwrap();
        let labels: Vec<&str> = request["days"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels.first(), Some(&"2026-11-09"));
        assert_eq!(labels.len(), 7);
    }

    #[test]
    fn a_summary_is_asked_for_one_day_that_the_tracker_counts() {
        let Plan::Whole(line) =
            planned(SUMMARY, &json!({ "day": "2026-11-16", "sessions": "all" })).unwrap()
        else {
            panic!("a summary is one reply")
        };
        let request: Value =
            serde_json::from_str(line.strip_prefix("dashboard-summary ").unwrap()).unwrap();
        assert_eq!(
            request,
            json!({ "sessions": "all", "day": { "label": "2026-11-16", "start": "2026-11-15T23:00:00Z", "end": "2026-11-16T23:00:00Z" } })
        );
        let Plan::Whole(today) = planned(SUMMARY, &json!({ "day": "today" })).unwrap() else {
            panic!("a summary is one reply")
        };
        assert!(today.contains(r#""label":"2026-11-18""#), "{today}");
        // A day the tracker does not count, and none at all, are refused here.
        assert!(planned(SUMMARY, &json!({ "day": "2025-01-01" })).is_err());
        assert!(planned(SUMMARY, &json!({})).is_err());
    }

    #[test]
    fn the_recommendations_are_asked_for_the_last_30_days() {
        let Plan::Whole(line) = planned(RECOMMENDATIONS, &Value::Null).unwrap() else {
            panic!("the recommendations are one reply")
        };
        let request: Value =
            serde_json::from_str(line.strip_prefix("recommendations ").unwrap()).unwrap();
        let days = request["days"].as_array().unwrap();
        assert_eq!(days.len(), 30);
        assert_eq!(days[0]["label"], "2026-10-20");
        assert_eq!(days[29]["label"], "2026-11-18");
    }

    #[test]
    fn a_call_without_what_it_needs_is_refused_before_the_agent_is_asked() {
        for (name, arguments) in [
            (SESSIONS, json!({ "group_by": "project", "group": "x" })),
            (
                SESSIONS,
                json!({ "period": "yesterday", "group_by": "project", "group": "x" }),
            ),
            (
                SESSIONS,
                json!({ "period": "today", "group_by": "project" }),
            ),
            (SUGGESTION, json!({})),
            (SUGGESTION, json!({ "id": "s1", "option": "" })),
            (CHAT, json!({})),
            (CHAT, json!({ "conversation": "c1\nchat-send {}" })),
            (CHATS, json!({ "limit": "ten" })),
            (CHATS, json!({ "limit": 0 })),
            (SUGGESTIONS, json!({ "limit": MAX_LIMIT + 1 })),
            (RENDER, json!("last week")),
        ] {
            assert!(planned(name, &arguments).is_err(), "{name} {arguments}");
        }
        assert!(plan("chat-send", &json!({}), &calendar()).is_none());
    }

    /// Every command a tool asks the agent, with arguments that reach each of its branches.
    fn every_command() -> Vec<String> {
        let calls = [
            (RENDER, json!({ "period": "today", "group_by": "project" })),
            (
                SESSIONS,
                json!({ "period": "today", "group_by": "project", "group": "x" }),
            ),
            (SUMMARY, json!({ "day": "today" })),
            (RECOMMENDATIONS, json!({})),
            (SUGGESTIONS, json!({})),
            (SUGGESTION, json!({ "id": "s1", "option": "run" })),
            (CHATS, json!({})),
            (CHAT, json!({ "conversation": "c1" })),
        ];
        let mut lines = Vec::new();
        for (name, arguments) in calls {
            let plan = planned(name, &arguments).unwrap();
            let (_, asked) = answered(
                plan,
                &[("suggestions-all", r#"{"suggestions":[{"id":"s1"}]}"#)],
            );
            lines.extend(asked);
        }
        lines
    }

    #[test]
    fn no_tool_asks_a_command_that_changes_something() {
        let commands: Vec<String> = every_command()
            .iter()
            .map(|l| l.split(' ').next().unwrap().to_owned())
            .collect();
        assert_eq!(
            commands,
            [
                "dashboard-render",
                "dashboard-sessions",
                "dashboard-summary",
                "recommendations",
                "suggestions-all",
                "suggestions-all",
                "suggestion-preview",
                "chat-list",
                "chat-get",
            ]
        );
    }

    #[test]
    fn the_tools_are_listed_with_the_arguments_of_render_dashboard_and_only_read() {
        let tools = tools();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                RENDER,
                SESSIONS,
                SUMMARY,
                RECOMMENDATIONS,
                SUGGESTIONS,
                SUGGESTION,
                CHATS,
                CHAT
            ]
        );
        assert!(
            tools
                .iter()
                .all(|t| t["annotations"]["readOnlyHint"] == true)
        );
        let closed: Vec<bool> = tools
            .iter()
            .map(|t| t["annotations"]["openWorldHint"] == false)
            .collect();
        // The recommendations may ask a model to word the cards; every other tool reads the app.
        assert_eq!(closed, [true, true, true, false, true, true, true, true]);
        let (_, render) = render_schema().unwrap();
        let sessions = &tools[1]["inputSchema"];
        assert_eq!(
            sessions["properties"]["group_by"],
            render["properties"]["group_by"]
        );
        assert_eq!(
            sessions["properties"]["period"],
            render["properties"]["period"]
        );
        assert_eq!(sessions["properties"]["limit"]["maximum"], MAX_PAGE);
        // The summary of a day is of AI sessions only, so it does not offer the source.
        assert!(
            tools[2]["inputSchema"]["properties"]
                .get("source")
                .is_none()
        );
        // The person's render_dashboard is told the tool file's text up to the dashboard file.
        let (file, _) = render_schema().unwrap();
        let own = tools[0]["description"].as_str().unwrap();
        assert!(file.starts_with(own) && own.len() < file.len(), "{own}");
    }

    #[test]
    fn a_list_is_answered_a_page_at_a_time_and_says_where_the_next_starts() {
        let reply = json!({ "conversations": (0..5).map(|i| json!({ "conversation": format!("c{i}") })).collect::<Vec<_>>() }).to_string();
        let plan = planned(CHATS, &json!({ "offset": 1, "limit": 2 })).unwrap();
        let (answer, asked) = answered(plan, &[("chat-list", &reply)]);
        assert_eq!(asked, ["chat-list"]);
        let page: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        assert_eq!(
            page,
            json!({ "conversations": [{ "conversation": "c1" }, { "conversation": "c2" }], "total": 5, "offset": 1, "next_offset": 3 })
        );
        // The most is allowed.
        assert_eq!(
            planned(SUGGESTIONS, &json!({ "limit": MAX_LIMIT })).unwrap(),
            Plan::Page {
                line: "suggestions-all".to_owned(),
                key: "suggestions",
                offset: 0,
                limit: MAX_LIMIT
            }
        );
    }

    #[test]
    fn a_page_of_long_texts_is_cut_and_shrinks_until_it_fits_the_answer() {
        let long = "w".repeat(MESSAGE_LIMIT * 2);
        let reply: String = (0..MAX_LIMIT)
            .map(|_| {
                json!({ "kind": "turn", "role": "assistant", "time": "t", "text": long })
                    .to_string()
                    + "\n"
            })
            .collect();
        let plan = planned(CHAT, &json!({ "conversation": "c1", "limit": MAX_LIMIT })).unwrap();
        let (answer, _) = answered(plan, &[("chat-get", &reply)]);
        let answer = answer.unwrap();
        assert!(answer.chars().count() <= MAX_ANSWER, "{}", answer.len());
        let page: Value = serde_json::from_str(&answer).unwrap();
        let messages = page["messages"].as_array().unwrap();
        assert_eq!(
            messages[0]["text"].as_str().unwrap().chars().count(),
            MESSAGE_LIMIT + VALUE_CUT.len()
        );
        assert!(messages.len() < MAX_LIMIT);
        assert_eq!(page["next_offset"], messages.len());
    }

    #[test]
    fn a_page_whose_items_fit_and_whose_answer_does_not_loses_an_item() {
        // Items whose list is the limit exactly: the fields around it make the answer longer.
        let item = |text: String| json!({ "text": text });
        let one = item(String::new()).to_string().len();
        let text = "a".repeat((MAX_ANSWER - "[,]".len()) / 2 - one);
        let items = vec![item(text.clone()), item(text)];
        let list = Value::Array(items.clone()).to_string().len();
        let shown = page(items, "messages", 0, 2, MAX_ANSWER);
        assert!(list <= MAX_ANSWER, "{list}");
        assert_eq!(shown["messages"].as_array().unwrap().len(), 1);
        assert_eq!(shown["next_offset"], 1);
        assert!(fitted(&shown).is_ok());
    }

    #[test]
    fn one_item_longer_than_the_answer_is_refused_and_not_cut_into_broken_json() {
        let facts: Vec<Value> = (0..40)
            .map(|i| json!({ "fact": i, "text": "f".repeat(VALUE_LIMIT) }))
            .collect();
        let all = json!({ "suggestions": [{ "id": "s1", "facts": facts }] }).to_string();
        let (answer, _) = answered(
            planned(SUGGESTION, &json!({ "id": "s1" })).unwrap(),
            &[("suggestions-all", &all)],
        );
        assert_eq!(answer.unwrap_err(), TOO_LONG);
    }

    #[test]
    fn a_chat_gives_its_messages_and_not_the_calls_stored_for_the_model() {
        let reply = [
            json!({ "kind": "turn", "role": "user", "time": "1", "text": "how long on construct?" }),
            json!({ "kind": "toolcall", "hidden": true, "time": "2", "call_id": "a", "name": "render_dashboard", "arguments": "{}" }),
            json!({ "kind": "turn", "role": "tool", "time": "2", "text": "Looked at your dashboard" }),
            json!({ "kind": "turn", "role": "assistant", "time": "3", "text": "5 hours" }),
        ]
        .map(|v| v.to_string())
        .join("\n");
        let (answer, asked) = answered(
            planned(CHAT, &json!({ "conversation": "c1" })).unwrap(),
            &[("chat-get", &reply)],
        );
        assert_eq!(asked, ["chat-get c1"]);
        let page: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        let roles: Vec<&str> = page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "tool", "assistant"]);
        // An unknown conversation is the agent's reason.
        let (refused, _) = answered(
            planned(CHAT, &json!({ "conversation": "nope" })).unwrap(),
            &[("chat-get", r#"{"error":"unknown conversation"}"#)],
        );
        assert_eq!(refused.unwrap_err(), "unknown conversation");
    }

    #[test]
    fn a_suggestion_is_found_by_its_id_and_its_option_adds_what_the_run_would_use() {
        let all = json!({ "suggestions": [{ "id": "s1", "state": "open" }, { "id": "s2", "state": "closed" }] }).to_string();
        let preview = r#"{"uses":{"skills":["deploy"],"preferences":[]},"folder":"/work/api","generic":false}"#;
        let (answer, asked) = answered(
            planned(SUGGESTION, &json!({ "id": "s1", "option": "run" })).unwrap(),
            &[("suggestions-all", &all), ("suggestion-preview", preview)],
        );
        assert_eq!(
            asked,
            [
                "suggestions-all",
                r#"suggestion-preview {"id":"s1","option":"run"}"#
            ]
        );
        assert_eq!(
            serde_json::from_str::<Value>(&answer.unwrap()).unwrap(),
            json!({ "suggestion": { "id": "s1", "state": "open" }, "run_would_use": { "uses": { "skills": ["deploy"], "preferences": [] }, "folder": "/work/api", "generic": false } })
        );
        let (missing, asked) = answered(
            planned(SUGGESTION, &json!({ "id": "s9" })).unwrap(),
            &[("suggestions-all", &all)],
        );
        assert_eq!(asked, ["suggestions-all"]);
        assert!(missing.is_err());
    }

    #[test]
    fn the_render_text_and_a_whole_reply_with_its_texts_cut_are_the_answers() {
        let (text, _) = answered(
            Plan::Text("dashboard-render {}".to_owned()),
            &[("dashboard-render", r#"{"text":"Total: 1 h"}"#)],
        );
        assert_eq!(text.unwrap(), "Total: 1 h");
        let long = "x".repeat(VALUE_LIMIT + 10);
        let reply =
            json!({ "ok": true, "state": "done", "cards": [{ "reason": long }] }).to_string();
        let (whole, _) = answered(
            Plan::Whole("recommendations {}".to_owned()),
            &[("recommendations", &reply)],
        );
        let whole: Value = serde_json::from_str(&whole.unwrap()).unwrap();
        assert_eq!(whole["state"], "done");
        assert!(
            whole["cards"][0]["reason"]
                .as_str()
                .unwrap()
                .ends_with(VALUE_CUT)
        );
    }
}
