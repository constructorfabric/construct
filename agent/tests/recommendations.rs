//! Recurring work and the saving it would give, from sessions given in the test: no database.

#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

mod common;

use common::sessions::{at, run, session};
use construct_agent::activity::rules::{Day, SessionMinutes};
use construct_agent::activity::tasks::Task;
use construct_agent::recommendations::{Category, candidates, recommend};

/// 28 UTC days from 2026-11-01 (four whole weeks).
fn days() -> Vec<Day> {
    (1..=28)
        .map(|d| {
            let start = at(&format!("2026-11-{d:02}T00:00"));
            Day {
                label: format!("2026-11-{d:02}"),
                start,
                end: start + 24 * 60,
            }
        })
        .collect()
}

fn on(activity: &str, name: &str, day: u32, from: &str, minutes: i64) -> SessionMinutes {
    let mut s = session(
        "claude",
        name,
        "/w/shop",
        "",
        &run(at(&format!("2026-11-{day:02}T{from}")), minutes),
    );
    s.tasks = vec![Task {
        name: name.to_owned(),
        activity: activity.to_owned(),
        ..Task::default()
    }];
    s
}

fn fixture() -> Vec<SessionMinutes> {
    let mut all = Vec::new();
    // Status reporting: 4 Mondays, 60 minutes each: 240 minutes, 4 occurrences in 4 weeks.
    for day in [2, 9, 16, 23] {
        all.push(on(
            "Status reporting",
            &format!("report-{day}"),
            day,
            "09:00",
            60,
        ));
    }
    // Meetings: 8 days of 30 minutes.
    for day in [3, 4, 10, 11, 17, 18, 24, 25] {
        all.push(on("Meetings", &format!("sync-{day}"), day, "14:00", 30));
    }
    // Twice only: does not recur.
    for day in [5, 12] {
        all.push(on(
            "Requirements writing",
            &format!("spec-{day}"),
            day,
            "10:00",
            90,
        ));
    }
    // Recurs, but no change is assumed for it.
    for day in [6, 7, 13, 14] {
        all.push(on("Development", &format!("dev-{day}"), day, "10:00", 120));
    }
    // A script's time is not work time: four days of it make no candidate.
    for day in [8, 15, 22, 26] {
        let mut s = on(
            "Release communication",
            &format!("bot-{day}"),
            day,
            "16:00",
            60,
        );
        s.unattended = true;
        all.push(s);
    }
    // Parallel time counts once: two sessions of one hour, at the same time, in 3 days.
    for day in [19, 20, 21] {
        all.push(on(
            "Delivery follow-up",
            &format!("a-{day}"),
            day,
            "11:00",
            60,
        ));
        all.push(on(
            "Delivery follow-up",
            &format!("b-{day}"),
            day,
            "11:00",
            60,
        ));
    }
    // Days under 5 minutes are no occurrence and are left out of every number.
    for day in [12, 27, 28] {
        all.push(on(
            "Status reporting",
            &format!("quick-{day}"),
            day,
            "08:00",
            4,
        ));
    }
    // The same saving as Status reporting: the tie goes by name.
    for day in [1, 8, 15, 22] {
        all.push(on(
            "Sprint routine",
            &format!("sprint-{day}"),
            day,
            "13:00",
            60,
        ));
    }
    // Exactly 5 minutes is an occurrence; the script's hour on other days does not count.
    for day in 1..=7 {
        all.push(on(
            "Release communication",
            &format!("note-{day}"),
            day,
            "18:00",
            5,
        ));
    }
    // Recurs, but the saving is under the least worth showing.
    for day in [9, 16, 23] {
        all.push(on(
            "Roadmap planning",
            &format!("map-{day}"),
            day,
            "12:00",
            5,
        ));
    }
    all
}

#[test]
fn recurring_activities_get_a_saving_range_and_the_assumptions_in_words() {
    let found = candidates(&fixture(), &days()).unwrap();
    let names: Vec<_> = found.iter().map(|c| c.activity.as_str()).collect();
    // Largest saving first; none for what happens twice, has no assumption or ran unattended.
    assert_eq!(
        names,
        [
            "Sprint routine",
            "Status reporting",
            "Delivery follow-up",
            "Meetings",
            "Release communication",
        ]
    );

    // 60 min x 1 a week = 60 min/week; Automate saves 50-75%.
    let status = &found[1];
    assert_eq!(status.category, Category::Automate);
    assert_eq!((status.occurrences, status.session_days), (4, 4));
    assert!((status.minutes_per_occurrence - 60.0).abs() < 1e-9);
    assert!((status.occurrences_per_week - 1.0).abs() < 1e-9);
    assert_eq!((status.low, status.high), (30, 45));
    assert_eq!(
        status.assumption,
        "Tracked: Status reporting on 4 of the last 28 days, 60 min each on average (240 min in \
         all). Assuming 50–75% of that time is saved, because an automated draft replaces \
         the manual work and the rest is review: save 30–45 min/week, excluding setup."
    );

    // The parallel hour counts once: 60 min per occurrence, 3 days in 4 weeks.
    let follow = &found[2];
    assert_eq!(follow.session_days, 6);
    assert!((follow.minutes_per_occurrence - 60.0).abs() < 1e-9);
    assert_eq!((follow.low, follow.high), (23, 34));

    // 30 min on 8 days: 60 min/week; Consolidate saves 15-30%.
    let meetings = &found[3];
    assert_eq!(meetings.category, Category::Consolidate);
    assert_eq!((meetings.low, meetings.high), (9, 18));
    assert!(
        meetings
            .assumption
            .contains("Assuming 15–30% of that time is saved")
    );

    // Equal savings sort by name.
    let sprint = &found[0];
    assert_eq!((sprint.low, sprint.high), (30, 45));

    // A day of exactly 5 minutes counts; unattended time does not.
    let notes = &found[4];
    assert_eq!(notes.occurrences, 7);
    assert!((notes.minutes_per_occurrence - 5.0).abs() < 1e-9);
    assert_eq!((notes.low, notes.high), (4, 7));
}

#[test]
fn at_most_three_are_recommended_and_nothing_recurs_in_an_empty_period() {
    let mut all = fixture();
    for day in [1, 8, 15, 22] {
        all.push(on(
            "Learning and development",
            &format!("learn-{day}"),
            day,
            "17:00",
            60,
        ));
    }
    let found = candidates(&all, &days()).unwrap();
    assert_eq!(found.len(), 6);
    let learning = found
        .iter()
        .find(|c| c.activity == "Learning and development")
        .unwrap();
    assert_eq!(learning.category, Category::Focus);
    assert!(
        learning
            .assumption
            .contains("Assuming 10–20% of that time is saved")
    );
    assert_eq!(recommend(&all, &days()).unwrap().len(), 3);
    assert!(candidates(&[], &days()).unwrap().is_empty());
}

#[test]
fn days_that_overlap_are_refused() {
    let mut two = days();
    two[1].start = two[0].start;
    assert!(candidates(&fixture(), &two).is_err());
}
