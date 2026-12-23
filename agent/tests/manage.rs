//! Prompts to the Construct host: the live queue, the backfill, the journal and the retries,
//! against a fake host (a local port that records the calls and answers as scripted).
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use connectors::{Author, Record, Role, Turn};
use construct_agent::chat::Link;
use construct_agent::host::Connection;
use construct_agent::manage::{CONTEXT_TURNS, Correction, Manager, Timing};
use construct_agent::records::{FileSink, Progress, Sink};
use construct_agent::settings::{Settings, Update};
use construct_agent::spend::{Spend, Used, WINDOW};
use serde_json::{Value, json};

mod common;

use common::fake_host::{FakeHost, NO_CHANGE, STORED, TOKEN};
use common::stand::{timing, wait_for};
use common::step_clock::StepClock;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Stand {
    dir: PathBuf,
    settings: Settings,
    link: Link,
}

impl Stand {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cb-manage-it-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = Settings::open(&dir.join("config")).unwrap();
        common::stand::answer(&settings);
        let update =
            json!({ "model": { "base_url": "http://127.0.0.1:9", "model": "m", "api_key": "k" } });
        settings
            .apply(Update::parse(&update.to_string()).unwrap())
            .unwrap();
        Self {
            dir: dir.join("data"),
            settings,
            link: Link::default(),
        }
    }

    fn manager(&self) -> Manager {
        Manager::open_with(
            &self.dir,
            self.settings.clone(),
            self.link.clone(),
            timing(),
        )
        .unwrap()
    }

    fn manager_with_failed_pause(&self, failed: Duration) -> Manager {
        let timing = Timing { failed, ..timing() };
        Manager::open_with(&self.dir, self.settings.clone(), self.link.clone(), timing).unwrap()
    }

    fn manager_with_settle(&self, settle: Duration) -> Manager {
        let timing = Timing { settle, ..timing() };
        Manager::open_with(&self.dir, self.settings.clone(), self.link.clone(), timing).unwrap()
    }

    fn manager_with_short(&self, short: usize) -> Manager {
        let timing = Timing { short, ..timing() };
        Manager::open_with(&self.dir, self.settings.clone(), self.link.clone(), timing).unwrap()
    }

    fn data(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        if let Some(parent) = self.dir.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }
}

fn turn(tool: &str, session: &str, time: &str, role: Role, text: &str) -> Turn {
    Turn {
        tool: tool.into(),
        session: session.into(),
        time: time.into(),
        folder: String::new(),
        branch: String::new(),
        role,
        author: Author::Unknown,
        text: text.into(),
        tools: Vec::new(),
    }
}

/// Stores turns the way the readers do.
fn store(data: &Path, turns: &[Turn]) {
    let mut sink = FileSink::new(data);
    for t in turns {
        sink.append(&Record::Turn(t.clone())).unwrap();
    }
    sink.save_progress(&Progress::default()).unwrap();
}

/// A time a little after the first start (the first start is when the manager opens).
fn later(seconds: u64) -> String {
    let now = std::time::SystemTime::now() + Duration::from_secs(seconds);
    let t = time::OffsetDateTime::from(now);
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap()
}

/// `n` ago, as a time in the record store: before the manager's first start.
fn ago(days: i64, minute: u32) -> String {
    let t = time::OffsetDateTime::now_utc() - time::Duration::days(days)
        + time::Duration::minutes(i64::from(minute));
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap()
}

fn set_collection(stand: &Stand, update: &str) {
    common::stand::set_collection(&stand.settings, update);
}

fn backfill_state(manage: &Manager) -> String {
    manage.status()["backfill"]["state"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Gives `n` history prompts to the store: `a` of them from codex and the rest from claude-code.
fn history(data: &Path, n: usize, a: usize) {
    for i in 0..n {
        let (tool, session) = if i < a {
            ("codex", "cx")
        } else {
            ("claude-code", "cc")
        };
        let minute = u32::try_from(i).unwrap();
        store(
            data,
            &[
                turn(
                    tool,
                    session,
                    &ago(3, minute * 2),
                    Role::User,
                    &format!("prompt {i:03}"),
                ),
                turn(
                    tool,
                    session,
                    &ago(3, minute * 2 + 1),
                    Role::Assistant,
                    "ok",
                ),
            ],
        );
    }
}

#[test]
fn a_live_prompt_goes_out_with_the_turns_before_it_as_context() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // Twelve turns before the prompt: only the last ten go with it.
    let mut before = Vec::new();
    for i in 0..12 {
        let role = if i % 2 == 0 {
            Role::User
        } else {
            Role::Assistant
        };
        before.push(turn(
            "claude-code",
            "s1",
            &ago(1, u32::try_from(i).unwrap()),
            role,
            &format!("turn {i}"),
        ));
    }
    let manage = stand.manager();
    let prompt = turn(
        "claude-code",
        "s1",
        &later(60),
        Role::User,
        "I write Rust in the gears-rust repository",
    );
    before.push(prompt.clone());
    store(stand.data(), &before);
    stand.link.set(host.connection());
    manage.spawn();
    (manage.observer())(&prompt);

    wait_for("the call", || host.count() == 1);
    let call = &host.calls.lock().unwrap()[0];
    assert!(call.path.ends_with("/facts/manage"), "{}", call.path);
    assert!(
        call.path.starts_with("/construct/v1/subjects/"),
        "{}",
        call.path
    );
    assert_eq!(call.method, "POST");
    assert_eq!(call.authorization, format!("Bearer {TOKEN}"));
    assert_eq!(
        call.body["message"],
        "I write Rust in the gears-rust repository"
    );
    let conversation = call.body["conversation"].as_str().unwrap();
    assert_eq!(conversation.lines().count(), CONTEXT_TURNS);
    assert!(conversation.starts_with("user: turn 2\n"), "{conversation}");
    assert!(
        conversation.ends_with("assistant: turn 11"),
        "{conversation}"
    );
    wait_for("the status", || manage.status()["live"]["stored"] == 1);
    assert_eq!(manage.status()["added"], 1);
}

#[test]
fn a_prompt_from_before_the_first_start_is_not_sent_by_itself() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let old = turn("codex", "c1", &ago(2, 0), Role::User, "an old prompt");
    store(stand.data(), std::slice::from_ref(&old));
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    (manage.observer())(&old);
    // A new one proves the thread is awake.
    let new = turn("codex", "c1", &later(30), Role::User, "a new prompt");
    store(stand.data(), std::slice::from_ref(&new));
    (manage.observer())(&new);

    wait_for("the new prompt", || host.count() >= 1);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.messages(), ["a new prompt"]);
}

#[test]
fn a_dry_run_counts_the_prompts_per_tool_and_sends_nothing() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 7, 3);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();

    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(reply["dry_run"], true);
    assert_eq!(
        reply["prompts"],
        json!({ "chat": 0, "chatgpt": 0, "claude-app": 0, "claude-code": 4, "codex": 3 })
    );
    assert_eq!(reply["total"], 7);
    let limited: Value =
        serde_json::from_str(&manage.backfill(r#"{"dry_run":true,"limit":2}"#)).unwrap();
    assert_eq!(limited["would_send"], 2);
    // A window shorter than the age of the prompts leaves them out.
    let short: Value =
        serde_json::from_str(&manage.backfill(r#"{"dry_run":true,"days":1}"#)).unwrap();
    assert_eq!(short["total"], 0);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(host.count(), 0);
}

/// Two chat conversations of earlier days, one prompt and one answer in each.
fn chat_history(data: &Path) {
    for (session, minute, text) in [("c1", 0, "chat prompt one"), ("c2", 10, "chat prompt two")] {
        store(
            data,
            &[
                turn("chat", session, &ago(2, minute), Role::User, text),
                turn("chat", session, &ago(2, minute + 1), Role::Assistant, "ok"),
            ],
        );
    }
}

#[test]
fn a_backfill_counts_and_sends_the_chat_and_app_prompts_and_follows_each_switch() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 2, 1);
    chat_history(stand.data());
    store(
        stand.data(),
        &[
            turn("claude-app", "a1", &ago(2, 20), Role::User, "app prompt"),
            turn("claude-app", "a1", &ago(2, 21), Role::Assistant, "ok"),
            turn("chatgpt", "g1", &ago(2, 30), Role::User, "chatgpt prompt"),
            turn("chatgpt", "g1", &ago(2, 31), Role::Assistant, "ok"),
        ],
    );
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();

    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(
        reply["prompts"],
        json!({ "chat": 2, "chatgpt": 1, "claude-app": 1, "claude-code": 1, "codex": 1 })
    );
    assert_eq!(reply["total"], 6);

    // The chat has no switch of its own: the tools' switches do not change its count, and each
    // switch takes its own source out, Codex and ChatGPT apart although they share a folder.
    set_collection(&stand, r#"{"claude_code":false,"codex":false}"#);
    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(
        reply["prompts"],
        json!({ "chat": 2, "chatgpt": 1, "claude-app": 1, "claude-code": 0, "codex": 0 })
    );
    set_collection(&stand, r#"{"codex":true,"chatgpt":false}"#);
    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(
        reply["prompts"],
        json!({ "chat": 2, "chatgpt": 0, "claude-app": 1, "claude-code": 0, "codex": 1 })
    );
    set_collection(&stand, r#"{"codex":false,"claude_app":false}"#);
    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(
        reply["prompts"],
        json!({ "chat": 2, "chatgpt": 0, "claude-app": 0, "claude-code": 0, "codex": 0 })
    );
    set_collection(&stand, r#"{"claude_app":true,"chatgpt":true}"#);
    // With collection off nothing is counted.
    set_collection(&stand, r#"{"enabled":false}"#);
    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(reply["total"], 0);

    set_collection(&stand, r#"{"enabled":true}"#);
    let reply: Value = serde_json::from_str(&manage.backfill("{}")).unwrap();
    assert_eq!(reply["queued"], 4, "{reply}");
    wait_for("the run", || backfill_state(&manage) == "done");
    assert_eq!(
        host.messages(),
        [
            "chat prompt one",
            "chat prompt two",
            "app prompt",
            "chatgpt prompt"
        ]
    );
}

#[test]
fn a_prompt_typed_while_collection_is_off_is_refused_for_good_and_counted_apart() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    set_collection(&stand, r#"{"enabled":false}"#);
    live_prompt(&stand, &manage, "typed while off", 10);
    wait_for("the refusal", || manage.status()["refused"] == 1);
    assert_eq!(manage.status()["sent"], 0);

    set_collection(&stand, r#"{"enabled":true}"#);
    let again = stand.manager();
    again.spawn();
    live_prompt(&stand, &again, "typed while on", 20);
    wait_for("the call", || host.count() == 1);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.messages(), ["typed while on"]);
}

#[test]
fn a_prompt_queued_when_collection_goes_off_is_dropped_unmarked_and_goes_out_after_a_restart() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    manage.spawn();
    // No host yet, so the prompt waits in the queue.
    live_prompt(&stand, &manage, "queued", 10);
    wait_for("the queue", || manage.status()["live"]["queued"] == 1);
    set_collection(&stand, r#"{"enabled":false}"#);
    stand.link.set(host.connection());
    wait_for("the queue to empty", || {
        manage.status()["live"]["queued"] == 0
    });
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.count(), 0);
    assert_eq!(manage.status()["refused"], 0);

    set_collection(&stand, r#"{"enabled":true}"#);
    let again = stand.manager();
    again.spawn();
    wait_for("the call", || host.count() == 1);
    assert_eq!(host.messages(), ["queued"]);
}

#[test]
fn what_was_typed_while_collection_was_off_is_not_in_the_context_of_a_later_prompt() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let (off, answer) = (later(10), later(11));
    set_collection(&stand, r#"{"enabled":false}"#);
    let typed = turn("chat", "c1", &off, Role::User, "typed while off");
    let reply = turn("chat", "c1", &answer, Role::Assistant, "answer to it");
    store(stand.data(), &[typed.clone(), reply]);
    (manage.observer())(&typed);
    wait_for("the refusal", || manage.status()["refused"] == 1);
    set_collection(&stand, r#"{"enabled":true}"#);
    let kept = turn("chat", "c1", &later(20), Role::User, "typed while on");
    let next = turn("chat", "c1", &later(30), Role::User, "the next one");
    store(stand.data(), &[kept.clone(), next.clone()]);
    (manage.observer())(&kept);
    (manage.observer())(&next);
    wait_for("both prompts", || manage.status()["live"]["sent"] == 2);
    // The two wait together or one after the other; either way nothing typed while off is in
    // what the first call carries.
    assert_eq!(host.calls.lock().unwrap()[0].body["conversation"], "");
    let last = turn("chat", "c1", &later(40), Role::User, "the last one");
    store(stand.data(), std::slice::from_ref(&last));
    (manage.observer())(&last);
    wait_for("the last call", || manage.status()["live"]["sent"] == 3);
    let calls = host.calls.lock().unwrap();
    let conversation = calls.last().unwrap().body["conversation"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        conversation.starts_with("user: typed while on"),
        "{conversation}"
    );
    assert!(!conversation.contains("typed while off"), "{conversation}");
}

#[test]
fn an_answer_to_a_refused_prompt_does_not_enter_the_window_from_its_edge() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    set_collection(&stand, r#"{"enabled":false}"#);
    // One prompt typed while off, with two answers (the chat stores text around a tool call).
    let typed = turn("chat", "c1", &later(10), Role::User, "typed while off");
    let first = turn(
        "chat",
        "c1",
        &later(11),
        Role::Assistant,
        "first part of the answer",
    );
    let second = turn(
        "chat",
        "c1",
        &later(12),
        Role::Assistant,
        "second part of the answer",
    );
    store(stand.data(), &[typed.clone(), first, second]);
    (manage.observer())(&typed);
    wait_for("the refusal", || manage.status()["refused"] == 1);
    set_collection(&stand, r#"{"enabled":true}"#);
    // Four exchanges: with the earlier turns, the last ten start inside the refused answer.
    let mut exchanges = Vec::new();
    for i in 0..4_u64 {
        let user = format!("question {i}");
        let answer = format!("answer {i}");
        exchanges.push(turn("chat", "c1", &later(20 + 2 * i), Role::User, &user));
        exchanges.push(turn(
            "chat",
            "c1",
            &later(21 + 2 * i),
            Role::Assistant,
            &answer,
        ));
    }
    let last = turn("chat", "c1", &later(40), Role::User, "the last one");
    exchanges.push(last.clone());
    store(stand.data(), &exchanges);
    // Only the last prompt is offered; the others are history of the session.
    (manage.observer())(&last);
    wait_for("the call", || host.count() == 1);
    let calls = host.calls.lock().unwrap();
    let conversation = calls[0].body["conversation"].as_str().unwrap();
    assert!(
        !conversation.contains("part of the answer"),
        "{conversation}"
    );
    assert!(!conversation.contains("typed while off"), "{conversation}");
    assert!(
        conversation.starts_with("user: question 0"),
        "{conversation}"
    );
}

#[test]
fn a_backfill_stops_when_collection_goes_off_while_it_runs() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 3, 0);
    *host.delay.lock().unwrap() = Duration::from_millis(300);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the first call", || host.count() == 1);
    set_collection(&stand, r#"{"enabled":false}"#);
    wait_for("the stop", || backfill_state(&manage) == "stopped");
    assert_eq!(manage.status()["backfill"]["error"], "collection is off");
    assert_eq!(host.count(), 1);
}

#[test]
fn a_chat_message_whose_conversation_was_deleted_is_not_sent() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    manage.spawn();
    // Queued with no host, and the conversation is not in the store: it was deleted.
    let prompt = turn(
        "chat",
        "gone",
        &later(10),
        Role::User,
        "from a deleted conversation",
    );
    (manage.observer())(&prompt);
    wait_for("the queue", || manage.status()["live"]["queued"] == 1);
    stand.link.set(host.connection());
    wait_for("the queue to empty", || {
        manage.status()["live"]["queued"] == 0
    });
    assert_eq!(host.count(), 0);
}

#[test]
fn a_limited_backfill_sends_that_many_oldest_first_and_the_next_run_the_rest() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 25, 10);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();

    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"limit":20}"#)).unwrap();
    assert_eq!(reply["queued"], 20, "{reply}");
    wait_for("the first run", || backfill_state(&manage) == "done");
    assert_eq!(host.count(), 20);
    // Oldest first, across both tools.
    let first = host.messages();
    let expected: Vec<String> = (0..20).map(|i| format!("prompt {i:03}")).collect();
    assert_eq!(first, expected);

    let reply: Value = serde_json::from_str(&manage.backfill("{}")).unwrap();
    assert_eq!(reply["queued"], 5, "{reply}");
    wait_for("the second run", || host.count() == 25);
    wait_for("the second run to end", || {
        backfill_state(&manage) == "done"
    });
    let all = host.messages();
    let mut sorted = all.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 25, "a prompt was sent twice: {all:?}");
    assert_eq!(
        all[20..],
        (20..25)
            .map(|i| format!("prompt {i:03}"))
            .collect::<Vec<_>>()
    );
    let status = manage.status();
    assert_eq!(status["sent"], 25);
    assert_eq!(status["backfill"]["sent"], 5);
}

#[test]
fn a_restart_does_not_send_a_prompt_again() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 6, 0);
    {
        let manage = stand.manager();
        stand.link.set(host.connection());
        manage.spawn();
        let _ = manage.backfill(r#"{"limit":4}"#);
        wait_for("four calls", || backfill_state(&manage) == "done");
    }
    assert_eq!(host.count(), 4);
    // The agent starts again on the same files: the first start is still the old one.
    let manage = stand.manager();
    manage.spawn();
    let dry: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(dry["total"], 2, "{dry}");
    let _ = manage.backfill("{}");
    wait_for("the rest", || host.count() == 6);
    wait_for("the end", || backfill_state(&manage) == "done");
    let mut all = host.messages();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 6);
}

#[test]
fn live_prompts_that_were_stored_but_not_sent_go_out_after_a_restart() {
    // The same for a coding tool and for the chat: the new manager finds the prompt in the store.
    for tool in ["claude-code", "chat"] {
        let stand = Stand::new();
        let host = FakeHost::start();
        let first = stand.manager();
        let prompt = turn(
            tool,
            "s",
            &later(5),
            Role::User,
            "typed while the agent was down",
        );
        store(stand.data(), std::slice::from_ref(&prompt));
        drop(first);
        stand.link.set(host.connection());
        let manage = stand.manager();
        manage.spawn();
        wait_for("the recovered prompt", || host.count() == 1);
        assert_eq!(
            host.messages(),
            ["typed while the agent was down"],
            "{tool}"
        );
    }
}

/// `turn` as a script wrote it.
fn by_script(turn: Turn) -> Turn {
    Turn {
        author: Author::Unattended,
        ..turn
    }
}

#[test]
fn the_prompts_of_scripts_in_a_session_go_out_with_the_first_prompt_of_a_person_and_not_before() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let mut sink = FileSink::new(stand.data()).with_observer(manage.observer());
    let chore = by_script(turn("claude-code", "job", &later(5), Role::User, "a chore"));
    sink.append(&Record::Turn(chore)).unwrap();
    // Nobody typed in the session: its prompt is not kept, and nothing is sent.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(host.count(), 0);

    let typed = turn("claude-code", "job", &later(10), Role::User, "typed");
    sink.append(&Record::Turn(typed)).unwrap();
    wait_for("both prompts", || manage.status()["live"]["sent"] == 2);
    thread::sleep(Duration::from_millis(200));
    // In one call or in two, in this order.
    assert_eq!(host.messages().join("\n\n"), "a chore\n\ntyped");
}

#[test]
fn a_restart_after_the_first_prompt_of_a_person_sends_the_scripts_prompts_of_the_session_too() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let first = stand.manager();
    // Stored with nobody told, as if the agent stopped between the two: a session of scripts, a
    // person's prompt after it, and a session of scripts alone.
    store(
        stand.data(),
        &[
            by_script(turn(
                "claude-code",
                "mixed",
                &later(5),
                Role::User,
                "a chore",
            )),
            turn("claude-code", "mixed", &later(10), Role::User, "typed"),
            by_script(turn("claude-code", "job", &later(7), Role::User, "lonely")),
        ],
    );
    drop(first);
    stand.link.set(host.connection());
    let manage = stand.manager();
    manage.spawn();
    wait_for("the recovered prompts", || {
        manage.status()["live"]["sent"] == 2
    });
    thread::sleep(Duration::from_millis(300));
    // In one call or in two, in this order.
    assert_eq!(host.messages().join("\n\n"), "a chore\n\ntyped");
}

#[test]
fn a_backfill_counts_a_session_a_person_typed_in_whole_and_one_nobody_typed_in_not_at_all() {
    let stand = Stand::new();
    let host = FakeHost::start();
    store(
        stand.data(),
        &[
            by_script(turn(
                "claude-code",
                "mixed",
                &ago(3, 0),
                Role::User,
                "early",
            )),
            turn("claude-code", "mixed", &ago(3, 1), Role::User, "typed"),
            by_script(turn("claude-code", "mixed", &ago(3, 2), Role::User, "late")),
            by_script(turn("claude-code", "job", &ago(3, 3), Role::User, "lonely")),
            by_script(turn("codex", "run", &ago(3, 4), Role::User, "another")),
        ],
    );
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let reply: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(reply["prompts"]["claude-code"], 3, "{reply}");
    assert_eq!(reply["prompts"]["codex"], 0, "{reply}");
    assert_eq!(reply["total"], 3);
}

#[test]
fn a_live_prompt_waits_for_one_call_at_most_while_a_backfill_runs() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 8, 0);
    *host.delay.lock().unwrap() = Duration::from_millis(150);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the backfill to start", || host.count() >= 1);
    let live = turn("claude-code", "cc", &later(30), Role::User, "live one");
    store(stand.data(), std::slice::from_ref(&live));
    (manage.observer())(&live);
    wait_for("the end", || backfill_state(&manage) == "done");
    let order = host.messages();
    let at = order.iter().position(|m| m == "live one").unwrap();
    assert!(at <= 2, "the live prompt was call {at} of {}", order.len());
}

#[test]
fn an_unavailable_answer_is_retried_and_the_prompt_is_sent_once_in_the_end() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(503, r#"{"title":"unavailable"}"#);
    host.answer(
        200,
        r#"{"outcome":"nothing_changed","reason":"timeout","added":0,"replaced":0,"removed":0}"#,
    );
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let prompt = turn("codex", "c", &later(5), Role::User, "retry me");
    store(stand.data(), std::slice::from_ref(&prompt));
    (manage.observer())(&prompt);
    wait_for("the third call", || host.count() == 3);
    wait_for("the status", || manage.status()["live"]["stored"] == 1);
    assert_eq!(host.messages(), ["retry me", "retry me", "retry me"]);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(host.count(), 3, "a prompt that was stored is sent again");
}

#[test]
fn a_host_that_refuses_the_agent_stops_the_backfill_with_the_reason() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 5, 0);
    host.answer(404, r#"{"title":"not found"}"#);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the stop", || backfill_state(&manage) == "stopped");
    let status = manage.status();
    assert_eq!(status["backfill"]["error"], "the host answered 404");
    assert_eq!(host.count(), 1);
    // The prompt was taken back: the next run sends it.
    let dry: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(dry["total"], 5);
}

#[test]
fn a_backfill_stops_after_prompts_fail_one_after_the_other() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 10, 0);
    for _ in 0..9 {
        host.answer(503, "{}");
    }
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the stop", || backfill_state(&manage) == "stopped");
    assert_eq!(host.count(), 9);
    assert_eq!(manage.status()["backfill"]["failed"], 3);
}

#[test]
fn a_backfill_is_refused_without_a_host_a_model_or_while_one_runs() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 3, 0);
    let manage = stand.manager();
    let reply = manage.backfill("{}");
    assert!(reply.contains("not running"), "{reply}");
    stand.link.set(host.connection());
    stand
        .settings
        .apply(Update::parse(r#"{"model":{"remove_key":true}}"#).unwrap())
        .unwrap();
    let reply = manage.backfill("{}");
    assert!(reply.contains("no model"), "{reply}");
    assert!(manage.backfill(r#"{"days":0}"#).contains("error"));
    assert!(manage.backfill(r#"{"nope":1}"#).contains("error"));
    // The dry run needs neither.
    assert!(
        manage
            .backfill(r#"{"dry_run":true}"#)
            .contains(r#""total":3"#)
    );
}

#[test]
fn with_no_model_set_the_prompts_wait_until_claude_code_is_chosen() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 2, 0);
    stand
        .settings
        .apply(Update::parse(r#"{"model":{"remove_key":true}}"#).unwrap())
        .unwrap();
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let live = turn("claude-code", "cc", &later(5), Role::User, "live one");
    store(stand.data(), std::slice::from_ref(&live));
    (manage.observer())(&live);
    wait_for("the queue", || manage.status()["live"]["queued"] == 1);
    // Ten rounds of the sender: nothing goes out while no model answers.
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.count(), 0);
    assert!(manage.backfill("{}").contains("no model"));

    stand
        .settings
        .apply(Update::parse(r#"{"chat":{"harness":"claude-code"}}"#).unwrap())
        .unwrap();
    wait_for("the live prompt", || manage.status()["live"]["sent"] == 1);
    assert_eq!(host.messages(), ["live one"]);
    let reply: Value = serde_json::from_str(&manage.backfill("{}")).unwrap();
    assert_eq!(reply["queued"], 2, "{reply}");
}

#[test]
fn nothing_a_prompt_said_is_in_the_status_or_the_journal() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 2, 0);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the end", || backfill_state(&manage) == "done");
    assert!(!manage.status().to_string().contains("prompt 00"));
    let journal = std::fs::read_to_string(stand.data().join("manage-sent.log")).unwrap();
    assert!(!journal.contains("prompt"));
    for file in ["manage-sent.log", "manage-state.json"] {
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(stand.data().join(file))
                .unwrap()
                .permissions(),
        );
        assert_eq!(mode & 0o777, 0o600, "{file}");
    }
}

#[test]
fn the_text_of_the_no_change_answer_counts_as_sent() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(200, NO_CHANGE);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let prompt = turn("codex", "c", &later(5), Role::User, "thanks");
    store(stand.data(), std::slice::from_ref(&prompt));
    (manage.observer())(&prompt);
    wait_for("the status", || manage.status()["live"]["sent"] == 1);
    assert_eq!(manage.status()["live"]["stored"], 0);
}

/// How many prompts the journal holds as sent.
fn journal_marks(data: &Path) -> usize {
    let text = std::fs::read_to_string(data.join("manage-sent.log")).unwrap_or_default();
    let mut sent = std::collections::HashSet::new();
    for line in text.lines() {
        match line.split_at(1) {
            ("+", key) => sent.insert(key.to_string()),
            _ => sent.remove(&line[1..]),
        };
    }
    sent.len()
}

fn live_prompt(stand: &Stand, manage: &Manager, text: &str, seconds: u64) {
    let prompt = turn("codex", "c", &later(seconds), Role::User, text);
    store(stand.data(), std::slice::from_ref(&prompt));
    (manage.observer())(&prompt);
}

/// Stores live prompts `(session, text)`, one second apart, and hands them to the manager's
/// observer while no host is linked, so they all wait in the queue together.
fn queue_together(stand: &Stand, manage: &Manager, prompts: &[(&str, &str)]) {
    for (at, (session, text)) in prompts.iter().enumerate() {
        let prompt = turn("codex", session, &later(5 + at as u64), Role::User, text);
        store(stand.data(), std::slice::from_ref(&prompt));
        (manage.observer())(&prompt);
    }
}

fn call_bodies(host: &FakeHost) -> Vec<Value> {
    host.calls
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.body.clone())
        .collect()
}

#[test]
fn a_chat_that_arrives_one_prompt_at_a_time_goes_out_in_one_call() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // Each gap is well under the pause, so a busy machine still sends one call; together the gaps
    // are longer than one pause, so the pause must count from the newest prompt.
    let manage = stand.manager_with_settle(Duration::from_millis(1500));
    manage.spawn();
    for (at, text) in ["one", "two", "three"].into_iter().enumerate() {
        let prompt = turn("codex", "c", &later(5 + at as u64), Role::User, text);
        store(stand.data(), std::slice::from_ref(&prompt));
        (manage.observer())(&prompt);
        thread::sleep(Duration::from_millis(800));
    }

    wait_for("the status", || manage.status()["live"]["sent"] == 3);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(host.messages(), ["one\n\ntwo\n\nthree"]);
}

#[test]
fn prompts_that_keep_coming_still_go_out() {
    let stand = Stand::new();
    let host = FakeHost::start();
    stand.link.set(host.connection());
    // A burst waits at most five pauses of 100 ms.
    let manage = stand.manager_with_settle(Duration::from_millis(100));
    manage.spawn();
    for at in 0..30 {
        let prompt = turn("codex", "c", &later(5 + at), Role::User, &format!("p{at}"));
        store(stand.data(), std::slice::from_ref(&prompt));
        (manage.observer())(&prompt);
        thread::sleep(Duration::from_millis(50));
    }
    // 30 prompts 50 ms apart take 1.5 s, and no pause of 100 ms falls between them.
    assert!(
        host.count() >= 1,
        "nothing went out while prompts kept coming"
    );
    wait_for("the status", || manage.status()["live"]["sent"] == 30);
}

#[test]
fn a_group_of_short_prompts_only_is_not_sent_and_is_context_for_the_next_prompt() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager_with_short(20);
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "go ahead", 5);
    wait_for("the mark", || manage.status()["short"] == 1);
    assert_eq!(manage.status()["live"]["queued"], 0);
    assert_eq!(host.count(), 0);

    live_prompt(&stand, &manage, "move the release to Friday", 6);
    wait_for("the call", || manage.status()["live"]["sent"] == 1);
    let bodies = call_bodies(&host);
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["message"], "move the release to Friday");
    assert_eq!(bodies[0]["conversation"], "user: go ahead");
    assert_eq!(manage.status()["short"], 1);
}

#[test]
fn a_short_prompt_goes_out_with_a_longer_one_of_its_group() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager_with_short(20);
    queue_together(
        &stand,
        &manage,
        &[("c", "go ahead"), ("c", "move the release to Friday")],
    );
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the status", || manage.status()["live"]["sent"] == 2);
    assert_eq!(host.messages(), ["go ahead\n\nmove the release to Friday"]);
    assert_eq!(manage.status()["short"], 0);
}

#[test]
fn a_short_prompt_is_counted_in_characters_without_the_spaces_around_it() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // Three characters in five bytes, and the same with spaces around it.
    let manage = stand.manager_with_short(3);
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "ок!", 5);
    wait_for("the first mark", || manage.status()["short"] == 1);
    live_prompt(&stand, &manage, "  да!  ", 6);
    wait_for("the second mark", || manage.status()["short"] == 2);
    live_prompt(&stand, &manage, "окей", 7);

    wait_for("the call", || manage.status()["live"]["sent"] == 1);
    assert_eq!(host.messages(), ["окей"]);
}

#[test]
fn the_waiting_prompts_of_one_session_go_out_in_one_call() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    store(
        stand.data(),
        &[
            turn("codex", "c", &ago(1, 0), Role::User, "earlier question"),
            turn("codex", "c", &ago(1, 1), Role::Assistant, "earlier answer"),
        ],
    );
    queue_together(
        &stand,
        &manage,
        &[("c", "one"), ("c", "two"), ("c", "three")],
    );
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the status", || manage.status()["live"]["sent"] == 3);
    thread::sleep(Duration::from_millis(150));
    let bodies = call_bodies(&host);
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["message"], "one\n\ntwo\n\nthree");
    assert_eq!(
        bodies[0]["conversation"],
        "user: earlier question\nassistant: earlier answer"
    );
    let live = manage.status()["live"].clone();
    assert_eq!(live["sent"], 3);
    assert_eq!(live["calls"], 1);
    assert_eq!(live["queued"], 0);
    assert_eq!(journal_marks(stand.data()), 3);
}

#[test]
fn prompts_of_two_sessions_make_two_calls() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    queue_together(&stand, &manage, &[("a", "a1"), ("b", "b1"), ("a", "a2")]);
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the status", || manage.status()["live"]["sent"] == 3);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(host.messages(), ["a1\n\na2", "b1"]);
    assert_eq!(manage.status()["live"]["calls"], 2);
}

#[test]
fn prompts_over_the_message_limit_split_over_two_calls_and_none_is_lost_or_doubled() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    let (a, b, c) = ("a".repeat(1_500), "b".repeat(1_500), "c".repeat(1_500));
    queue_together(&stand, &manage, &[("s", &a), ("s", &b), ("s", &c)]);
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the status", || manage.status()["live"]["sent"] == 3);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(host.messages(), [format!("{a}\n\n{b}"), c]);
    assert_eq!(manage.status()["live"]["calls"], 2);
    assert_eq!(journal_marks(stand.data()), 3);
}

#[test]
fn a_prompt_that_does_not_fit_holds_back_the_short_ones_behind_it() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    let (a, b, c) = ("a".repeat(3_000), "b".repeat(2_000), "c".repeat(10));
    queue_together(&stand, &manage, &[("s", &a), ("s", &b), ("s", &c)]);
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the status", || manage.status()["live"]["sent"] == 3);
    thread::sleep(Duration::from_millis(150));
    // The short one does not jump the one before it: the order of the session holds.
    assert_eq!(host.messages(), [a, format!("{b}\n\n{c}")]);
}

#[test]
fn a_group_the_host_refuses_goes_again_one_prompt_at_a_time_and_only_the_refused_one_is_lost() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // The group, then its first prompt alone.
    host.answer(422, "{}");
    host.answer(422, "{}");
    let manage = stand.manager();
    queue_together(
        &stand,
        &manage,
        &[("c", "bad"), ("c", "good"), ("c", "fine")],
    );
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the rest", || manage.status()["live"]["sent"] == 2);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(
        host.messages(),
        ["bad\n\ngood\n\nfine", "bad", "good", "fine"]
    );
    assert_eq!(manage.status()["live"]["failed"], 1);
    // The refused one stays marked, as a prompt refused alone always did: it is not sent again.
    assert_eq!(journal_marks(stand.data()), 3);
}

#[test]
fn a_prompt_with_no_text_takes_no_room_in_the_group() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    let (a, b) = ("a".repeat(2_000), "b".repeat(1_998));
    // Joined the texts are exactly 4,000 characters, and the empty prompt is not among them.
    queue_together(&stand, &manage, &[("s", ""), ("s", &a), ("s", &b)]);
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the status", || manage.status()["live"]["sent"] == 2);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(host.messages(), [format!("{a}\n\n{b}")]);
}

#[test]
fn the_rest_of_a_refused_group_goes_one_prompt_at_a_time() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // The group, then the last prompt alone: it is the one the host will not take.
    host.answer(422, "{}");
    for _ in 0..2 {
        host.answer(200, STORED);
    }
    host.answer(422, "{}");
    let manage = stand.manager();
    queue_together(&stand, &manage, &[("c", "one"), ("c", "two"), ("c", "bad")]);
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the rest", || manage.status()["live"]["sent"] == 2);
    thread::sleep(Duration::from_millis(150));
    // Not "two\n\nbad" again after "one": every prompt of the refused group has a call of its own.
    assert_eq!(host.messages(), ["one\n\ntwo\n\nbad", "one", "two", "bad"]);
    assert_eq!(manage.status()["live"]["failed"], 1);
}

#[test]
fn a_refused_group_behind_a_prompt_with_no_text_still_goes_one_prompt_at_a_time() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // The group, then its first prompt alone.
    host.answer(422, "{}");
    host.answer(422, "{}");
    let manage = stand.manager();
    queue_together(&stand, &manage, &[("c", ""), ("c", "bad"), ("c", "good")]);
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the rest", || manage.status()["live"]["sent"] == 1);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(host.messages(), ["bad\n\ngood", "bad", "good"]);
    assert_eq!(manage.status()["live"]["failed"], 1);
}

#[test]
fn a_prompt_with_no_text_in_the_middle_of_a_group_takes_no_room_either() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    let (a, b) = ("a".repeat(2_000), "b".repeat(1_998));
    queue_together(&stand, &manage, &[("s", &a), ("s", ""), ("s", &b)]);
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the status", || manage.status()["live"]["sent"] == 2);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(host.messages(), [format!("{a}\n\n{b}")]);
}

#[test]
fn a_prompt_of_a_refused_group_that_fails_alone_is_tried_alone_again() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // The group is refused, then the first prompt alone fails its three calls.
    host.answer(422, "{}");
    for _ in 0..3 {
        host.answer(503, "{}");
    }
    let manage = stand.manager();
    queue_together(
        &stand,
        &manage,
        &[("c", "one"), ("c", "two"), ("c", "three")],
    );
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the rest", || manage.status()["live"]["sent"] == 3);
    thread::sleep(Duration::from_millis(150));
    // The strike does not give the prompt back to a group: it is tried alone again.
    assert_eq!(
        host.messages(),
        [
            "one\n\ntwo\n\nthree",
            "one",
            "one",
            "one",
            "one",
            "two",
            "three"
        ]
    );
}

#[test]
fn after_a_restart_no_prompt_of_a_settled_group_is_queued_again() {
    let stand = Stand::new();
    let host = FakeHost::start();
    {
        let manage = stand.manager();
        queue_together(
            &stand,
            &manage,
            &[("c", "one"), ("c", "two"), ("c", "three")],
        );
        stand.link.set(host.connection());
        manage.spawn();
        wait_for("the status", || manage.status()["live"]["sent"] == 3);
    }
    let again = stand.manager();
    again.spawn();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(host.count(), 1);
    assert_eq!(again.status()["live"]["queued"], 0);
}

#[test]
fn a_group_that_fails_every_round_is_left_for_the_next_start_with_every_prompt() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // Three rounds of three calls.
    for _ in 0..9 {
        host.answer(503, "{}");
    }
    let manage = stand.manager();
    queue_together(
        &stand,
        &manage,
        &[("c", "one"), ("c", "two"), ("c", "three")],
    );
    stand.link.set(host.connection());
    manage.spawn();

    wait_for("the strikes", || manage.status()["live"]["failed"] == 3);
    assert_eq!(host.count(), 9);
    assert_eq!(manage.status()["live"]["queued"], 0);
    assert_eq!(journal_marks(stand.data()), 0);

    let again = stand.manager();
    again.spawn();
    wait_for("the call of the next start", || host.count() == 10);
    assert_eq!(host.messages()[9], "one\n\ntwo\n\nthree");
    wait_for("the status", || again.status()["live"]["sent"] == 3);
    assert_eq!(journal_marks(stand.data()), 3);
}

#[test]
fn a_write_whose_result_is_unknown_is_not_sent_again() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(
        503,
        r#"{"detail":"The write was sent, but its result is unknown: it may have been stored."}"#,
    );
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "maybe stored", 5);
    wait_for("the call", || host.count() == 1);
    wait_for("the queue to empty", || {
        manage.status()["live"]["queued"] == 0
    });
    live_prompt(&stand, &manage, "the next one", 6);
    wait_for("the next call", || host.count() == 2);
    assert_eq!(host.messages(), ["maybe stored", "the next one"]);
    assert_eq!(journal_marks(stand.data()), 2, "the mark was taken back");
}

#[test]
fn a_server_error_that_may_have_stored_the_prompt_is_not_sent_again() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(502, "{}");
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "behind a bad gateway", 5);
    wait_for("the queue to empty", || {
        host.count() == 1 && manage.status()["live"]["queued"] == 0
    });
    thread::sleep(Duration::from_millis(200));
    assert_eq!(host.count(), 1);
    assert_eq!(journal_marks(stand.data()), 1);
}

#[test]
fn a_refused_connection_leaves_the_prompt_unsent_and_it_goes_out_when_the_host_returns() {
    let stand = Stand::new();
    // A port nothing listens on.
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
    let manage = stand.manager();
    manage.spawn();
    live_prompt(&stand, &manage, "typed while the host is down", 5);
    wait_for("the prompt to be left for the next start", || {
        manage.status()["live"]["failed"] == 1
    });
    assert_eq!(
        journal_marks(stand.data()),
        0,
        "an undelivered prompt stays marked"
    );
    assert_eq!(manage.status()["live"]["sent"], 0);

    let host = FakeHost::start_at(port);
    // The strikes ran out and left the prompt for the next start; a new manager takes it up.
    let again = stand.manager();
    again.spawn();
    wait_for("the call", || host.count() == 1);
    assert_eq!(host.messages(), ["typed while the host is down"]);
    wait_for("the status", || again.status()["live"]["sent"] == 1);
    assert_eq!(journal_marks(stand.data()), 1);
}

#[test]
fn a_stalled_host_does_not_hold_up_the_readers_or_status() {
    let stand = Stand::new();
    let host = FakeHost::start();
    *host.delay.lock().unwrap() = Duration::from_secs(3);
    history(stand.data(), 3, 0);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("a call in flight", || host.count() == 1);

    let started = Instant::now();
    let prompt = turn(
        "codex",
        "c",
        &later(5),
        Role::User,
        "typed during the stall",
    );
    store(stand.data(), std::slice::from_ref(&prompt));
    (manage.observer())(&prompt);
    let _ = manage.status();
    let dry = manage.backfill(r#"{"dry_run":true}"#);
    assert!(dry.contains("dry_run"), "{dry}");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "the readers waited {:?} for a stalled call",
        started.elapsed()
    );
}

#[test]
fn a_refusal_of_one_prompt_drops_it_and_the_next_goes_out() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(422, "{}");
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "refused", 5);
    live_prompt(&stand, &manage, "accepted", 6);
    wait_for("both calls", || host.count() == 2);
    assert_eq!(host.messages(), ["refused", "accepted"]);
    wait_for("the status", || manage.status()["live"]["sent"] == 1);
    assert_eq!(manage.status()["live"]["failed"], 1);
}

#[test]
fn a_backoff_is_not_cut_short_by_a_new_prompt() {
    let stand = Stand::new();
    let host = FakeHost::start();
    for _ in 0..3 {
        host.answer(503, "{}");
    }
    let manage = stand.manager_with_failed_pause(Duration::from_millis(800));
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "first", 5);
    // The first round of three failed calls is over, and the thread pauses.
    wait_for("the first round", || host.count() == 3);
    thread::sleep(Duration::from_millis(100));
    live_prompt(&stand, &manage, "second", 6);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(host.count(), 3, "a new prompt cut the pause short");
    wait_for("the call after the pause", || host.count() >= 4);
}

#[test]
fn a_host_that_refuses_every_prompt_stops_the_backfill_after_a_few() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 10, 0);
    for _ in 0..10 {
        host.answer(422, "{}");
    }
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the stop", || backfill_state(&manage) == "stopped");
    assert_eq!(host.count(), 3);
    assert_eq!(manage.status()["backfill"]["failed"], 3);
    assert_eq!(
        journal_marks(stand.data()),
        3,
        "only the refused prompts stay marked"
    );
}

#[test]
fn another_4xx_is_taken_for_a_refusal_of_every_call_and_marks_nothing() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 5, 0);
    host.answer(405, "{}");
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the stop", || backfill_state(&manage) == "stopped");
    assert_eq!(host.count(), 1);
    assert_eq!(journal_marks(stand.data()), 0);
}

#[test]
fn a_call_that_timed_out_is_not_sent_again() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // The host answers after the call has given up waiting (600 ms).
    *host.delay.lock().unwrap() = Duration::from_millis(1200);
    let manage = stand.manager();
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "slow", 5);
    wait_for("the unsure count", || manage.status()["unsure"] == 1);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(host.count(), 1, "a call that may have run was sent again");
    assert_eq!(journal_marks(stand.data()), 1);
    assert_eq!(manage.status()["live"]["queued"], 0);
}

/// What the host answers when its model ran out of time: nothing stored, and the reason.
const TIMEOUT: &str =
    r#"{"outcome":"nothing_changed","reason":"timeout","added":0,"replaced":0,"removed":0}"#;

/// A line of `size` characters that starts with `tag`; at 400 each fills a message of its own, at
/// 240 two share one.
fn line_of(tag: &str, size: usize) -> String {
    format!("{tag}{}", "x".repeat(size - tag.len()))
}

fn lines_of(tags: &[&str], size: usize) -> Vec<String> {
    tags.iter().map(|tag| line_of(tag, size)).collect()
}

#[test]
fn a_message_the_host_refuses_for_itself_is_left_out_and_the_ones_behind_it_are_sent() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(200, STORED);
    host.answer(422, "{}");
    let manage = stand.manager();
    stand.link.set(host.connection());
    let done = manage.remember(&lines_of(&["a", "b", "c"], 400), &|| true);
    assert_eq!(done.error, None);
    assert_eq!(done.stored, 2);
    // The refused line is dealt with: the caller does not send it again.
    assert_eq!(done.done, 3);
    let refused = done.refused.unwrap();
    assert_eq!(refused.count, 1);
    assert!(refused.reason.contains("422"), "{}", refused.reason);
    assert_eq!(host.count(), 3);
}

#[test]
fn every_line_of_a_refused_message_is_counted_as_refused() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(413, "{}");
    let manage = stand.manager();
    stand.link.set(host.connection());
    // Two lines to a message, and a third in a message of its own.
    let mut lines = lines_of(&["a", "b"], 240);
    lines.push(line_of("c", 400));
    let done = manage.remember(&lines, &|| true);
    assert_eq!(done.done, 3);
    assert_eq!(done.stored, 1);
    assert_eq!(done.refused.unwrap().count, 2);
    assert_eq!(host.count(), 2);
}

#[test]
fn a_change_the_host_refuses_for_itself_is_left_out_and_the_ones_behind_it_are_sent() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(422, "{}");
    host.answer(200, NO_CHANGE);
    host.answer(200, NO_CHANGE);
    let manage = stand.manager();
    stand.link.set(host.connection());
    let changes = [
        Correction::Replace {
            old: "one".into(),
            new: "two".into(),
        },
        Correction::Remove {
            old: "three".into(),
        },
        Correction::Replace {
            old: "four".into(),
            new: "five".into(),
        },
    ];
    let done = manage.correct(&changes, &|| true);
    assert_eq!(done.error, None);
    assert_eq!(done.done, 3);
    assert_eq!(done.refused.unwrap().count, 1);
    // The refused replace says nothing as a statement; the one that changed nothing does.
    assert_eq!(done.unmatched, ["five"]);
    assert_eq!(host.count(), 3);
}

#[test]
fn a_timeout_inside_one_call_is_taken_by_the_lines_of_the_messages_before_it() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(200, STORED);
    host.answer(200, STORED);
    // The third message times out on each of its tries.
    for _ in 0..3 {
        host.answer(200, TIMEOUT);
    }
    let manage = stand.manager();
    stand.link.set(host.connection());
    // Two lines to a message: the messages hold a and b, c and d, e.
    let lines = lines_of(&["a", "b", "c", "d", "e"], 240);
    let done = manage.remember(&lines, &|| true);
    assert!(
        done.error.as_deref().unwrap().contains("timeout"),
        "{done:?}"
    );
    assert_eq!(done.stored, 2);
    assert_eq!(done.done, 4);
    assert_eq!(host.count(), 5);
    assert_eq!(host.messages()[1], format!("{}\n{}", lines[2], lines[3]));
    // The line left is sent alone when the caller sends the rest.
    let rest = manage.remember(&lines[done.done..], &|| true);
    assert_eq!(rest.error, None);
    assert_eq!(rest.done, 1);
    assert_eq!(host.messages().last().unwrap(), &lines[4]);
}

#[test]
fn a_message_the_host_may_have_stored_is_not_taken_and_is_sent_again_with_the_rest() {
    let stand = Stand::new();
    let host = FakeHost::start();
    host.answer(200, STORED);
    host.answer(
        503,
        r#"{"detail":"The write was sent, but its result is unknown: it may have been stored."}"#,
    );
    let manage = stand.manager();
    stand.link.set(host.connection());
    let lines = lines_of(&["a", "b"], 400);
    let done = manage.remember(&lines, &|| true);
    assert!(done.error.is_some(), "{done:?}");
    // The first line is taken; the second is for the caller to send again.
    assert_eq!(done.done, 1);
    assert_eq!(done.refused, None);
    let again = manage.remember(&lines[done.done..], &|| true);
    assert_eq!(again.error, None);
    assert_eq!(again.done, 1);
    let said = host.messages();
    assert_eq!(said.len(), 3);
    assert_eq!(said[1], said[2]);
}

/// What the host answers when its model failed in all its tries.
const MODEL_FAILED: &str =
    r#"{"outcome":"nothing_changed","reason":"model_failed","added":0,"replaced":0,"removed":0}"#;

/// A host that answers each call on a thread of its own with `STORED`, and notes how many calls
/// were being answered at once at most and in what order the messages came. The first call is
/// held until the test lets it go, so the test decides what happens while it is in progress.
struct BusyHost {
    port: u16,
    order: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    most_at_once: std::sync::Arc<AtomicUsize>,
    held: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl BusyHost {
    fn start(delay: Duration) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let most_at_once = std::sync::Arc::new(AtomicUsize::new(0));
        let closed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let calling = std::sync::Arc::new(AtomicUsize::new(0));
        let (seen, most, hold) = (order.clone(), most_at_once.clone(), closed.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (seen, most, calling, hold) =
                    (seen.clone(), most.clone(), calling.clone(), hold.clone());
                thread::spawn(move || {
                    let call = common::fake_host::read_call(&mut stream);
                    let at_once = calling.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(at_once, Ordering::SeqCst);
                    let first = {
                        let mut seen = seen.lock().unwrap();
                        seen.push(call.body["message"].as_str().unwrap().to_owned());
                        seen.len() == 1
                    };
                    if first {
                        let until = Instant::now() + Duration::from_secs(10);
                        while hold.load(Ordering::SeqCst) && Instant::now() < until {
                            thread::sleep(Duration::from_millis(2));
                        }
                    }
                    thread::sleep(delay);
                    calling.fetch_sub(1, Ordering::SeqCst);
                    common::status(&mut stream, 200, STORED);
                });
            }
        });
        Self {
            port,
            order,
            most_at_once,
            held: closed,
        }
    }

    fn connection(&self) -> Connection {
        Connection {
            port: self.port,
            token: TOKEN.into(),
            connector_token: String::new(),
        }
    }

    /// Lets the first call end.
    fn release(&self) {
        self.held.store(false, Ordering::SeqCst);
    }
}

/// The pauses of the tests, with calls that may be held for a while.
fn held_timing() -> Timing {
    Timing {
        call: Duration::from_secs(10),
        ..timing()
    }
}

#[test]
fn a_request_of_the_person_takes_its_turn_after_the_call_in_progress_and_before_the_queue() {
    let stand = Stand::new();
    let host = BusyHost::start(Duration::from_millis(50));
    let manage = Manager::open_with(
        stand.data(),
        stand.settings.clone(),
        stand.link.clone(),
        held_timing(),
    )
    .unwrap();
    stand.link.set(host.connection());
    manage.spawn();
    for i in 0..6 {
        live_prompt(&stand, &manage, &format!("queued {i}"), 5 + i);
    }
    wait_for("the first call", || !host.order.lock().unwrap().is_empty());
    // The queue's first call is in progress, and the person asks.
    let asking = {
        let manage = manage.clone();
        thread::spawn(move || manage.remember_now(&["person's line".to_owned()], &|| true))
    };
    wait_for("the person to wait", || manage.person_waits());
    assert_eq!(host.order.lock().unwrap().len(), 1);
    host.release();
    let done = asking.join().unwrap();
    assert_eq!(done.error, None);
    assert_eq!(done.stored, 1);
    // The call in progress ended first, then this one, and none of the queue's calls ran beside
    // either of them, nor between them.
    let order = host.order.lock().unwrap().clone();
    assert_eq!(order[1], "person's line", "{order:?}");
    assert_eq!(host.most_at_once.load(Ordering::SeqCst), 1, "{order:?}");
    // The queue goes on afterwards and sends all that waited.
    wait_for("the queue", || manage.status()["live"]["sent"] == 6);
    // The person's call and the queue's calls, which carry the six prompts together or apart.
    let calls = manage.status()["live"]["calls"].as_u64().unwrap();
    assert_eq!(host.order.lock().unwrap().len() as u64, calls + 1);
    assert_eq!(host.most_at_once.load(Ordering::SeqCst), 1);
    assert!(!manage.person_waits());
}

#[test]
fn what_the_person_waits_for_is_tried_a_second_time_and_not_a_third() {
    let stand = Stand::new();
    let host = FakeHost::start();
    for _ in 0..3 {
        host.answer(200, TIMEOUT);
    }
    let manage = stand.manager();
    stand.link.set(host.connection());
    let done = manage.remember_now(&lines_of(&["a"], 40), &|| true);
    assert!(
        done.error.as_deref().unwrap().contains("timeout"),
        "{done:?}"
    );
    assert_eq!(host.count(), 2);

    // A first call that fails and a second that goes through is a success.
    let host = FakeHost::start();
    host.answer(200, TIMEOUT);
    host.answer(200, STORED);
    stand.link.set(host.connection());
    let done = manage.remember_now(&lines_of(&["b"], 40), &|| true);
    assert_eq!(done.error, None);
    assert_eq!(done.stored, 1);
    assert_eq!(host.count(), 2);
}

#[test]
fn a_second_call_for_the_person_is_made_only_when_the_route_still_fits_in_their_time() {
    let stand = Stand::new();
    let host = FakeHost::start();
    // The first call takes 300 ms of the 400 the person gives it, and the route may take 300.
    *host.delay.lock().unwrap() = Duration::from_millis(300);
    host.answer(200, TIMEOUT);
    let timing = Timing {
        person: Duration::from_millis(400),
        route: Duration::from_millis(300),
        call: Duration::from_secs(2),
        ..timing()
    };
    let manage = Manager::open_with(
        stand.data(),
        stand.settings.clone(),
        stand.link.clone(),
        timing,
    )
    .unwrap();
    stand.link.set(host.connection());
    let done = manage.remember_now(&lines_of(&["a"], 40), &|| true);
    assert!(
        done.error.as_deref().unwrap().contains("timeout"),
        "{done:?}"
    );
    assert_eq!(host.count(), 1);
}

#[test]
fn a_model_that_failed_in_all_its_tries_is_asked_again_for_the_person_and_not_at_once_for_the_queue()
 {
    let stand = Stand::new();
    // The person: the second call goes out.
    let host = FakeHost::start();
    host.answer(200, MODEL_FAILED);
    host.answer(200, STORED);
    let manage = stand.manager();
    stand.link.set(host.connection());
    let done = manage.remember_now(&lines_of(&["a"], 40), &|| true);
    assert_eq!(done.error, None);
    assert_eq!(host.count(), 2);

    // The queue: one call for each round of the prompt, three rounds, not three calls in each.
    let host = FakeHost::start();
    for _ in 0..9 {
        host.answer(200, MODEL_FAILED);
    }
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "fails", 5);
    wait_for("the failed count", || {
        manage.status()["live"]["failed"] == 1
    });
    assert_eq!(host.count(), 3);
}

#[test]
fn what_the_setups_outbox_sends_takes_its_turn_behind_the_person() {
    let stand = Stand::new();
    let host = BusyHost::start(Duration::from_millis(50));
    let manage = Manager::open_with(
        stand.data(),
        stand.settings.clone(),
        stand.link.clone(),
        held_timing(),
    )
    .unwrap();
    stand.link.set(host.connection());
    let background = {
        let manage = manage.clone();
        thread::spawn(move || {
            let lines = lines_of(&["x", "y", "z"], 400);
            manage.remember(&lines, &|| true)
        })
    };
    wait_for("the outbox's first call", || {
        !host.order.lock().unwrap().is_empty()
    });
    let asking = {
        let manage = manage.clone();
        thread::spawn(move || manage.remember_now(&lines_of(&["p"], 40), &|| true))
    };
    wait_for("the person to wait", || manage.person_waits());
    host.release();
    assert_eq!(asking.join().unwrap().error, None);
    let sent = background.join().unwrap();
    assert_eq!(sent.error, None);
    let order = host.order.lock().unwrap().clone();
    // The person goes right after the call in progress, and the outbox's other two follow.
    assert!(order[1].starts_with('p'), "{order:?}");
    assert_eq!(order.len(), 4);
    assert_eq!(host.most_at_once.load(Ordering::SeqCst), 1, "{order:?}");
}

const CAP_ONE_DOLLAR: &str = r#"{"chat":{"spend_cap_usd_per_hour":1.0}}"#;

fn cap_one_dollar(stand: &Stand) {
    stand
        .settings
        .apply(Update::parse(CAP_ONE_DOLLAR).unwrap())
        .unwrap();
}

/// Several pauses of the queue's thread: long enough for it to have sent what it would send.
const SEVERAL_IDLE_PAUSES: Duration = Duration::from_millis(300);

/// The calls on Claude Code cost `dollars` in the last hour, on a clock the test moves, and the
/// manager is told.
fn spent(manage: &Manager, dollars: f64) -> Arc<StepClock> {
    let clock = Arc::new(StepClock(Mutex::new(SystemTime::UNIX_EPOCH + WINDOW)));
    let spend = Spend::with_clock(clock.clone());
    spend.add(dollars);
    manage.set_spend(spend);
    clock
}

#[test]
fn a_live_prompt_is_not_sent_over_the_cap_and_goes_out_once_after_the_spend_falls_under_it() {
    let stand = Stand::new();
    let host = FakeHost::start();
    cap_one_dollar(&stand);
    let manage = stand.manager();
    let clock = spent(&manage, 2.0);
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "typed over the cap", 5);

    thread::sleep(SEVERAL_IDLE_PAUSES);
    assert_eq!(host.count(), 0, "a prompt was sent over the cap");
    let status = manage.status();
    assert_eq!(status["live"]["sent"], 0);
    assert_eq!(status["live"]["failed"], 0);
    assert_eq!(journal_marks(stand.data()), 0);

    clock.advance(WINDOW);
    wait_for("the call", || host.count() == 1);
    wait_for("the status", || manage.status()["live"]["sent"] == 1);
    thread::sleep(SEVERAL_IDLE_PAUSES);
    assert_eq!(host.messages(), ["typed over the cap"]);
    assert_eq!(manage.status()["live"]["failed"], 0);
}

#[test]
fn a_backfill_prompt_is_not_sent_over_the_cap_and_goes_out_after_the_spend_falls_under_it() {
    let stand = Stand::new();
    let host = FakeHost::start();
    cap_one_dollar(&stand);
    history(stand.data(), 3, 0);
    let manage = stand.manager();
    let clock = spent(&manage, 2.0);
    stand.link.set(host.connection());
    manage.spawn();
    let reply: Value = serde_json::from_str(&manage.backfill("{}")).unwrap();
    assert_eq!(reply["queued"], 3, "{reply}");

    thread::sleep(SEVERAL_IDLE_PAUSES);
    assert_eq!(host.count(), 0, "a prompt was sent over the cap");
    assert_eq!(backfill_state(&manage), "running");
    assert_eq!(manage.status()["backfill"]["failed"], 0);

    clock.advance(WINDOW);
    wait_for("the backfill", || backfill_state(&manage) == "done");
    assert_eq!(host.messages(), ["prompt 000", "prompt 001", "prompt 002"]);
}

#[test]
fn a_request_of_the_person_is_sent_over_the_cap_and_the_queue_stays_held() {
    let stand = Stand::new();
    let host = FakeHost::start();
    cap_one_dollar(&stand);
    let manage = stand.manager();
    let _clock = spent(&manage, 2.0);
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "typed over the cap", 5);

    let done = manage.remember_now(&lines_of(&["p"], 40), &|| true);
    assert_eq!(done.error, None);
    assert_eq!(done.stored, 1);
    thread::sleep(SEVERAL_IDLE_PAUSES);
    assert_eq!(host.messages(), [line_of("p", 40)]);
}

#[test]
fn with_no_cap_a_prompt_is_sent_however_high_the_spend() {
    let stand = Stand::new();
    let host = FakeHost::start();
    let manage = stand.manager();
    let _clock = spent(&manage, 500.0);
    stand.link.set(host.connection());
    manage.spawn();
    live_prompt(&stand, &manage, "typed with no cap", 5);

    wait_for("the call", || host.count() == 1);
    assert_eq!(host.messages(), ["typed with no cap"]);
}

/// A host whose planner uses `calls` calls of 1000 tokens in, 10 out and a cent for each prompt:
/// each call the host gets is added to `spend` the way the model does.
fn scripted_model(host: &FakeHost, spend: &Spend, calls: u64) {
    let spend = spend.clone();
    *host.on_call.lock().unwrap() = Some(Box::new(move |_| {
        for _ in 0..calls {
            spend.add_planner(Used {
                calls: 1,
                prompt: 1000,
                answer: 10,
                usd: 0.01,
                unpriced: 0,
            });
        }
    }));
}

#[test]
fn the_totals_of_a_backfill_are_the_sum_of_its_calls_and_status_estimates_before_and_counts_after()
{
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 5, 0);
    let manage = stand.manager();
    let spend = Spend::default();
    manage.set_spend(spend.clone());
    // What the planner used before the backfill is not the backfill's.
    spend.add_planner(Used {
        calls: 7,
        prompt: 70_000,
        answer: 700,
        usd: 1.0,
        unpriced: 0,
    });
    scripted_model(&host, &spend, 2);
    stand.link.set(host.connection());
    manage.spawn();

    // Before the run, `status` gives the estimate; the dry-run reply gives the same as an extra.
    let idle = manage.status()["backfill"].clone();
    assert_eq!(idle["state"], "idle");
    assert_eq!(idle["estimate"]["estimate"], true, "{idle}");
    assert_eq!(idle["estimate"]["basis"], "default");
    assert_eq!(idle["estimate"]["prompts"], 5);
    assert_eq!(idle["estimate"]["in"], 5 * 24_000);
    assert_eq!(idle["estimate"]["usd"], 0.3);
    let dry: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(dry["estimate"], idle["estimate"]);
    assert_eq!(dry["estimate"]["estimate"], true, "{dry}");
    assert_eq!(dry["estimate"]["basis"], "default");
    assert_eq!(dry["estimate"]["prompts"], 5);
    assert_eq!(dry["estimate"]["in"], 5 * 24_000);
    assert_eq!(dry["estimate"]["usd"], 0.3);
    assert_eq!(host.count(), 0);

    let _ = manage.backfill("{}");
    wait_for("the backfill", || backfill_state(&manage) == "done");
    let backfill = manage.status()["backfill"].clone();
    assert_eq!(backfill["sent"], 5);
    assert_eq!(backfill["used"]["calls"], 10, "{backfill}");
    assert_eq!(backfill["used"]["in"], 10_000);
    assert_eq!(backfill["used"]["out"], 100);
    assert_eq!(backfill["used"]["usd"], 0.1);
    assert!(
        backfill.get("estimate").is_none(),
        "no history prompt waits, so there is nothing to estimate"
    );
    // The next run is estimated from what this one used for each prompt.
    let next: Value =
        serde_json::from_str(&manage.backfill(r#"{"dry_run":true,"days":30}"#)).unwrap();
    assert_eq!(next["estimate"]["basis"], "measured");
    assert_eq!(next["estimate"]["in"], 0, "no prompt is left: {next}");
}

#[test]
fn status_estimates_the_prompts_that_are_left_while_a_backfill_runs() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 4, 0);
    *host.delay.lock().unwrap() = Duration::from_millis(300);
    let manage = stand.manager();
    let spend = Spend::default();
    manage.set_spend(spend.clone());
    scripted_model(&host, &spend, 1);
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    let backfill = manage.status()["backfill"].clone();
    assert_eq!(backfill["state"], "running");
    assert_eq!(backfill["estimate"]["estimate"], true, "{backfill}");
    assert_eq!(backfill["estimate"]["prompts"], backfill["left"]);
    wait_for("the backfill", || backfill_state(&manage) == "done");
    assert_eq!(manage.status()["backfill"]["used"]["calls"], 4);
}

#[test]
fn an_idle_status_estimates_the_backfill_before_it_starts() {
    let stand = Stand::new();
    history(stand.data(), 5, 0);
    let manage = stand.manager();
    let status = manage.status()["backfill"].clone();
    assert_eq!(status["state"], "idle");
    assert_eq!(status["left"], 0);
    assert_eq!(status["estimate"]["estimate"], true, "{status}");
    assert_eq!(status["estimate"]["basis"], "default");
    assert_eq!(status["estimate"]["prompts"], 5);
    assert_eq!(status["estimate"]["in"], 5 * 24_000);
}

#[test]
fn status_counts_the_waiting_prompts_once_for_the_polls_that_follow() {
    let stand = Stand::new();
    history(stand.data(), 5, 0);
    let manage = stand.manager();
    let first = manage.status()["backfill"]["estimate"]["prompts"].clone();
    assert_eq!(first, 5);
    // A prompt that comes in between two polls is not read again by the second one.
    store(
        stand.data(),
        &[
            turn(
                "claude-code",
                "later",
                &ago(2, 0),
                Role::User,
                "a later prompt",
            ),
            turn("claude-code", "later", &ago(2, 1), Role::Assistant, "ok"),
        ],
    );
    assert_eq!(manage.status()["backfill"]["estimate"]["prompts"], 5);
    // The files do hold it: only the count is kept for the polls.
    let dry: Value = serde_json::from_str(&manage.backfill(r#"{"dry_run":true}"#)).unwrap();
    assert_eq!(dry["would_send"], 6, "the files hold the new prompt");
}

#[test]
fn status_does_not_read_the_history_while_a_backfill_runs() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 4, 0);
    *host.delay.lock().unwrap() = Duration::from_millis(300);
    let manage = stand.manager();
    let spend = Spend::default();
    manage.set_spend(spend.clone());
    scripted_model(&host, &spend, 1);
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    // A prompt that arrives now would change a fresh count; the estimate is for what is left.
    store(
        stand.data(),
        &[
            turn(
                "claude-code",
                "later",
                &ago(2, 0),
                Role::User,
                "a later prompt",
            ),
            turn("claude-code", "later", &ago(2, 1), Role::Assistant, "ok"),
        ],
    );
    let running = manage.status()["backfill"].clone();
    assert_eq!(running["state"], "running");
    assert_eq!(running["estimate"]["prompts"], running["left"]);
    wait_for("the backfill", || backfill_state(&manage) == "done");
    // The backfill is over, so what waits is counted again, the later prompt included.
    assert_eq!(manage.status()["backfill"]["estimate"]["prompts"], 1);
}

#[test]
fn an_idle_status_has_no_estimate_when_no_history_prompt_waits() {
    let stand = Stand::new();
    let manage = stand.manager();
    let status = manage.status()["backfill"].clone();
    assert_eq!(status["state"], "idle");
    assert!(status.get("estimate").is_none(), "{status}");
}

#[test]
fn a_backfill_that_stops_after_failed_prompts_still_reports_what_it_spent() {
    let stand = Stand::new();
    let host = FakeHost::start();
    history(stand.data(), 10, 0);
    for _ in 0..9 {
        host.answer(503, "{}");
    }
    let manage = stand.manager();
    let spend = Spend::default();
    manage.set_spend(spend.clone());
    scripted_model(&host, &spend, 1);
    stand.link.set(host.connection());
    manage.spawn();
    let _ = manage.backfill("{}");
    wait_for("the stop", || backfill_state(&manage) == "stopped");
    let backfill = manage.status()["backfill"].clone();
    assert_eq!(backfill["failed"], 3);
    assert_eq!(backfill["used"]["calls"], 9, "{backfill}");
    assert_eq!(backfill["used"]["in"], 9_000);
}
