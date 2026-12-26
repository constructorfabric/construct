//! Work that recurs and the time it would save, from the sessions of the last days.
//!
//! [`candidates`] counts each activity of the person's own sessions day by day through
//! [`crate::dashboard_numbers::numbers`], so it counts what the Time tracker counts: unattended
//! sessions are left out and parallel time counts once. It does not depend on the view of the page:
//! the caller sends the days (the last 30), whole days of the period: the weekly rate divides by
//! the number of days sent, so a period the person tracked only in part understates it. [`candidates`]
//! counts all the sessions, including those of projects the page hides; [`candidates_for`] leaves
//! those projects out, as the page does.
//!
//! An activity recurs when it has time on at least [`MIN_DAYS`] days. A day is an occurrence when
//! the activity has at least [`MIN_OCCURRENCE_MINUTES`] on it; shorter days are left out of every
//! number. What is tracked is real: the minutes of an occurrence (the average over its occurrences)
//! and the occurrences in a week. What is guessed is
//! the share of that time a change saves, and it is one fixed assumption for each [`Category`],
//! written in the text of the candidate so the person can judge it. The saving is a range in
//! minutes per week, from the low share to the high one; setup is not counted.

use std::collections::BTreeMap;

use crate::activity::rules::SessionMinutes;
use crate::activity::rules::{Day, DaysError, Grouping, Kind, check_days};
use crate::dashboard_numbers::{Spec, numbers};

/// The fewest days an activity has time on to recur.
pub const MIN_DAYS: usize = 3;
/// The least time on a day, in minutes, that makes the day an occurrence of an activity.
pub const MIN_OCCURRENCE_MINUTES: f64 = 5.0;
/// The lowest high end, in minutes a week, a candidate may have.
pub const MIN_SAVING: u32 = 5;
/// The most recommendations [`recommend`] gives.
pub const MAX_RECOMMENDATIONS: usize = 3;

/// What a change to the work does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum Category {
    /// A model or a script writes the draft; the person reviews it.
    Automate,
    /// Several small occurrences become fewer, longer ones.
    Consolidate,
    /// The work gets a fixed slot with nothing else in it.
    Focus,
}

impl Category {
    /// The name a card shows.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Automate => "Automate",
            Self::Consolidate => "Consolidate",
            Self::Focus => "Focus",
        }
    }

    /// The fixed assumption: the share of the tracked time that is saved, as whole percents from
    /// the low end to the high one.
    #[must_use]
    pub fn share_percent(self) -> (u32, u32) {
        match self {
            Self::Automate => (50, 75),
            Self::Consolidate => (15, 30),
            Self::Focus => (10, 20),
        }
    }

    /// What the share is of, in words, for the text of a candidate.
    fn reason(self) -> &'static str {
        match self {
            Self::Automate => "an automated draft replaces the manual work and the rest is review",
            Self::Consolidate => "fewer, longer occurrences cut the time to pick the work up again",
            Self::Focus => "one fixed slot without interruptions cuts the time lost to switching",
        }
    }
}

/// The category of an activity of the common list, or none when no change is assumed for it.
#[must_use]
pub fn category_of(activity: &str) -> Option<Category> {
    match activity {
        "Status reporting" | "Sprint routine" | "Delivery follow-up" | "Release communication" => {
            Some(Category::Automate)
        }
        "Meetings"
        | "Stakeholder alignment and decisions"
        | "Customer and partner communication" => Some(Category::Consolidate),
        "Requirements writing" | "Roadmap planning" | "PM review" | "Learning and development" => {
            Some(Category::Focus)
        }
        _ => None,
    }
}

/// Work that recurs, with what it would save.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub category: Category,
    pub activity: String,
    /// The days with at least [`MIN_OCCURRENCE_MINUTES`] of the activity.
    pub occurrences: usize,
    /// The sessions with time in the activity, summed over the occurrences: a session that runs
    /// past midnight counts once for each day.
    pub session_days: usize,
    pub total_minutes: f64,
    pub minutes_per_occurrence: f64,
    pub occurrences_per_week: f64,
    /// The saving in whole minutes a week, low and high.
    pub low: u32,
    pub high: u32,
    /// The assumptions in words, with the tracked numbers they apply to.
    pub assumption: String,
}

#[derive(Default)]
struct Tally {
    occurrences: usize,
    session_days: usize,
    minutes: f64,
}

/// Whole minutes, rounded to the nearest.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a small, positive count
fn whole(minutes: f64) -> u32 {
    minutes.round().max(0.0) as u32
}

#[allow(clippy::cast_precision_loss)] // a count of days
fn candidate(activity: &str, category: Category, tally: &Tally, days: usize) -> Option<Candidate> {
    if tally.occurrences < MIN_DAYS {
        return None;
    }
    let per_occurrence = tally.minutes / tally.occurrences as f64;
    let weeks = days as f64 / 7.0;
    let per_week = tally.occurrences as f64 / weeks;
    let (low_share, high_share) = category.share_percent();
    let weekly = per_occurrence * per_week;
    let low = whole(weekly * f64::from(low_share) / 100.0);
    let high = whole(weekly * f64::from(high_share) / 100.0);
    if high < MIN_SAVING {
        return None;
    }
    let assumption = format!(
        "Tracked: {activity} on {} of the last {days} days, {} min each on average ({} min in \
         all). Assuming {low_share}–{high_share}% of that time is saved, because {}: save \
         {low}–{high} min/week, excluding setup.",
        tally.occurrences,
        whole(per_occurrence),
        whole(tally.minutes),
        category.reason(),
    );
    Some(Candidate {
        category,
        activity: activity.to_owned(),
        occurrences: tally.occurrences,
        session_days: tally.session_days,
        total_minutes: tally.minutes,
        minutes_per_occurrence: per_occurrence,
        occurrences_per_week: per_week,
        low,
        high,
        assumption,
    })
}

/// The recurring activities of `days`, the largest saving first.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn candidates(sessions: &[SessionMinutes], days: &[Day]) -> Result<Vec<Candidate>, DaysError> {
    candidates_for(sessions, days, &[], &BTreeMap::new())
}

/// The recurring activities of `days`, the largest saving first, counted as the page counts: the
/// projects it hides are left out, and `project_names` are the names it shows, which a hidden
/// project may be listed by.
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn candidates_for(
    sessions: &[SessionMinutes],
    days: &[Day],
    hidden_projects: &[String],
    project_names: &BTreeMap<String, String>,
) -> Result<Vec<Candidate>, DaysError> {
    check_days(days)?;
    let spec = Spec {
        kind: Some(Kind::Person),
        grouping: Some(Grouping::Activity),
        hidden_projects: hidden_projects.to_vec(),
        project_names: project_names.clone(),
        ..Spec::default()
    };
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    for day in days {
        let answer = numbers(sessions, std::slice::from_ref(day), &spec)?;
        for group in answer.groups {
            if group.minutes < MIN_OCCURRENCE_MINUTES {
                continue;
            }
            let tally = tallies.entry(group.key).or_default();
            tally.session_days += group.sessions;
            tally.minutes += group.minutes;
            tally.occurrences += 1;
        }
    }
    let mut found: Vec<Candidate> = tallies
        .iter()
        .filter_map(|(activity, tally)| {
            candidate(activity, category_of(activity)?, tally, days.len())
        })
        .collect();
    found.sort_by(|a, b| {
        b.high
            .cmp(&a.high)
            .then(b.low.cmp(&a.low))
            .then_with(|| a.activity.cmp(&b.activity))
    });
    Ok(found)
}

/// The candidates a card list shows: at most [`MAX_RECOMMENDATIONS`].
///
/// # Errors
/// Fails when a day is empty or two days overlap.
pub fn recommend(sessions: &[SessionMinutes], days: &[Day]) -> Result<Vec<Candidate>, DaysError> {
    let mut found = candidates(sessions, days)?;
    found.truncate(MAX_RECOMMENDATIONS);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_activity_with_a_category_is_in_the_common_list() {
        let list: Vec<&str> = crate::activity::common::names().collect();
        for name in [
            "Status reporting",
            "Sprint routine",
            "Delivery follow-up",
            "Release communication",
            "Meetings",
            "Stakeholder alignment and decisions",
            "Customer and partner communication",
            "Requirements writing",
            "Roadmap planning",
            "PM review",
            "Learning and development",
        ] {
            assert!(list.contains(&name), "{name}");
            assert!(category_of(name).is_some(), "{name}");
        }
    }
}
