//! The labels of the sessions, made by the agent itself.
//!
//! Every few minutes [`Labeller::pass`] takes the sessions of the person that have no label yet,
//! asks the model about each one on its own (one call at a time, a plain chat completion with no
//! tools), and keeps the answer in `labels.json` of the workspace, which the feed reads next to
//! the `findings.json` of the setup. A session the setup labelled is not asked again, and nor is
//! one the model has answered for: a session is labelled once, as it was when it had been quiet
//! for [`QUIET_MINUTES`], and a later turn does not ask again. When the list of activities or the
//! rules of the labels change ([`LIST_VERSION`]), a session of the last [`DAYS`] days is asked
//! again when the model answered for it under an earlier list, or when the setup's label has an
//! activity the list no longer holds; the new answer replaces the old label. A list that changes only
//! the labels of a folder that names no project ([`SAME_FOR_A_REPOSITORY`]) leaves the answers for
//! a repository or a chat app as they are, and one that changes only how a long part is cut
//! ([`WINDOWS_FROM`]) leaves the answers for a session with no such part as they are; one that changes
//! only what is taken for, or told of, the tickets of a task ([`TICKETS_FROM`]) leaves the answers for a session
//! whose assistant names no ticket.
//!
//! The time follows the labels only as far as they say when: a task of a whole session takes
//! every minute of it, and the tasks of one part share the minutes of the part equally. So a
//! session is asked about part by part ([`session_parts`]): each day, cut again where it was quiet
//! for [`GAP_MINUTES`], and a part that runs on for [`WINDOW_MINUTES`] or more is cut again into
//! windows of about that length, each asked about with its own turns, so a session of many hours
//! and many pieces of work has tasks that hold their own hours. The window after another is told
//! the names of the one before, to write the same name for the same work. What the setup labelled
//! as a whole is not the labeller's to leave alone when the session is of several parts: the
//! labeller's tasks, which hold their parts, are the ones the feed counts then
//! ([`super::findings::Findings::with_labels`]).
//!
//! The instruction is the one the setup gives for the labels; the session is an excerpt of the
//! person's own turns, and of the assistant's only what it said of tickets, since the number of a
//! ticket made in the session is nowhere else ([`crate::session_files::excerpt`]), with the projects
//! and the products the person's profile holds ([`Profile`]) and the products earlier labels named: the model gives each
//! task the profile's project it is for, so the Time tracker counts the work under it rather than
//! the working folder, which work in a chat app does not have, and writes a product the way it was
//! written before. A session labelled while the profile could not be read is asked again once it
//! can be. A session that ran unattended, with no
//! turn a person wrote, is never sent, nor one that is still being written. The sessions are those
//! of the collected tools and of the app's own chat. The collection switches of Settings are the
//! off switch: a source that is off is not read, and the chat is off while collection is. The text
//! of a session is in no log line.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use connectors::{Author, Record, Role, compare_times};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::assign::{self, Place};
use super::feed::{FINDINGS_FILE, Feed};
use super::tasks::{self, Task, Tasks};
use crate::chat::setup::LABELLING;
use crate::dashboard_document::MAX_BYTES;
use crate::records::FileSink;
use crate::settings::{Settings, TOOLS};
use crate::spend::Spend;
use crate::vault::checkpoint::Slot;
use crate::workspace::{Error, Workspace};

mod history;

/// The file of the labels in the workspace.
pub const LABELS_FILE: &str = "labels.json";
/// The most sessions one pass asks about, so a first run over a week does not hold the model.
pub const PER_PASS: usize = 40;
/// The most characters of a session sent to the model.
pub const MAX_SESSION: usize = 17_500;
/// Refusals in a row that end a pass without charging any session.
const MAX_REFUSED_IN_A_ROW: usize = 3;
/// Unreadable answers a session gets before it is left alone until the agent starts again.
pub const MAX_FAILURES: u32 = 3;

/// How far back the sessions are taken, in days.
pub const DAYS: i64 = 30;
/// The version of the list of activities and the rules the labels follow, kept with each answer.
/// Change it when they change: the sessions of the last [`DAYS`] days answered for under an
/// earlier one are then asked again. An answer with no version was made under the first.
pub const LIST_VERSION: u64 = 8;
/// The earliest list whose answers still stand for a session in a repository or a chat app: the
/// lists after it changed only the labels of a folder that names no project, how a long part is cut
/// ([`WINDOWS_FROM`]), and what is taken for, or told of, the tickets of a task ([`TICKETS_FROM`]).
const SAME_FOR_A_REPOSITORY: u64 = 4;
/// The earliest list whose answers still stand for a session in a folder that names no project:
/// the one that began to label such a folder's work by a project of its own.
const NO_PROJECT_FROM: u64 = 5;
/// The list that cut a part that runs long into windows ([`WINDOW_MINUTES`]). An answer under an
/// earlier one stands only for a session none of whose parts are cut so, whatever its folder: a
/// part is the same as before when it is not cut, and the time of a part that is has to be asked
/// again.
const WINDOWS_FROM: u64 = 6;
/// The list that began to tell the model of every ticket the assistant names, where before it was
/// told of those of six turns at most (and before that, of none). An answer under an earlier one
/// stands only for a session whose assistant names no ticket: the model was not told of them all.
const TICKETS_FROM: u64 = 8;
/// How long a session is quiet before it is labelled, so it is not labelled half done.
const QUIET_MINUTES: i64 = 10;
/// How long a session goes on before it is labelled without waiting for the quiet.
const GOING_MINUTES: i64 = 30;
/// How much a session still going grows after its label before it is labelled again.
const GROWN_MINUTES: i64 = 60;
/// How long a session is quiet before its next records make a new part of it.
const GAP_MINUTES: i64 = 60;
/// How long a part runs before the next turn of the person starts a new window of it: the tasks of
/// a window share its minutes, so a longer stretch would give them each an equal share of hours
/// they were not done in.
const WINDOW_MINUTES: i64 = 90;
/// How often a pass runs.
const EVERY: Duration = Duration::from_mins(5);
/// The passes that wait for the profile before the sessions are labelled without it.
const PROFILE_WAITS: u32 = 3;
/// The most projects, and the most products, given to the model.
pub const MAX_KNOWN: usize = 200;

/// What came of a call for a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The text of the model's answer.
    Text(String),
    /// The model refused this session: a request it will not take (too long, filtered) or an
    /// answer with no text. Another try gives the same.
    Refused,
    /// There is no answer for any session now: the model is not set up, rejects the key, is
    /// unreachable or is overloaded.
    Unavailable,
}

/// The names the profile holds in the work space: the model picks a task's project from them and
/// writes a product the way they do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub projects: Vec<String>,
    pub products: Vec<String>,
    /// The names earlier labels gave to the work of folders that name no project, which the model
    /// reuses for the same work.
    pub named: Vec<String>,
}

/// The person's profile, read on each pass.
#[async_trait]
pub trait Profile: Send + Sync {
    /// `None` while the profile cannot be read.
    async fn read(&self) -> Option<Known>;
}

/// The work projects and products of a profile body as the Construct host answers it, each once,
/// at most [`MAX_KNOWN`] of each; `None` when the body is no profile.
#[must_use]
pub fn profile_known(body: &[u8]) -> Option<Known> {
    let root: Value = serde_json::from_slice(body).ok()?;
    let mut known = Known::default();
    for category in root.get("categories")?.as_array()? {
        let list = match category.get("entity_kind").and_then(Value::as_str) {
            Some("project") => &mut known.projects,
            Some("product") => &mut known.products,
            _ => continue,
        };
        for fact in category
            .get("facts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let value = fact.get("value");
            if value.and_then(|v| v.get("space")).and_then(Value::as_str) == Some("personal") {
                continue;
            }
            let name = tasks::short(
                value
                    .and_then(|v| v.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            );
            add_known(list, name);
        }
    }
    Some(known)
}

/// Adds `name` to `list` unless it is empty, already there in any case, or the list is full.
fn add_known(list: &mut Vec<String>, name: String) {
    if !name.is_empty()
        && !list.iter().any(|one| one.eq_ignore_ascii_case(&name))
        && list.len() < MAX_KNOWN
    {
        list.push(name);
    }
}

/// The profile the Construct host keeps.
pub struct HostProfile {
    link: crate::chat::Link,
    client: reqwest::Client,
}

impl HostProfile {
    #[must_use]
    pub fn new(link: crate::chat::Link) -> Self {
        Self {
            link,
            client: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl Profile for HostProfile {
    async fn read(&self) -> Option<Known> {
        let connection = self.link.get()?;
        let read = self
            .client
            .get(connection.profile_url())
            .bearer_auth(&connection.token)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .ok()?;
        if read.status() != reqwest::StatusCode::OK {
            return None;
        }
        profile_known(&read.bytes().await.ok()?)
    }
}

/// What answers a plain chat completion: the model of the person, whatever the harness.
#[async_trait]
pub trait Ask: Send + Sync {
    async fn ask(&self, system: &str, user: &str) -> Answer;
}

/// The body of the request for a label: a chat completion with no tools. The gateway sets the
/// model of the person, whatever `model` says.
#[must_use]
pub fn request_body(model: &str, system: &str, user: &str) -> Value {
    json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user },
        ],
    })
}

/// The text of the first choice of a chat completion.
#[must_use]
pub fn reply_text(reply: &Value) -> Option<&str> {
    reply.pointer("/choices/0/message/content")?.as_str()
}

/// The name of the request parameter that a 400 says the model does not support, when the error
/// is `OpenAI`'s `unsupported_parameter` or `unsupported_value` (its `param`), or its message names a
/// parameter of `body` as not supported. Only a parameter the request carries beyond `model` and
/// `messages` counts: those two are the request itself.
fn unsupported_parameter(error: &Value, body: &Value) -> Option<String> {
    let error = error.get("error").unwrap_or(error);
    let code = error.get("code").and_then(Value::as_str).unwrap_or("");
    let message = error.get("message").and_then(Value::as_str).unwrap_or("");
    let removable = |name: &str| name != "model" && name != "messages" && body.get(name).is_some();
    if matches!(code, "unsupported_parameter" | "unsupported_value")
        && let Some(param) = error.get("param").and_then(Value::as_str)
    {
        return removable(param).then(|| param.to_owned());
    }
    let lower = message.to_lowercase();
    if !(lower.contains("unsupported") || lower.contains("not supported")) {
        return None;
    }
    body.as_object()?
        .keys()
        .find(|name| removable(name) && message.contains(name.as_str()))
        .cloned()
}

/// Asks with `body`. A 400 that names a parameter of the request as not supported is asked once
/// more without it, and is no refusal of the session; any other 400 is.
pub async fn ask_with_body(gateway: &crate::model::ModelGateway, mut body: Value) -> Answer {
    let mut retried = false;
    loop {
        let (status, bytes) = match post(gateway, &body).await {
            Ok(answer) => answer,
            Err(answer) => return answer,
        };
        if status.is_success() {
            // A body that is not JSON is not a model's answer: the address is wrong.
            let Ok(reply) = serde_json::from_slice::<Value>(&bytes) else {
                return Answer::Unavailable;
            };
            return reply_text(&reply)
                .map_or(Answer::Refused, |text| Answer::Text(text.to_owned()));
        }
        if status.as_u16() == 400 && !retried {
            let error = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
            if let Some(param) = unsupported_parameter(&error, &body) {
                body.as_object_mut().map(|object| object.remove(&param));
                retried = true;
                continue;
            }
        }
        // A request the model will not take (too long, filtered) is this session's. The key, the
        // quota, the address and the server's health are every session's. A wrong model name is a
        // 400 too, which the pass tells by the same refusal coming session after session.
        return if matches!(status.as_u16(), 400 | 413 | 422) {
            Answer::Refused
        } else {
            Answer::Unavailable
        };
    }
}

/// One call to the gateway: the status and the body of the answer, or what no answer comes to.
async fn post(
    gateway: &crate::model::ModelGateway,
    body: &Value,
) -> Result<(http::StatusCode, bytes::Bytes), Answer> {
    use http::{Method, Request};
    use oagw_sdk::{Body, ServiceGatewayClientV1};
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("/{}", crate::model::UPSTREAM_ALIAS))
        .header("content-type", "application/json")
        .body(Body::Bytes(body.to_string().into()))
        .map_err(|_| Answer::Unavailable)?;
    let response = gateway
        .proxy_request(toolkit_security::SecurityContext::anonymous(), request)
        .await
        .map_err(|_| Answer::Unavailable)?;
    let status = response.status();
    let bytes = response.into_body().into_bytes().await;
    if status.is_success() {
        return bytes
            .map(|bytes| (status, bytes))
            .map_err(|_| Answer::Unavailable);
    }
    // The body of a refusal only tells which parameter; a refusal stands without it.
    Ok((status, bytes.unwrap_or_default()))
}

#[async_trait]
impl Ask for crate::model::ModelGateway {
    async fn ask(&self, system: &str, user: &str) -> Answer {
        ask_with_body(
            self,
            request_body(crate::model::UPSTREAM_ALIAS, system, user),
        )
        .await
    }
}

/// The agent's own gateway to the model of the person for `flow`: My model, or Claude Code when
/// that is the harness. `None` when the HTTP client cannot be built.
#[must_use]
pub fn gateway(
    settings: &Settings,
    state: &crate::model::ModelState,
    flow: crate::model::Flow,
) -> Option<crate::model::ModelGateway> {
    crate::model::ModelGateway::new(settings.clone(), state.clone())
        .ok()
        .map(|gateway| gateway.with_flow(flow).with_data_claude())
}

/// The system text: the instruction of the setup for the labels and the common list, as the
/// evaluation (`tests/activity_eval.rs`) gives them to the model.
#[must_use]
pub fn system_text() -> String {
    format!(
        "You label the sessions of a person's work. {LABELLING}\nThe file `activities.json` is:\n{}\n\
         Each task has also `project`: the project of the person's profile the work is for, written \
         exactly as the list of the profile's projects after the session gives it, and only when the \
         session shows the work is for it; when none of them fits, leave it out, never make one up. \
         Only when the text after the session says the session ran in a folder that names no \
         project, and none of the profile's projects fits, give `project` a short name of the \
         project the work is for: a few words, never a task, a ticket, a link or a folder; write a \
         name given there exactly as given when it is that work, and leave `project` out when the \
         session is no project's work. \
         `product` is the name of a product, never a link, a ticket, a pull request or a folder; when \
         it is one of the known products listed after the session, write it exactly as listed, also \
         when the session spells it another way, and a new name only when none of them is it.\n\
         The session below is what the history file holds, in short. Give the `tasks` for it.",
        super::common::TEXT
    )
}

/// The user text: the session and the way to answer.
#[must_use]
pub fn user_text(session: &str) -> String {
    user_text_with(session, &Known::default(), Place::NoFolder)
}

/// Whether the work of a session in `place` takes a project the model names: its folder names
/// none.
fn names_project(place: Place) -> bool {
    matches!(place, Place::Plain | Place::Shared)
}

/// The user text with the projects of the person's profile, which the model picks from, the
/// known products, whose names it reuses, and, for a session in a folder that names no project,
/// the names given to such work before.
#[must_use]
pub fn user_text_with(session: &str, known: &Known, place: Place) -> String {
    user_text_after(session, known, place, &[])
}

/// The names of the tasks of a part, each once, in the order they come.
fn names_of(found: &[Task]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for task in found.iter().filter(|t| !t.name.is_empty()) {
        if !names.contains(&task.name) {
            names.push(task.name.clone());
        }
    }
    names
}

/// [`user_text_with`] for a part of a longer session that follows another: `before` holds the
/// names of the tasks of the part before it, and the model writes the same name for the same work
/// that goes on, so the tasks of the parts count as one.
#[must_use]
pub fn user_text_after(session: &str, known: &Known, place: Place, before: &[String]) -> String {
    let projects = if known.projects.is_empty() {
        "The profile has no projects: leave `project` out.".to_owned()
    } else {
        format!(
            "The projects of the profile, as a JSON list: {}",
            Value::from(known.projects.clone())
        )
    };
    let products = if known.products.is_empty() {
        "No product is known yet.".to_owned()
    } else {
        format!(
            "The known products, as a JSON list: {}",
            Value::from(known.products.clone())
        )
    };
    let folder = if !names_project(place) {
        String::new()
    } else if known.named.is_empty() {
        "\nThe session ran in a folder that names no project.".to_owned()
    } else {
        format!(
            "\nThe session ran in a folder that names no project. The names given to such work \
             before, as a JSON list: {}",
            Value::from(known.named.clone())
        )
    };
    let after = if before.is_empty() {
        String::new()
    } else {
        format!(
            "\nThis is a part of a longer session. The names of the tasks of the part before it, as a \
             JSON list: {}\nWhen the same work goes on here, write its name exactly as listed; \
             when this is other work, name it as usual.",
            Value::from(before.to_vec())
        )
    };
    format!(
        "{session}\n\n{projects}\n{products}{folder}{after}\n\nAnswer with only the JSON array that is \
         the `tasks` of this session, and nothing else."
    )
}

/// The tasks in the answer of the model for the session of `tool` and `id`, or `None` when the
/// answer holds no JSON array. A task is the model's, checked as the setup's are; the tool and the
/// session are set here, never read from the answer.
#[must_use]
pub fn read_answer(text: &str, tool: &str, id: &str) -> Option<Vec<Task>> {
    read_answer_with(text, tool, id, &Known::default(), Place::NoFolder)
}

/// The longest project name the model may give, in characters.
const MAX_NAMED: usize = 60;

/// Whether a product name is a link or a path rather than a name. A slash alone does not make a
/// path ("CI/CD", "A/B testing"): a path starts as one, holds a backslash, or is one word whose
/// part after its first slash is in lower case, as a folder or a repository is written
/// ("work/gears-rust"; the first letter may have been capitalized already).
fn is_no_product(name: &str) -> bool {
    let name = name.trim();
    let folder = name.split_once('/').is_some_and(|(_, rest)| {
        !name.contains(char::is_whitespace)
            && rest.chars().any(char::is_alphabetic)
            && rest == rest.to_lowercase()
    });
    let path = ["/", "~/", "./", "../"]
        .iter()
        .any(|start| name.starts_with(start))
        || name.contains('\\')
        || folder;
    name.contains("://") || name.starts_with("www.") || path
}

/// [`read_answer`] where a task's project is kept only when it is one of the known projects, and
/// a product that is a known one in another case takes the known spelling; a product that is a
/// link or a path is none. For a session in `place` whose folder names no project, a project the
/// model names, or else the product, is kept too, and a shared folder's work with neither is
/// [`assign::NO_PROJECT`].
#[must_use]
pub fn read_answer_with(
    text: &str,
    tool: &str,
    id: &str,
    known: &Known,
    place: Place,
) -> Option<Vec<Task>> {
    let start = text.find('[')?;
    let end = text.rfind(']')? + 1;
    let Value::Array(entries) = serde_json::from_str::<Value>(text.get(start..end)?).ok()? else {
        return None;
    };
    let entries: Vec<Value> = entries
        .into_iter()
        .filter_map(|entry| match entry {
            Value::Object(mut map) => {
                map.insert("tool".into(), tool.into());
                map.insert("session".into(), id.into());
                Some(Value::Object(map))
            }
            _ => None,
        })
        .collect();
    let found: Vec<Task> = tasks::parse(&json!({ "tasks": entries }))
        .into_values()
        .flatten()
        .map(|mut task| {
            let spelled = |list: &[String], name: &str| {
                list.iter()
                    .find(|one| one.eq_ignore_ascii_case(name.trim()))
                    .cloned()
            };
            // A known product is the person's own name for it, whatever it holds.
            task.product = match spelled(&known.products, &task.product) {
                Some(known) => known,
                None if is_no_product(&task.product) => String::new(),
                None => task.product,
            };
            // Where the folder names no project, the product names it when the model gave none.
            let named = match task.project.trim() {
                "" if names_project(place) => task.product.as_str(),
                named => named,
            };
            task.project = match spelled(&known.projects, named) {
                Some(profile) => profile,
                None if names_project(place)
                    && !named.is_empty()
                    && named.chars().count() <= MAX_NAMED
                    && !is_no_product(named) =>
                {
                    spelled(&known.named, named).unwrap_or_else(|| named.to_owned())
                }
                None => String::new(),
            };
            // A folder where work of every kind starts never names the project.
            if place == Place::Shared && task.project.is_empty() {
                assign::NO_PROJECT.clone_into(&mut task.project);
            }
            task
        })
        .collect();
    Some(found)
}

/// Adds to `known` the products the labels so far name, and the projects they named that the
/// profile does not have, for the model to reuse.
fn add_earlier(known: &mut Known, state: &State) {
    for product in state.products() {
        add_known(&mut known.products, product);
    }
    for project in state.projects() {
        let of_profile = known
            .projects
            .iter()
            .any(|one| one.eq_ignore_ascii_case(&project));
        if !of_profile && project != assign::NO_PROJECT {
            add_known(&mut known.named, project);
        }
    }
}

/// Whether the answer to a session in `place` is under an earlier list that still stands for it,
/// for the lists since change nothing there. A session with a part cut into windows (`windowed`)
/// stands only under the list that cut them.
fn earlier_stands(
    state: &State,
    key: &Key,
    place: Place,
    profile_read: bool,
    parts: &[Part],
) -> bool {
    let windowed = parts.iter().any(|part| part.window);
    state.answered.get(key).is_some_and(|a| {
        !a.current(profile_read)
            && a.stands_in(profile_read, place, ticketed(parts))
            && (!windowed || a.list >= WINDOWS_FROM)
    })
}

/// Whether the assistant names a ticket in a session of these parts.
fn ticketed(parts: &[Part]) -> bool {
    parts
        .iter()
        .any(|part| crate::session_files::assistant_names_a_ticket(&part.records))
}

/// Where a session ran, as far as its folder names its project.
fn place_of_session(records: &[Record]) -> Place {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    assign::place_of(folder_of(records), home.as_deref())
}

/// The working folder of a session: that of its first turn that has one, empty for a chat app.
fn folder_of(records: &[Record]) -> &str {
    records
        .iter()
        .find_map(|r| match r {
            Record::Turn(t) if !t.folder.is_empty() => Some(t.folder.as_str()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Whether the person wrote nothing in the session: it ran unattended, or has no turn of theirs.
fn unattended(records: &[Record]) -> bool {
    let mut users = records.iter().filter_map(|r| match r {
        Record::Turn(t) if t.role == Role::User => Some(t.author),
        _ => None,
    });
    !users.any(|author| author != Author::Unattended)
}

/// Whether `last` is at least [`GROWN_MINUTES`] after `answered`.
fn grown(answered: &str, last: &str) -> bool {
    match (
        super::rules::minute_number(answered),
        super::rules::minute_number(last),
    ) {
        (Some(a), Some(b)) => b - a >= GROWN_MINUTES,
        _ => false,
    }
}

/// Whether the session's first record is at least [`GOING_MINUTES`] before `now`.
fn going_for_a_while(records: &[Record], now: OffsetDateTime) -> bool {
    let Some(limit) = before(now, time::Duration::minutes(GOING_MINUTES)) else {
        return false;
    };
    records
        .iter()
        .map(Record::time)
        .min_by(|a, b| compare_times(a, b))
        .is_some_and(|first| compare_times(first, &limit).is_le())
}

/// A part of a session, labelled on its own.
struct Part {
    /// The minutes (as [`super::rules::minute_number`] counts them) the part starts and ends at;
    /// both 0 for a session of one part, which is labelled whole.
    from: i64,
    to: i64,
    records: Vec<Record>,
    /// Whether the part is a window of a longer stretch ([`WINDOW_MINUTES`]).
    window: bool,
}

/// Whether the record is a turn the person wrote.
fn is_own(record: &Record) -> bool {
    matches!(record, Record::Turn(t) if t.role == Role::User && t.author != Author::Unattended)
}

/// A stretch of records (each with its minute, in time order) cut into windows, each with its first
/// minute: the stretch is cut at a turn of the person once the window before it has run for
/// [`WINDOW_MINUTES`], so every window has a turn of the person and none is longer than that and the
/// wait for the next turn.
fn windows(stretch: Vec<(i64, Record)>) -> Vec<(i64, Vec<Record>)> {
    let mut cut: Vec<(i64, Vec<Record>)> = Vec::new();
    let mut with_turn = false;
    for (minute, record) in stretch {
        let own = is_own(&record);
        let full = cut
            .last()
            .is_some_and(|(start, _)| minute - start >= WINDOW_MINUTES);
        if cut.is_empty() || (own && with_turn && full) {
            cut.push((minute, Vec::new()));
            with_turn = false;
        }
        with_turn |= own;
        if let Some((_, window)) = cut.last_mut() {
            window.push(record);
        }
    }
    cut
}

/// The parts of a session to label one by one, each with the minutes it starts and ends at: each
/// day (in the computer's time zone) of the labelling window that holds a turn of the person, cut
/// again where the session was quiet for [`GAP_MINUTES`] or more, and cut again into windows where
/// a stretch ran on for [`WINDOW_MINUTES`] or more. The parts of a day cover it whole, from
/// midnight to midnight. A session of one such part is labelled whole, with no minutes.
fn session_parts(records: &[Record], since: &str) -> Vec<Part> {
    use chrono::TimeZone as _;
    let local = |record: &Record| {
        chrono::DateTime::parse_from_rfc3339(record.time())
            .ok()
            .map(|t| t.with_timezone(&chrono::Local))
    };
    let own = |stretch: &[(i64, Record)]| stretch.iter().any(|(_, r)| is_own(r));
    let mut days: BTreeMap<chrono::NaiveDate, Vec<(i64, Record)>> = BTreeMap::new();
    for record in records {
        if let Some(time) = local(record) {
            days.entry(time.date_naive())
                .or_default()
                .push((time.timestamp().div_euclid(60), record.clone()));
        }
    }
    let first_day = chrono::DateTime::parse_from_rfc3339(since)
        .ok()
        .map(|t| t.with_timezone(&chrono::Local).date_naive());
    let midnight = |day: chrono::NaiveDate| {
        day.and_hms_opt(0, 0, 0)
            .and_then(|start| chrono::Local.from_local_datetime(&start).earliest())
            .map(|t| t.timestamp().div_euclid(60))
    };
    let mut parts: Vec<Part> = Vec::new();
    let mut outside = false;
    for (day, mut held) in days {
        held.sort_by_key(|(minute, _)| *minute);
        // The day's records cut where the session was quiet.
        let mut pieces: Vec<Vec<(i64, Record)>> = Vec::new();
        let mut previous: Option<i64> = None;
        for (minute, record) in held {
            match pieces.last_mut() {
                Some(piece) if previous.is_some_and(|p| minute - p < GAP_MINUTES) => {
                    piece.push((minute, record));
                }
                _ => pieces.push(vec![(minute, record)]),
            }
            previous = Some(minute);
        }
        // A piece with no turn of the person joins the one before it.
        let mut joined: Vec<Vec<(i64, Record)>> = Vec::new();
        for piece in pieces {
            match joined.last_mut() {
                Some(before) if !own(&piece) => before.extend(piece),
                _ => joined.push(piece),
            }
        }
        joined.retain(|piece| own(piece));
        if joined.is_empty() {
            continue;
        }
        if first_day.is_some_and(|first| day < first) {
            outside = true;
            continue;
        }
        let (Some(start), Some(end)) = (midnight(day), day.succ_opt().and_then(midnight)) else {
            continue;
        };
        // Each piece that ran long is cut into windows; a window keeps whether it was cut.
        let mut cut: Vec<(i64, bool, Vec<Record>)> = Vec::new();
        for piece in joined {
            let held = windows(piece);
            let several = held.len() > 1;
            cut.extend(
                held.into_iter()
                    .map(|(minute, records)| (minute, several, records)),
            );
        }
        let count = cut.len();
        let starts: Vec<i64> = cut.iter().map(|(minute, ..)| *minute).collect();
        for (index, (_, window, records)) in cut.into_iter().enumerate() {
            let from = if index == 0 { start } else { starts[index] };
            let to = if index + 1 == count {
                end
            } else {
                starts[index + 1]
            };
            parts.push(Part {
                from,
                to,
                records,
                window,
            });
        }
    }
    if parts.len() < 2 && !outside {
        return vec![Part {
            from: 0,
            to: 0,
            records: records.to_vec(),
            window: false,
        }];
    }
    parts
}

/// Whether the parts hold the minutes they start and end at, so the tasks of each hold only their
/// part of the session, and not the whole.
fn spanned(parts: &[Part]) -> bool {
    parts.iter().any(|part| part.from != 0 || part.to != 0)
}

/// The tasks of the parts of a session in `place` that had ended when it was labelled last, under
/// a list that stands for it. A part is told by its minutes, so one that is cut otherwise now
/// (into windows) is not among them and is asked again.
fn ended_tasks(
    state: &State,
    key: &Key,
    profile_read: bool,
    place: Place,
    parts: &[Part],
) -> Vec<Task> {
    let Some(last) = state
        .answered
        .get(key)
        .filter(|a| a.stands_in(profile_read, place, ticketed(parts)))
        .and_then(|a| super::rules::minute_number(&a.last))
    else {
        return Vec::new();
    };
    state
        .tasks
        .get(key)
        .into_iter()
        .flatten()
        .filter(|t| t.to != 0 && t.to <= last)
        .cloned()
        .collect()
}

/// The time `back` before `now`, as the records write it.
fn before(now: OffsetDateTime, back: time::Duration) -> Option<String> {
    now.checked_sub(back)?
        .to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .ok()
}

type Key = (String, String);

/// What asking the model for the parts of a session came to.
enum Parts {
    Found(Vec<Task>),
    Skip,
    Stop,
}

/// What `labels.json` holds: the tasks, and for every session the model has answered for the time
/// of its last record, so the oldest can be dropped when the file is too long, and the
/// [`LIST_VERSION`] it was answered under.
#[derive(Default)]
struct State {
    tasks: Tasks,
    answered: BTreeMap<Key, Answered>,
}

struct Answered {
    last: String,
    list: u64,
    /// Whether the profile was read when the model answered; a session labelled without it is
    /// asked again once it can be read.
    profile: bool,
}

impl Answered {
    /// Whether the answer stands: given under this list, and with the profile when it can be read.
    fn current(&self, profile_read: bool) -> bool {
        self.list == LIST_VERSION && (self.profile || !profile_read)
    }

    /// Whether the answer stands for a session in `place`, where an answer under an earlier list
    /// can stand too; `ticketed` when the assistant names a ticket in it.
    fn stands_in(&self, profile_read: bool, place: Place, ticketed: bool) -> bool {
        let earliest = if ticketed {
            TICKETS_FROM
        } else if names_project(place) {
            NO_PROJECT_FROM
        } else {
            SAME_FOR_A_REPOSITORY
        };
        self.list >= earliest && (self.profile || !profile_read)
    }
}

impl State {
    /// The products the labels that still stand name, the most used first.
    fn products(&self) -> Vec<String> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (key, list) in &self.tasks {
            if self
                .answered
                .get(key)
                .is_some_and(|a| a.list >= SAME_FOR_A_REPOSITORY)
            {
                for task in list.iter().filter(|t| !t.product.is_empty()) {
                    *counts.entry(task.product.as_str()).or_default() += 1;
                }
            }
        }
        let mut order: Vec<(&str, usize)> = counts.into_iter().collect();
        order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        order.into_iter().map(|(name, _)| name.to_owned()).collect()
    }

    /// The projects the labels that still stand name, the most used first.
    fn projects(&self) -> Vec<String> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (key, list) in &self.tasks {
            if self
                .answered
                .get(key)
                .is_some_and(|a| a.list >= SAME_FOR_A_REPOSITORY)
            {
                for task in list.iter().filter(|t| !t.project.is_empty()) {
                    *counts.entry(task.project.as_str()).or_default() += 1;
                }
            }
        }
        let mut order: Vec<(&str, usize)> = counts.into_iter().collect();
        order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        order.into_iter().map(|(name, _)| name.to_owned()).collect()
    }

    fn parse(text: &str) -> Self {
        let root: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let answered = root
            .get("sessions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|e| {
                Some((
                    (
                        e.get("tool")?.as_str()?.to_owned(),
                        e.get("session")?.as_str()?.to_owned(),
                    ),
                    Answered {
                        last: e.get("last")?.as_str()?.to_owned(),
                        list: e.get("list").and_then(Value::as_u64).unwrap_or(1),
                        profile: e.get("profile").and_then(Value::as_bool) != Some(false),
                    },
                ))
            })
            .collect();
        Self {
            tasks: tasks::parse(&root),
            answered,
        }
    }

    /// The text of the file. When it would be over `max` bytes, the sessions whose last record
    /// is oldest are left out until it fits, except `keep`, the one just answered for: that
    /// answer is not refused, whatever its last record.
    fn text(&self, max: usize, keep: Option<&Key>) -> String {
        let mut order: Vec<&Key> = self
            .answered
            .keys()
            .filter(|key| Some(*key) != keep)
            .collect();
        order.sort_by(|a, b| compare_times(&self.answered[*a].last, &self.answered[*b].last));
        let mut dropped = 0;
        loop {
            let gone: BTreeSet<&Key> = order[..dropped].iter().copied().collect();
            let entries: Vec<Value> = self
                .tasks
                .iter()
                .filter(|(key, _)| !gone.contains(key))
                .flat_map(|((tool, session), list)| {
                    list.iter().map(move |t| {
                        let mut entry = json!({ "tool": tool, "session": session, "name": t.name,
                                "product": t.product, "activity": t.activity,
                                "ticket": t.tickets_json(), "epic": t.epic, "story": t.story,
                                "unclear": t.unclear });
                        if !t.project.is_empty() {
                            entry["project"] = json!(t.project);
                        }
                        if t.from != 0 || t.to != 0 {
                            entry["from"] = json!(t.from);
                            entry["to"] = json!(t.to);
                        }
                        entry
                    })
                })
                .collect();
            let sessions: Vec<Value> = self
                .answered
                .iter()
                .filter(|(key, _)| !gone.contains(key))
                .map(|((tool, session), answered)| {
                    let mut entry = json!({ "tool": tool, "session": session,
                            "last": answered.last, "list": answered.list });
                    if !answered.profile {
                        entry["profile"] = json!(false);
                    }
                    entry
                })
                .collect();
            let text = json!({ "tasks": entries, "sessions": sessions }).to_string();
            if text.len() <= max || dropped >= order.len() {
                return text;
            }
            // A tenth of what is left at a time, so a file far over the limit is not rebuilt for
            // each session.
            dropped += (order.len() - dropped).div_ceil(10);
        }
    }
}

/// What a pass did, as counts only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Sessions the model labelled.
    pub labelled: usize,
    /// Sessions the model answered for with no task.
    pub empty: usize,
    /// Sessions that ran unattended and were not sent.
    pub skipped: usize,
    /// Answers that held no task list.
    pub unreadable: usize,
    /// Sessions the model refused.
    pub refused: usize,
    /// Calls with no answer at all: the model is not set up, or unreachable.
    pub unanswered: usize,
}

/// The sessions of the person, labelled by the model one at a time.
pub struct Labeller {
    workspace: Arc<Workspace>,
    sink: FileSink,
    settings: Settings,
    model: Arc<dyn Ask>,
    feed: Option<Feed>,
    /// Where the profile comes from; none gives the model no project to pick.
    profile: Option<Arc<dyn Profile>>,
    history: history::Pass,
    /// The most bytes the file of the labels may hold.
    max_bytes: usize,
    /// What the calls on Claude Code cost, when the host keeps the record: over the cap on it, a
    /// pass labels nothing.
    spend: Option<Spend>,
}

impl Labeller {
    #[must_use]
    pub fn new(
        workspace: Arc<Workspace>,
        sink: FileSink,
        settings: Settings,
        model: Arc<dyn Ask>,
    ) -> Self {
        Self {
            workspace,
            sink,
            settings,
            model,
            feed: None,
            profile: None,
            history: history::Pass::open(Slot::for_model("activity-labels")),
            max_bytes: usize::try_from(MAX_BYTES).unwrap_or(usize::MAX),
            spend: None,
        }
    }

    /// Skips the passes while `spend` is at the cap the person set on it.
    #[must_use]
    pub fn with_spend(mut self, spend: Spend) -> Self {
        self.spend = Some(spend);
        self
    }

    /// Whether the calls on Claude Code of the last hour cost the cap the person set, or more.
    fn over_cap(&self) -> bool {
        self.spend
            .as_ref()
            .is_some_and(|spend| spend.check(self.settings.spend_cap()).reached())
    }

    /// Tells `feed` when the labels change, so the Time tracker shows them at once.
    #[must_use]
    pub fn with_feed(mut self, feed: Feed) -> Self {
        self.feed = Some(feed);
        self
    }

    /// Gives the model the projects and products of the profile `profile` reads.
    #[must_use]
    pub fn with_profile(mut self, profile: Arc<dyn Profile>) -> Self {
        self.profile = Some(profile);
        self
    }

    /// The profile for this pass, and whether it was read: `None` when the pass waits for it,
    /// which it does for [`PROFILE_WAITS`] passes in a row before it labels without it.
    async fn read_profile(&mut self) -> Option<(Known, bool)> {
        let Some(source) = &self.profile else {
            return Some((Known::default(), true));
        };
        let known = source.read().await;
        let mut history = self.history.current()?;
        if let Some(known) = known {
            history.profile_waits = 0;
            return Some((known, true));
        }
        history.profile_waits = history.profile_waits.saturating_add(1);
        (history.profile_waits > PROFILE_WAITS).then(|| (Known::default(), false))
    }

    /// Remembers the sessions the file holds an answer for that stands, for the file may drop them
    /// when it is full. An answer under an earlier list is asked again, and so is one given without
    /// the profile once the profile is read.
    fn remember(&mut self, state: &State, profile_read: bool) {
        let Some(mut history) = self.history.current() else {
            return;
        };
        for (key, answered) in &state.answered {
            if answered.current(profile_read) {
                history.sessions.entry(key.clone()).or_default().answered = true;
            } else if answered.list == LIST_VERSION
                && let Some(session) = history.sessions.get_mut(key)
            {
                session.answered = false;
            }
        }
    }

    /// Holds the file of the labels to `bytes`; the default is what the feed reads.
    #[must_use]
    pub fn with_file_limit(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }

    /// The sessions the setup named in `findings.json`; `None` when the file is there and cannot
    /// be read as findings, since then it is not known what the setup labelled.
    fn setup_labelled(&self) -> Option<BTreeSet<Key>> {
        match self.workspace.read_whole(FINDINGS_FILE, MAX_BYTES) {
            Ok(text) => super::findings::Findings::try_parse(&text).map(|found| {
                found
                    .tasks()
                    .iter()
                    .filter(|(_, list)| !tasks::is_stale(list))
                    .map(|(key, _)| key.clone())
                    .collect()
            }),
            Err(Error::NotFound) => Some(BTreeSet::new()),
            Err(_) => None,
        }
    }

    fn save(&self, state: &State, keep: &Key) -> bool {
        if self
            .workspace
            .write(LABELS_FILE, &state.text(self.max_bytes, Some(keep)))
            .is_err()
        {
            return false;
        }
        if let Some(feed) = &self.feed {
            feed.findings_changed();
        }
        true
    }

    /// Counts a session's refusal or unreadable answer, and leaves it alone after
    /// [`MAX_FAILURES`].
    fn failed(&mut self, key: Key) {
        self.history.update(key, |session| {
            session.failures = session.failures.saturating_add(1);
        });
    }

    /// What `labels.json` holds, or nothing when it is missing or cannot be read.
    fn read_state(&self) -> State {
        let text = self.workspace.read_whole(LABELS_FILE, MAX_BYTES);
        State::parse(&text.unwrap_or_default())
    }

    /// Keeps the answer for `key` (no tasks when `found` is empty) and saves the file; `false`
    /// when it could not be saved.
    fn record(
        &mut self,
        state: &mut State,
        key: &Key,
        (last, profile): (&str, bool),
        found: Vec<Task>,
    ) -> bool {
        // Serialize the local write with erasure, never the model request.
        let Some(mut history) = self.history.current() else {
            return false;
        };
        if found.is_empty() {
            // An answer under a later list replaces the earlier one, also with nothing.
            state.tasks.remove(key);
        } else {
            state.tasks.insert(key.clone(), found);
        }
        state.answered.insert(
            key.clone(),
            Answered {
                last: last.to_owned(),
                list: LIST_VERSION,
                profile,
            },
        );
        // A local write failure must not charge for the same answer on every pass.
        history.sessions.entry(key.clone()).or_default().answered = true;
        let saved = self.save(state, key);
        if !saved {
            // Counts only: the file is the person's and so is the text in it.
            eprintln!("labels: the file of the labels could not be saved");
        }
        saved
    }

    /// Counts a refusal for `key`, charging the session that was unavailable before it too, since
    /// the model answered after it. The same refusal for [`MAX_REFUSED_IN_A_ROW`] sessions in a
    /// row is a request that is wrong for all of them, such as a model name the provider does not
    /// know: the sessions are not charged, and the pass is to end (the result is `true`).
    fn refuse(&mut self, key: Key, unavailable: &mut Option<Key>, refused: &mut Vec<Key>) -> bool {
        if let Some(earlier) = unavailable.take() {
            self.failed(earlier);
        }
        self.failed(key.clone());
        refused.push(key);
        if refused.len() < MAX_REFUSED_IN_A_ROW {
            return false;
        }
        for earlier in refused.iter() {
            self.uncharge(earlier);
        }
        true
    }

    /// Takes back what [`Labeller::failed`] counted for a session.
    fn uncharge(&mut self, key: &Key) {
        if let Some(mut history) = self.history.current()
            && let Some(session) = history.sessions.get_mut(key)
        {
            session.failures = session.failures.saturating_sub(1);
        }
    }

    /// Takes a session that has grown out of the ones answered for, so that it is asked about
    /// again, and says whether it was one still going that has grown since its label by
    /// [`GROWN_MINUTES`]. A label of the setup was kept for the session as it was: once the session
    /// has more records it may have become one of several parts, and it is looked at again.
    /// Returns none for sessions already answered or left alone.
    fn look_again(
        &self,
        state: &State,
        key: &Key,
        last_time: &str,
        quiet_now: bool,
    ) -> Option<bool> {
        let grew = !quiet_now
            && state
                .answered
                .get(key)
                .is_some_and(|a| grown(&a.last, last_time));
        let mut history = self.history.current()?;
        if let Some(session) = history.sessions.get_mut(key) {
            if grew
                || session
                    .setup_kept
                    .as_ref()
                    .is_some_and(|last| last != last_time)
            {
                session.setup_kept = None;
                session.answered = false;
            }
            if session.unattended || session.answered || session.failures >= MAX_FAILURES {
                return None;
            }
        }
        Some(grew)
    }

    /// Labels the sessions of the last [`DAYS`] days that have no label, at most [`PER_PASS`],
    /// one call after another. When a call has no answer, one more session is tried before the
    /// pass ends: if that one is answered, the model is there and the first was what it cannot
    /// take, so it is charged. A call with no answer for any session (see
    /// [`Answer::Unavailable`]) ends the pass and counts against none, and the next pass asks
    /// again. A refusal, and an answer that holds no task list, count against their session,
    /// which is left alone after [`MAX_FAILURES`] of them and so does not hold back the ones
    /// behind it. Over the cap on the spend nothing is asked: the sessions wait for a later pass.
    pub async fn pass(&mut self, now: OffsetDateTime) -> Outcome {
        self.history.begin();
        if self.over_cap() {
            return Outcome::default();
        }
        self.label_sessions(now).await
    }

    /// What [`Labeller::pass`] does when the spend is under the cap.
    async fn label_sessions(&mut self, now: OffsetDateTime) -> Outcome {
        let mut outcome = Outcome::default();
        let (Some(cutoff), Some(quiet), Some((mut known, profile_read))) = (
            before(now, time::Duration::days(DAYS)),
            before(now, time::Duration::minutes(QUIET_MINUTES)),
            self.read_profile().await,
        ) else {
            return outcome;
        };
        let Some(setup) = self.setup_labelled() else {
            return outcome;
        };
        let mut state = self.read_state();
        self.remember(&state, profile_read);
        add_earlier(&mut known, &state);
        let system = system_text();
        let mut sent = 0;
        let mut refused: Vec<Key> = Vec::new();
        let mut unavailable: Option<Key> = None;
        'sources: for source in TOOLS.into_iter().chain([crate::chat::SOURCE]) {
            let Ok(listed) = self.sink.list_sessions(source) else {
                continue;
            };
            for info in listed {
                let key = (source.to_owned(), info.session.clone());
                let quiet_now = compare_times(&info.last_time, &quiet).is_le();
                if compare_times(&info.last_time, &cutoff).is_lt() {
                    continue;
                }
                let Some(grew) = self.look_again(&state, &key, &info.last_time, quiet_now) else {
                    continue;
                };
                // Looked at before each call, so a switch turned off during a pass takes effect.
                if !self.settings.collects(source) {
                    continue 'sources;
                }
                if sent >= PER_PASS {
                    break 'sources;
                }
                let Ok(records) = self.sink.read_session(source, &info.session) else {
                    continue;
                };
                // A session still going waits until it has gone on for a while.
                if !quiet_now && !going_for_a_while(&records, now) {
                    continue;
                }
                if unattended(&records) {
                    self.history
                        .update(key, |session| session.unattended = true);
                    outcome.skipped += 1;
                    continue;
                }
                let place = place_of_session(&records);
                let parts = session_parts(&records, &cutoff);
                // The setup labelled a session as a whole: a session of one part keeps that label,
                // and one of several parts gets tasks that hold their own parts, which are the ones
                // counted then.
                if setup.contains(&key) && !spanned(&parts) {
                    self.history.keep(key, Some(info.last_time));
                    continue;
                }
                if !grew && earlier_stands(&state, &key, place, profile_read, &parts) {
                    self.history.keep(key, None);
                    continue;
                }
                let earlier = ended_tasks(&state, &key, profile_read, place, &parts);
                // A session of several days or parts is labelled part by part, each part's tasks with its time.
                let found = match self
                    .ask_parts(
                        &system,
                        &known,
                        source,
                        &key,
                        &info.session,
                        place,
                        parts,
                        &earlier,
                        &mut sent,
                        &mut outcome,
                        &mut unavailable,
                        &mut refused,
                    )
                    .await
                {
                    Parts::Found(found) => found,
                    Parts::Skip => continue,
                    Parts::Stop => break 'sources,
                };
                let labelled = !found.is_empty();
                if !self.record(&mut state, &key, (&info.last_time, profile_read), found) {
                    break 'sources;
                }
                if labelled {
                    outcome.labelled += 1;
                } else {
                    outcome.empty += 1;
                }
            }
        }
        // The only session there was: not told from an outage, so it is charged to none.
        if unavailable.is_some() {
            outcome.unanswered += 1;
        }
        outcome
    }

    /// Asks the model for each part of a session and gives the tasks of all of them, each with the
    /// minutes of its part; [`Parts::Skip`] when a part got no answer that counts for this session,
    /// [`Parts::Stop`] when the pass must stop.
    #[allow(clippy::too_many_arguments)]
    async fn ask_parts(
        &mut self,
        system: &str,
        known: &Known,
        source: &str,
        key: &Key,
        session: &str,
        place: Place,
        parts: Vec<Part>,
        earlier: &[Task],
        sent: &mut usize,
        outcome: &mut Outcome,
        unavailable: &mut Option<Key>,
        refused: &mut Vec<Key>,
    ) -> Parts {
        let mut found_all: Vec<Task> = Vec::new();
        // The names of the tasks of the part before, so the same work keeps its name.
        let mut before: Vec<String> = Vec::new();
        for Part {
            from,
            to,
            records: part,
            ..
        } in parts
        {
            // A part labelled before, which had ended by then, keeps its tasks.
            let kept: Vec<Task> = earlier
                .iter()
                .filter(|t| t.from == from && t.to == to)
                .cloned()
                .collect();
            if !kept.is_empty() {
                before = names_of(&kept);
                found_all.extend(kept);
                continue;
            }
            let Some(excerpt) = crate::session_files::excerpt(source, session, &part, MAX_SESSION)
            else {
                continue;
            };
            if self.history.current().is_none() {
                return Parts::Stop;
            }
            *sent += 1;
            let answer = match self
                .model
                .ask(system, &user_text_after(&excerpt, known, place, &before))
                .await
            {
                Answer::Text(answer) => {
                    refused.clear();
                    if let Some(earlier) = unavailable.take() {
                        self.failed(earlier);
                    }
                    answer
                }
                Answer::Refused => {
                    outcome.refused += 1;
                    if self.refuse(key.clone(), unavailable, refused) {
                        outcome.unanswered += 1;
                        return Parts::Stop;
                    }
                    return Parts::Skip;
                }
                Answer::Unavailable => {
                    if unavailable.take().is_some() {
                        outcome.unanswered += 1;
                        return Parts::Stop;
                    }
                    *unavailable = Some(key.clone());
                    return Parts::Skip;
                }
            };
            let Some(found) = read_answer_with(&answer, source, session, known, place) else {
                outcome.unreadable += 1;
                self.failed(key.clone());
                return Parts::Skip;
            };
            before = names_of(&found);
            found_all.extend(found.into_iter().map(|mut task| {
                task.from = from;
                task.to = to;
                task
            }));
        }
        Parts::Found(found_all)
    }

    /// Keep the original next pass time across a lock so repeated unlocks
    /// do not immediately retry an unavailable provider.
    pub async fn run(mut self) {
        let next = self.history.current().and_then(|history| history.next_pass);
        if let Some(wait) = next.and_then(|time| time.duration_since(SystemTime::now()).ok()) {
            tokio::time::sleep(wait.min(EVERY)).await;
        }
        loop {
            let outcome = self.pass(OffsetDateTime::now_utc()).await;
            if outcome != Outcome::default() {
                crate::diagnostics::Event::Labels(outcome).emit();
            }
            if let Some(mut history) = self.history.current() {
                history.next_pass = Some(SystemTime::now() + EVERY);
            }
            tokio::time::sleep(EVERY).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn lock_restores_label_retries_and_erase_invalidates_a_pass_in_progress() {
        use crate::vault::checkpoint::{erase_for_test, flush_for_test};

        struct NoCalls;
        #[async_trait]
        impl Ask for NoCalls {
            async fn ask(&self, _: &str, _: &str) -> Answer {
                panic!("the test does not run the model")
            }
        }
        let root = std::env::temp_dir().join(format!("labels-lock-{}", uuid::Uuid::new_v4()));
        let open = || {
            let mut labeller = Labeller::new(
                Arc::new(Workspace::open(&root.join("data")).unwrap()),
                FileSink::new(&root.join("data")),
                Settings::open(&root.join("config")).unwrap(),
                Arc::new(NoCalls),
            );
            labeller.history = history::Pass::open(Slot::test(&root, "activity-labels"));
            labeller
        };
        let key = ("codex".to_owned(), "first".to_owned());
        let mut first = open();
        let next_pass = SystemTime::now() + EVERY;
        for _ in 1..MAX_FAILURES {
            first.failed(key.clone());
        }
        {
            let mut history = first.history.current().unwrap();
            history.profile_waits = PROFILE_WAITS;
            history.next_pass = Some(next_pass);
        }
        flush_for_test(&root);
        let mut resumed = open();
        let mut state = State::default();
        assert_eq!(
            resumed.history.current().unwrap().next_pass,
            Some(next_pass)
        );
        assert_eq!(
            resumed.history.current().unwrap().profile_waits,
            PROFILE_WAITS
        );
        assert_eq!(resumed.look_again(&state, &key, "", true), Some(false));
        resumed.failed(key.clone());
        assert_eq!(resumed.look_again(&state, &key, "", true), None);
        erase_for_test(&root);
        assert!(!resumed.record(&mut state, &key, ("", true), vec![]));
        assert!(state.answered.is_empty());
        resumed.history.begin();
        assert!(resumed.history.current().unwrap().sessions.is_empty());
        assert_eq!(resumed.look_again(&state, &key, "", true), Some(false));
        flush_for_test(&root);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_link_or_a_path_is_no_product_and_a_name_with_a_slash_is_one() {
        for none in [
            "https://example.com/pull/7",
            "www.example.com",
            "/Users/me/work",
            "~/work/app",
            "./app",
            "C:\\work\\app",
            "work/gears-rust",
            "Work/gears-rust",
            "constructorfabric/construct",
        ] {
            assert!(is_no_product(none), "{none}");
        }
        for product in ["CI/CD", "A/B testing", "Glasshouse", "TCP/IP", "UI/UX"] {
            assert!(!is_no_product(product), "{product}");
        }
    }

    #[test]
    fn a_known_product_with_a_slash_is_taken_in_its_known_spelling() {
        let known = Known {
            products: vec!["work/tools".to_owned()],
            ..Known::default()
        };
        let found = read_answer_with(
            r#"[{"name":"n","activity":"Development","product":"WORK/TOOLS"},
                {"name":"m","activity":"Development","product":"other/folder"}]"#,
            "t",
            "s",
            &known,
            Place::NoFolder,
        )
        .unwrap();
        assert_eq!(found[0].product, "work/tools");
        assert_eq!(found[1].product, "");
    }

    #[test]
    fn a_folder_that_names_no_project_takes_the_name_the_model_gives_or_the_product() {
        let known = Known {
            projects: vec!["Langdock".to_owned()],
            named: vec!["Pricing review".to_owned()],
            ..Known::default()
        };
        let answer = r#"[{"name":"a","activity":"Development","project":"langdock"},
            {"name":"b","activity":"Development","project":"PRICING REVIEW"},
            {"name":"c","activity":"Development","project":"Quarter plan"},
            {"name":"d","activity":"Development","project":"/Users/me/notes"},
            {"name":"e","activity":"Development"},
            {"name":"f","activity":"Development","product":"Desktop app"},
            {"name":"g","activity":"Development","project":"Quarter\nplan\u0007"}]"#;
        let projects = |place| {
            read_answer_with(answer, "t", "s", &known, place)
                .unwrap()
                .into_iter()
                .map(|t| t.project)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            projects(Place::Plain),
            [
                "Langdock",
                "Pricing review",
                "Quarter plan",
                "",
                "",
                "Desktop app",
                "Quarter plan"
            ]
        );
        assert_eq!(
            projects(Place::Shared),
            [
                "Langdock",
                "Pricing review",
                "Quarter plan",
                "No project",
                "No project",
                "Desktop app",
                "Quarter plan"
            ]
        );
        // A repository and a chat app keep to the profile's projects, as before.
        for place in [Place::Repository, Place::NoFolder] {
            assert_eq!(projects(place), ["Langdock", "", "", "", "", "", ""]);
        }
        assert!(!user_text_with("s", &known, Place::Repository).contains("names no project"));
        assert!(user_text_with("s", &known, Place::Plain).contains(
            r#"The names given to such work before, as a JSON list: ["Pricing review"]"#
        ));
    }

    fn turn(time: &str, role: Role, author: Author) -> Record {
        Record::Turn(connectors::Turn {
            tool: "t".into(),
            session: "s".into(),
            time: time.into(),
            folder: String::new(),
            branch: String::new(),
            role,
            author,
            text: "text".into(),
            tools: Vec::new(),
        })
    }

    /// The minutes of a day from `hours` and `minutes`, as the stretches count them.
    fn at(hours: i64, minutes: i64) -> i64 {
        hours * 60 + minutes
    }

    fn stretch(turns: &[(i64, Role, Author)]) -> Vec<(i64, Record)> {
        turns
            .iter()
            .map(|(minute, role, author)| {
                (
                    *minute,
                    turn(
                        &format!("2026-11-10T{:02}:{:02}:00Z", minute / 60, minute % 60),
                        *role,
                        *author,
                    ),
                )
            })
            .collect()
    }

    #[test]
    fn a_stretch_is_cut_at_a_turn_of_the_person_once_it_has_run_for_the_window() {
        let person = (Role::User, Author::Person);
        let (user, by) = person;
        let assistant = (Role::Assistant, Author::Unknown);
        let held = windows(stretch(&[
            (at(9, 0), user, by),
            (at(9, 20), assistant.0, assistant.1),
            (at(10, 0), user, by),
            // Past the window, but a turn of the assistant and a script's prompt do not cut it.
            (at(10, 40), assistant.0, assistant.1),
            (at(10, 45), Role::User, Author::Unattended),
            (at(11, 5), user, by),
            (at(11, 30), assistant.0, assistant.1),
            (at(12, 0), user, by),
        ]));
        let starts: Vec<i64> = held.iter().map(|(minute, _)| *minute).collect();
        assert_eq!(starts, [at(9, 0), at(11, 5)]);
        let sizes: Vec<usize> = held.iter().map(|(_, records)| records.len()).collect();
        assert_eq!(sizes, [5, 3]);
        // Every window has a turn of the person, and a stretch shorter than the window is one.
        assert!(held.iter().all(|(_, records)| records.iter().any(is_own)));
        let short = windows(stretch(&[(at(9, 0), user, by), (at(10, 29), user, by)]));
        assert_eq!(short.len(), 1);
    }

    #[test]
    fn a_window_is_never_cut_before_it_holds_a_turn_of_the_person() {
        let (user, by) = (Role::User, Author::Person);
        let held = windows(stretch(&[
            (at(9, 0), Role::Assistant, Author::Unknown),
            (at(11, 0), Role::Assistant, Author::Unknown),
            (at(11, 10), user, by),
            (at(11, 20), user, by),
        ]));
        // The assistant's two hours and the first turn of the person are one window, which holds
        // that turn; the next turn of the person cuts it.
        let sizes: Vec<usize> = held.iter().map(|(_, records)| records.len()).collect();
        assert_eq!(sizes, [3, 1]);
        assert!(held.iter().all(|(_, records)| records.iter().any(is_own)));
    }

    #[test]
    fn a_day_that_runs_for_hours_is_parts_with_minutes_that_cover_it_and_a_short_one_is_one_whole()
    {
        let mut records = Vec::new();
        // Seven hours with a turn every twenty minutes, never quiet for an hour.
        for step in 0..21 {
            let minute = 8 * 60 + step * 20;
            records.push(turn(
                &format!("2026-11-10T{:02}:{:02}:00Z", minute / 60, minute % 60),
                Role::User,
                Author::Person,
            ));
        }
        let parts = session_parts(&records, "2026-11-01T00:00:00Z");
        assert!(parts.len() >= 4, "{}", parts.len());
        assert!(parts.iter().all(|part| part.window));
        // One part follows the other with no gap, and a window is a window of the day's turns.
        for pair in parts.windows(2) {
            assert_eq!(pair[0].to, pair[1].from);
        }
        assert!(parts.iter().all(|part| part.from < part.to));
        assert_eq!(
            parts.iter().map(|part| part.records.len()).sum::<usize>(),
            records.len()
        );
        assert!(spanned(&parts));
        // The same turns in a stretch shorter than the window are one part of the whole session.
        let few: Vec<Record> = records.iter().take(4).cloned().collect();
        let whole = session_parts(&few, "2026-11-01T00:00:00Z");
        assert_eq!(whole.len(), 1);
        assert!(!whole[0].window && !spanned(&whole));
    }

    #[test]
    fn a_part_after_another_is_told_the_names_before_it() {
        let known = Known::default();
        let plain = user_text_after("s", &known, Place::NoFolder, &[]);
        assert_eq!(plain, user_text_with("s", &known, Place::NoFolder));
        assert!(!plain.contains("part of a longer session"));
        let after = user_text_after(
            "s",
            &known,
            Place::NoFolder,
            &["Fix the export".to_owned(), "Review \"it\"".to_owned()],
        );
        assert!(
            after.contains(r#"["Fix the export","Review \"it\""]"#),
            "{after}"
        );
        assert!(after.contains("part of a longer session"));
    }

    #[test]
    fn the_labels_file_keeps_the_ticket_epic_and_story_of_a_task() {
        let state = State::parse(
            &json!({ "tasks": [
                { "tool": "t", "session": "s", "name": "n", "activity": "Development",
                  "ticket": "ABC-12", "epic": "Growth", "story": "Sign-up" },
                { "tool": "t", "session": "s", "name": "m", "activity": "Planning",
                  "ticket": "not an id" },
                { "tool": "t", "session": "s", "name": "k", "activity": "Review",
                  "ticket": "owner/repo#148" },
                { "tool": "t", "session": "s", "name": "j", "activity": "Review",
                  "ticket": ["#7", "ABC-1"] }
            ] })
            .to_string(),
        );
        let written = State::parse(&state.text(usize::MAX, None));
        let list = &written.tasks[&("t".to_owned(), "s".to_owned())];
        assert_eq!(list[0].tickets_json(), "ABC-12");
        assert_eq!(list[0].epic, "Growth");
        assert_eq!(list[0].story, "Sign-up");
        assert_eq!(list[1].tickets_json(), "");
        assert_eq!(list[2].tickets_json(), "owner/repo#148");
        assert_eq!(list[3].tickets_json(), json!(["#7", "ABC-1"]));
        assert_eq!(written.tasks, state.tasks);
    }
}
