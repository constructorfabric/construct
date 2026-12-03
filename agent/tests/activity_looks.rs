//! The time of a chat from the looks at the screen, on hand-made sessions: no database, no clock,
//! no time zone.

#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use construct_agent::activity::rules::{
    Day, Grouping, Kind, Look, PARTS_PER_MINUTE, SessionMinutes, calculate, minute_number,
    with_looks,
};

/// The mean time between two looks, in seconds, that the tests look by.
const EVERY: i64 = 40;

fn at(time: &str) -> i64 {
    minute_number(time).unwrap()
}

/// `count` minutes in a row from `start`.
fn run(start: &str, count: i64) -> Vec<i64> {
    (at(start)..at(start) + count).collect()
}

fn chat(name: &str, unattended: bool, minutes: Vec<i64>) -> SessionMinutes {
    SessionMinutes {
        tool: "claude-code".into(),
        session: name.into(),
        project: format!("/work/{name}"),
        ticket: String::new(),
        ticket_url: String::new(),
        area: String::new(),
        collection: String::new(),
        tasks: Vec::new(),
        unattended,
        minutes,
    }
}

/// The looks of `minutes` minutes from `start`, one every [`EVERY`] seconds, all showing `chat`.
fn looks(start: &str, minutes: i64, chat: Option<&str>) -> Vec<Look> {
    let first = at(start) * 60;
    (0..minutes * 60 / EVERY)
        .map(|n| Look {
            second: first + n * EVERY,
            chat: chat.map(|name| ("claude-code".to_owned(), name.to_owned())),
        })
        .collect()
}

fn day() -> Vec<Day> {
    vec![Day {
        label: "2026-11-11".into(),
        start: at("2026-11-11T00:00"),
        end: at("2026-11-12T00:00"),
    }]
}

/// The minutes the report gives the project of a chat.
fn minutes_of(sessions: &[SessionMinutes], name: &str) -> f64 {
    let report = calculate(sessions, &day(), Kind::Both, Grouping::Project).unwrap();
    #[allow(clippy::cast_precision_loss)] // a few minutes
    report
        .groups
        .iter()
        .find(|group| group.key == name)
        .map_or(0.0, |group| group.parts as f64 / PARTS_PER_MINUTE as f64)
}

#[test]
fn two_chats_ten_minutes_each_in_front_get_about_ten_each() {
    // Both chats worked all twenty minutes, one after the other in front.
    let sessions = [
        chat("a", false, run("2026-11-11T10:00", 20)),
        chat("b", false, run("2026-11-11T10:00", 20)),
    ];
    let mut seen = looks("2026-11-11T10:00", 10, Some("a"));
    seen.extend(looks("2026-11-11T10:10", 10, Some("b")));
    let counted = with_looks(&sessions, &seen);
    assert!((minutes_of(&counted, "a") - 10.0).abs() <= 1.0);
    assert!((minutes_of(&counted, "b") - 10.0).abs() <= 1.0);
}

#[test]
fn an_answer_written_while_another_chat_is_in_front_goes_to_the_other_chat() {
    // The prompt of `a` is at 10:00, the person turns to `b` at 10:03 for 15 minutes, and the
    // answer of `a` is written at 10:10.
    let sessions = [
        chat("a", false, run("2026-11-11T10:00", 11)),
        chat("b", false, run("2026-11-11T10:03", 15)),
    ];
    let mut seen = looks("2026-11-11T10:00", 2, Some("a"));
    seen.extend(looks("2026-11-11T10:03", 15, Some("b")));
    let counted = with_looks(&sessions, &seen);
    assert!(
        minutes_of(&counted, "a") <= 3.0,
        "{}",
        minutes_of(&counted, "a")
    );
    assert!((minutes_of(&counted, "b") - 15.0).abs() <= 1.0);
}

#[test]
fn a_prompt_and_twelve_hours_of_the_agent_alone_count_only_around_the_prompt_and_the_answer() {
    // The agent worked in every minute of twelve hours. The person was in front of the chat for
    // two minutes at the start and two at the end, and away in between.
    let sessions = [chat("a", false, run("2026-11-11T08:00", 12 * 60 + 2))];
    let mut seen = looks("2026-11-11T08:00", 2, Some("a"));
    seen.extend(looks("2026-11-11T08:02", 12 * 60 - 2, None));
    seen.extend(looks("2026-11-11T20:00", 2, Some("a")));
    let counted = with_looks(&sessions, &seen);
    let minutes = minutes_of(&counted, "a");
    assert!(minutes <= 6.0, "{minutes}");
    assert!(minutes >= 2.0, "{minutes}");
}

#[test]
fn five_minutes_of_another_application_give_no_chat_time() {
    // The agent worked while the person had the browser in front.
    let sessions = [chat("a", false, run("2026-11-11T10:00", 6))];
    let seen = looks("2026-11-11T10:00", 6, None);
    let counted = with_looks(&sessions, &seen);
    assert!(counted.is_empty(), "{counted:?}");
    assert!(minutes_of(&counted, "a").abs() < f64::EPSILON);
}

#[test]
fn with_the_screen_off_the_time_is_what_the_logs_give() {
    let sessions = [
        chat("a", false, run("2026-11-11T10:00", 20)),
        chat("b", true, run("2026-11-11T11:00", 5)),
    ];
    assert_eq!(with_looks(&sessions, &[]), sessions);
    let off = calculate(&sessions, &day(), Kind::Both, Grouping::Project).unwrap();
    let same = calculate(
        &with_looks(&sessions, &[]),
        &day(),
        Kind::Both,
        Grouping::Project,
    )
    .unwrap();
    assert_eq!(off, same);
}

#[test]
fn time_where_nobody_looked_stays_what_the_logs_give() {
    // Looks at 10:00 only: the log minutes of the afternoon are not touched.
    let sessions = [chat("a", false, run("2026-11-11T14:00", 7))];
    let seen = looks("2026-11-11T10:00", 5, Some("a"));
    let counted = with_looks(&sessions, &seen);
    assert!((minutes_of(&counted, "a") - 12.0).abs() <= 1.0);
    let afternoon = counted[0]
        .minutes
        .iter()
        .filter(|m| **m >= at("2026-11-11T14:00"))
        .count();
    assert_eq!(afternoon, 7);
}

#[test]
fn an_unattended_session_keeps_the_minutes_of_its_log() {
    let sessions = [chat("script", true, run("2026-11-11T10:00", 8))];
    let seen = looks("2026-11-11T10:00", 8, None);
    assert_eq!(with_looks(&sessions, &seen), sessions);
}

#[test]
fn a_chat_in_front_between_two_looks_keeps_the_minutes_between() {
    // Two looks 100 seconds apart, both of the chat: the minute between them is the chat's.
    let first = at("2026-11-11T10:00") * 60 + 50;
    let seen = [
        Look {
            second: first,
            chat: Some(("claude-code".into(), "a".into())),
        },
        Look {
            second: first + 100,
            chat: Some(("claude-code".into(), "a".into())),
        },
    ];
    let sessions = [chat("a", false, vec![at("2026-11-11T09:00")])];
    let counted = with_looks(&sessions, &seen);
    let mut minutes = counted[0].minutes.clone();
    minutes.sort_unstable();
    assert_eq!(
        minutes,
        vec![
            at("2026-11-11T09:00"),
            at("2026-11-11T10:00"),
            at("2026-11-11T10:01"),
            at("2026-11-11T10:02"),
        ]
    );
}
