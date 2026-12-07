//! What a suggestion needs of the person's profile: the things in it that a suggestion can be
//! about (read by their ids), the names the person goes by, and a way to keep a statement in it.

use serde_json::Value;

use super::store::Link;

/// The most things of the profile the finder is shown.
pub const MAX_THINGS: usize = 150;
/// The kinds of node a suggestion links to.
pub const KINDS: [&str; 5] = ["person", "project", "product", "ticket", "commitment"];
/// The fields a node of these kinds is named by, in order.
const NAME_FIELDS: [&str; 4] = ["name", "title", "id", "text"];
const MAX_NAME: usize = 120;
/// The kind of the node that is the person themselves, named by its `name`.
const ME: &str = "me";

/// What the host of the person's profile gives. Blocking: the agent's own calls to the host are.
pub trait Profile: Send + Sync {
    /// The things a suggestion can link to; `None` when the profile cannot be read now.
    fn things(&self) -> Option<Vec<Link>>;

    /// The names the person goes by in the profile (its own node of them); none when it has no
    /// name for them or cannot be read now.
    fn names(&self) -> Vec<String> {
        Vec::new()
    }

    /// Keeps the statements (one to a line) in the profile through the facts route, and says how
    /// many facts the host stored. The person is waiting for the answer, so it goes before what
    /// the agent sends on its own, and it is not tried over and over.
    ///
    /// # Errors
    /// One line of why the host did not take them.
    fn remember(&self, lines: &[String], go: &dyn Fn() -> bool) -> Result<u64, String>;

    /// Whether a request of the person waits on the host now: the suggester's own calls to the
    /// model do not start meanwhile.
    fn person_waits(&self) -> bool {
        false
    }
}

/// The kind of a node in a profile read. The host's profile route names it once, on the category;
/// a fact carries only its `property`, which is the kind as well. A fact that names its kind
/// itself (the other routes do) is read as it says.
fn kind_in<'a>(category: &'a Value, fact: &'a Value) -> Option<&'a str> {
    fact["entity_kind"]
        .as_str()
        .or_else(|| category["entity_kind"].as_str())
        .or_else(|| fact["property"].as_str())
}

/// The things of a profile read (the body of the host's profile route): the nodes of the kinds a
/// suggestion links to, with an id and a name each.
#[must_use]
pub fn things_of(body: &Value) -> Vec<Link> {
    let mut out = Vec::new();
    for category in body["categories"].as_array().into_iter().flatten() {
        for fact in category["facts"].as_array().into_iter().flatten() {
            let (Some(id), Some(kind)) = (fact["fact_id"].as_str(), kind_in(category, fact)) else {
                continue;
            };
            if !KINDS.contains(&kind) {
                continue;
            }
            let value = &fact["value"];
            let Some(name) = NAME_FIELDS
                .iter()
                .filter_map(|f| value[*f].as_str())
                .map(str::trim)
                .find(|n| !n.is_empty())
            else {
                continue;
            };
            out.push(Link {
                id: id.to_owned(),
                kind: kind.to_owned(),
                name: name.chars().take(MAX_NAME).collect(),
            });
        }
    }
    // The nodes a suggestion links to first, so a long list of commitments cannot push them out.
    out.sort_by_key(|t| KINDS.iter().position(|k| *k == t.kind));
    out
}

/// The names of the person in a profile read: the name of their own node (the one of kind `me`).
#[must_use]
pub fn names_of(body: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for category in body["categories"].as_array().into_iter().flatten() {
        for fact in category["facts"].as_array().into_iter().flatten() {
            if kind_in(category, fact) != Some(ME) {
                continue;
            }
            let Some(name) = fact["value"]["name"].as_str().map(str::trim) else {
                continue;
            };
            let name: String = name.chars().take(MAX_NAME).collect();
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// The profile of the running host, read and written through its routes.
pub struct HostProfile {
    pub link: crate::chat::Link,
    pub manager: crate::manage::Manager,
}

impl HostProfile {
    /// The profile as the host gives it; none when there is no host or it does not answer.
    fn read(&self) -> Option<Value> {
        let connection = self.link.get()?;
        let mut response = crate::host::loopback_agent(std::time::Duration::from_secs(5))
            .get(&connection.subject_url("profile"))
            .header("Authorization", format!("Bearer {}", connection.token))
            .call()
            .ok()?;
        if response.status().as_u16() != 200 {
            return None;
        }
        serde_json::from_str(&response.body_mut().read_to_string().ok()?).ok()
    }
}

impl Profile for HostProfile {
    fn things(&self) -> Option<Vec<Link>> {
        self.read().map(|body| things_of(&body))
    }

    fn names(&self) -> Vec<String> {
        self.read().map(|body| names_of(&body)).unwrap_or_default()
    }

    fn person_waits(&self) -> bool {
        self.manager.person_waits()
    }

    fn remember(&self, lines: &[String], go: &dyn Fn() -> bool) -> Result<u64, String> {
        let done = self.manager.remember_now(lines, go);
        // A line the host refused is not stored: it is no success.
        match (done.error, done.refused) {
            (Some(error), _) => Err(error),
            (None, Some(refused)) => Err(refused.reason),
            (None, None) => Ok(done.stored),
        }
    }
}
