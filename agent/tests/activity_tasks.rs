//! The tasks of the Time tracker on hand-made sessions: labels from the findings and exact time
//! by activity, product, task, project and ticket. The page and the chat both answer through
//! `count`, which these tests call.

#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

mod common;

use common::sessions::{at, run, session};
use construct_agent::activity::findings::Findings;
use construct_agent::activity::rules::{Day, Grouping, Kind, SessionMinutes};
use construct_agent::dashboard_numbers::{Data, Spec, count};

fn week() -> Vec<Day> {
    ["09", "10", "11", "12", "13"]
        .iter()
        .map(|d| Day {
            label: format!("2026-11-{d}"),
            start: at(&format!("2026-11-{d}T00:00")),
            end: at(&format!("2026-11-{d}T23:59")) + 1,
        })
        .collect()
}

fn labelled(sessions: Vec<SessionMinutes>, findings: &str) -> Vec<SessionMinutes> {
    let tasks = Findings::try_parse(findings).unwrap().tasks().clone();
    sessions
        .into_iter()
        .map(|mut s| {
            s.tasks = tasks
                .get(&(s.tool.clone(), s.session.clone()))
                .cloned()
                .unwrap_or_default();
            s
        })
        .collect()
}

fn by(data: &Data, group: Grouping, kind: Kind) -> (f64, Vec<(String, f64)>) {
    let spec = Spec {
        grouping: Some(group),
        kind: Some(kind),
        ..Spec::default()
    };
    let answer = count(data, &week(), &spec).unwrap();
    (
        answer.total_minutes,
        answer
            .groups
            .into_iter()
            .map(|g| (g.key, g.minutes))
            .collect(),
    )
}

const LABELS: &str = r#"{"tasks":[
  {"tool":"claude","session":"dev","name":"Size the market for Atlas","product":"Atlas","activity":"Market analysis"},
  {"tool":"claude","session":"pm","name":"Size the market for Atlas","product":"Atlas","activity":"market analysis"},
  {"tool":"claude","session":"code","name":"Fix the export","product":"Atlas","activity":"Development"}
]}"#;

fn data() -> Data {
    let mut bot = session(
        "claude",
        "bot",
        "/w/atlas",
        "AT-2",
        &run(at("2026-11-12T09:00"), 60),
    );
    // Unattended: no part of the person's time.
    bot.unattended = true;
    labelled(
        vec![
            session(
                "claude",
                "dev",
                "/w/atlas",
                "AT-1",
                &run(at("2026-11-10T09:00"), 30),
            ),
            session(
                "claude",
                "pm",
                "/w/plans",
                "",
                &run(at("2026-11-11T09:00"), 30),
            ),
            // Overlaps the last ten minutes of `dev` in the same project: counted once.
            session(
                "claude",
                "code",
                "/w/atlas",
                "AT-1",
                &run(at("2026-11-10T09:20"), 20),
            ),
            bot,
            // Two blocks more than the pause apart: the gap is not counted.
            session(
                "claude",
                "gap",
                "/w/atlas",
                "AT-3",
                &[
                    run(at("2026-11-13T09:00"), 3),
                    run(at("2026-11-13T09:30"), 3),
                ]
                .concat(),
            ),
        ],
        LABELS,
    )
    .into()
}

#[test]
fn market_research_has_its_activity_and_product_for_a_developer_and_a_pm() {
    let (_, activities) = by(&data(), Grouping::Activity, Kind::Person);
    let research = activities
        .iter()
        .find(|(k, _)| k == "Market analysis")
        .unwrap();
    assert!((research.1 - 55.0).abs() < 1e-9, "{activities:?}");
    let (_, products) = by(&data(), Grouping::Product, Kind::Person);
    assert!(
        products
            .iter()
            .any(|(k, m)| k == "Atlas" && (*m - 70.0).abs() < 1e-9)
    );
}

#[test]
fn the_tasks_add_up_to_the_total_by_every_grouping() {
    for group in [
        Grouping::Project,
        Grouping::Activity,
        Grouping::Product,
        Grouping::Task,
        Grouping::Ticket,
    ] {
        let (total, groups) = by(&data(), group, Kind::Person);
        let sum: f64 = groups.iter().map(|(_, m)| m).sum();
        assert!((sum - total).abs() < 1e-6, "{group:?}: {groups:?}");
        // 40 for the two overlapping sessions (counted once), 30 for the PM's session and 6
        // for the one with a gap, which is not counted.
        assert!((total - 76.0).abs() < 1e-6, "{total}");
    }
}

#[test]
fn unattended_time_and_unlabelled_time_stay_apart() {
    let (own, groups) = by(&data(), Grouping::Activity, Kind::Person);
    assert!(groups.iter().any(|(k, _)| k == "Not classified"));
    let (all, _) = by(&data(), Grouping::Activity, Kind::Both);
    assert!((all - own - 60.0).abs() < 1e-6);
}

#[test]
fn a_task_is_its_name_product_and_ticket() {
    // The same name in two tickets is two tasks; each session here is one task.
    let (total, tasks) = by(&data(), Grouping::Task, Kind::Person);
    let keys: Vec<&str> = tasks.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        keys.contains(&"Size the market for Atlas · Atlas · AT-1"),
        "{keys:?}"
    );
    assert!(
        keys.contains(&"Size the market for Atlas · Atlas · No ticket"),
        "{keys:?}"
    );
    let sum: f64 = tasks.iter().map(|(_, m)| m).sum();
    assert!((sum - total).abs() < 1e-6);
}
