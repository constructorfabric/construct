//! The Memory of the computer as the phone sync reads it: the facts of the person with the linked profile, read once for
//! every page and every type of a pass, the token that stands for them, and the items of `sync-facts`. The objects of the
//! types are in [`super::memory_types`].

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Value, json};

use super::sync::{Data, FactsRead, ProfileRead, Reason, digest, token};

/// The facts of one read, with what they stand for: the version of the profile they were read
/// at and how many erasures had begun by then.
struct KeptFacts {
    version: u64,
    erasures: u64,
    read: Arc<FactsRead>,
}

/// The Memory over one [`Data`].
pub(super) struct Memory {
    data: Arc<dyn Data>,
    /// The facts read last, kept while the profile stays at the version they were read at.
    kept: Mutex<Option<KeptFacts>>,
    /// How many erasures have begun (see `manage::Manager::erasures`).
    erasures: OnceLock<Arc<dyn Fn() -> u64 + Send + Sync>>,
}

impl Memory {
    pub(super) fn new(data: Arc<dyn Data>) -> Self {
        Self {
            data,
            kept: Mutex::new(None),
            erasures: OnceLock::new(),
        }
    }

    /// What was read is not used again once `erasures` says another number. Only the first call counts.
    pub(super) fn kept_until(&self, erasures: Arc<dyn Fn() -> u64 + Send + Sync>) {
        let _ = self.erasures.set(erasures);
    }

    /// The token of the Memory; reads only the version of the profile when it has one.
    pub(super) fn token(&self) -> Result<String, Reason> {
        // A profile with no version has no natural token: the facts themselves are the basis.
        if let Some(version) = self.data.facts_version()? {
            return Ok(token("facts", &format!("v{version}")));
        }
        Ok(token_of(&*self.data.facts().map(Arc::new)?))
    }

    /// The facts, read from the data once for every page of a pass.
    ///
    /// A pass over the facts is several requests, and each one needs the same read; a person with
    /// a big profile cannot be read again for each page within a phone's wait. The read is kept
    /// while the version of the profile (which is also what the token stands for) and the number
    /// of erasures are the ones it was read at, and a read that comes while another is going on
    /// waits for it. A profile with no version is read for each request, as there is nothing to
    /// tell that it did not change.
    pub(super) fn read(&self) -> Result<Arc<FactsRead>, Reason> {
        let mut kept = crate::sync::lock(&self.kept);
        let now = self.data.facts_version()?;
        let erasures = self.erasures.get().map_or(0, |erasures| erasures());
        if let (Some(version), Some(held)) = (now, kept.as_ref())
            && held.version == version
            && held.erasures == erasures
        {
            return Ok(Arc::clone(&held.read));
        }
        let read = Arc::new(self.data.facts()?);
        // Keyed by the version the read started at: when the facts moved on meanwhile, the next
        // request sees a newer version and reads again.
        *kept = read.version.map(|version| KeptFacts {
            version,
            erasures,
            read: Arc::clone(&read),
        });
        Ok(read)
    }
}

/// The token of what was read.
pub(super) fn token_of(read: &FactsRead) -> String {
    let basis = match read.version {
        Some(version) => format!("v{version}"),
        None => digest(
            &items(read)
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .iter()
                .map(String::as_bytes)
                .collect::<Vec<_>>(),
        ),
    };
    token("facts", &basis)
}

/// The items of `sync-facts`: the facts, then the profile.
pub(super) fn items(read: &FactsRead) -> Vec<Value> {
    read.facts
        .iter()
        .filter_map(fact_item)
        .chain(profile_items(&read.profile))
        .collect()
}

/// The parts of a node that make a `thing` item, or `None` for a node the gear gave without one.
fn thing_parts(raw: &Value) -> Option<(&str, &str, &str, &Value, &str)> {
    let text = |key: &str| raw.get(key).and_then(Value::as_str);
    Some((
        text("fact_id")?,
        text("entity_kind")?,
        text("property")?,
        raw.get("value")?,
        text("stored_at")?,
    ))
}

/// The `thing`, `link` and `learned` items of a profile, in this order.
pub(super) fn profile_items(profile: &ProfileRead) -> Vec<Value> {
    let ids: BTreeSet<&str> = profile
        .nodes
        .iter()
        .filter_map(|n| thing_parts(n).map(|(id, ..)| id))
        .collect();
    let mut things = Vec::new();
    let mut links = Vec::new();
    let mut learned = Vec::new();
    for raw in &profile.nodes {
        let text = |key: &str| raw.get(key).and_then(Value::as_str);
        let Some((id, kind, property, value, time)) = thing_parts(raw) else {
            continue;
        };
        let mut item = json!({
            "kind": "thing",
            "id": id,
            "entity_kind": kind,
            "property": property,
            "value": value,
            "time": time,
        });
        if let Some(space) = value.get("space").and_then(Value::as_str) {
            item["space"] = json!(space);
        }
        if let Some(owner) = text("owner") {
            item["owner"] = json!(owner);
        }
        things.push(item);
        let Some(detail) = profile.details.get(id) else {
            continue;
        };
        for group in detail["neighbours"].as_array().into_iter().flatten() {
            let Some(link) = group["link"].as_str() else {
                continue;
            };
            for neighbour in group["neighbours"].as_array().into_iter().flatten() {
                // A link to a node that is not on the page (forgotten, or cut off) is left out.
                let (Some("out"), Some(to)) = (
                    neighbour["direction"].as_str(),
                    neighbour["node"]["fact_id"]
                        .as_str()
                        .filter(|to| ids.contains(to)),
                ) else {
                    continue;
                };
                links.push(json!({
                    "kind": "link",
                    "from": id,
                    "link": link,
                    "to": to,
                    "fields": neighbour.get("fields").cloned().unwrap_or_else(|| json!({})),
                }));
            }
        }
        for source in detail["learned_from"].as_array().into_iter().flatten() {
            if let (Some(tool), Some(count)) = (source["tool"].as_str(), source["count"].as_u64()) {
                learned.push(json!({"kind": "learned", "id": id, "tool": tool, "count": count}));
            }
        }
    }
    things.extend(links);
    things.extend(learned);
    things
}

pub(super) fn fact_item(raw: &Value) -> Option<Value> {
    let text = |key: &str| raw.get(key).and_then(Value::as_str);
    let mut item = json!({
        "kind": "fact",
        "id": text("fact_id")?,
        "entity_kind": text("entity_kind")?,
        "property": text("property")?,
        "value": raw.get("value")?,
        "time": text("stored_at")?,
    });
    if let Some(tool) = text("tool") {
        item["tool"] = json!(tool);
    }
    Some(item)
}
