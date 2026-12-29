//! The erasure of the person and the switch that follows it, against a fake host (a local port
//! that records the calls and answers as scripted).
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use connectors::{Author, Record, Role, Turn};
use construct_agent::chat::Link;
use construct_agent::erase::{OwnStore, OwnStores};
use construct_agent::host::Connection;
use construct_agent::manage::Manager;
use construct_agent::records::{FileSink, Progress, Sink};
use construct_agent::settings::{Settings, Update};
use serde_json::{Value, json};

mod common;

use common::fake_host::{FakeHost, TOKEN};
use common::stand::{set_collection, timing, wait_for};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const SETTINGS_ON: &str =
    r#"{"subject_id":"s","personalization_enabled":true,"erasure_in_progress":false}"#;
const SETTINGS_OFF: &str =
    r#"{"subject_id":"s","personalization_enabled":false,"erasure_in_progress":false}"#;
/// The list of the facts of a person who has a profile.
const PROFILE: &str = r#"{"items":[{}],"page_info":{},"version":3}"#;
const ERASING: &str =
    r#"{"subject_id":"s","personalization_enabled":false,"erasure_in_progress":true}"#;

struct Stand {
    root: PathBuf,
    settings: Settings,
    link: Link,
    manage: Manager,
}

impl Stand {
    /// A person who has answered the first-start question and kept the switches.
    fn new() -> Self {
        let stand = Self::unanswered();
        common::stand::answer(&stand.settings);
        stand
    }

    /// A fresh install: the first-start question is open.
    fn unanswered() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cb-erase-it-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let settings = Settings::open(&root.join("config")).unwrap();
        // A model is set, so a queued prompt would really be sent.
        let model =
            json!({ "model": { "base_url": "http://127.0.0.1:9", "model": "m", "api_key": "k" } });
        settings
            .apply(Update::parse(&model.to_string()).unwrap())
            .unwrap();
        let link = Link::default();
        let manage =
            Manager::open_with(&root.join("data"), settings.clone(), link.clone(), timing())
                .unwrap();
        Self {
            root,
            settings,
            link,
            manage,
        }
    }

    fn switch(&self, json: &str) -> Result<(), String> {
        self.manage.apply_settings(Update::parse(json).unwrap())
    }

    fn switch_on(&self) -> Result<(), String> {
        self.switch(r#"{"collection":{"enabled":true}}"#)
    }

    fn collecting(&self) -> bool {
        self.settings.collection_on()
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn calls(host: &FakeHost) -> Vec<(String, String)> {
    host.calls
        .lock()
        .unwrap()
        .iter()
        .map(|c| (c.method.clone(), c.path.clone()))
        .collect()
}

fn route(rest: &str) -> String {
    format!(
        "/construct/v1/subjects/{}/{rest}",
        toolkit_security::constants::DEFAULT_SUBJECT_ID
    )
}

fn reply(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_erase_command_calls_the_erasure_route_and_turns_all_collection_off() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert!(stand.collecting());

    let answer = reply(&stand.manage.erase());
    assert_eq!(answer["erasure"], "started", "{answer}");
    assert_eq!(answer["collection_enabled"], false);
    assert!(!stand.collecting());
    assert_eq!(
        calls(&host),
        [
            ("GET".to_string(), route("settings")),
            ("POST".to_string(), route("erasure")),
        ]
    );
    let calls = host.calls.lock().unwrap();
    assert!(
        calls
            .iter()
            .all(|c| c.authorization == format!("Bearer {TOKEN}"))
    );
}

#[test]
fn a_switch_on_during_the_erasure_is_refused() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    host.answer(200, ERASING);

    let reason = stand.switch_on().unwrap_err();
    assert_eq!(reason, "collection stays off: an erasure is still running");
    assert!(!stand.collecting());
    assert_eq!(calls(&host), [("GET".to_string(), route("settings"))]);
}

#[test]
fn after_the_erasure_a_switch_on_turns_personalization_on_before_anything_is_collected() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    host.answer(200, SETTINGS_OFF);
    host.answer(200, SETTINGS_ON);
    // The answer to the second call is held back, so the state in between can be looked at.
    *host.delay.lock().unwrap() = Duration::from_millis(400);

    let stand = std::sync::Arc::new(stand);
    let switching = {
        let stand = std::sync::Arc::clone(&stand);
        thread::spawn(move || stand.switch_on())
    };
    wait_for("the call that turns personalization on", || {
        host.count() == 2
    });
    assert!(
        !stand.collecting(),
        "collection was on before the host had personalization on"
    );
    switching.join().unwrap().unwrap();
    assert!(stand.collecting());

    assert_eq!(
        calls(&host),
        [
            ("GET".to_string(), route("settings")),
            ("PUT".to_string(), route("settings")),
        ]
    );
    assert_eq!(
        host.calls.lock().unwrap()[1].body,
        json!({ "personalization_enabled": true })
    );
}

#[test]
fn a_switch_on_leaves_personalization_alone_when_it_is_on() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    host.answer(200, SETTINGS_ON);

    stand.switch_on().unwrap();
    assert!(stand.collecting());
    assert_eq!(calls(&host), [("GET".to_string(), route("settings"))]);
}

#[test]
fn a_resume_that_waited_behind_an_erasure_leaves_collection_and_personalization_off() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let at = (time::OffsetDateTime::now_utc() + time::Duration::hours(1))
        .replace_nanosecond(0)
        .unwrap();
    let pause = json!({ "collection": { "enabled": false, "resume_at": at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap() } });
    stand
        .settings
        .apply(Update::parse(&pause.to_string()).unwrap())
        .unwrap();
    // The erasure's two calls, then what a switch-on behind it would be answered.
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    host.answer(200, SETTINGS_OFF);
    host.answer(200, SETTINGS_ON);

    // The resume found the pause due, and the erasure got the lock first.
    let apply = |update: Update| {
        assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
        stand.manage.apply_settings(update)
    };
    construct_agent::resume::resume_once(&stand.settings, &apply, at);

    assert!(!stand.collecting());
    assert_eq!(stand.settings.collection().resume_at, None);
    assert_eq!(
        calls(&host),
        [
            ("GET".to_string(), route("settings")),
            ("POST".to_string(), route("erasure")),
        ]
    );
}

/// What the agent answers to a timed pause asked for while everything is being deleted.
const PAUSE_REFUSED: &str = "a timed pause cannot start while everything is being deleted";

/// An hour from now, to the second.
fn in_an_hour() -> time::OffsetDateTime {
    (time::OffsetDateTime::now_utc() + time::Duration::hours(1))
        .replace_nanosecond(0)
        .unwrap()
}

/// The request of "For 1 hour" in the menu: collection off until `at`.
fn timed_pause(at: time::OffsetDateTime) -> String {
    json!({ "collection": { "enabled": false, "resume_at": at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap() } })
    .to_string()
}

/// A gear reset that says when it has started and returns only once `release` is set, so a test
/// can act while the erase command runs.
fn held_gear_reset(stand: &Stand) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (s, r) = (Arc::clone(&started), Arc::clone(&release));
    stand.manage.set_gear_reset(Arc::new(move || {
        s.store(true, Ordering::SeqCst);
        while !r.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }));
    (started, release)
}

#[test]
fn a_timed_pause_asked_for_while_the_erase_command_runs_is_refused_and_never_resumes() {
    let stand = Arc::new(Stand::new());
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let (started, release) = held_gear_reset(&stand);
    host.answer(200, SETTINGS_ON);
    let erasing = {
        let stand = Arc::clone(&stand);
        thread::spawn(move || stand.manage.erase())
    };
    wait_for("the erase command to reset the gear", || {
        started.load(Ordering::SeqCst)
    });

    // The menu still says "Collecting", and the person picks "For 1 hour".
    let at = in_an_hour();
    assert_eq!(stand.switch(&timed_pause(at)).unwrap_err(), PAUSE_REFUSED);
    assert_eq!(stand.settings.collection().resume_at, None);
    // A pause that could not be kept anyway is told its own reason first.
    let past = at - time::Duration::hours(2);
    assert_eq!(
        stand.switch(&timed_pause(past)).unwrap_err(),
        "the resume time is not valid"
    );

    release.store(true, Ordering::SeqCst);
    assert_eq!(reply(&erasing.join().unwrap())["erasure"], "started");
    assert_eq!(stand.settings.collection().resume_at, None);
    // When the hour has come, nothing switches collection back on.
    construct_agent::resume::resume_once(&stand.settings, &|u| stand.manage.apply_settings(u), at);
    assert!(!stand.collecting());

    // Once the erasure is over, a timed pause is a fresh choice and is kept.
    stand.switch(&timed_pause(at)).unwrap();
    assert_eq!(stand.settings.collection().resume_at, Some(at));
}

#[test]
fn a_timed_pause_during_a_full_read_that_wipes_the_profile_is_kept_at_once() {
    let stand = Arc::new(Stand::new());
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // As `main` sets it: the erase command erases the gear's stores itself.
    count_gear_resets(&stand, Ok(()));
    // The wipe looks, finds a profile, asks for the erasure, and finds the host still erasing.
    host.answer(200, SETTINGS_ON);
    host.answer(200, PROFILE);
    host.answer(202, ERASING);
    host.answer(200, ERASING);
    let (waiting, release) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let wiping = {
        let (stand, waiting, release) = (
            Arc::clone(&stand),
            Arc::clone(&waiting),
            Arc::clone(&release),
        );
        thread::spawn(move || {
            stand.manage.wipe_profile(&|| {}, &|| {
                waiting.store(true, Ordering::SeqCst);
                while !release.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(5));
                }
                false
            })
        })
    };
    wait_for("the wipe to wait for the host", || {
        waiting.load(Ordering::SeqCst)
    });

    // Nothing is being deleted for the person: the pause neither waits for the wipe nor is refused.
    let at = in_an_hour();
    let pausing = {
        let stand = Arc::clone(&stand);
        thread::spawn(move || stand.switch(&timed_pause(at)))
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !pausing.is_finished() && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let waited = !pausing.is_finished();
    release.store(true, Ordering::SeqCst);
    assert!(
        !waited,
        "the timed pause waited for the wipe of the profile"
    );
    pausing.join().unwrap().unwrap();
    assert_eq!(stand.settings.collection().resume_at, Some(at));
    assert!(wiping.join().unwrap().is_err(), "the wipe was stopped");
}

#[test]
fn a_timed_pause_asked_for_while_the_host_still_erases_is_refused_over_the_socket() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let socket = serve(&stand);
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(socket.ask("memory-erase")["erasure"], "started");

    let at = in_an_hour();
    host.answer(200, ERASING);
    let refused = socket.ask(&format!("settings-set {}", timed_pause(at)));
    assert_eq!(refused["error"], PAUSE_REFUSED, "{refused}");
    assert_eq!(stand.settings.collection().resume_at, None);

    host.answer(200, SETTINGS_OFF);
    let kept = socket.ask(&format!("settings-set {}", timed_pause(at)));
    assert_eq!(kept["collection"]["enabled"], false, "{kept}");
    assert_eq!(stand.settings.collection().resume_at, Some(at));
}

#[test]
fn a_timed_pause_saved_before_an_erasure_is_cleared_by_it() {
    let stand = Stand::new();
    let at = in_an_hour();
    // The host is not up yet: a pause needs none, and no erasure can be running.
    stand.switch(&timed_pause(at)).unwrap();
    assert_eq!(stand.settings.collection().resume_at, Some(at));

    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    assert_eq!(stand.settings.collection().resume_at, None);
    assert!(!stand.collecting());
}

#[test]
fn a_resume_that_loses_to_a_plain_pause_turns_personalization_back_off() {
    let stand = Arc::new(Stand::new());
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // Timed pause after an erasure, which left personalization off.
    let at = in_an_hour();
    stand
        .settings
        .apply(Update::parse(&timed_pause(at)).unwrap())
        .unwrap();
    host.answer(200, SETTINGS_OFF);
    host.answer(200, SETTINGS_ON);
    host.answer(200, SETTINGS_OFF);
    // The answer to the call that turns personalization on is held back, so a pause can land
    // between that call and the save.
    *host.delay.lock().unwrap() = Duration::from_millis(400);

    let resuming = {
        let stand = Arc::clone(&stand);
        thread::spawn(move || {
            construct_agent::resume::resume_once(
                &stand.settings,
                &|u| stand.manage.apply_settings(u),
                at,
            );
        })
    };
    wait_for("the call that turns personalization on", || {
        host.count() == 2
    });
    // The person switches collection off in Settings meanwhile.
    stand.switch(r#"{"collection":{"enabled":false}}"#).unwrap();
    resuming.join().unwrap();

    assert!(!stand.collecting());
    assert_eq!(stand.settings.collection().resume_at, None);
    let calls = host.calls.lock().unwrap();
    let personalization: Vec<_> = calls
        .iter()
        .filter(|c| c.method == "PUT")
        .map(|c| c.body["personalization_enabled"].clone())
        .collect();
    assert_eq!(
        personalization,
        [json!(true), json!(false)],
        "personalization is left on while collection is off"
    );
}

#[test]
fn a_switch_on_whose_call_to_turn_personalization_on_fails_turns_it_back_off() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    // The host may have taken the change before its answer failed, as after a timeout.
    host.answer(200, SETTINGS_OFF);
    host.answer(503, "{}");

    let reason = stand.switch_on().unwrap_err();
    assert_eq!(
        reason,
        "collection stays off: the Construct host answered 503"
    );
    assert!(!stand.collecting());
    let calls = host.calls.lock().unwrap();
    let personalization: Vec<_> = calls
        .iter()
        .filter(|c| c.method == "PUT")
        .map(|c| c.body["personalization_enabled"].clone())
        .collect();
    assert_eq!(personalization, [json!(true), json!(false)]);
}

#[test]
fn an_unreachable_host_leaves_the_switch_off_with_the_reason() {
    let stand = Stand::new();
    set_collection(&stand.settings, r#"{"enabled":false}"#);

    // The host has not announced itself yet.
    let reason = stand.switch_on().unwrap_err();
    assert_eq!(
        reason,
        "collection stays off: the Construct host is not ready yet"
    );
    assert!(!stand.collecting());

    // The host is announced, but nothing listens on its port.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    stand.link.set(Connection {
        port,
        token: TOKEN.into(),
        connector_token: String::new(),
    });
    let reason = stand.switch_on().unwrap_err();
    assert_eq!(
        reason,
        "collection stays off: the Construct host cannot be reached"
    );
    assert!(!stand.collecting());

    // Other changes are not held up by the host.
    stand.switch(r#"{"collection":{"codex":false}}"#).unwrap();
    assert!(!stand.settings.collection().codex);
}

#[test]
fn the_first_answer_on_a_new_install_is_saved_at_once_without_the_host() {
    let stand = Stand::unanswered();
    // The switches say on before the answer, and still nothing is collected.
    assert!(stand.settings.collection().enabled && !stand.collecting());
    // The host is not up yet, as on a first start while PostgreSQL initialises: the answer is
    // saved all the same, because no erasure can have run since the switch was last switched on.
    stand
        .switch(r#"{"answered":true,"collection":{"enabled":true,"codex":false}}"#)
        .unwrap();
    assert!(stand.settings.answered() && stand.collecting());
    assert!(!stand.settings.collection().codex);
}

#[test]
fn an_answer_after_a_delete_everything_waits_for_the_host_like_any_switch_on() {
    let stand = Stand::unanswered();
    // "Delete everything" before the answer leaves the switch off.
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    let allow = r#"{"answered":true,"collection":{"enabled":true}}"#;

    assert_eq!(
        stand.switch(allow).unwrap_err(),
        "collection stays off: the Construct host is not ready yet"
    );
    assert!(!stand.settings.answered() && !stand.collecting());

    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_OFF);
    host.answer(200, SETTINGS_ON);
    stand.switch(allow).unwrap();
    assert!(stand.settings.answered() && stand.collecting());
    assert_eq!(
        calls(&host),
        [
            ("GET".to_string(), route("settings")),
            ("PUT".to_string(), route("settings")),
        ]
    );
}

#[test]
fn closing_the_first_start_question_needs_no_host() {
    let stand = Stand::unanswered();
    stand
        .switch(r#"{"answered":true,"collection":{"enabled":false}}"#)
        .unwrap();
    assert!(stand.settings.answered() && !stand.collecting());
}

#[test]
fn a_prompt_typed_before_the_person_answered_is_history_however_the_answer_was_saved() {
    let stand = Stand::unanswered();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    stand.manage.spawn();
    // Typed after the agent started, while the question was open.
    let before = prompt_now("typed before the answer");
    thread::sleep(Duration::from_millis(20));
    let since = stand.manage.status()["since"].clone();
    // Saved straight into the settings, as the socket does when the manager could not open.
    common::stand::answer(&stand.settings);
    assert_ne!(
        stand.manage.status()["since"],
        since,
        "history still ends at the first start"
    );

    // Once the person agrees, the follower reads what was written while the question was open:
    // that prompt is history and stays unsent, and a prompt typed after the answer goes out.
    store(&stand, &before);
    (stand.manage.observer())(&before);
    let after = prompt_now("typed after the answer");
    store(&stand, &after);
    (stand.manage.observer())(&after);
    wait_for("the live prompt", || host.count() >= 1);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.messages(), ["typed after the answer"]);

    // A restart queues the live prompts that were stored and not sent: not the earlier one.
    let restarted = Manager::open_with(
        &stand.root.join("data"),
        stand.settings.clone(),
        stand.link.clone(),
        timing(),
    )
    .unwrap();
    restarted.spawn();
    thread::sleep(Duration::from_secs(1));
    assert_eq!(host.messages(), ["typed after the answer"]);
    assert_eq!(restarted.status()["since"], stand.manage.status()["since"]);
}

#[test]
fn a_host_that_refuses_the_switch_leaves_it_off() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    host.answer(200, SETTINGS_OFF);
    host.answer(503, "{}");

    let reason = stand.switch_on().unwrap_err();
    assert_eq!(
        reason,
        "collection stays off: the Construct host answered 503"
    );
    assert!(!stand.collecting());
}

#[test]
fn a_second_erase_request_while_one_runs_changes_nothing() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    assert!(!stand.collecting());

    // Collection is put back on behind the agent's back, so the second request has something to
    // change if it wrongly acts: it must leave collection as it finds it.
    set_collection(&stand.settings, r#"{"enabled":true}"#);
    host.answer(200, ERASING);
    let second = reply(&stand.manage.erase());
    assert_eq!(second["erasure"], "running", "{second}");
    assert_eq!(second["collection_enabled"], true);
    assert!(stand.collecting());
    let posts = calls(&host)
        .iter()
        .filter(|(method, _)| method == "POST")
        .count();
    assert_eq!(posts, 1, "the erasure was asked for twice");
    assert_eq!(host.count(), 3);
}

/// A Claude Code prompt typed now.
fn prompt_now(text: &str) -> Turn {
    Turn {
        tool: "claude-code".into(),
        session: "s1".into(),
        time: time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap(),
        folder: String::new(),
        branch: String::new(),
        role: Role::User,
        author: Author::Unknown,
        text: text.into(),
        tools: Vec::new(),
    }
}

/// Stores `turn` as the readers do.
fn store(stand: &Stand, turn: &Turn) {
    let mut sink = FileSink::new(&stand.root.join("data"));
    sink.append(&Record::Turn(turn.clone())).unwrap();
    sink.save_progress(&Progress::default()).unwrap();
}

/// A prompt typed after the manager opened, as the readers store it.
fn store_live_prompt(stand: &Stand, text: &str) {
    let time = time::OffsetDateTime::now_utc() + time::Duration::seconds(5);
    let turn = Turn {
        tool: "claude-code".into(),
        session: "s1".into(),
        time: time
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap(),
        folder: String::new(),
        branch: String::new(),
        role: Role::User,
        author: Author::Unknown,
        text: text.into(),
        tools: Vec::new(),
    };
    let mut sink = FileSink::new(&stand.root.join("data"));
    sink.append(&Record::Turn(turn)).unwrap();
    sink.save_progress(&Progress::default()).unwrap();
}

#[test]
fn a_prompt_typed_before_the_erasure_and_not_sent_stays_unsent_after_a_restart() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    store_live_prompt(&stand, "an earlier prompt, never sent");
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");

    // The agent restarts and the person has turned collection on again: the old prompt is
    // not queued, so the host hears nothing but the two calls of the erase.
    set_collection(&stand.settings, r#"{"enabled":true}"#);
    let restarted = Manager::open_with(
        &stand.root.join("data"),
        stand.settings.clone(),
        stand.link.clone(),
        timing(),
    )
    .unwrap();
    restarted.spawn();
    // The sender runs with a model and a host: a prompt that was queued would be sent within this
    // time, because the pauses of the test manager are tens of milliseconds.
    thread::sleep(Duration::from_secs(1));
    assert_eq!(host.count(), 2, "{:?}", calls(&host));
    assert_eq!(restarted.status()["refused"], 1);
}

#[test]
fn a_script_prompt_erased_before_a_person_typed_in_its_session_is_not_sent_when_they_do() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let soon = |seconds: i64| {
        (time::OffsetDateTime::now_utc() + time::Duration::seconds(seconds))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    };
    let turn = |time: String, author: Author, text: &str| Turn {
        time,
        author,
        text: text.into(),
        session: "job".into(),
        ..prompt_now(text)
    };
    // Nobody has typed in the session, so the prompt of the script is stored and not told.
    let mut sink = FileSink::new(&stand.root.join("data")).with_observer(stand.manage.observer());
    sink.append(&Record::Turn(turn(
        soon(5),
        Author::Unattended,
        "a chore, erased",
    )))
    .unwrap();
    sink.save_progress(&Progress::default()).unwrap();
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");

    // Collection is on again and a person types in that session: what was erased stays erased.
    set_collection(&stand.settings, r#"{"enabled":true}"#);
    stand.manage.spawn();
    sink.append(&Record::Turn(turn(
        soon(10),
        Author::Person,
        "typed after the erasure",
    )))
    .unwrap();
    wait_for("the new prompt", || {
        host.messages()
            .contains(&"typed after the erasure".to_string())
    });
    thread::sleep(Duration::from_millis(500));
    assert_eq!(host.messages(), ["typed after the erasure"]);
}

#[test]
fn an_erase_that_cannot_reach_the_host_changes_nothing() {
    let stand = Stand::new();
    let answer = reply(&stand.manage.erase());
    assert!(answer["error"].is_string(), "{answer}");
    assert!(stand.collecting());
}

#[test]
fn an_erasure_the_host_refuses_leaves_collection_off_and_says_so() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    host.answer(501, "{}");

    let answer = reply(&stand.manage.erase());
    assert_eq!(
        answer["error"],
        "collection is off and the agent's own data is erased, but the erasure in Construct did \
         not finish: the Construct host answered 501; it is finished at the next start, or when \
         you press again"
    );
    assert!(!stand.collecting());
}

/// Counts how often the paired phones were told.
fn count_phone_resets(stand: &Stand) -> std::sync::Arc<AtomicUsize> {
    let told = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&told);
    stand.manage.set_phone_reset(std::sync::Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }));
    told
}

#[test]
fn an_erase_that_starts_tells_the_paired_phones_once_and_one_that_changes_nothing_does_not() {
    let stand = Stand::new();
    let told = count_phone_resets(&stand);

    // The host is not ready: nothing was erased, the phones are not told.
    assert!(reply(&stand.manage.erase())["error"].is_string());
    assert_eq!(told.load(Ordering::SeqCst), 0);

    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    assert_eq!(told.load(Ordering::SeqCst), 1);

    // A request while an erasure runs changes nothing, the marker too.
    host.answer(200, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "running");
    assert_eq!(told.load(Ordering::SeqCst), 1);
}

#[test]
fn an_erasure_the_host_refuses_still_tells_the_phones_because_the_agent_erased_its_own() {
    let stand = Stand::new();
    let told = count_phone_resets(&stand);
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    host.answer(501, "{}");
    assert!(reply(&stand.manage.erase())["error"].is_string());
    assert_eq!(told.load(Ordering::SeqCst), 1);
}

#[test]
fn when_the_phones_cannot_be_told_nothing_is_erased() {
    let stand = Stand::new();
    stand
        .manage
        .set_phone_reset(std::sync::Arc::new(|| Err("no".to_owned())));
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    let answer = reply(&stand.manage.erase());
    assert_eq!(
        answer["error"],
        "collection is off, but the paired phones could not be told, so nothing was erased"
    );
    assert!(
        calls(&host).iter().all(|(method, _)| method != "POST"),
        "the host was asked to erase"
    );
}

#[test]
fn the_manager_says_it_is_erasing_while_the_host_erases_and_not_otherwise() {
    let stand = Stand::new();
    // No host yet: not known to be erasing.
    assert!(!stand.manage.erasing());
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, ERASING);
    assert!(stand.manage.erasing());
    host.answer(200, SETTINGS_OFF);
    assert!(!stand.manage.erasing());
}

/// Made-up data for an engine that only has to answer a check.
struct Nothing;

impl construct_agent::phone::sync::Data for Nothing {
    fn facts(&self) -> Result<construct_agent::phone::sync::FactsRead, &'static str> {
        Ok(construct_agent::phone::sync::FactsRead::default())
    }
    fn chats(&self) -> Result<Vec<construct_agent::phone::sync::ChatRead>, &'static str> {
        Ok(Vec::new())
    }
    fn document(&self) -> Result<Option<Value>, &'static str> {
        Ok(None)
    }
    fn activity(
        &self,
        _: construct_agent::dashboard::Source,
    ) -> Result<construct_agent::dashboard_numbers::Data, &'static str> {
        Ok(Vec::new().into())
    }
}

#[test]
fn the_manager_changes_the_marker_the_phones_see_and_makes_their_checks_wait_for_the_erasure() {
    use construct_agent::phone::paired::Paired;
    use construct_agent::phone::sync::{Engine, local_calendar};
    use std::sync::Arc;

    let stand = Stand::new();
    std::fs::create_dir_all(stand.root.join("phones")).unwrap();
    let paired = Arc::new(Paired::load(&stand.root.join("phones")).unwrap());
    paired.add("phone").unwrap();
    let before = paired.reset_marker().unwrap();
    // The same two closures that `main` gives the manager and the engine.
    let marker = Arc::clone(&paired);
    stand.manage.set_phone_reset(Arc::new(move || {
        marker.renew_reset().map_err(|_| "no".to_owned())
    }));
    let (asking, counting) = (stand.manage.clone(), stand.manage.clone());
    let engine = Engine::new(Arc::new(Nothing), local_calendar()).with_erasing(
        Arc::new(move || asking.erasing()),
        Arc::new(move || counting.erasures()),
    );
    let host = FakeHost::start();
    stand.link.set(host.connection());

    host.answer(200, SETTINGS_OFF);
    assert_eq!(engine.answer(&json!({"cmd": "sync-check"}))["ok"], true);

    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    assert_ne!(paired.reset_marker().unwrap(), before);

    // The host still erases: a check waits. When it has ended, the check answers again.
    host.answer(200, ERASING);
    assert_eq!(
        engine.answer(&json!({"cmd": "sync-check"})),
        json!({"error": "erasing"})
    );
    host.answer(200, SETTINGS_OFF);
    assert_eq!(engine.answer(&json!({"cmd": "sync-check"}))["ok"], true);
}

#[test]
fn the_manager_is_erasing_while_the_erase_command_runs() {
    let stand = std::sync::Arc::new(Stand::new());
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    *host.delay.lock().unwrap() = Duration::from_millis(500);
    let erasing = {
        let stand = std::sync::Arc::clone(&stand);
        thread::spawn(move || stand.manage.erase())
    };
    wait_for("the erase command to ask the host", || host.count() >= 1);
    // No call to the host is needed to know: the command holds the lock.
    assert!(stand.manage.erasing());
    assert_eq!(reply(&erasing.join().unwrap())["erasure"], "started");
}

#[test]
fn the_manager_counts_the_erasures_that_got_as_far_as_deleting() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    assert_eq!(stand.manage.erasures(), 0);
    // One that finds the host already erasing deletes nothing and is not counted.
    host.answer(200, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "running");
    assert_eq!(stand.manage.erasures(), 0);
    // One that deletes is counted, and stays counted once it is over: a command that checked
    // before it, and writes after it, sees the number change though nothing is running by then.
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    host.answer(200, SETTINGS_OFF);
    assert!(!stand.manage.erasing());
    assert_eq!(stand.manage.erasures(), 1);
}

/// A store of the agent's own that tells what the manager counts while its own erasure runs.
struct Counting {
    manage: Manager,
    seen: Arc<AtomicU64>,
}

impl OwnStore for Counting {
    fn name(&self) -> &'static str {
        "a store that reads the count"
    }

    fn erase(&self) -> Result<(), String> {
        self.seen.store(self.manage.erasures(), Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn the_count_has_changed_when_the_agents_own_stores_start_to_be_deleted() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // A command that read the count before the deleting began and writes after it must see the
    // change, so the count is made before the first store is erased.
    let seen = Arc::new(AtomicU64::new(0));
    stand
        .manage
        .set_own_stores(OwnStores::new(vec![Arc::new(Counting {
            manage: stand.manage.clone(),
            seen: Arc::clone(&seen),
        })]));
    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

/// The commands over the agent's socket, the way the app sends them.
struct Socket {
    path: PathBuf,
}

fn serve(stand: &Stand) -> Socket {
    let path = stand.root.join("run").join("agent.sock");
    let server = construct_agent::ipc::Server::bind(&path)
        .unwrap()
        .with_settings(stand.settings.clone())
        .with_manage(stand.manage.clone());
    thread::spawn(move || server.serve());
    Socket { path }
}

impl Socket {
    fn ask(&self, line: &str) -> Value {
        let text =
            construct_agent::ipc::request(&self.path, line, Duration::from_secs(20)).unwrap();
        reply(&text)
    }
}

#[test]
fn the_socket_serves_memory_erase_and_holds_the_switch_back_during_an_erasure() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let socket = serve(&stand);

    host.answer(200, SETTINGS_ON);
    host.answer(202, ERASING);
    let erased = socket.ask("memory-erase");
    assert_eq!(erased["erasure"], "started", "{erased}");
    assert!(!stand.collecting());

    host.answer(200, ERASING);
    let refused = socket.ask(r#"settings-set {"collection":{"enabled":true}}"#);
    assert_eq!(
        refused["error"],
        "collection stays off: an erasure is still running"
    );
    assert!(!stand.collecting());

    host.answer(200, SETTINGS_OFF);
    host.answer(200, SETTINGS_ON);
    let on = socket.ask(r#"settings-set {"collection":{"enabled":true}}"#);
    assert_eq!(on["collection"]["enabled"], true, "{on}");
    assert!(stand.collecting());
}

/// A gear reset that counts its calls and answers `result`.
fn count_gear_resets(stand: &Stand, result: Result<(), String>) -> std::sync::Arc<AtomicUsize> {
    count_resets_of(&stand.manage, result)
}

/// Like [`count_gear_resets`], for a manager of a later start.
fn count_resets_of(manage: &Manager, result: Result<(), String>) -> std::sync::Arc<AtomicUsize> {
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&calls);
    manage.set_gear_reset(std::sync::Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        result.clone()
    }));
    calls
}

#[test]
fn the_agent_erases_the_gears_stores_itself_and_does_not_ask_the_host_to_erase_in_the_background() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let resets = count_gear_resets(&stand, Ok(()));
    host.answer(200, SETTINGS_ON);

    let answer = reply(&stand.manage.erase());
    assert_eq!(answer["erasure"], "started", "{answer}");
    assert_eq!(answer["collection_enabled"], false);
    assert_eq!(resets.load(Ordering::SeqCst), 1);
    assert!(!stand.collecting());
    // The look at the settings, then personalization off in the new host: no erasure request,
    // so no 140 s wait and no mark.
    assert_eq!(
        calls(&host),
        [
            ("GET".to_string(), route("settings")),
            ("PUT".to_string(), route("settings")),
        ]
    );
    assert_eq!(
        host.calls.lock().unwrap()[1].body["personalization_enabled"],
        false
    );
}

#[test]
fn a_gear_reset_that_fails_says_so_and_leaves_collection_off() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    count_gear_resets(
        &stand,
        Err("the graph database could not be emptied".into()),
    );
    host.answer(200, SETTINGS_ON);

    let answer = reply(&stand.manage.erase());
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.contains("the graph database could not be emptied"),
        "{answer}"
    );
    assert!(!stand.collecting());
}

#[test]
fn a_mark_an_older_agent_left_is_waited_out_and_erases_nothing_of_the_agents_own_again() {
    // An agent from before the note asked the host to erase after it had switched collection off
    // and erased its own stores, and stopped while the host erased: only the host's mark is left.
    let stand = Stand::new();
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let own = count_own_erasures(&stand.manage);
    let resets = count_gear_resets(&stand, Ok(()));
    host.answer(200, ERASING);
    host.answer(200, SETTINGS_OFF);

    assert!(!stand.manage.heal_leftover_erasure());
    assert_eq!(own.load(Ordering::SeqCst), 0);
    assert_eq!(resets.load(Ordering::SeqCst), 0);
    assert!(!stand.collecting());
    // The host finishes by itself; personalization stays off with collection.
    assert_eq!(
        calls(&host),
        [
            ("GET".to_string(), route("settings")),
            ("GET".to_string(), route("settings")),
        ]
    );
}

#[test]
fn a_start_without_a_leftover_mark_erases_nothing() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let resets = count_gear_resets(&stand, Ok(()));
    host.answer(200, SETTINGS_ON);

    assert!(!stand.manage.heal_leftover_erasure());
    assert_eq!(resets.load(Ordering::SeqCst), 0);
    assert!(stand.collecting());
}

/// A store of the agent's own (the chats, the journal, the Time tracker) that counts how often it
/// is erased.
struct Kept(Arc<AtomicUsize>);

impl OwnStore for Kept {
    fn name(&self) -> &'static str {
        "a store the person keeps"
    }

    fn erase(&self) -> Result<(), String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// The manager of the next start: the same data directory, settings and host.
fn restart(stand: &Stand) -> Manager {
    Manager::open_with(
        &stand.root.join("data"),
        stand.settings.clone(),
        stand.link.clone(),
        timing(),
    )
    .unwrap()
}

/// How often `manage` erases the agent's own stores.
fn count_own_erasures(manage: &Manager) -> Arc<AtomicUsize> {
    let erased = Arc::new(AtomicUsize::new(0));
    manage.set_own_stores(OwnStores::new(vec![Arc::new(Kept(Arc::clone(&erased)))]));
    erased
}

#[test]
fn a_full_read_cut_off_while_the_host_erases_leaves_the_agents_own_stores_and_collection_at_the_next_start()
 {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // The full read wipes the profile with the host's erasure, and is stopped while the host
    // still erases: the host keeps its mark across the restart.
    host.answer(200, SETTINGS_ON);
    host.answer(200, PROFILE);
    host.answer(202, ERASING);
    host.answer(200, ERASING);
    assert_eq!(
        stand.manage.wipe_profile(&|| {}, &|| false).unwrap_err(),
        "the wait for the erasure was stopped"
    );
    assert!(stand.collecting());

    let manage = restart(&stand);
    let own = count_own_erasures(&manage);
    let resets = count_resets_of(&manage, Ok(()));
    // The host is still erasing at the start, then it is done, and personalization is off, where
    // the erasure leaves it.
    host.answer(200, ERASING);
    host.answer(200, SETTINGS_OFF);
    host.answer(200, SETTINGS_OFF);

    let finished = manage.heal_leftover_erasure();
    assert_eq!(
        own.load(Ordering::SeqCst),
        0,
        "the agent's own stores were erased"
    );
    assert!(stand.collecting(), "collection was switched off");
    assert_eq!(resets.load(Ordering::SeqCst), 0, "the gear was reset");
    assert!(!finished);
    // What the wipe would have done had it waited: personalization goes back on.
    assert_eq!(
        calls(&host)[4..],
        [
            ("GET".to_string(), route("settings")),
            ("GET".to_string(), route("settings")),
            ("GET".to_string(), route("settings")),
            ("PUT".to_string(), route("settings")),
        ]
    );
    assert_eq!(
        host.calls.lock().unwrap()[7].body,
        json!({ "personalization_enabled": true })
    );
}

/// A step of an erasure that does not answer until the agent ends.
type Hang = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// An own store whose erasure is `Hang`.
struct Hanging(Hang);

impl OwnStore for Hanging {
    fn name(&self) -> &'static str {
        "a store whose erasure does not answer"
    }

    fn erase(&self) -> Result<(), String> {
        (self.0)()
    }
}

/// A "Delete everything" in an agent that is killed or crashes in the middle of it: in the gear
/// reset, once the agent's own stores are erased, when `in_reset`, or else while the own stores
/// are erased. That step never answers while the returned sender is kept; this answers once it
/// has been reached.
fn cut_off_erase(stand: &Stand, host: &FakeHost, in_reset: bool) -> std::sync::mpsc::Sender<()> {
    let (stop, never) = std::sync::mpsc::channel::<()>();
    let never = std::sync::Mutex::new(never);
    let asked = Arc::new(AtomicUsize::new(0));
    let reached = Arc::clone(&asked);
    let hang: Hang = Arc::new(move || {
        reached.fetch_add(1, Ordering::SeqCst);
        let _ = never.lock().unwrap().recv();
        Err("the agent is stopping".into())
    });
    if in_reset {
        stand.manage.set_gear_reset(hang);
    } else {
        stand
            .manage
            .set_own_stores(OwnStores::new(vec![Arc::new(Hanging(hang))]));
        count_gear_resets(stand, Ok(()));
    }
    host.answer(200, SETTINGS_ON);
    let manage = stand.manage.clone();
    thread::spawn(move || manage.erase());
    wait_for("the erasure to reach the step that hangs", || {
        asked.load(Ordering::SeqCst) == 1
    });
    stop
}

/// Counts how often `manage` tells the paired phones.
fn count_phones_of(manage: &Manager) -> Arc<AtomicUsize> {
    let phones = Arc::new(AtomicUsize::new(0));
    let told = Arc::clone(&phones);
    manage.set_phone_reset(Arc::new(move || {
        told.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }));
    phones
}

#[test]
fn a_delete_everything_cut_off_by_a_crash_before_the_own_stores_are_erased_is_finished_at_the_next_start()
 {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let _stopped = cut_off_erase(&stand, &host, false);
    assert!(!stand.collecting());

    let manage = restart(&stand);
    let own = count_own_erasures(&manage);
    let resets = count_resets_of(&manage, Ok(()));
    let phones = count_phones_of(&manage);

    assert!(manage.heal_leftover_erasure());
    assert_eq!(own.load(Ordering::SeqCst), 1);
    assert_eq!(resets.load(Ordering::SeqCst), 1);
    assert_eq!(phones.load(Ordering::SeqCst), 1);
    assert!(!stand.collecting());
    assert_eq!(manage.erasures(), 1);
    // Personalization off in the new host, as after the press; the host was not asked to erase.
    assert_eq!(calls(&host)[1..], [("PUT".to_string(), route("settings"))]);
    assert_eq!(
        host.calls.lock().unwrap()[1].body,
        json!({ "personalization_enabled": false })
    );

    // It is finished once: the start after that only looks at the host.
    let again = restart(&stand);
    let own_again = count_own_erasures(&again);
    let resets_again = count_resets_of(&again, Ok(()));
    host.answer(200, SETTINGS_OFF);
    assert!(!again.heal_leftover_erasure());
    assert_eq!(own_again.load(Ordering::SeqCst), 0);
    assert_eq!(resets_again.load(Ordering::SeqCst), 0);
}

#[test]
fn a_timed_pause_saved_at_the_next_start_before_the_unfinished_erasure_is_finished_is_cleared_by_it()
 {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let _stopped = cut_off_erase(&stand, &host, false);

    // "For 1 hour" clicked as the agent starts again, before the unfinished erasure is finished.
    let manage = restart(&stand);
    let at = in_an_hour();
    manage
        .apply_settings(Update::parse(&timed_pause(at)).unwrap())
        .unwrap();
    assert_eq!(stand.settings.collection().resume_at, Some(at));

    let _own = count_own_erasures(&manage);
    let _resets = count_resets_of(&manage, Ok(()));
    let _phones = count_phones_of(&manage);
    assert!(manage.heal_leftover_erasure());
    // The erasure is the person's last choice: the pause must not switch collection back on.
    assert_eq!(stand.settings.collection().resume_at, None);
    assert!(!stand.collecting());
}

#[test]
fn a_delete_everything_cut_off_by_a_crash_in_the_gear_reset_only_resets_the_gear_at_the_next_start()
{
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let _stopped = cut_off_erase(&stand, &host, true);

    let manage = restart(&stand);
    let own = count_own_erasures(&manage);
    let resets = count_resets_of(&manage, Ok(()));
    let phones = count_phones_of(&manage);
    assert!(manage.heal_leftover_erasure());
    assert_eq!(own.load(Ordering::SeqCst), 0);
    assert_eq!(phones.load(Ordering::SeqCst), 0);
    assert_eq!(resets.load(Ordering::SeqCst), 1);
    assert_eq!(manage.erasures(), 0);
    assert!(!note(&stand).exists());
}

#[test]
fn a_cut_off_delete_everything_whose_gear_reset_fails_at_the_start_leaves_only_the_gear_for_the_next()
 {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let _stopped = cut_off_erase(&stand, &host, false);

    // The first start erases the own stores, and its gear reset fails.
    let first = restart(&stand);
    let own_first = count_own_erasures(&first);
    count_resets_of(&first, Err("the Construct host did not start again".into()));
    assert!(!first.heal_leftover_erasure());
    assert_eq!(own_first.load(Ordering::SeqCst), 1);

    // The second only resets the gear.
    let second = restart(&stand);
    let own_second = count_own_erasures(&second);
    let resets = count_resets_of(&second, Ok(()));
    assert!(second.heal_leftover_erasure());
    assert_eq!(own_second.load(Ordering::SeqCst), 0);
    assert_eq!(resets.load(Ordering::SeqCst), 1);
}

#[test]
fn a_switch_on_after_a_cut_off_delete_everything_keeps_what_was_collected_since() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let _stopped = cut_off_erase(&stand, &host, false);
    // Collection is on again before the unfinished erasure is looked at.
    set_collection(&stand.settings, r#"{"enabled":true}"#);

    let manage = restart(&stand);
    let own = count_own_erasures(&manage);
    let resets = count_resets_of(&manage, Ok(()));
    assert!(!manage.heal_leftover_erasure());
    assert_eq!(own.load(Ordering::SeqCst), 0);
    assert_eq!(resets.load(Ordering::SeqCst), 0);
    assert!(stand.collecting());

    // The note is gone with that: a later start with collection off erases nothing either.
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    let later = restart(&stand);
    let own_later = count_own_erasures(&later);
    host.answer(200, SETTINGS_OFF);
    assert!(!later.heal_leftover_erasure());
    assert_eq!(own_later.load(Ordering::SeqCst), 0);
}

/// The note of an unfinished "Delete everything" in the manager's directory.
fn note(stand: &Stand) -> PathBuf {
    stand.root.join("data").join("erasure-unfinished")
}

/// The next start finds nothing of an erasure to finish: it only looks at the host, which is not
/// erasing, and erases nothing.
fn nothing_is_erased_at_the_next_start(stand: &Stand, host: &FakeHost) {
    assert!(!note(stand).exists(), "the note outlived the answer");
    let manage = restart(stand);
    let own = count_own_erasures(&manage);
    let resets = count_resets_of(&manage, Ok(()));
    let before = host.count();
    host.answer(200, SETTINGS_OFF);
    assert!(!manage.heal_leftover_erasure());
    assert_eq!(
        own.load(Ordering::SeqCst),
        0,
        "the own stores were erased again"
    );
    assert_eq!(resets.load(Ordering::SeqCst), 0, "the gear was reset again");
    assert_eq!(
        calls(host)[before..],
        [("GET".to_string(), route("settings"))]
    );
}

/// The next start finishes what is left of the erasure, the gear's part: the own stores are not
/// erased again and the phones are not told again.
fn the_next_start_resets_only_the_gear(stand: &Stand) {
    assert!(note(stand).exists(), "the note was not kept");
    let manage = restart(stand);
    let own = count_own_erasures(&manage);
    let resets = count_resets_of(&manage, Ok(()));
    let phones = count_phones_of(&manage);
    assert!(manage.heal_leftover_erasure());
    assert_eq!(
        own.load(Ordering::SeqCst),
        0,
        "the own stores were erased again"
    );
    assert_eq!(
        phones.load(Ordering::SeqCst),
        0,
        "the phones were told again"
    );
    assert_eq!(resets.load(Ordering::SeqCst), 1);
    assert!(!stand.collecting());
    assert!(!note(stand).exists());
}

#[test]
fn a_delete_everything_that_answers_leaves_nothing_for_the_next_start() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    count_gear_resets(&stand, Ok(()));
    host.answer(200, SETTINGS_ON);
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    nothing_is_erased_at_the_next_start(&stand, &host);
}

#[test]
fn a_delete_everything_whose_phones_cannot_be_told_leaves_nothing_for_the_next_start() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    count_gear_resets(&stand, Ok(()));
    stand
        .manage
        .set_phone_reset(Arc::new(|| Err("no".to_owned())));
    host.answer(200, SETTINGS_ON);
    let answer = reply(&stand.manage.erase());
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("nothing was erased"),
        "{answer}"
    );
    nothing_is_erased_at_the_next_start(&stand, &host);
}

#[test]
fn a_delete_everything_whose_gear_reset_fails_says_the_rest_is_finished_at_the_next_start() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let own = count_own_erasures(&stand.manage);
    count_gear_resets(
        &stand,
        Err("the graph database could not be emptied".into()),
    );
    host.answer(200, SETTINGS_ON);
    let answer = reply(&stand.manage.erase());
    assert_eq!(
        answer["error"],
        "collection is off and the agent's own data is erased, but the erasure in Construct did \
         not finish: the graph database could not be emptied; it is finished at the next start, \
         or when you press again"
    );
    assert_eq!(own.load(Ordering::SeqCst), 1);
    the_next_start_resets_only_the_gear(&stand);
}

#[test]
fn a_delete_everything_the_agent_is_stopped_in_is_finished_at_the_next_start() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // A graceful stop ends the loop that resets the gear: the reset answers this, and the erase
    // answers before the process ends.
    count_gear_resets(&stand, Err("the agent is stopping".into()));
    host.answer(200, SETTINGS_ON);
    assert!(reply(&stand.manage.erase())["error"].is_string());
    the_next_start_resets_only_the_gear(&stand);
}

/// An own store that holds what it is given, as the app's chat holds conversations, until it is
/// erased.
struct Held(Arc<std::sync::Mutex<Vec<String>>>);

impl OwnStore for Held {
    fn name(&self) -> &'static str {
        "the chats"
    }

    fn erase(&self) -> Result<(), String> {
        self.0.lock().unwrap().clear();
        Ok(())
    }
}

#[test]
fn what_the_person_makes_after_a_failed_delete_everything_survives_the_next_start() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let chats = Arc::new(std::sync::Mutex::new(vec!["before the press".to_string()]));
    stand
        .manage
        .set_own_stores(OwnStores::new(vec![Arc::new(Held(Arc::clone(&chats)))]));
    count_gear_resets(
        &stand,
        Err("the graph database could not be emptied".into()),
    );
    host.answer(200, SETTINGS_ON);
    assert!(reply(&stand.manage.erase())["error"].is_string());
    assert!(chats.lock().unwrap().is_empty());
    // The app's chat keeps conversations whatever the collection switch says.
    chats.lock().unwrap().push("after the answer".into());

    let manage = restart(&stand);
    manage.set_own_stores(OwnStores::new(vec![Arc::new(Held(Arc::clone(&chats)))]));
    let resets = count_resets_of(&manage, Ok(()));
    assert!(manage.heal_leftover_erasure());
    assert_eq!(resets.load(Ordering::SeqCst), 1);
    assert_eq!(*chats.lock().unwrap(), ["after the answer"]);
}

#[test]
fn while_a_delete_everything_is_unfinished_collection_stays_off_and_a_new_press_finishes_it() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // The first reset fails and leaves the host down, as the agent's reset does; the one of the
    // next press starts it again.
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&tries);
    let (link, connection) = (stand.link.clone(), host.connection());
    stand.manage.set_gear_reset(Arc::new(move || {
        if counted.fetch_add(1, Ordering::SeqCst) == 0 {
            link.clear();
            Err("the Construct host did not start again".into())
        } else {
            link.set(connection.clone());
            Ok(())
        }
    }));
    host.answer(200, SETTINGS_ON);
    assert!(reply(&stand.manage.erase())["error"].is_string());

    assert_eq!(
        stand.switch_on().unwrap_err(),
        "collection stays off: an erasure is still running"
    );
    assert!(!stand.collecting());
    assert!(stand.manage.erasing());
    assert_eq!(stand.manage.status()["erasure"], "unfinished");

    // A second press finishes it without the host, and collection may go on again.
    assert_eq!(reply(&stand.manage.erase())["erasure"], "started");
    assert_eq!(tries.load(Ordering::SeqCst), 2);
    assert!(!note(&stand).exists());
    assert!(stand.manage.status().get("erasure").is_none());
    host.answer(200, SETTINGS_OFF);
    assert!(!stand.manage.erasing());
}

#[test]
fn a_start_with_collection_on_turns_personalization_on_when_the_host_left_it_off() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // A full read cut off while the agent ran: the host finished, and left personalization off.
    // The first look at the start fails.
    host.answer(500, "{}");
    host.answer(200, SETTINGS_OFF);
    host.answer(200, SETTINGS_OFF);

    assert!(!stand.manage.heal_leftover_erasure());
    assert!(stand.collecting());
    // The look that finds it off, then the look again under the lock, then the change.
    assert_eq!(
        calls(&host),
        [
            ("GET".to_string(), route("settings")),
            ("GET".to_string(), route("settings")),
            ("GET".to_string(), route("settings")),
            ("PUT".to_string(), route("settings")),
        ]
    );
    assert_eq!(
        host.calls.lock().unwrap()[3].body,
        json!({ "personalization_enabled": true })
    );
}

#[test]
fn a_start_with_collection_off_leaves_personalization_off() {
    let stand = Stand::new();
    set_collection(&stand.settings, r#"{"enabled":false}"#);
    let host = FakeHost::start();
    stand.link.set(host.connection());
    host.answer(200, SETTINGS_OFF);

    assert!(!stand.manage.heal_leftover_erasure());
    assert_eq!(calls(&host), [("GET".to_string(), route("settings"))]);
}

/// An own store whose first erasure answers and whose second never does while the returned
/// sender is kept; `reached` counts the erasures that began.
fn hangs_the_second_time(reached: &Arc<AtomicUsize>) -> (Hanging, std::sync::mpsc::Sender<()>) {
    let (stop, never) = std::sync::mpsc::channel::<()>();
    let never = std::sync::Mutex::new(never);
    let reached = Arc::clone(reached);
    let store = Hanging(Arc::new(move || {
        if reached.fetch_add(1, Ordering::SeqCst) > 0 {
            let _ = never.lock().unwrap().recv();
            return Err("the agent is stopping".into());
        }
        Ok(())
    }));
    (store, stop)
}

#[test]
fn a_second_press_cut_off_while_it_erases_the_own_stores_is_finished_in_full_at_the_next_start() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    let reached = Arc::new(AtomicUsize::new(0));
    let (store, _stopped) = hangs_the_second_time(&reached);
    stand
        .manage
        .set_own_stores(OwnStores::new(vec![Arc::new(store)]));
    count_gear_resets(
        &stand,
        Err("the graph database could not be emptied".into()),
    );
    // The first press erases the own stores, and its gear reset fails: only the gear is left.
    host.answer(200, SETTINGS_ON);
    assert!(reply(&stand.manage.erase())["error"].is_string());
    // The person chats meanwhile, presses again, and the agent ends while that press erases the
    // own stores: what was made between the presses is to go too.
    host.answer(200, SETTINGS_OFF);
    let manage = stand.manage.clone();
    thread::spawn(move || manage.erase());
    wait_for("the second press to erase the own stores", || {
        reached.load(Ordering::SeqCst) == 2
    });

    let next = restart(&stand);
    let own = count_own_erasures(&next);
    let resets = count_resets_of(&next, Ok(()));
    assert!(next.heal_leftover_erasure());
    assert_eq!(
        own.load(Ordering::SeqCst),
        1,
        "the own stores were not erased"
    );
    assert_eq!(resets.load(Ordering::SeqCst), 1);
}
