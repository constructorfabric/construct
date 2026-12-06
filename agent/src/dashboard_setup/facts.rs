//! What the findings say, as statements of the person, one to a line, for the facts route.

use std::fmt::Write as _;

use serde_json::Value;

use crate::activity::findings::{list, text};
use crate::manage::Correction;
use crate::pattern_calls::State;
use crate::profile_build::NewKind;

/// The longest piece of a finding that goes into a fact, in characters.
const MAX_PIECE: usize = 300;

const KIND_OPEN: &str = " [kind: ";
const KIND_CLOSE: &str = "]";

/// The line of a pattern the read gave a kind: its text, then the kind.
fn with_kind(text: &str, kind: &str) -> String {
    format!("{text}{KIND_OPEN}{kind}{KIND_CLOSE}")
}

/// Whether `rest` is what [`with_kind`] puts after the text of a line.
pub(super) fn is_kind(rest: &str) -> bool {
    rest.starts_with(KIND_OPEN) && rest.ends_with(KIND_CLOSE)
}

/// A string member of `object`, as the assignment of sessions reads it and cut.
fn piece(object: &Value, member: &str) -> String {
    cut(&text(object, member))
}

fn pieces(object: &Value, member: &str) -> Vec<String> {
    list(object, member)
        .iter()
        .map(|piece| cut(piece))
        .collect()
}

fn cut(piece: &str) -> String {
    piece.chars().take(MAX_PIECE).collect()
}

/// What the findings say, as statements of the person, one to a line, for the facts route.
pub(super) fn lines(findings: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    for tracker in findings
        .get("trackers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = piece(tracker, "name");
        if name.is_empty() {
            continue;
        }
        let kind = piece(tracker, "kind");
        lines.push(if kind.is_empty() {
            format!("I work with the task tracker {name}.")
        } else {
            format!("I work with the task tracker {name} ({kind}).")
        });
    }
    for mapping in findings
        .get("mappings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (tracker, project) = (piece(mapping, "tracker"), piece(mapping, "project"));
        let repository = piece(mapping, "repository");
        let folders = pieces(mapping, "folders");
        if repository.is_empty() && project.is_empty() {
            continue;
        }
        let mut line = if project.is_empty() {
            format!("I work on the repository {repository}, which belongs to no tracker project.")
        } else if repository.is_empty() {
            format!("I work on the project {project} of the task tracker {tracker}.")
        } else {
            format!(
                "I work on the repository {repository}, which is the project {project} of the task tracker {tracker}."
            )
        };
        if !folders.is_empty() {
            let _ = write!(line, " It is in my folders {}.", folders.join(", "));
        }
        if mapping.get("important").and_then(Value::as_bool) == Some(true) {
            line.push_str(" It is one of the projects that matter most to me.");
        }
        lines.push(line);
    }
    for grouping in findings
        .get("groupings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (name, projects) = (piece(grouping, "name"), pieces(grouping, "projects"));
        if !name.is_empty() && !projects.is_empty() {
            lines.push(format!(
                "I group my projects {} together as {name}.",
                projects.join(", ")
            ));
        }
    }
    lines
}

/// What the patterns of a read change in the profile, against the state before the read: the
/// patterns that are new as statements, one to a line (with the kind that covers one, when the
/// read added it), and a correction for each pattern whose sentence is not what the profile holds
/// any more, or that is not a pattern any more. A pattern written again in the same words changes
/// nothing.
pub(super) fn pattern_facts(
    before: &State,
    after: &State,
    kinds: &[NewKind],
) -> (Vec<String>, Vec<Correction>) {
    let mut lines = Vec::new();
    let mut changes = Vec::new();
    for pattern in &after.patterns {
        match before.patterns.iter().find(|held| held.id == pattern.id) {
            None => {
                let kind = kinds
                    .iter()
                    .find(|kind| kind.patterns.contains(&pattern.id));
                lines.push(match kind {
                    Some(kind) => with_kind(&pattern.text, &kind.name),
                    None => pattern.text.clone(),
                });
            }
            Some(held) if held.text != pattern.text => changes.push(Correction::Replace {
                old: held.text.clone(),
                new: pattern.text.clone(),
            }),
            Some(_) => {}
        }
    }
    for held in &before.patterns {
        if !after.patterns.iter().any(|pattern| pattern.id == held.id) {
            changes.push(Correction::Remove {
                old: held.text.clone(),
            });
        }
    }
    (lines, changes)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::pattern_calls::Pattern;

    fn pattern(id: &str, text: &str) -> Pattern {
        Pattern {
            id: id.into(),
            text: text.into(),
            quotes: Vec::new(),
            fallback: false,
        }
    }

    fn state(patterns: Vec<Pattern>) -> State {
        State {
            patterns,
            ..State::default()
        }
    }

    #[test]
    fn a_read_adds_new_patterns_and_corrects_the_ones_it_wrote_again_or_dropped() {
        let before = state(vec![
            pattern("a", "I run tests first."),
            pattern("b", "I write decks in markdown."),
            pattern("c", "I answer briefly."),
        ]);
        let after = state(vec![
            pattern("a", "I run the tests first."),
            pattern("b", "I write decks in markdown."),
            pattern("d", "I review before I merge."),
        ]);
        let kinds = [NewKind {
            name: "habit".into(),
            description: String::new(),
            patterns: vec!["d".into()],
        }];
        let (lines, changes) = pattern_facts(&before, &after, &kinds);
        assert_eq!(lines, ["I review before I merge. [kind: habit]"]);
        assert_eq!(
            changes,
            [
                Correction::Replace {
                    old: "I run tests first.".into(),
                    new: "I run the tests first.".into()
                },
                Correction::Remove {
                    old: "I answer briefly.".into()
                },
            ]
        );
    }

    #[test]
    fn a_full_read_has_only_new_patterns() {
        let after = state(vec![pattern("a", "I run tests first.")]);
        let (lines, changes) = pattern_facts(&State::default(), &after, &[]);
        assert_eq!(lines, ["I run tests first."]);
        assert!(changes.is_empty());
    }

    #[test]
    fn the_findings_become_one_statement_to_a_line() {
        let findings = json!({
            "trackers": [{ "name": "alpha", "kind": "issue tracker" }, { "name": "" }],
            "mappings": [
                { "tracker": "alpha", "project": "PLAT", "repository": "git@h:t/shop.git",
                  "folders": ["shop"], "important": true },
                { "repository": "git@h:t/lab.git", "folders": [] },
            ],
            "groupings": [{ "name": "work", "projects": ["PLAT", "BLOG"] }],
        });
        let lines = lines(&findings);
        assert_eq!(lines.len(), 4);
        assert_eq!(
            lines[0],
            "I work with the task tracker alpha (issue tracker)."
        );
        assert!(lines[1].contains("project PLAT of the task tracker alpha"));
        assert!(lines[1].ends_with("matter most to me."));
        assert!(lines[2].contains("belongs to no tracker project"));
        assert_eq!(lines[3], "I group my projects PLAT, BLOG together as work.");
    }
}
