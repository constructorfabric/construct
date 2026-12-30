//! The agent's own source for the sync commands: the facts from the Construct host, the chats of
//! the chat, the dashboard document and the activity store.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::act::{Act, Asked};
use super::steps::{GONE, Steps};
use super::sync::{ChatRead, Data, FactsRead, ProfileRead, Reason, chat_read};
use crate::chat::from_phone::{Push, Taken};
use crate::chat::{Chat, Link};
use crate::dashboard::Source;
use crate::dashboard_document::Dashboard;
use crate::dashboard_numbers::{Data as Activity, Numbers};
use crate::host::loopback_agent;
use crate::suggest::Suggester;
use crate::suggest::adding::{IS_ADDED_NOW, NOT_KEPT};
use crate::suggest::store::{ADD_ITEM, State};

const TIMEOUT: Duration = Duration::from_secs(5);
const PAGE: usize = 100;
/// The most pages of facts read in one go; a person with more is not copied whole.
const MAX_PAGES: usize = 200;
/// The most nodes of the profile sent; the profile is cut there, in the order the gear lists it.
pub const MAX_NODES: usize = 1000;
/// How long the profile may take to read; a read that takes longer is an error, and the phone asks
/// again.
const PROFILE_TIME: Duration = Duration::from_secs(30);
/// How many nodes of the profile are read at once; the gear answers each node on its own.
const READERS: usize = 8;

/// What the agent has to give.
pub struct Live {
    pub chat: Chat,
    pub link: Link,
    pub dashboard: Option<Dashboard>,
    pub numbers: Option<Numbers>,
    /// The suggester, when it is on; a computer without it gives no suggestions.
    pub suggest: Option<Suggester>,
}

impl Live {
    fn page(&self, query: &str) -> Result<Value, Reason> {
        self.get(&format!("facts?{query}"))?
            .ok_or("facts unavailable")
    }

    /// The JSON of a route of the person; `None` when the gear has no such route or node (404).
    fn get(&self, route: &str) -> Result<Option<Value>, Reason> {
        let connection = self.link.get().ok_or("facts unavailable")?;
        let mut response = loopback_agent(TIMEOUT)
            .get(&connection.subject_url(route))
            .header("Authorization", format!("Bearer {}", connection.token))
            .call()
            .map_err(|_| "facts unavailable")?;
        match response.status().as_u16() {
            200 => {}
            404 => return Ok(None),
            _ => return Err("facts unavailable"),
        }
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|_| "facts unavailable")?;
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| "facts unavailable")
    }

    fn profile(&self) -> Result<ProfileRead, Reason> {
        read_profile(&|route| self.get(route), PROFILE_TIME)
    }
}

/// The nodes of the profile and the read of each, through `get` (a route of the person to its
/// JSON, `None` for a 404). The nodes are read by up to [`READERS`] threads at once: one after the
/// other, a profile of some hundreds of nodes takes longer than a phone waits.
///
/// A gear without the route gives no profile, and the profile is cut at [`MAX_NODES`], in the
/// order the gear lists it; both are the same on every read, so the token can stand for them. A node
/// that is gone (404) is left out. Anything that could be otherwise on the next read (an error of
/// the profile or of a node, or the profile taking longer than `time`) is an error, never a copy
/// with a gap: the phone would keep the gap under the same token. The phone asks again.
///
/// # Errors
/// With a fixed reason when the profile cannot be read in full now.
#[doc(hidden)]
pub fn read_profile(
    get: &(dyn Fn(&str) -> Result<Option<Value>, Reason> + Sync),
    time: Duration,
) -> Result<ProfileRead, Reason> {
    let mut read = ProfileRead::default();
    let Some(body) = get("profile")? else {
        return Ok(read);
    };
    // The gear names the kind once, on the category; each node carries it here.
    for category in body["categories"].as_array().into_iter().flatten() {
        for fact in category["facts"].as_array().into_iter().flatten() {
            let mut node = fact.clone();
            if node.get("entity_kind").is_none() {
                node["entity_kind"] = category["entity_kind"].clone();
            }
            read.nodes.push(node);
        }
    }
    read.nodes.truncate(MAX_NODES);
    let ids: Vec<&str> = read
        .nodes
        .iter()
        .filter_map(|node| node["fact_id"].as_str())
        .collect();
    let started = Instant::now();
    let details = read_nodes(get, &ids, started, time)?;
    let mut gone = BTreeSet::new();
    for (id, detail) in ids.iter().zip(details) {
        match detail {
            Some(detail) => {
                read.details.insert((*id).to_owned(), detail);
            }
            // Forgotten since the list was read: gone from this copy too.
            None => {
                gone.insert((*id).to_owned());
            }
        }
    }
    read.nodes
        .retain(|node| !node["fact_id"].as_str().is_some_and(|id| gone.contains(id)));
    Ok(read)
}

/// The read of each node of `ids`, in their order. The first error of a node stops the others
/// from starting, and so does the time: no node starts after `time` since `started`, and nodes
/// that were all read but took longer than `time` in all are an error as well.
fn read_nodes(
    get: &(dyn Fn(&str) -> Result<Option<Value>, Reason> + Sync),
    ids: &[&str],
    started: Instant,
    time: Duration,
) -> Result<Vec<Option<Value>>, Reason> {
    let next = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let worker = || -> Result<Vec<(usize, Option<Value>)>, Reason> {
        let mut done = Vec::new();
        while !stopped.load(Ordering::Relaxed) {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(id) = ids.get(index) else {
                break;
            };
            let read = if started.elapsed() > time {
                Err("facts unavailable")
            } else {
                get(&format!("profile/nodes/{}", encoded(id)))
            };
            match read {
                Ok(detail) => done.push((index, detail)),
                Err(reason) => {
                    stopped.store(true, Ordering::Relaxed);
                    return Err(reason);
                }
            }
        }
        Ok(done)
    };
    let mut details: Vec<Option<Value>> = vec![None; ids.len()];
    let mut failed = None;
    thread::scope(|scope| {
        let workers: Vec<_> = (0..READERS.min(ids.len()))
            .map(|_| scope.spawn(worker))
            .collect();
        for handle in workers {
            match handle.join() {
                Ok(Ok(done)) => {
                    for (index, detail) in done {
                        details[index] = detail;
                    }
                }
                Ok(Err(reason)) => failed = failed.or(Some(reason)),
                Err(_) => failed = failed.or(Some("facts unavailable")),
            }
        }
    });
    match failed {
        Some(reason) => Err(reason),
        None if started.elapsed() > time => Err("facts unavailable"),
        None => Ok(details),
    }
}

fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

fn version_of(body: &Value) -> Option<u64> {
    body.get("version").and_then(Value::as_u64)
}

impl Data for Live {
    fn facts(&self) -> Result<FactsRead, Reason> {
        let mut read = FactsRead::default();
        let mut cursor: Option<String> = None;
        for page in 0..MAX_PAGES {
            let query = match &cursor {
                None => format!("limit={PAGE}"),
                Some(c) => format!("limit={PAGE}&cursor={}", encoded(c)),
            };
            let body = self.page(&query)?;
            if page == 0 {
                read.version = version_of(&body);
            }
            read.facts.extend(
                body.get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            );
            cursor = body
                .get("page_info")
                .and_then(|p| p.get("next_cursor"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            if cursor.is_none() {
                read.profile = self.profile()?;
                return Ok(read);
            }
        }
        Err("facts unavailable")
    }

    fn facts_version(&self) -> Result<Option<u64>, Reason> {
        Ok(version_of(&self.page("limit=1")?))
    }

    fn chats(&self) -> Result<Vec<ChatRead>, Reason> {
        let stored = self.chat.conversations().map_err(|_| "chats unavailable")?;
        let line = |name: &str, arguments: &str| self.chat.tool_line(name, arguments);
        Ok(stored
            .into_iter()
            .filter_map(|(id, records)| chat_read(id, &records, &line))
            .collect())
    }

    fn chat(&self, id: &str) -> Result<Option<ChatRead>, Reason> {
        let records = self
            .chat
            .conversation(id)
            .map_err(|_| "chats unavailable")?;
        let line = |name: &str, arguments: &str| self.chat.tool_line(name, arguments);
        Ok(chat_read(id.to_owned(), &records, &line))
    }

    fn take_chat(&self, push: &Push, erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        self.chat.take_from_phone(push, erased)
    }

    fn delete_chat(&self, id: &str, time: &str, erased: &dyn Fn() -> bool) -> Result<(), Reason> {
        self.chat.delete_from_phone(id, time, erased).map(|_| ())
    }

    fn suggestions(&self) -> Result<Vec<Value>, Reason> {
        let suggest = self.suggest.as_ref().ok_or("suggestions unavailable")?;
        Ok(suggest
            .store()
            .listed()
            .iter()
            .map(super::suggestions::item)
            .collect())
    }

    fn suggestion_steps(&self, id: &str, after: u64) -> Result<Steps, Reason> {
        let suggest = self.suggest.as_ref().ok_or("suggestions unavailable")?;
        let (suggestion, page) = suggest.steps(id, after).ok_or(GONE)?;
        if !suggestion.is_listed() {
            return Err(GONE);
        }
        let running = suggestion.is_running();
        Ok(Steps { running, page })
    }

    fn act_on_suggestion(&self, asked: &Asked<'_>) -> Result<Option<Value>, Reason> {
        let suggest = self.suggest.as_ref().ok_or("suggestions unavailable")?;
        let (id, press) = (asked.id, asked.press);
        let done = match (asked.act, press) {
            (Act::Close, _) => suggest.settle(id, State::Closed),
            (Act::Dismiss, _) => suggest.settle(id, State::Dismissed),
            // Without an id of the press, as an older phone sends it, the end could not be asked for.
            (Act::Run(ADD_ITEM), Some(press)) => suggest.begin_add_item(id, press),
            (Act::Run(option), _) => suggest.begin_option(id, option, press),
            (Act::Instruct(words), _) => suggest.begin_instruction(id, words, press),
            (Act::Reply(words), _) => suggest.begin_reply(id, words, press),
        }
        .map_err(|line| reason_of(&line))?;
        Ok(done.is_listed().then(|| super::suggestions::item(&done)))
    }

    fn document(&self) -> Result<Option<Value>, Reason> {
        let Some(dashboard) = &self.dashboard else {
            return Ok(None);
        };
        let document = dashboard.to_json()["document"].clone();
        Ok((!document.is_null()).then_some(document))
    }

    fn activity(&self, source: Source) -> Result<Activity, Reason> {
        self.numbers
            .as_ref()
            .ok_or("the activity time could not be read")?
            .read_data(source)
    }
}

/// The fixed reason (see [`super::act`]) for a line the suggester gave for why nothing was done.
/// A line it does not know is `cannot act`: the failure of an agent is a text that may quote the
/// person.
fn reason_of(line: &str) -> Reason {
    match line {
        "no open suggestion has this id" => "no open suggestion",
        "a run is going on this suggestion" => "busy",
        "this suggestion has a finished run; reply to it" => "finished",
        "this option does not run the agent" => "no run",
        "no folder to work in" => "no folder",
        "this suggestion has an option to run" => "has option",
        "no finished run to reply to" => "no run to reply to",
        "another suggestion for this period is going on"
        | "a newer suggestion covers this period: reply there" => "reply elsewhere",
        "a reply is needed" | "an instruction is needed" => "invalid sync request",
        words if words.contains(" is of up to ") && words.ends_with(" characters") => {
            "invalid sync request"
        }
        IS_ADDED_NOW => "adding",
        NOT_KEPT => "not kept",
        "runs are not available" => "suggestions unavailable",
        "the suggestions file could not be written" => "cannot write",
        _ => "cannot act",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_the_suggester_is_a_fixed_reason_and_an_unknown_one_says_nothing_of_itself() {
        for (line, reason) in [
            ("no open suggestion has this id", "no open suggestion"),
            ("a run is going on this suggestion", "busy"),
            (
                "this suggestion has a finished run; reply to it",
                "finished",
            ),
            ("this option does not run the agent", "no run"),
            ("no folder to work in", "no folder"),
            ("this suggestion is being added now", "adding"),
            ("the item was not kept in Memory", "not kept"),
            ("runs are not available", "suggestions unavailable"),
            ("the suggestions file could not be written", "cannot write"),
            (
                "a newer suggestion covers this period: reply there",
                "reply elsewhere",
            ),
            ("a suggestion id is needed", "cannot act"),
            ("this press is being started", "cannot act"),
            ("Not signed in to Anna's account", "cannot act"),
        ] {
            assert_eq!(reason_of(line), reason, "{line}");
        }
    }
}
