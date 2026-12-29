//! What the findings say, as statements of the person, one to a line, for the facts route.

use std::fmt::Write as _;

use serde_json::Value;

use crate::activity::findings::{list, text};
use crate::manage::Correction;
use crate::pattern_calls::State;
use crate::profile_build::{NewKind, without_local_paths};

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

/// A repository with every tracker project the findings link it to, or one project that has none.
struct Linked {
    repository: String,
    /// The projects with their trackers, the main one first.
    projects: Vec<(String, String)>,
    /// Whether the main one is important.
    important: bool,
    folders: Vec<String>,
}

/// An address of a repository without what differs between two ways to write it.
fn address_key(repository: &str) -> String {
    let address = repository.trim_end_matches('/').to_lowercase();
    address
        .strip_suffix(".git")
        .map(str::to_owned)
        .unwrap_or(address)
}

/// The last part of a path or an address, without `.git`, in lower case: `git@h:t/Shop.git` and
/// `/w/shop/` are both `shop`.
fn last_part(name: &str) -> String {
    let name = name.trim_end_matches(['/', '\\']);
    let name = name.rsplit(['/', '\\', ':']).next().unwrap_or(name);
    name.strip_suffix(".git").unwrap_or(name).to_lowercase()
}

/// Whether `project` is only the name of one of `places`, a repository or a folder: that is where
/// the work was done, not a project.
fn names_a_place<'a>(project: &str, places: impl IntoIterator<Item = &'a str>) -> bool {
    let project = last_part(project);
    !project.is_empty()
        && places
            .into_iter()
            .any(|place| !place.is_empty() && last_part(place) == project)
}

/// The links of the findings, a repository once however many projects it is linked to. Its main
/// project is the first that is important, or the first when none is. A project that is only the
/// name of the repository or of a folder is left out.
fn linked(findings: &Value) -> Vec<Linked> {
    let mut all: Vec<Linked> = Vec::new();
    for mapping in findings
        .get("mappings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (project, tracker) = (piece(mapping, "project"), piece(mapping, "tracker"));
        let repository = piece(mapping, "repository");
        if repository.is_empty() && project.is_empty() {
            continue;
        }
        let important = mapping.get("important").and_then(Value::as_bool) == Some(true);
        let folders = pieces(mapping, "folders");
        let place = names_a_place(
            &project,
            std::iter::once(repository.as_str()).chain(folders.iter().map(String::as_str)),
        );
        let project = (!project.is_empty() && !place).then_some((project, tracker));
        if repository.is_empty() && project.is_none() {
            continue;
        }
        let key = address_key(&repository);
        let held = all
            .iter_mut()
            .find(|held| !key.is_empty() && address_key(&held.repository) == key);
        let Some(held) = held else {
            all.push(Linked {
                repository,
                projects: project.into_iter().collect(),
                important,
                folders,
            });
            continue;
        };
        if let Some(project) = project {
            if important && !held.important {
                held.projects.retain(|other| *other != project);
                held.projects.insert(0, project);
            } else if !held.projects.contains(&project) {
                held.projects.push(project);
            }
        }
        held.important |= important;
        for folder in folders {
            if !held.folders.contains(&folder) {
                held.folders.push(folder);
            }
        }
    }
    all
}

/// A project as a statement names it: with its tracker, when the findings give one.
fn project_name((project, tracker): &(String, String)) -> String {
    if tracker.is_empty() {
        format!("the project {project}")
    } else {
        format!("the project {project} of the task tracker {tracker}")
    }
}

/// What the findings say of the repositories and the projects of the trackers. A repository is
/// one statement: two that each name another project contradict each other, and the profile keeps
/// the one it hears last. The folders on the computer are not said.
fn mapping_lines(repositories: &[Linked]) -> Vec<String> {
    let mut lines = Vec::new();
    for link in repositories {
        let repository = &link.repository;
        let mut line = match link.projects.first() {
            None => format!(
                "I work on the repository {repository}, which belongs to no tracker project."
            ),
            Some(project) if repository.is_empty() => {
                format!("I work on {}.", project_name(project))
            }
            Some(project) => format!(
                "I work on the repository {repository}, which is {}.",
                project_name(project)
            ),
        };
        if link.important {
            match link.projects.first() {
                Some((project, _)) => {
                    let _ = write!(
                        line,
                        " The project {project} is one of the projects that matter most to me."
                    );
                }
                None => line.push_str(" It is one of the repositories I work on most."),
            }
        }
        let others: Vec<String> = link.projects.iter().skip(1).map(project_name).collect();
        if !others.is_empty() {
            let _ = write!(
                line,
                " I also link it to {}, which {}.",
                others.join(" and "),
                if others.len() == 1 {
                    "is not its main one"
                } else {
                    "are not its main ones"
                }
            );
        }
        lines.push(line);
    }
    lines
}

/// What the findings say, as statements of the person, one to a line, for the facts route. A
/// project of a grouping that is only the name of a repository or a folder is left out of it, and
/// a grouping left with none is said as the work its name gives.
pub(super) fn lines(findings: &Value) -> Vec<String> {
    let repositories = linked(findings);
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
    lines.extend(mapping_lines(&repositories));
    let projects: Vec<&str> = repositories
        .iter()
        .flat_map(|link| link.projects.iter().map(|(project, _)| project.as_str()))
        .collect();
    let places: Vec<String> = findings
        .get("mappings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|mapping| {
            std::iter::once(piece(mapping, "repository")).chain(pieces(mapping, "folders"))
        })
        .collect();
    for grouping in findings
        .get("groupings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = piece(grouping, "name");
        let grouped: Vec<String> = pieces(grouping, "projects")
            .into_iter()
            .filter(|project| {
                projects.contains(&project.as_str())
                    || !names_a_place(project, places.iter().map(String::as_str))
            })
            .collect();
        if name.is_empty() {
            continue;
        }
        lines.push(if grouped.is_empty() {
            format!("I work on {name}.")
        } else {
            format!(
                "I group my projects {} together as {name}.",
                grouped.join(", ")
            )
        });
    }
    lines.iter().map(|line| without_local_paths(line)).collect()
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
                let text = without_local_paths(&pattern.text);
                lines.push(match kind {
                    Some(kind) => with_kind(&text, &kind.name),
                    None => text,
                });
            }
            Some(held) if held.text != pattern.text => changes.push(Correction::Replace {
                old: held.text.clone(),
                new: without_local_paths(&pattern.text),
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

    fn link(tracker: &str, project: &str, repository: &str, important: bool) -> Value {
        json!({ "tracker": tracker, "project": project, "repository": repository,
            "folders": [], "important": important })
    }

    /// As in a real run: `site` works under PLAT, and one ticket of LAB was seen there.
    #[test]
    fn a_repository_of_two_projects_is_one_statement_that_says_which_is_the_main_one() {
        let site = "https://git.example.test/front/site";
        let mut main = link("YouTrack", "PLAT", site, true);
        main["folders"] = json!(["/w/site", "/w/site/packages/app"]);
        let mut other = link("YouTrack", "LAB", site, false);
        other["folders"] = json!(["/w/site"]);
        let shop = link(
            "YouTrack",
            "PLAT",
            "https://git.example.test/back/shop",
            false,
        );
        let said = "I work on the repository https://git.example.test/front/site, which is the \
             project PLAT of the task tracker YouTrack. The project PLAT is one of the projects \
             that matter most to me. I also link it to the project LAB of the task tracker YouTrack, which is not \
             its main one.";
        // The important one is the main one, wherever it is in the list.
        for links in [
            [main.clone(), shop.clone(), other.clone()],
            [other, shop, main],
        ] {
            let lines = lines(&json!({ "mappings": links }));
            assert_eq!(lines.len(), 2, "{lines:?}");
            assert_eq!(lines[0], said);
            assert!(lines[1].contains("back/shop"), "{lines:?}");
        }
    }

    #[test]
    fn the_first_project_of_a_repository_is_the_main_one_when_none_or_all_are_important() {
        for important in [false, true] {
            // The address of one repository, written in the ways it is written.
            let lines = lines(&json!({ "mappings": [
                link("YouTrack", "PLAT", "https://git.example.test/t/Shop", important),
                link("GitLab", "t/shop", "https://git.example.test/t/shop.git", important),
                link("YouTrack", "LAB", "https://git.example.test/t/shop/", important),
                // The same link again, and one that names no project, say nothing new.
                link("YouTrack", "PLAT", "https://git.example.test/t/shop", important),
                link("", "", "https://git.example.test/t/shop", important),
            ]}));
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert!(lines[0].contains("which is the project PLAT of the task tracker YouTrack."));
            assert!(
                lines[0].ends_with(
                    "I also link it to the project LAB of the task tracker YouTrack, which is \
                     not its main one."
                ),
                "{lines:?}"
            );
        }
    }

    /// As in a real run: the setup named the repository's folder as its project.
    #[test]
    fn a_repository_or_a_folder_written_as_a_project_is_never_said_to_be_one() {
        let repository = "git@github.com:me/knowledge-twin-pm.git";
        let folder = "/Users/me/work/knowledge-twin-pm";
        for project in [
            "knowledge-twin-pm",
            "Knowledge-Twin-PM",
            "me/knowledge-twin-pm",
        ] {
            let mut place = link("", project, repository, true);
            place["folders"] = json!([folder]);
            let lines = lines(&json!({ "mappings": [place] }));
            assert_eq!(
                lines,
                [format!(
                    "I work on the repository {repository}, which belongs to no tracker project. \
                     It is one of the repositories I work on most."
                )]
            );
        }
        let mut only_folder = link("", "knowledge-twin-pm", "", true);
        only_folder["folders"] = json!([folder]);
        assert!(lines(&json!({ "mappings": [only_folder] })).is_empty());
    }

    /// As in a real run: the setup grouped the folder as a project under the product's name.
    #[test]
    fn a_grouping_never_names_a_folder_or_a_repository_as_a_project() {
        let mut place = link(
            "me/knowledge-twin-pm",
            "knowledge-twin-pm",
            "git@github.com:me/knowledge-twin-pm.git",
            true,
        );
        place["folders"] = json!(["/Users/me/work/knowledge-twin-pm"]);
        let blog = link("beta", "BLOG", "git@github.com:me/site.git", false);
        let said = lines(&json!({
            "mappings": [place, blog],
            "groupings": [
                { "name": "Construct", "projects": ["knowledge-twin-pm"] },
                { "name": "work", "projects": ["knowledge-twin-pm", "BLOG", "Launch"] },
            ],
        }));
        assert_eq!(
            said,
            [
                "I work on the repository git@github.com:me/knowledge-twin-pm.git, which belongs \
                 to no tracker project. It is one of the repositories I work on most.",
                "I work on the repository git@github.com:me/site.git, which is the project BLOG \
                 of the task tracker beta.",
                "I work on Construct.",
                "I group my projects BLOG, Launch together as work.",
            ]
        );
    }

    /// As in a real run with no git remote: the projects are the working folders, grouped under
    /// the products' names.
    #[test]
    fn a_product_grouping_only_working_folders_is_still_said() {
        let folder = |name: &str| {
            let mut mapping = link("", name, "", false);
            mapping["folders"] = json!([format!("/Users/me/work/{name}")]);
            mapping
        };
        let said = lines(&json!({
            "mappings": [folder("fieldkit-product"), folder("fieldkit-app"), folder("Tutorly")],
            "groupings": [
                { "name": "FieldKit", "projects": ["fieldkit-product", "fieldkit-app"] },
                { "name": "Tutorly", "projects": ["Tutorly"] },
            ],
        }));
        assert_eq!(said, ["I work on FieldKit.", "I work on Tutorly."]);
    }

    #[test]
    fn no_statement_holds_a_path_on_the_computer() {
        let said = lines(&json!({
            "trackers": [{ "name": "/Users/me/work/notes/tracker", "kind": "" }],
            "mappings": [{ "tracker": "", "project": "Launch", "repository": "",
                "folders": ["/Users/me/work/site"], "important": false }],
        }));
        assert_eq!(
            said,
            [
                "I work with the task tracker tracker.",
                "I work on the project Launch."
            ]
        );
        let after = state(vec![pattern("a", "I keep drafts in ~/work/drafts.")]);
        let (lines, _) = pattern_facts(&State::default(), &after, &[]);
        assert_eq!(lines, ["I keep drafts in drafts."]);
    }

    #[test]
    fn a_project_with_no_tracker_is_said_without_one() {
        let lines = lines(&json!({ "mappings": [
            link("", "Onboarding", "", false),
            link("", "Onboarding", "https://git.example.test/t/shop", false),
        ]}));
        assert_eq!(
            lines,
            [
                "I work on the project Onboarding.",
                "I work on the repository https://git.example.test/t/shop, which is the project Onboarding."
            ]
        );
    }

    #[test]
    fn projects_with_no_repository_stay_statements_of_their_own() {
        let lines = lines(&json!({ "mappings": [
            link("YouTrack", "PLAT", "", false),
            link("YouTrack", "LAB", "", false),
        ]}));
        assert_eq!(
            lines,
            [
                "I work on the project PLAT of the task tracker YouTrack.",
                "I work on the project LAB of the task tracker YouTrack."
            ]
        );
    }
}
