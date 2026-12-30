//! What the dashboard session on Claude Code is given to start from: the notes the run has just
//! made of the sessions, the list of the session files, their folders and the list of the activities.
//!
//! A session of Claude Code sends all it has read again with each of its steps. Left to find its way
//! through `history` by itself it read most of the sessions once more, which the run had read
//! already to make the notes, and carried them to its end. With this in its first message it opens a
//! session file only for a detail that the notes leave open.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::Value;

use crate::rules_files;
use crate::session_files::{self, Listed};
use crate::session_notes;
use crate::workspace::Workspace;

/// The most bytes of the whole text; the oldest notes are left to be read from their files. It is
/// under 160 thousand tokens, for an account whose model takes 200 thousand.
const MAX_TEXT: usize = 400_000;
/// The most of one file that is read.
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// The lines of a session file that its head is within.
const HEAD_LINES: usize = 8;
/// The file of the workspace that every setup needs and never writes. Those it writes are not given:
/// Claude Code writes over a file only after it has read it.
const ACTIVITIES: &str = "activities.json";

/// The text for the session, or `None` when there are no notes in the folder: the session then finds
/// out by itself, as it does when the run makes none.
pub(super) fn text(workspace: &Workspace, listed: &[Listed]) -> Option<String> {
    let known: BTreeSet<String> = listed
        .iter()
        .map(|session| format!("{}/{}", session.tool, session.session))
        .collect();
    let mut files = workspace.glob("*.md", session_notes::DIR).ok()?;
    // The names begin with the time of the session.
    files.sort();
    let after = small_files(workspace);
    // The list is longest when each session names a file of notes, which is counted here.
    let line = "setup-notes/00000000000000-0000000000000000.md, refused\n".len();
    let mut size = HEAD.len() + NOTES.len() + after.len() + 1;
    let mut lines = Vec::new();
    for session in listed {
        let (folder, branch) = place(workspace, &session.path);
        let line_of = format!(
            "{} | {} | {} | {folder} | {branch} | {} to {} | {} | ",
            session.path, session.tool, session.session, session.first, session.last, session.bytes,
        );
        size += line_of.len() + line;
        lines.push((format!("{}/{}", session.tool, session.session), line_of));
    }

    let mut notes = Vec::new();
    // Where the notes of each session are.
    let mut places: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for file in files.into_iter().rev() {
        let Ok(text) = workspace.read_whole(&file, MAX_FILE) else {
            continue;
        };
        let (head, body) = text.split_once("\n\n").unwrap_or((&text, ""));
        let of: BTreeSet<&str> = head
            .lines()
            .filter_map(|line| line.strip_prefix("unit: "))
            .map(session_of)
            .filter(|session| known.contains(*session))
            .collect();
        if of.is_empty() {
            continue;
        }
        let body = of_known(body, &known);
        let body = body.trim();
        let place = if body == session_notes::REFUSED {
            "refused".to_owned()
        } else if size + body.len() < MAX_TEXT {
            size += body.len() + 1;
            notes.push(body.to_owned());
            "below".to_owned()
        } else {
            file
        };
        for session in of {
            places
                .entry(session.to_owned())
                .or_default()
                .insert(place.clone());
        }
    }
    if notes.is_empty() {
        return None;
    }
    notes.reverse();

    let mut out = String::from(HEAD);
    for (session, line) in lines {
        let place = places.get(&session).map_or("none".to_owned(), |places| {
            places.iter().cloned().collect::<Vec<_>>().join(", ")
        });
        out.push_str(&line);
        out.push_str(&place);
        out.push('\n');
    }
    out.push_str(&after);
    out.push_str(NOTES);
    out.push_str(&notes.join("\n"));
    out.push('\n');
    Some(out)
}

/// The line over the list of the sessions.
const HEAD: &str = "=== the session files: file | tool | session | folder | branch | first and last record | bytes | notes ===\n";
/// The line over the notes.
const NOTES: &str = "\n=== the notes, oldest session first ===\n";

/// The session of the unit `key`, as `tool/session`.
fn session_of(key: &str) -> &str {
    key.split('@').next().unwrap_or(key)
}

/// The `notes` without the parts of sessions that are not `known`: each part is under the line of
/// its unit. A setup that was stopped leaves its notes, and the person may have switched a tool off
/// since.
fn of_known(notes: &str, known: &BTreeSet<String>) -> String {
    let mut keep = true;
    let mut out = String::new();
    for line in notes.split_inclusive('\n') {
        let unit = line
            .trim()
            .strip_prefix("=== ")
            .and_then(|line| line.strip_suffix(" ==="))
            .filter(|unit| unit.contains('/') && unit.contains('@'));
        if let Some(unit) = unit {
            keep = known.contains(session_of(unit));
        }
        if keep {
            out.push_str(line);
        }
    }
    out
}

/// The folders, the activities and the list of the rules of the repositories.
fn small_files(workspace: &Workspace) -> String {
    let mut out = String::new();
    let folders = format!("{}/folders.json", session_files::DIR);
    for file in [folders.as_str(), ACTIVITIES] {
        let Ok(text) = workspace.read_whole(file, MAX_FILE) else {
            continue;
        };
        // Without the spaces of its layout, which are half of such a file.
        let text = serde_json::from_str::<Value>(&text).map_or(text, |value| value.to_string());
        // Writing to a `String` cannot fail.
        let _ = writeln!(out, "\n=== the file {file} ===\n{}", text.trim());
    }
    let index = workspace.read_whole(rules_files::RULES_INDEX, MAX_FILE);
    let index: Value = index
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let rules: String = index["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|file| file["scope"] == "repository" && file["kind"] == "rules")
        .filter_map(|file| Some((file["copy"].as_str()?, file["folder"].as_str()?)))
        .fold(String::new(), |mut lines, (copy, folder)| {
            let _ = writeln!(lines, "{copy} | {folder}");
            lines
        });
    if !rules.is_empty() {
        let _ = write!(
            out,
            "\n=== the rules files of the repositories: file | folder ===\n{rules}"
        );
    }
    out
}

/// The folder and the branch that the head of the session file `path` names.
fn place(workspace: &Workspace, path: &str) -> (String, String) {
    let head = workspace.read_whole(path, u64::MAX).unwrap_or_default();
    let of = |name: &str| {
        head.lines()
            .take(HEAD_LINES)
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    (of("folder:"), of("branch:"))
}

#[cfg(test)]
// A failed `unwrap` in a test is a failed test.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn listed(id: &str, bytes: usize) -> Listed {
        Listed {
            path: format!("history/{id}.txt"),
            tool: "claude-code".into(),
            session: id.into(),
            first: "2026-12-01T10:00:00Z".into(),
            last: "2026-12-01T11:00:00Z".into(),
            bytes,
        }
    }

    fn workspace(name: &str) -> (std::path::PathBuf, Workspace) {
        let dir = std::env::temp_dir().join(format!("cb-material-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let workspace = Workspace::open(&dir).unwrap();
        (dir, workspace)
    }

    #[test]
    fn the_session_gets_the_notes_the_list_and_the_small_files_and_none_of_a_session() {
        let (dir, workspace) = workspace("all");
        for id in ["a", "b"] {
            let text = format!(
                "tool: claude-code\nsession: {id}\nfolder: /work/{id}\nbranch: feat/{id}\nfirst: x\nlast: y\n\nsecret words of {id}\n"
            );
            workspace
                .write(&format!("history/{id}.txt"), &text)
                .unwrap();
        }
        workspace
            .write("history/folders.json", "{\n  \"folders\": [ ]\n}")
            .unwrap();
        workspace
            .write("activities.json", "{ \"groups\": 1 }")
            .unwrap();
        workspace
            .write(
                "setup-notes/2026-2.md",
                "unit: claude-code/a@t#1\n\n=== claude-code/a@t#1 ===\nlater part\n",
            )
            .unwrap();
        workspace
            .write(
                "setup-notes/2026-1.md",
                "unit: claude-code/a@t#0\n\n=== claude-code/a@t#0 ===\nfirst part\n",
            )
            .unwrap();
        let text = text(&workspace, &[listed("a", 10), listed("b", 20)]).unwrap();
        assert!(
            text.contains("history/a.txt | claude-code | a | /work/a | feat/a | 2026-12-01T10:00:00Z to 2026-12-01T11:00:00Z | 10 | below\n"),
            "{text}"
        );
        // A session of an earlier run has no notes in this one, and the list says so.
        assert!(
            text.contains("| feat/b | 2026-12-01T10:00:00Z to 2026-12-01T11:00:00Z | 20 | none\n"),
            "{text}"
        );
        assert!(
            text.contains("=== the file history/folders.json ===\n{\"folders\":[]}\n"),
            "{text}"
        );
        assert!(
            text.contains("=== the file activities.json ===\n{\"groups\":1}\n"),
            "{text}"
        );
        assert!(text.find("first part").unwrap() < text.find("later part").unwrap());
        assert!(!text.contains("unit: "), "{text}");
        assert!(!text.contains("secret words"), "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn note(workspace: &Workspace, name: &str, units: &[&str], body: &str) {
        let units = units.join("\nunit: ");
        workspace
            .write(
                &format!("setup-notes/{name}.md"),
                &format!("unit: {units}\n\n{body}\n"),
            )
            .unwrap();
    }

    /// The last field of the line of the session `id`: where its notes are.
    fn notes_of(text: &str, id: &str) -> String {
        let line = text
            .lines()
            .find(|line| line.starts_with(&format!("history/{id}.txt | ")))
            .unwrap();
        line.rsplit(" | ").next().unwrap().to_owned()
    }

    #[test]
    fn notes_over_the_limit_are_named_where_their_sessions_are_and_the_newest_are_kept() {
        let (dir, workspace) = workspace("long");
        let long = |letter: &str| letter.repeat(MAX_TEXT * 2 / 3);
        note(&workspace, "2026-1", &["claude-code/o@t#0"], &long("o"));
        note(&workspace, "2026-2", &["claude-code/n@t#0"], &long("n"));
        let text = text(&workspace, &[listed("o", 10), listed("n", 10)]).unwrap();
        assert!(text.contains(&long("n")));
        assert!(!text.contains(&long("o")));
        assert_eq!(notes_of(&text, "n"), "below");
        assert_eq!(notes_of(&text, "o"), "setup-notes/2026-1.md");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The list and the notes are one message, so a long list leaves less room for the notes.
    #[test]
    fn the_whole_text_keeps_its_limit_however_many_sessions_there_are() {
        let (dir, workspace) = workspace("many");
        let many: Vec<Listed> = (0..1000).map(|n| listed(&format!("s{n}"), 10)).collect();
        for n in 0..100 {
            let unit = format!("claude-code/s{n}@t#0");
            note(
                &workspace,
                &format!("2026-{n:03}"),
                &[&unit],
                &"w".repeat(5_000),
            );
        }
        let text = text(&workspace, &many).unwrap();
        assert!(text.len() <= MAX_TEXT, "{}", text.len());
        assert!(text.len() > MAX_TEXT * 3 / 4, "{}", text.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_session_the_model_refused_to_read_is_named_so() {
        let (dir, workspace) = workspace("refused");
        note(
            &workspace,
            "2026-1",
            &["claude-code/r@t#0"],
            session_notes::REFUSED,
        );
        note(&workspace, "2026-2", &["claude-code/p@t#0"], "first part");
        note(
            &workspace,
            "2026-3",
            &["claude-code/p@t#1"],
            session_notes::REFUSED,
        );
        let text = text(&workspace, &[listed("r", 10), listed("p", 10)]).unwrap();
        assert_eq!(notes_of(&text, "r"), "refused");
        assert_eq!(notes_of(&text, "p"), "below, refused");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Notes stay in the folder when a setup is stopped, and the person may switch a tool off before
    /// the next one.
    #[test]
    fn the_notes_of_a_session_that_is_not_in_the_list_are_not_given() {
        let (dir, workspace) = workspace("off");
        note(
            &workspace,
            "2026-1",
            &["codex/gone@t#0"],
            "=== codex/gone@t#0 ===\nall of it",
        );
        note(
            &workspace,
            "2026-2",
            &["codex/gone@t#1", "claude-code/a@t#0"],
            "=== codex/gone@t#1 ===\nof the other tool\n\n=== claude-code/a@t#0 ===\nof this one",
        );
        let text = text(&workspace, &[listed("a", 10)]).unwrap();
        assert!(text.contains("of this one"), "{text}");
        assert!(!text.contains("all of it"), "{text}");
        assert!(!text.contains("of the other tool"), "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_rules_of_the_repositories_are_listed_and_not_the_other_copies() {
        let (dir, workspace) = workspace("rules");
        note(&workspace, "2026-1", &["claude-code/a@t#0"], "words");
        workspace
            .write(
                "history/rules/index.json",
                r#"{"truncated": false, "files": [
                    {"copy": "history/rules/1.md", "scope": "repository", "tool": "codex", "kind": "rules", "folder": "/work/shop", "original": "/work/shop/AGENTS.md"},
                    {"copy": "history/rules/2.md", "scope": "user", "tool": "codex", "kind": "rules", "folder": "", "original": "/home/AGENTS.md"},
                    {"copy": "history/rules/3.md", "scope": "repository", "tool": "claude-code", "kind": "skill", "folder": "/work/shop", "original": "/work/shop/x"}]}"#,
            )
            .unwrap();
        let text = text(&workspace, &[listed("a", 10)]).unwrap();
        assert!(
            text.contains("\nhistory/rules/1.md | /work/shop\n"),
            "{text}"
        );
        assert!(!text.contains("history/rules/2.md"), "{text}");
        assert!(!text.contains("history/rules/3.md"), "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_notes_there_is_nothing_to_start_from() {
        let (dir, workspace) = workspace("none");
        assert_eq!(text(&workspace, &[listed("a", 10)]), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
