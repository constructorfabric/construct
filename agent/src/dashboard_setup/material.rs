//! What the dashboard session on Claude Code is given to start from: the notes the run has just
//! made of the sessions, the list of the session files, their folders and the list of the activities.
//!
//! A session of Claude Code sends all it has read again with each of its steps. Left to find its way
//! through `history` by itself it read most of the sessions once more, which the run had read
//! already to make the notes, and carried them to its end. With this in its first message it opens a
//! session file only for a detail that the notes leave open.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::session_files::{self, Listed};
use crate::session_notes;
use crate::workspace::Workspace;

/// The most bytes of notes that are given; the oldest are left to be read from their files.
const MAX_NOTES: usize = 400_000;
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
    let mut files = workspace.glob("*.md", session_notes::DIR).ok()?;
    // The names begin with the time of the session.
    files.sort();
    let mut notes = Vec::new();
    let mut left_out = Vec::new();
    let mut read = BTreeSet::new();
    let mut size = 0;
    for file in files.into_iter().rev() {
        let Ok(text) = workspace.read_whole(&file, MAX_FILE) else {
            continue;
        };
        let (head, body) = text.split_once("\n\n").unwrap_or((&text, ""));
        read.extend(head.lines().filter_map(|line| {
            let key = line.strip_prefix("unit: ")?;
            Some(key.split('@').next().unwrap_or(key).to_owned())
        }));
        if size + body.len() > MAX_NOTES {
            left_out.push(file);
            continue;
        }
        size += body.len();
        notes.push(body.trim().to_owned());
    }
    if notes.is_empty() {
        return None;
    }
    notes.reverse();
    left_out.reverse();

    let mut out = String::from(
        "=== the session files: file | tool | session | folder | branch | first and last record | bytes | notes ===\n",
    );
    for session in listed {
        let (folder, branch) = place(workspace, &session.path);
        let has = read.contains(&format!("{}/{}", session.tool, session.session));
        // Writing to a `String` cannot fail.
        let _ = writeln!(
            out,
            "{} | {} | {} | {folder} | {branch} | {} to {} | {} | {}",
            session.path,
            session.tool,
            session.session,
            session.first,
            session.last,
            session.bytes,
            if has { "below" } else { "none" }
        );
    }
    let folders = format!("{}/folders.json", session_files::DIR);
    for file in [folders.as_str(), ACTIVITIES] {
        let Ok(text) = workspace.read_whole(file, MAX_FILE) else {
            continue;
        };
        // Without the spaces of its layout, which are half of such a file.
        let text = serde_json::from_str::<serde_json::Value>(&text)
            .map_or(text, |value| value.to_string());
        let _ = writeln!(out, "\n=== the file {file} ===\n{}", text.trim());
    }
    if !left_out.is_empty() {
        let _ = writeln!(
            out,
            "\n=== older notes that are not below; read these files ===\n{}",
            left_out.join("\n")
        );
    }
    out.push_str("\n=== the notes, oldest session first ===\n");
    out.push_str(&notes.join("\n"));
    out.push('\n');
    Some(out)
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

    #[test]
    fn notes_over_the_limit_are_named_and_the_newest_are_kept() {
        let (dir, workspace) = workspace("long");
        for (name, letter) in [("2026-1", "o"), ("2026-2", "n")] {
            let text = format!(
                "unit: claude-code/{letter}@t#0\n\n{}\n",
                letter.repeat(300_000)
            );
            workspace
                .write(&format!("setup-notes/{name}.md"), &text)
                .unwrap();
        }
        let text = text(&workspace, &[]).unwrap();
        assert!(text.contains(&"n".repeat(300_000)));
        assert!(!text.contains(&"o".repeat(300_000)));
        assert!(text.contains("read these files ===\nsetup-notes/2026-1.md\n"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_notes_there_is_nothing_to_start_from() {
        let (dir, workspace) = workspace("none");
        assert_eq!(text(&workspace, &[listed("a", 10)]), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
