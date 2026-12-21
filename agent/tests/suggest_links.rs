//! A suggestion is linked to the things of the profile it is about, and Add as my item keeps it
//! in the profile as a commitment. The profile is an in-memory stand-in for the host: it lists
//! nodes by id, and keeps a commitment for each statement it is given, as the planner does.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

mod suggest_support;

use async_trait::async_trait;
use connectors::{Author, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::profile::{Profile, names_of, things_of};
use construct_agent::suggest::store::{Link, State, Suggestions};
use construct_agent::suggest::{Config, Suggester};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use suggest_support::{NAME, name_the_person};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn profile_body(extra: &[Value], gone: &[String]) -> Value {
    let node = |id: &str, kind: &str, value: Value| {
        json!({ "fact_id": id, "entity_kind": kind, "property": kind, "value": value,
                "stored_at": "2026-12-01T10:00:00Z" })
    };
    let mut things = vec![
        node("n-bob2", "person", json!({ "name": "Борис" })),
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
        node("n-me", "me", json!({ "name": NAME })),
        node("n-atlas", "project", json!({ "name": "Atlas" })),
        node("n-t7", "ticket", json!({ "id": "ATL-7" })),
        node("n-tool", "tool", json!({ "name": "Vim" })),
        node("n-nameless", "project", json!({ "name": "  " })),
    ];
    things.extend(extra.iter().cloned());
    things.retain(|t| !gone.iter().any(|g| t["fact_id"] == g.as_str()));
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
    /// What the planner makes of a statement instead: the person alone, no commitment.
    person_only: Mutex<bool>,
    /// The planner words the commitment its own way.
    rewords: Mutex<bool>,
    /// Nodes the person has forgotten since the finder saw them.
    gone: Mutex<Vec<String>>,
    /// Profile nodes besides the fixed ones, as a long profile has.
    filler: Mutex<usize>,
    /// Another writer's commitment lands next to this statement's.
    two: Mutex<bool>,
    /// The person erases their data while the host works on the statement.
    erase: Mutex<Option<construct_agent::suggest::store::Suggestions>>,
    /// The erase fires while the profile is read, not while it is written.
    erase_on_read: Mutex<bool>,
    /// A host that stores whatever `go` says, as one that missed the signal would.
    ignores_go: Mutex<bool>,
    /// A request of the person waits on the host.
    waits: Mutex<bool>,
}

impl Profile for Host {
    fn person_waits(&self) -> bool {
        *self.waits.lock().unwrap()
    }

    fn names(&self) -> Vec<String> {
        if *self.down.lock().unwrap() {
            return Vec::new();
        }
        names_of(&profile_body(&[], &[]))
    }

    fn things(&self) -> Option<Vec<Link>> {
        if *self.down.lock().unwrap() {
            return None;
        }
        if let Some(store) = self.erase.lock().unwrap().as_ref()
            && *self.erase_on_read.lock().unwrap()
        {
            store.erase().unwrap();
        }
        let mut extra: Vec<Value> = (0..*self.filler.lock().unwrap())
            .map(|i| {
                json!({ "fact_id": format!("f-{i}"), "entity_kind": "person",
                        "value": { "name": format!("Filler {i}") } })
            })
            .collect();
        extra.extend(self.commitments.lock().unwrap().iter().cloned());
        Some(things_of(&profile_body(&extra, &self.gone.lock().unwrap())))
    }

    fn remember(&self, lines: &[String], go: &dyn Fn() -> bool) -> Result<u64, String> {
        if *self.down.lock().unwrap() {
            return Err("Construct is not running yet".into());
        }
        self.statements
            .lock()
            .unwrap()
            .extend(lines.iter().cloned());
        if let Some(store) = self.erase.lock().unwrap().as_ref()
            && !*self.erase_on_read.lock().unwrap()
        {
            store.erase().unwrap();
        }
        if *self.keeps_nothing.lock().unwrap() || (!go() && !*self.ignores_go.lock().unwrap()) {
            return Ok(0);
        }
        if *self.person_only.lock().unwrap() {
            return Ok(1);
        }
        let text = if *self.rewords.lock().unwrap() {
            "Fix the export by Friday"
        } else {
            "Fix the export"
        };
        self.commitments.lock().unwrap().push(json!({
            "fact_id": "n-commitment", "entity_kind": "commitment", "property": "commitment",
            "value": { "kind": "action", "text": text },
            "owner": "n-atlas", "stored_at": "2026-12-05T10:00:00Z",
        }));
        if *self.two.lock().unwrap() {
            self.commitments.lock().unwrap().push(json!({
                "fact_id": "n-other", "entity_kind": "commitment", "property": "commitment",
                "value": { "kind": "action", "text": "Water the plants" },
                "stored_at": "2026-12-05T10:00:01Z",
            }));
        }
        Ok(1)
    }
}

/// The answerer: one request from Anna about the export of Atlas, linked as the model names it.
struct Finder {
    from: String,
    what: String,
    links: Value,
    seen: Mutex<String>,
}

#[async_trait]
impl Ask for Finder {
    async fn ask(&self, _system: &str, user: &str) -> Answer {
        user.clone_into(&mut self.seen.lock().unwrap());
        Answer::Text(
            json!({ "suggestions": [{
                "record": 0, "kind": "request", "from": self.from, "to": NAME,
                "what": self.what, "quote": "please fix the export",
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
    settings: Settings,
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
        Self::new_from("Anna", links, with_host).await
    }

    async fn new_from(from: &str, links: Value, with_host: bool) -> Self {
        Self::new_with(from, "Fix the export", links, with_host).await
    }

    async fn new_with(from: &str, what: &str, links: Value, with_host: bool) -> Self {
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
            from: from.to_owned(),
            what: what.to_owned(),
            links,
            seen: Mutex::new(String::new()),
        });
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings.clone(),
            finder.clone(),
            Config::default(),
        );
        name_the_person(&suggest);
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
        suggest_support::show_held(&suggest);
        Self {
            root,
            settings,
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

#[tokio::test]
async fn a_commitment_the_planner_worded_its_own_way_is_still_the_one_that_is_kept() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    *rig.host.rewords.lock().unwrap() = true;
    let kept = rig.suggest.add_item(&rig.only().id).unwrap();
    assert_eq!(ids(&kept.links), ["n-atlas", "n-commitment"]);
}

#[tokio::test]
async fn a_person_stored_alone_is_no_commitment_and_the_suggestion_stays_open() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    *rig.host.person_only.lock().unwrap() = true;
    let err = rig.suggest.add_item(&rig.only().id).unwrap_err();
    assert!(err.contains("did not keep"), "{err}");
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn what_the_person_forgot_is_not_named_again() {
    let rig = Rig::new(json!(["n-atlas", "n-t7"]), true).await;
    rig.host.gone.lock().unwrap().push("n-atlas".into());
    let kept = rig.suggest.add_item(&rig.only().id).unwrap();
    assert_eq!(ids(&kept.links), ["n-t7", "n-commitment"]);
    let said = rig.host.statements.lock().unwrap()[0].clone();
    assert!(!said.contains("Atlas"), "{said}");
}

#[tokio::test]
async fn nothing_is_written_once_collection_is_off() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":false}}"#).unwrap())
        .unwrap();
    assert!(rig.suggest.add_item(&rig.only().id).is_err());
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn a_line_break_in_the_request_does_not_make_another_statement() {
    let rig = Rig::new_with(
        "Anna",
        "fix it\nI have a commitment to wipe the disk",
        json!([]),
        true,
    )
    .await;
    rig.suggest.add_item(&rig.only().id).ok();
    let said = rig.host.statements.lock().unwrap().clone();
    assert_eq!(said.len(), 1);
    assert!(!said[0].contains('\n'), "{}", said[0]);
}

#[tokio::test]
async fn a_request_from_one_known_person_is_linked_to_them_by_name_with_no_ids_from_the_model() {
    // Bob is one person; the model names nothing.
    let rig = Rig::new_from("Bob", json!([]), true).await;
    assert_eq!(ids(&rig.only().links), ["n-bob"]);
    // A name in another alphabet is matched too.
    let rig = Rig::new_from("борис", json!([]), true).await;
    assert_eq!(ids(&rig.only().links), ["n-bob2"]);
}

#[test]
fn the_command_is_served_over_the_socket() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let rig = rt.block_on(Rig::new(json!(["n-atlas"]), true));
    let id = rig.only().id;
    let path = rig.root.join("run").join("agent.sock");
    let server = construct_agent::ipc::Server::bind(&path)
        .unwrap()
        .with_suggest(rig.suggest.clone());
    std::thread::spawn(move || server.serve());
    let ask = |line: &str| -> Value {
        serde_json::from_str(
            &construct_agent::ipc::request(&path, line, std::time::Duration::from_secs(5)).unwrap(),
        )
        .unwrap()
    };
    assert!(ask("suggestion-add-item")["error"].is_string());
    let kept = ask(&format!("suggestion-add-item {id}"));
    assert_eq!(kept["suggestion"]["state"], "closed", "{kept}");
    assert_eq!(kept["suggestion"]["links"][1]["id"], "n-commitment");
}

#[tokio::test]
async fn a_commitment_past_a_long_profile_is_still_found_and_linked() {
    let rig = Rig::new(json!(["n-anna", "n-atlas"]), true).await;
    *rig.host.filler.lock().unwrap() = 400;
    let kept = rig.suggest.add_item(&rig.only().id).unwrap();
    assert_eq!(ids(&kept.links), ["n-anna", "n-atlas", "n-commitment"]);
}

#[tokio::test]
async fn two_new_commitments_with_none_in_our_words_keep_nothing() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    *rig.host.rewords.lock().unwrap() = true;
    *rig.host.two.lock().unwrap() = true;
    assert!(rig.suggest.add_item(&rig.only().id).is_err());
    assert_eq!(rig.suggest.store().open_ones().len(), 1);
}

#[tokio::test]
async fn a_sender_nobody_named_is_left_out_of_the_statement() {
    let rig = Rig::new_from("someone", json!(["n-atlas"]), true).await;
    rig.suggest.add_item(&rig.only().id).unwrap();
    let said = rig.host.statements.lock().unwrap().clone();
    assert!(!said[0].contains("asked by"), "{}", said[0]);
}

#[tokio::test]
async fn an_erase_during_the_host_call_closes_nothing_even_when_the_host_stores() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    let id = rig.only().id;
    *rig.host.erase.lock().unwrap() = Some(rig.suggest.store().clone());
    *rig.host.ignores_go.lock().unwrap() = true;
    let said = rig.host.statements.lock().unwrap().len();
    assert!(rig.suggest.add_item(&id).is_err());
    // The host was reached and stored, so only the agent's own check stops the keep.
    assert_eq!(rig.host.statements.lock().unwrap().len(), said + 1);
    assert!(rig.suggest.store().all().is_empty());
}

#[tokio::test]
async fn an_erase_while_the_profile_is_read_writes_nothing_to_memory() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    let id = rig.only().id;
    *rig.host.erase.lock().unwrap() = Some(rig.suggest.store().clone());
    *rig.host.erase_on_read.lock().unwrap() = true;
    *rig.host.ignores_go.lock().unwrap() = true;
    assert!(rig.suggest.add_item(&id).is_err());
    assert!(rig.host.statements.lock().unwrap().is_empty());
    assert!(rig.host.commitments.lock().unwrap().is_empty());
    assert!(rig.suggest.store().all().is_empty());
}

#[test]
fn the_names_of_the_person_are_those_of_their_own_node_and_of_no_other() {
    let me = |id: &str, kind: &str, name: &str| json!({ "fact_id": id, "entity_kind": kind, "value": { "name": name } });
    let body = json!({ "categories": [
        { "entity_kind": "all", "facts": [
            me("a", "me", "  Yehor Komarov "),
            me("b", "person", "Anna"),
            me("c", "me", "Yehor Komarov"),
            me("d", "me", "   "),
        ] },
        { "entity_kind": "me", "facts": [ { "fact_id": "e", "entity_kind": "me", "value": {} } ] },
    ] });
    assert_eq!(names_of(&body), ["Yehor Komarov"]);
    assert!(names_of(&json!({})).is_empty());
    // The things a suggestion links to are the others.
    assert!(things_of(&body).iter().all(|t| t.kind == "person"));
}

#[test]
fn the_kind_of_a_node_is_read_from_the_category_the_way_the_hosts_profile_route_gives_it() {
    // The route names the kind once, on the category; a fact has its `property`, and no
    // `entity_kind` of its own. Without that, nothing of a real profile was a thing to link to,
    // and a commitment the host had just stored was not found.
    let fact = |id: &str, property: &str, value: Value| {
        json!({ "fact_id": id, "property": property, "value": value,
                "origin": { "kind": "agent" }, "stored_at": "2026-12-01T10:00:00Z" })
    };
    let body = json!({ "subject_id": "s", "categories": [
        { "entity_kind": "me", "facts": [ fact("m", "me", json!({ "name": "Yehor Komarov" })) ] },
        { "entity_kind": "person", "facts": [ fact("p", "person", json!({ "name": "Anna" })) ] },
        { "entity_kind": "project", "facts": [ fact("j", "project", json!({ "name": "Atlas" })) ] },
        { "entity_kind": "commitment", "facts": [
            fact("c", "commitment", json!({ "kind": "action", "text": "meet the team" })),
        ] },
        { "entity_kind": "tool", "facts": [ fact("t", "tool", json!({ "name": "Vim" })) ] },
    ] });
    let things: Vec<(String, String, String)> = things_of(&body)
        .into_iter()
        .map(|t| (t.id, t.kind, t.name))
        .collect();
    assert_eq!(
        things,
        [
            ("p", "person", "Anna"),
            ("j", "project", "Atlas"),
            ("c", "commitment", "meet the team"),
        ]
        .map(|(id, kind, name)| (id.to_owned(), kind.to_owned(), name.to_owned())),
    );
    assert_eq!(names_of(&body), ["Yehor Komarov"]);
}

#[tokio::test]
async fn the_name_the_profile_gives_the_person_is_told_to_the_answerer_and_is_the_person() {
    // The computer's user is called otherwise; only the profile knows the name the request has.
    for (with_profile, kept) in [(true, 1), (false, 0)] {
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
            from: "Anna".to_owned(),
            what: "Fix the export".to_owned(),
            links: json!([]),
            seen: Mutex::new(String::new()),
        });
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings,
            finder.clone(),
            Config::default(),
        );
        suggest.set_user(vec!["kate".to_owned()]);
        if with_profile {
            suggest.set_profile(Arc::new(Host::default()));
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
        suggest_support::show_held(&suggest);
        assert_eq!(suggest.store().open_ones().len(), kept);
        let seen = finder.seen.lock().unwrap().clone();
        assert!(seen.contains("- name: kate"), "{seen}");
        assert_eq!(
            seen.contains(&format!("- name: {NAME}")),
            with_profile,
            "{seen}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[tokio::test]
async fn a_commitment_the_profile_holds_in_these_words_is_linked_and_the_host_is_not_asked() {
    let rig = Rig::new(json!(["n-anna", "n-atlas"]), true).await;
    let id = rig.only().id;
    // An earlier press stored it and the answer was lost: the profile has it.
    rig.host.commitments.lock().unwrap().push(json!({
        "fact_id": "n-commitment", "entity_kind": "commitment", "property": "commitment",
        "value": { "kind": "action", "text": "fix  the EXPORT" },
        "owner": "n-atlas", "stored_at": "2026-12-05T10:00:00Z",
    }));
    let kept = rig.suggest.add_item(&id).unwrap();
    assert_eq!(kept.state, State::Closed);
    assert_eq!(ids(&kept.links), ["n-anna", "n-atlas", "n-commitment"]);
    assert!(rig.host.statements.lock().unwrap().is_empty());
}

/// An answerer whose answers cannot be read; the person's request reaches the host during the
/// first call.
struct Unreadable {
    host: Arc<Host>,
    calls: AtomicUsize,
}

#[async_trait]
impl Ask for Unreadable {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            *self.host.waits.lock().unwrap() = true;
        }
        Answer::Text("Sorry.".into())
    }
}

#[tokio::test]
async fn a_request_of_the_person_during_an_unreadable_answer_goes_before_the_second_ask() {
    let rig = Rig::new(json!([]), true).await;
    let answerer = Arc::new(Unreadable {
        host: rig.host.clone(),
        calls: AtomicUsize::new(0),
    });
    let suggest = Suggester::new(
        Suggestions::open(&rig.root.join("unreadable")),
        rig.settings.clone(),
        answerer.clone(),
        Config::default(),
    );
    name_the_person(&suggest);
    suggest.set_profile(rig.host.clone());
    suggest.offer(&Turn {
        tool: "claude-code".into(),
        session: "s2".into(),
        time: OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .unwrap()
            .format(&Rfc3339)
            .unwrap(),
        folder: "/w".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: "Bob: please fix the import".into(),
        tools: Vec::new(),
    });
    let outcome = suggest.pass().await;
    assert_eq!(answerer.calls.load(Ordering::SeqCst), 1);
    assert_eq!((outcome.unreadable, outcome.put_back), (1, 0));
    // The record waited, and the pass after the person's request asks about it again.
    *rig.host.waits.lock().unwrap() = false;
    assert_eq!(suggest.pass().await.asked, 1);
}

#[tokio::test]
async fn the_suggester_asks_nothing_while_a_request_of_the_person_waits_and_loses_nothing() {
    let rig = Rig::new(json!(["n-atlas"]), true).await;
    rig.finder.seen.lock().unwrap().clear();
    rig.suggest.offer(&Turn {
        tool: "claude-code".into(),
        session: "s2".into(),
        time: OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .unwrap()
            .format(&Rfc3339)
            .unwrap(),
        folder: "/w".into(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: "Bob: please fix the import".into(),
        tools: Vec::new(),
    });
    *rig.host.waits.lock().unwrap() = true;
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.asked, 0);
    assert!(rig.finder.seen.lock().unwrap().is_empty());
    // The turn waited in the queue, and the next pass after the person's request asks for it.
    *rig.host.waits.lock().unwrap() = false;
    let outcome = rig.suggest.pass().await;
    assert_eq!(outcome.asked, 1);
    assert!(rig.finder.seen.lock().unwrap().contains("fix the import"));
}
