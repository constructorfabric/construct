//! The person's memory for the tools outside the app: `memory-search <JSON object>`
//! (`{"query": <words>, "limit": <n>}`) finds the entries of the profile whose kind or fields hold
//! the words, and `memory-entry <JSON object>` (`{"id": <entry id>}`) reads one entry with the
//! entries it owns and those it links to. Both only read, through the host's own routes.
//!
//! An answer holds the person's data: it goes back to the caller and to no log line.

use serde_json::{Value, json};
use url::Url;

use crate::chat::Link;
use crate::host::Connection;
use crate::mcp::{DEFAULT_LIMIT, MAX_LIMIT};
use crate::settings::Settings;

/// Most characters of one text in an entry's fields, as the chat cuts a fact.
pub const VALUE_LIMIT: usize = 2048;
/// The end of a text that was cut.
pub const VALUE_CUT: &str = " [cut]";
/// The answer of every read of the person's data while collection is off.
pub const MEMORY_OFF: &str = "memory is off: collection is turned off in Construct";
/// The wait for one answer of the host.
const HOST_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Every text of `value` cut at [`VALUE_LIMIT`] characters.
fn cut(value: &mut Value) {
    cut_at(value, VALUE_LIMIT);
}

/// Every text of `value` cut at `limit` characters, and marked with [`VALUE_CUT`].
pub fn cut_at(value: &mut Value, limit: usize) {
    match value {
        Value::String(s) if s.chars().count() > limit => {
            *s = s.chars().take(limit).collect::<String>() + VALUE_CUT;
        }
        Value::Array(items) => items.iter_mut().for_each(|item| cut_at(item, limit)),
        Value::Object(map) => map.values_mut().for_each(|item| cut_at(item, limit)),
        _ => {}
    }
}

fn kind_of(fact: &Value) -> Option<&str> {
    fact["entity_kind"]
        .as_str()
        .or_else(|| fact["property"].as_str())
}

/// One entry as a tool reads it: its id, its kind and its fields, each text cut.
fn entry_of(fact: &Value) -> Option<Value> {
    let id = fact["fact_id"].as_str()?;
    let kind = kind_of(fact)?;
    let mut fields = fact["value"].clone();
    cut(&mut fields);
    let mut entry = json!({ "id": id, "kind": kind, "fields": fields });
    if let Some(owner) = fact["owner"].as_str() {
        entry["owner"] = owner.into();
    }
    Some(entry)
}

/// Every text of a value, lower-cased, one after another.
fn texts(value: &Value, out: &mut String) {
    match value {
        Value::String(s) => {
            out.push(' ');
            out.push_str(&s.to_lowercase());
        }
        Value::Array(items) => items.iter().for_each(|v| texts(v, out)),
        Value::Object(map) => map.values().for_each(|v| texts(v, out)),
        Value::Number(n) => {
            out.push(' ');
            out.push_str(&n.to_string());
        }
        Value::Bool(_) | Value::Null => {}
    }
}

/// The entries of a profile read (the body of the host's profile route) whose kind or fields hold
/// the words of `query`, those with the most words first, at most `limit`. A query with no words
/// answers the entries in the order of the profile.
#[must_use]
pub fn search(body: &Value, query: &str, limit: usize) -> Vec<Value> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut found: Vec<(usize, usize, &Value)> = Vec::new();
    let facts = body["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|category| category["facts"].as_array().into_iter().flatten());
    for (order, fact) in facts.enumerate() {
        let Some(kind) = kind_of(fact) else {
            continue;
        };
        let mut text = kind.to_lowercase();
        texts(&fact["value"], &mut text);
        let hits = words.iter().filter(|w| text.contains(w.as_str())).count();
        if words.is_empty() || hits > 0 {
            found.push((hits, order, fact));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found
        .into_iter()
        .filter_map(|(_, _, fact)| entry_of(fact))
        .take(limit)
        .collect()
}

/// One entry of a node read (the body of the host's node route): the entry, at most
/// [`MAX_LIMIT`] entries it owns, and at most [`MAX_LIMIT`] entries one link away with the link's
/// kind and direction. `owned_left_out` and `linked_left_out` count the entries past the limit.
#[must_use]
pub fn entry(body: &Value) -> Option<Value> {
    let node = entry_of(&body["node"])?;
    let owned: Vec<Value> = body["owned"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(entry_of)
        .collect();
    let mut linked = Vec::new();
    for group in body["neighbours"].as_array().into_iter().flatten() {
        let link = group["link"].as_str().unwrap_or_default();
        for neighbour in group["neighbours"].as_array().into_iter().flatten() {
            if let Some(mut other) = entry_of(&neighbour["node"]) {
                other["link"] = link.into();
                other["direction"] = neighbour["direction"].clone();
                linked.push(other);
            }
        }
    }
    let mut answer = json!({ "entry": node });
    for (name, mut entries) in [("owned", owned), ("linked", linked)] {
        let left_out = entries.len().saturating_sub(MAX_LIMIT);
        entries.truncate(MAX_LIMIT);
        answer[name] = entries.into();
        if left_out > 0 {
            answer[format!("{name}_left_out")] = left_out.into();
        }
    }
    Some(answer)
}

/// The URL of a route of the subject, each segment escaped on its own.
fn subject_url(connection: &Connection, segments: &[&str]) -> Option<Url> {
    let mut url = Url::parse(&connection.subject_url("")).ok()?;
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend(segments);
    Some(url)
}

fn error(message: &str) -> String {
    json!({ "error": message }).to_string()
}

/// What a read of the host came to.
enum Read {
    Body(Value),
    Missing,
    Failed(&'static str),
}

/// The memory of the running host, read through its routes while the collection switch is on, as
/// the chat reads it.
#[derive(Clone)]
pub struct Memory {
    link: Link,
    settings: Settings,
}

impl Memory {
    #[must_use]
    pub fn new(link: Link, settings: Settings) -> Self {
        Self { link, settings }
    }

    fn read(&self, segments: &[&str]) -> Read {
        if !self.settings.collection_on() {
            return Read::Failed(MEMORY_OFF);
        }
        let Some(connection) = self.link.get() else {
            return Read::Failed("Construct is not running yet");
        };
        let Some(url) = subject_url(&connection, segments) else {
            return Read::Failed("the address of Construct could not be built");
        };
        let Ok(mut response) = crate::host::loopback_agent(HOST_WAIT)
            .get(url.as_str())
            .header("Authorization", format!("Bearer {}", connection.token))
            .call()
        else {
            return Read::Failed("Construct did not answer");
        };
        match response.status().as_u16() {
            200 => response
                .body_mut()
                .read_to_string()
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .map_or(
                    Read::Failed("the answer of Construct could not be read"),
                    Read::Body,
                ),
            404 => Read::Missing,
            _ => Read::Failed("Construct refused the read"),
        }
    }

    /// The answer to `memory-search`: `{"entries": [...]}`, or `{"error": ...}`.
    #[must_use]
    pub fn search_reply(&self, argument: &str) -> String {
        let Ok(request) = serde_json::from_str::<Value>(argument) else {
            return error("memory-search takes a JSON object");
        };
        let Some(query) = request["query"].as_str() else {
            return error("memory-search needs a query");
        };
        let limit = request["limit"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(DEFAULT_LIMIT)
            .clamp(1, MAX_LIMIT);
        match self.read(&["profile"]) {
            Read::Body(body) => json!({ "entries": search(&body, query, limit) }).to_string(),
            Read::Missing => json!({ "entries": [] }).to_string(),
            Read::Failed(reason) => error(reason),
        }
    }

    /// The answer to `memory-entry`: the entry with what it owns and links to, or `{"error": ...}`.
    #[must_use]
    pub fn entry_reply(&self, argument: &str) -> String {
        let Ok(request) = serde_json::from_str::<Value>(argument) else {
            return error("memory-entry takes a JSON object");
        };
        let Some(id) = request["id"].as_str().filter(|id| !id.is_empty()) else {
            return error("memory-entry needs an id");
        };
        // The URL drops these segments, so they would read another route.
        if id == "." || id == ".." {
            return error("there is no entry with this id");
        }
        match self.read(&["profile", "nodes", id]) {
            Read::Body(body) => entry(&body).map_or_else(
                || error("the answer of Construct could not be read"),
                |e| e.to_string(),
            ),
            Read::Missing => error("there is no entry with this id"),
            Read::Failed(reason) => error(reason),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn profile() -> Value {
        json!({ "categories": [
            { "entity_kind": "person", "facts": [
                { "fact_id": "p1", "entity_kind": "person", "property": "person",
                  "value": { "name": "Maria Lopez", "role": "runs the Northwind pilot" } },
                { "fact_id": "p2", "entity_kind": "person", "property": "person",
                  "value": { "name": "Tom Berg" } },
            ]},
            { "entity_kind": "commitment", "facts": [
                { "fact_id": "c1", "entity_kind": "commitment", "property": "commitment",
                  "owner": "p1", "value": { "text": "send the pilot plan", "due": "2026-12-15" } },
            ]},
            { "entity_kind": "project", "facts": [
                { "fact_id": "j1", "entity_kind": "project", "property": "project",
                  "value": { "title": "Northwind pilot" } },
            ]},
        ]})
    }

    fn ids(entries: &[Value]) -> Vec<&str> {
        entries.iter().map(|e| e["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn a_search_finds_the_entries_with_the_words_most_words_first() {
        let found = search(&profile(), "Northwind pilot?", 10);
        assert_eq!(ids(&found), ["p1", "j1", "c1"]);
    }

    #[test]
    fn a_search_reads_the_kind_in_any_case_and_keeps_the_owner() {
        let found = search(&profile(), "COMMITMENT", 10);
        assert_eq!(ids(&found), ["c1"]);
        assert_eq!(found[0]["owner"], "p1");
        assert_eq!(found[0]["fields"]["due"], "2026-12-15");
    }

    #[test]
    fn a_search_answers_at_most_its_limit() {
        assert_eq!(ids(&search(&profile(), "pilot", 1)), ["p1"]);
    }

    #[test]
    fn a_search_without_words_answers_the_profile_in_its_order() {
        assert_eq!(ids(&search(&profile(), " ", 2)), ["p1", "p2"]);
    }

    #[test]
    fn a_search_of_words_nobody_has_finds_nothing() {
        assert!(search(&profile(), "Contoso", 10).is_empty());
    }

    #[test]
    fn an_entry_has_what_it_owns_and_what_it_links_to() {
        let body = json!({
            "node": { "fact_id": "p1", "entity_kind": "person", "property": "person",
                      "value": { "name": "Maria Lopez" } },
            "owned": [ { "fact_id": "c1", "entity_kind": "commitment", "property": "commitment",
                         "owner": "p1", "value": { "text": "send the pilot plan" } } ],
            "neighbours": [ { "link": "works_on", "neighbours": [
                { "direction": "out", "fields": {},
                  "node": { "fact_id": "j1", "entity_kind": "project", "property": "project",
                            "value": { "title": "Northwind pilot" } } } ] } ],
            "learned_from": [ { "tool": "chat", "count": 2 } ],
        });
        let read = entry(&body).unwrap();
        assert_eq!(read["entry"]["id"], "p1");
        assert_eq!(read["owned"][0]["id"], "c1");
        assert_eq!(read["linked"][0]["id"], "j1");
        assert_eq!(read["linked"][0]["link"], "works_on");
        assert_eq!(read["linked"][0]["direction"], "out");
        assert_eq!(read["linked"][0]["fields"]["title"], "Northwind pilot");
    }

    #[test]
    fn a_long_text_is_cut_and_says_so_and_a_search_still_finds_words_past_the_cut() {
        let long = format!("{} needle", "a".repeat(VALUE_LIMIT));
        let body = json!({ "categories": [ { "entity_kind": "note", "facts": [
            { "fact_id": "n1", "entity_kind": "note", "value": { "text": long, "short": "ok" } } ] } ] });
        let found = search(&body, "needle", 5);
        let text = found[0]["fields"]["text"].as_str().unwrap();
        assert_eq!(text.chars().count(), VALUE_LIMIT + VALUE_CUT.len());
        assert!(text.ends_with(VALUE_CUT));
        assert_eq!(found[0]["fields"]["short"], "ok");
    }

    #[test]
    fn an_entry_answers_at_most_the_limit_of_each_list_and_counts_the_rest() {
        let fact = |n: usize| {
            json!({ "fact_id": format!("c{n}"), "entity_kind": "commitment",
                                       "value": { "text": "x" } })
        };
        let body = json!({
            "node": { "fact_id": "p1", "entity_kind": "person", "value": {} },
            "owned": (0..MAX_LIMIT + 3).map(fact).collect::<Vec<_>>(),
            "neighbours": [ { "link": "knows", "neighbours": [
                { "direction": "out", "node": fact(999) } ] } ],
        });
        let read = entry(&body).unwrap();
        assert_eq!(read["owned"].as_array().unwrap().len(), MAX_LIMIT);
        assert_eq!(read["owned_left_out"], 3);
        assert_eq!(read["linked"].as_array().unwrap().len(), 1);
        assert!(read.get("linked_left_out").is_none());
    }

    #[test]
    fn an_id_is_one_segment_of_the_path() {
        let connection = Connection {
            port: 4100,
            token: String::new(),
            connector_token: String::new(),
        };
        let url = subject_url(&connection, &["profile", "nodes", "a/b c?d"]).unwrap();
        assert!(
            url.as_str()
                .starts_with("http://127.0.0.1:4100/construct/v1/subjects/")
        );
        assert!(url.as_str().ends_with("/profile/nodes/a%2Fb%20c%3Fd"));
        assert_eq!(url.query(), None);
    }
}
