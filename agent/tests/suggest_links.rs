//! A suggestion is linked to the things of the profile it is about, and Add as my item keeps it
//! in the profile as a commitment. The profile is an in-memory stand-in for the host: it lists
//! nodes by id, and keeps a commitment for each statement it is given, as the planner does.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::profile::{Profile, things_of};
use construct_agent::suggest::store::{Link, State, Suggestions};
use construct_agent::suggest::{Config, Suggester};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn profile_body(extra: &[Value]) -> Value {
    let node = |id: &str, kind: &str, value: Value| {
        json!({ "fact_id": id, "entity_kind": kind, "property": kind, "value": value,
                "stored_at": "2026-12-01T10:00:00Z" })
    };
    let mut things = vec![
        node(
            "n-anna",
            "person",
            json!({ "name": "Anna", "space": "work" }),
        ),
        node(
            "n-anna-home",
            "person",
            json!({ "name": "Anna", "space": "personal" }),
        ),
        node("n-bob", "person", json!({ "name": "Bob" })),
        node("n-atlas", "project", json!({ "name": "Atlas" })),
        node("n-t7", "ticket", json!({ "id": "ATL-7" })),
        node("n-tool", "tool", json!({ "name": "Vim" })),
        node("n-nameless", "project", json!({ "name": "  " })),
    ];
    things.extend(extra.iter().cloned());
    json!({ "categories": [{ "entity_kind": "all", "facts": things }] })
}

/// The host as a test stands it: a fixed profile, and a commitment for each statement.
#[derive(Default)]
struct Host {
    statements: Mutex<Vec<String>>,
    commitments: Mutex<Vec<Value>>,
    /// What the planner makes of a statement: nothing, when set.
    keeps_nothing: Mutex<bool>,
    down: Mutex<bool>,
}

impl Profile for Host {
    fn things(&self) -> Option<Vec<Link>> {
        if *self.down.lock().unwrap() {
            return None;
        }
        Some(things_of(&profile_body(&self.commitments.lock().unwrap())))
    }

    fn remember(&self, lines: &[String]) -> Result<u64, String> {
        if *self.down.lock().unwrap() {
            return Err("Construct is not running yet".into());
        }
        self.statements
            .lock()
            .unwrap()
            .extend(lines.iter().cloned());
        if *self.keeps_nothing.lock().unwrap() {
            return Ok(0);
        }
        self.commitments.lock().unwrap().push(json!({
            "fact_id": "n-commitment", "entity_kind": "commitment", "property": "commitment",
            "value": { "kind": "action", "text": "Fix the export" },
            "owner": "n-atlas", "stored_at": "2026-12-05T10:00:00Z",
        }));
        Ok(1)
    }
}

/// The answerer: one request from Anna about the export of Atlas, linked as the model names it.
struct Finder {
    links: Value,
    seen: Mutex<String>,
}

#[async_trait]
impl Ask for Finder {
    async fn ask(&self, _system: &str, user: &str) -> Answer {
        user.clone_into(&mut self.seen.lock().unwrap());
        Answer::Text(
            json!({ "suggestions": [{
                "record": 0, "kind": "request", "from": "Anna",
                "what": "Fix the export", "quote": "please fix the export",
                "line": "I would fix the export.",
                "options": [{ "id": "add_item", "does": "Adds it to your list." }],
                "links": self.links,
            }] })
            .to_string(),
        )
    }
}

struct Rig {
    root: PathBuf,
    suggest: Suggester,
    host: Arc<Host>,
    finder: Arc<Finder>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Rig {
    async fn new(links: Value, with_host: bool) -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "cb-suggest-links-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let finder = Arc::new(Finder {
            links,
            seen: Mutex::new(String::new()),
        });
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings,
            finder.clone(),
            Config::default(),
        );
        let host = Arc::new(Host::default());
        if with_host {
            suggest.set_profile(host.clone());
        }
        suggest.offer(&Turn {
            tool: "claude-code".into(),
            session: "s1".into(),
            time: OffsetDateTime::now_utc()
                .replace_nanosecond(0)
                .unwrap()
                .format(&Rfc3339)
                .unwrap(),
            folder: "/w".into(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: "Anna: please fix the export".into(),
            tools: Vec::new(),
        });
        suggest.pass().await;
        Self {
            root,
            suggest,
            host,
            finder,
        }
    }

    fn only(&self) -> construct_agent::suggest::store::Suggestion {
        let open = self.suggest.store().open_ones();
        assert_eq!(open.len(), 1);
        open[0].clone()
    }
}

fn ids(links: &[Link]) -> Vec<&str> {
    links.iter().map(|l| l.id.as_str()).collect()
}

#[tokio::test]
async fn a_request_from_a_colleague_about_a_project_is_linked_to_both() {
    let rig = Rig::new(json!(["n-anna", "n-atlas", "n-t7"]), true).await;
    let s = rig.only();
    assert_eq!(ids(&s.links), ["n-anna", "n-atlas", "n-t7"]);
    assert_eq!(s.links[0].kind, "person");
    assert_eq!(s.links[1].name, "Atlas");
    // The answerer is shown the things by id, and only the kinds a suggestion links to.
    let shown = rig.finder.seen.lock().unwrap().clone();
    assert!(shown.contains("- id n-atlas (project): Atlas"));
    assert!(shown.contains("- id n-t7 (ticket): ATL-7"));
    assert!(!shown.contains("Vim"));
    // The links are in the list the app reads.
    let line: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert_eq!(line["suggestions"][0]["links"][1]["id"], "n-atlas");
}

#[tokio::test]
async fn an_id_the_answerer_made_up_is_not_a_link() {
    let rig = Rig::new(json!(["n-atlas", "n-nope", "n-tool", "n-atlas"]), true).await;
    // Atlas once; the made-up id and the kind that is no link are left out. Two people are
    // called Anna, so who asked is not guessed from the name.
    assert_eq!(ids(&rig.only().links), ["n-atlas"]);
}

#[tokio::test]
async fn without_a_profile_a_suggestion_has_no_links() {
    let rig = Rig::new(json!(["n-atlas"]), false).await;
    assert!(rig.only().links.is_empty());
    assert!(rig.finder.seen.lock().unwrap().contains("(nothing)"));
    let line: Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert!(line["suggestions"][0].get("links").is_none());
}

#[tokio::test]
async fn add_as_my_item_keeps_a_commitment_linked_to_the_same_things() {
    let rig = Rig::new(json!(["n-anna", "n-atlas", "n-t7"]), true).await;
    let id = rig.only().id;
    let kept = rig.suggest.add_item(&id).unwrap();
    assert_eq!(kept.state, State::Closed);
    // The profile shows the commitment, and the suggestion links to it with the rest.
    assert_eq!(
        ids(&kept.links),
        ["n-anna", "n-atlas", "n-t7", "n-commitment"]
    );
    assert_eq!(kept.links[3].kind, "commitment");
    // The one statement names the things, so the planner links the commitment to the same nodes,
    // and it is the only thing sent anywhere.
    let said = rig.host.statements.lock().unwrap().clone();
    assert_eq!(said.len(), 1);
    for part in [
        "Fix the export",
        "asked by Anna",
        "project Atlas",
        "ticket ATL-7",
    ] {
        assert!(said[0].contains(part), "{part}: {}", said[0]);
    }
    assert!(rig.suggest.store().open_ones().is_empty());
    // Once kept it is not kept again.
    assert!(rig.suggest.add_item(&id).is_err());
    assert_eq!(rig.host.statements.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_line_of_the_command_is_the_closed_suggestion_or_an_error() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    let id = rig.only().id;
    let line: Value = serde_json::from_str(&rig.suggest.add_item_line(&id)).unwrap();
    assert_eq!(line["suggestion"]["state"], "closed");
    let line: Value = serde_json::from_str(&rig.suggest.add_item_line("nope")).unwrap();
    assert!(line["error"].as_str().is_some());
}

#[tokio::test]
async fn a_host_that_keeps_nothing_leaves_the_suggestion_open() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    *rig.host.keeps_nothing.lock().unwrap() = true;
    let id = rig.only().id;
    assert!(
        rig.suggest
            .add_item(&id)
            .unwrap_err()
            .contains("did not keep")
    );
    *rig.host.down.lock().unwrap() = true;
    assert!(rig.suggest.add_item(&id).is_err());
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn without_a_profile_add_as_my_item_keeps_nothing() {
    let rig = Rig::new(json!([]), false).await;
    let id = rig.only().id;
    assert!(rig.suggest.add_item(&id).is_err());
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}
