//! The tasks of a session, tidied so the Time tracker lists what the person did.
//!
//! A session labelled by windows ([`super::label`]) has tasks for each window, and the model
//! writes the same work the same way only most of the time: one name comes back under another
//! product, with a ticket in one window and none in the next, or under another activity. Listed
//! as they are, the bits of one piece of work are several rows, and a window of many tasks and few
//! minutes leaves rows of a fraction of a minute. [`tidy`] reads the labels that exist, with no
//! model and no new question, and makes of them what the page should list:
//!
//! * The tasks of one name (letters in any case) are one task. Its product, project, activity,
//!   epic and story are the ones the minutes of the name mostly carry: a blank label does not
//!   compete with a real one, so a name given a product in one window and none in the next is of
//!   that product. Its tickets are those of every window, each with the time of its own window,
//!   since one piece of work can be for several; a window that names none is of the tickets the
//!   minutes of the name mostly carry. An unnamed task is no name and is not joined with another.
//! * A task of under a minute in all (see [`SMALL`]) is not listed alone: it is folded into the
//!   task of the same work (the same activity and project) in its own window or the window before
//!   or after it, the one with the most minutes, or else into the task with the most minutes of
//!   its own window. A task with no other task near it stays as it is.
//!
//! Folding only gives a task the label of another, never takes a task out of a window, so every
//! minute still has its tasks: what a day holds does not change, only how it is split.
//!
//! The minutes of a task are those of the session alone, counted as the rules do
//! ([`super::rules::part_at`]: a minute is shared equally by the tasks of its part), whatever the
//! period a page asks for, so a task has the same rows on a day and on a week.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::rules::{self, PARTS_PER_MINUTE, SessionMinutes};
use super::tasks::Task;

/// A task of fewer minutes than this, in [`PARTS_PER_MINUTE`]ths, is not listed on its own.
pub const SMALL: u64 = PARTS_PER_MINUTE;

/// Tidies the tasks of `session`, as the module says. A session of fewer than two tasks is left
/// as it is.
pub fn tidy(session: &mut SessionMinutes) {
    if session.tasks.len() < 2 {
        return;
    }
    let blocks = rules::blocks(&session.minutes);
    join_names(&mut session.tasks, &blocks);
    fold_small(&mut session.tasks, &blocks);
}

/// What each task holds of the session's minutes, in [`PARTS_PER_MINUTE`]ths: the share of each
/// minute (the pauses the rules join into a block included) the tasks of its part have.
fn held(tasks: &[Task], blocks: &[(i64, i64)]) -> Vec<u64> {
    let mut held = vec![0; tasks.len()];
    for &(first, last) in blocks {
        for minute in first..=last {
            let at = rules::part_at(tasks, minute);
            let each = PARTS_PER_MINUTE / at.len().max(1) as u64;
            for i in at {
                held[i] += each;
            }
        }
    }
    held
}

/// The tasks of a name, by the name in small letters; an unnamed task is a name of its own.
fn by_name(tasks: &[Task]) -> BTreeMap<String, Vec<usize>> {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, task) in tasks.iter().enumerate() {
        let key = if task.name.is_empty() {
            format!("\0{i}")
        } else {
            task.name.to_lowercase()
        };
        groups.entry(key).or_default().push(i);
    }
    groups
}

/// The value of `field` the most minutes of `members` carry, the first when two carry as many; a
/// member without one does not count, so there is none only when no member has it.
fn dominant<'a, T: PartialEq + ?Sized>(
    members: &[usize],
    tasks: &'a [Task],
    held: &[u64],
    field: impl Fn(&'a Task) -> Option<&'a T>,
) -> Option<&'a T> {
    let mut sums: Vec<(&T, u64)> = Vec::new();
    for &i in members {
        let Some(value) = field(&tasks[i]) else {
            continue;
        };
        match sums.iter_mut().find(|(seen, _)| *seen == value) {
            Some((_, sum)) => *sum += held[i],
            None => sums.push((value, held[i])),
        }
    }
    let mut best: Option<(&T, u64)> = None;
    for (value, sum) in sums {
        if best.is_none_or(|(_, most)| sum > most) {
            best = Some((value, sum));
        }
    }
    best.map(|(value, _)| value)
}

/// `task` with the labels of `other`: its name, its product and everything the page lists it by.
/// The part of the session it is for stays its own.
fn take_labels(task: &mut Task, other: &Task) {
    task.name.clone_from(&other.name);
    task.product.clone_from(&other.product);
    task.project.clone_from(&other.project);
    task.activity.clone_from(&other.activity);
    task.tickets.clone_from(&other.tickets);
    task.epic.clone_from(&other.epic);
    task.story.clone_from(&other.story);
    task.unclear = other.unclear;
}

/// `tasks` without a task that is the same as one before it.
fn without_repeats(tasks: &mut Vec<Task>) {
    let mut kept: Vec<Task> = Vec::with_capacity(tasks.len());
    for task in tasks.drain(..) {
        if !kept.contains(&task) {
            kept.push(task);
        }
    }
    *tasks = kept;
}

/// Makes the tasks of one name one task, as the module says.
fn join_names(tasks: &mut Vec<Task>, blocks: &[(i64, i64)]) {
    let held = held(tasks, blocks);
    let mut joined = tasks.clone();
    for members in by_name(tasks).values().filter(|m| m.len() > 1) {
        let text = |field: fn(&Task) -> &str| {
            dominant(members, tasks, &held, |t| {
                Some(field(t)).filter(|value| !value.is_empty())
            })
            .unwrap_or_default()
        };
        let name = text(|t| &t.name);
        let activity = text(|t| &t.activity);
        let tickets = dominant(members, tasks, &held, |t| {
            Some(t.tickets.as_slice()).filter(|list| !list.is_empty())
        })
        .unwrap_or_default();
        let carried = Task {
            name: name.to_owned(),
            product: text(|t| &t.product).to_owned(),
            project: text(|t| &t.project).to_owned(),
            activity: activity.to_owned(),
            tickets: tickets.to_vec(),
            epic: text(|t| &t.epic).to_owned(),
            story: text(|t| &t.story).to_owned(),
            // Unsure only when every label that gave the activity was unsure.
            unclear: members
                .iter()
                .map(|&i| &tasks[i])
                .filter(|t| t.activity == activity)
                .all(|t| t.unclear),
            ..Task::default()
        };
        for &i in members {
            take_labels(&mut joined[i], &carried);
            if !tasks[i].tickets.is_empty() {
                joined[i].tickets.clone_from(&tasks[i].tickets);
            }
        }
    }
    without_repeats(&mut joined);
    *tasks = joined;
}

/// Folds each task of under a minute into a task near it, as the module says.
fn fold_small(tasks: &mut Vec<Task>, blocks: &[(i64, i64)]) {
    let held = held(tasks, blocks);
    // The windows of the session in time order, each a place a task can be in; the tasks of the
    // whole of it are one window.
    let windows: Vec<(i64, i64)> = tasks
        .iter()
        .map(|t| (t.from, t.to))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let window_of = |t: &Task| windows.binary_search(&(t.from, t.to)).unwrap_or_default();
    let groups = by_name(tasks);
    let total = |members: &[usize]| members.iter().map(|&i| held[i]).sum::<u64>();
    // The member with the most minutes stands for its name; the first when two hold as many.
    let lead = |members: &[usize]| {
        members
            .iter()
            .copied()
            .max_by_key(|&i| (held[i], Reverse(i)))
            .unwrap_or_default()
    };
    let (small, large): (Vec<&Vec<usize>>, Vec<&Vec<usize>>) =
        groups.values().partition(|members| total(members) < SMALL);
    if small.is_empty() || large.is_empty() {
        return;
    }
    let mut folded = tasks.clone();
    for members in small {
        let own: BTreeSet<usize> = members.iter().map(|&i| window_of(&tasks[i])).collect();
        let near: BTreeSet<usize> = own
            .iter()
            .flat_map(|&w| [w.saturating_sub(1), w, w.saturating_add(1)])
            .collect();
        let here = &tasks[lead(members)];
        // The task of the most minutes (the first of them) among the large names that have a task
        // in the windows asked for, and of the same work when `alike`.
        let pick = |windows: &BTreeSet<usize>, alike: bool| {
            large
                .iter()
                .filter(|other| {
                    other
                        .iter()
                        .any(|&i| windows.contains(&window_of(&tasks[i])))
                })
                .map(|other| lead(other))
                .filter(|&i| {
                    !alike
                        || (tasks[i].activity == here.activity && tasks[i].project == here.project)
                })
                .max_by_key(|&i| (held[i], Reverse(i)))
        };
        if let Some(target) = pick(&near, true).or_else(|| pick(&own, false)) {
            for &i in members {
                take_labels(&mut folded[i], &tasks[target]);
            }
        }
    }
    without_repeats(&mut folded);
    *tasks = folded;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::rules::{Day, Grouping, Kind, calculate};
    use crate::activity::tasks::TaskTicket;

    fn task(name: &str, from: i64, to: i64) -> Task {
        Task {
            name: name.to_owned(),
            activity: "Development".to_owned(),
            from,
            to,
            ..Task::default()
        }
    }

    fn tickets(id: &str) -> Vec<TaskTicket> {
        let id = Some(id.to_owned()).filter(|id| !id.is_empty());
        id.map(|id| TaskTicket {
            id,
            url: String::new(),
        })
        .into_iter()
        .collect()
    }

    fn with(mut task: Task, product: &str, ticket: &str) -> Task {
        task.product = product.to_owned();
        task.tickets = tickets(ticket);
        task
    }

    /// A session of one block of `minutes` starting at `first`.
    fn session(tasks: Vec<Task>, first: i64, minutes: i64) -> SessionMinutes {
        SessionMinutes {
            tool: "claude".to_owned(),
            session: "s".to_owned(),
            project: "/w/shop".to_owned(),
            ticket: String::new(),
            ticket_url: String::new(),
            area: String::new(),
            collection: String::new(),
            tasks,
            unattended: false,
            minutes: (first..first + minutes).collect(),
        }
    }

    fn lines(session: &SessionMinutes) -> Vec<(String, f64)> {
        let day = Day {
            label: "d".to_owned(),
            start: 0,
            end: 100_000,
        };
        let report = calculate(
            std::slice::from_ref(session),
            &[day],
            Kind::Person,
            Grouping::Task,
        )
        .unwrap();
        #[allow(clippy::cast_precision_loss)] // a few minutes
        report
            .groups
            .into_iter()
            .map(|g| (g.key, g.parts as f64 / PARTS_PER_MINUTE as f64))
            .collect()
    }

    #[test]
    fn one_name_is_one_task_of_the_product_its_minutes_mostly_carry_with_each_ticket_it_is_for() {
        // The name has a product and a ticket in the longest part of its time, another in one
        // window, and none in the rest.
        let mut s = session(
            vec![
                task("Run the stories", 0, 20),
                with(task("run the stories", 20, 40), "Atlas", "AT-7"),
                with(task("Run the stories", 40, 60), "Atlas", ""),
                with(task("Run the stories", 60, 80), "Beta", "BE-1"),
                with(task("Run the stories", 80, 140), "Atlas", "AT-7"),
            ],
            0,
            140,
        );
        let before = lines(&s);
        assert_eq!(before.len(), 5);
        tidy(&mut s);
        assert!(
            s.tasks
                .iter()
                .all(|t| t.name == "Run the stories" && t.product == "Atlas")
        );
        let after = lines(&s);
        assert_eq!(
            after,
            [
                ("Run the stories · Atlas · AT-7".to_owned(), 120.0),
                ("Run the stories · Atlas · BE-1".to_owned(), 20.0),
            ]
        );
    }

    #[test]
    fn a_blank_label_does_not_win_over_a_real_one() {
        // The blank has the most minutes and the product still comes from the one that is not.
        let mut s = session(
            vec![
                task("Review", 0, 100),
                with(task("Review", 100, 110), "Atlas", "AT-2"),
            ],
            0,
            110,
        );
        tidy(&mut s);
        assert!(
            s.tasks
                .iter()
                .all(|t| t.product == "Atlas" && t.tickets == tickets("AT-2"))
        );
        // With nothing but blanks, it stays blank.
        let mut blank = session(vec![task("Review", 0, 50), task("Review", 50, 60)], 0, 60);
        tidy(&mut blank);
        assert!(
            blank
                .tasks
                .iter()
                .all(|t| t.product.is_empty() && t.tickets.is_empty())
        );
    }

    #[test]
    fn the_bits_of_a_name_under_other_activities_are_one_task_of_the_main_one() {
        let main = |from, to| Task {
            project: "Shop".to_owned(),
            ..task("Restart the agents", from, to)
        };
        let other = |from, to| Task {
            activity: "PM review".to_owned(),
            project: "Elsewhere".to_owned(),
            unclear: true,
            ..task("Restart the agents", from, to)
        };
        let mut s = session(
            vec![main(0, 30), other(30, 40), task("Other work", 40, 60)],
            0,
            60,
        );
        tidy(&mut s);
        let restart: Vec<&Task> = s
            .tasks
            .iter()
            .filter(|t| t.name == "Restart the agents")
            .collect();
        assert_eq!(restart.len(), 2);
        assert!(
            restart
                .iter()
                .all(|t| t.activity == "Development" && t.project == "Shop" && !t.unclear)
        );
        // The part of the session each is for stays its own.
        assert_eq!((restart[1].from, restart[1].to), (30, 40));
    }

    #[test]
    fn unnamed_tasks_are_not_joined_with_each_other() {
        let mut s = session(
            vec![task("", 0, 10), task("", 10, 20), task("Named", 20, 30)],
            0,
            30,
        );
        let before = s.tasks.clone();
        tidy(&mut s);
        assert_eq!(s.tasks, before);
    }

    #[test]
    fn a_task_of_under_a_minute_is_folded_into_the_same_work_of_the_window_next_to_it() {
        // Two minutes shared by three tasks (two thirds of a minute each), then a long stretch.
        let follow_up = |name: &str, from, to| Task {
            activity: "Delivery follow-up".to_owned(),
            ..task(name, from, to)
        };
        let mut s = session(
            vec![
                task("Write the export", 0, 2),
                follow_up("Glance at the build", 0, 2),
                follow_up("Skim the logs", 0, 2),
                task("Write the export", 2, 60),
                follow_up("Check the release", 2, 60),
            ],
            0,
            60,
        );
        let before = lines(&s);
        assert!(
            before
                .iter()
                .any(|(k, m)| k.starts_with("Glance") && *m < 1.0)
        );
        tidy(&mut s);
        let after = lines(&s);
        // Both bits became the release check, the same work of the window after them.
        assert!(
            after
                .iter()
                .all(|(k, _)| k.starts_with("Write") || k.starts_with("Check"))
        );
        let sum = |lines: &[(String, f64)]| lines.iter().map(|(_, m)| m).sum::<f64>();
        assert!((sum(&before) - sum(&after)).abs() < 1e-9);
        assert_eq!(s.tasks.len(), 4);
        assert_eq!(s.tasks[1].name, "Check the release");
        assert_eq!((s.tasks[1].from, s.tasks[1].to), (0, 2));
    }

    #[test]
    fn a_task_of_under_a_minute_with_no_same_work_goes_to_the_largest_task_of_its_window() {
        let work = |name: &str, activity: &str, from, to| Task {
            activity: activity.to_owned(),
            ..task(name, from, to)
        };
        let mut s = session(
            vec![
                work("Main", "Delivery follow-up", 0, 2),
                work("Glance", "Sprint routine", 0, 2),
                work("Side", "Workflow automation", 0, 2),
                work("Main", "Delivery follow-up", 2, 100),
            ],
            0,
            100,
        );
        let before = lines(&s);
        tidy(&mut s);
        assert!(s.tasks.iter().all(|t| t.name == "Main"));
        let after = lines(&s);
        assert_eq!(after.len(), 1);
        let sum = |lines: &[(String, f64)]| lines.iter().map(|(_, m)| m).sum::<f64>();
        assert!((sum(&before) - sum(&after)).abs() < 1e-9);
    }

    #[test]
    fn a_task_of_under_a_minute_with_no_other_task_near_it_stays() {
        // Everything is small: there is nothing to fold into.
        let mut s = session(
            vec![task("A", 0, 2), task("B", 0, 2), task("C", 0, 2)],
            0,
            2,
        );
        let before = s.tasks.clone();
        tidy(&mut s);
        assert_eq!(s.tasks, before);
        // A large task two windows away is not near: the first window's bits stay, the second's
        // go to it.
        let mut far = session(
            vec![
                task("A1", 0, 2),
                task("B1", 0, 2),
                task("C1", 0, 2),
                task("A2", 2, 4),
                task("B2", 2, 4),
                task("C2", 2, 4),
                task("Long", 4, 100),
            ],
            0,
            100,
        );
        let before = far.tasks.clone();
        tidy(&mut far);
        assert_eq!(far.tasks[..3], before[..3]);
        assert!(far.tasks[3..].iter().all(|t| t.name == "Long"));
    }

    #[test]
    fn folding_keeps_the_minutes_of_the_day() {
        // Many bits in a window of three minutes, a long task in the next.
        let mut tasks = vec![task("Long work", 0, 3)];
        tasks.extend((0..5).map(|i| task(&format!("Bit {i}"), 0, 3)));
        tasks.push(task("Long work", 3, 90));
        let mut s = session(tasks, 0, 90);
        let before = lines(&s);
        assert_eq!(before.len(), 6);
        tidy(&mut s);
        let after = lines(&s);
        assert_eq!(
            after,
            [("Long work · No product · No ticket".to_owned(), 90.0)]
        );
        let sum = |lines: &[(String, f64)]| lines.iter().map(|(_, m)| m).sum::<f64>();
        assert!((sum(&before) - 90.0).abs() < 1e-9 && (sum(&after) - 90.0).abs() < 1e-9);
    }

    #[test]
    fn a_session_of_one_task_or_of_whole_tasks_of_a_name_is_left_alone() {
        let mut one = session(vec![task("Alone", 0, 0)], 0, 10);
        let before = one.tasks.clone();
        tidy(&mut one);
        assert_eq!(one.tasks, before);
        let mut whole = session(vec![task("A", 0, 0), task("B", 0, 0)], 0, 10);
        let before = whole.tasks.clone();
        tidy(&mut whole);
        assert_eq!(whole.tasks, before);
    }

    #[test]
    fn minutes_no_part_holds_go_to_the_part_nearest_to_them() {
        let tasks = [
            task("Before", 10, 20),
            task("After", 30, 40),
            task("Whole", 0, 0),
        ];
        let named = |minute: i64, tasks: &[Task]| -> Vec<String> {
            rules::part_at(tasks, minute)
                .into_iter()
                .map(|i| tasks[i].name.clone())
                .collect()
        };
        // A task of the whole session takes every minute, with the part's tasks in their part.
        assert_eq!(named(5, &tasks), ["Whole"]);
        assert_eq!(named(15, &tasks), ["Before", "Whole"]);
        let parts = &tasks[..2];
        assert_eq!(named(15, parts), ["Before"]);
        // Nearest: 2 minutes after the first part ends and 8 before the second begins.
        assert_eq!(named(21, parts), ["Before"]);
        assert_eq!(named(28, parts), ["After"]);
        assert_eq!(named(0, parts), ["Before"]);
        assert_eq!(named(90, parts), ["After"]);
        // As near to both: the earlier part (minutes 20 to 30 lie between 10..20 and 31..40).
        let apart = [task("Before", 10, 20), task("After", 31, 40)];
        assert_eq!(named(25, &apart), ["Before"]);
        assert_eq!(named(24, &apart), ["Before"]);
        assert_eq!(named(26, &apart), ["After"]);
    }

    #[test]
    fn minutes_outside_every_part_do_not_give_every_task_a_sliver() {
        // Ten parts of ten minutes, and ten minutes of activity far after the last one.
        let mut tasks: Vec<Task> = (0..10)
            .map(|i| task(&format!("Part {i}"), i * 100, i * 100 + 10))
            .collect();
        tasks.push(task("Last", 5000, 5010));
        let mut minutes: Vec<i64> = (0..10).flat_map(|i| i * 100..i * 100 + 10).collect();
        minutes.extend(5000..5010);
        minutes.extend(9000..9010);
        let s = SessionMinutes {
            minutes,
            ..session(tasks, 0, 0)
        };
        let rows = lines(&s);
        // The ten after the last part are its own, not a tenth of a minute for each of the tasks.
        let last = rows.iter().find(|(k, _)| k.starts_with("Last")).unwrap();
        assert!((last.1 - 20.0).abs() < 1e-9);
        assert!(
            rows.iter()
                .filter(|(k, _)| k.starts_with("Part"))
                .all(|(_, m)| (*m - 10.0).abs() < 1e-9)
        );
    }
}
