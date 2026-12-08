//! The project and the ticket of a session, by simple rules.
//!
//! * The project is the working folder without a `/.claude/worktrees/<name>` ending, with `\`
//!   read as `/`. A report names it by its last part, and by more of the path where two
//!   projects share a name.
//! * The ticket is the first id found in the name of the worktree folder, then in the branch
//!   name (unless it is a default branch or empty), then the id the user names most often in
//!   their messages of the session, where a tie gives none.
//!
//! The text of a message is read only by [`tickets_in_text`], which returns ids and nothing else.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

/// What a report calls the sessions that have no ticket.
pub const NO_TICKET: &str = "No ticket";
/// What a report calls the sessions that have no working folder.
pub const NO_PROJECT: &str = "No project";

/// Branches that name no work.
const DEFAULT_BRANCHES: [&str; 4] = ["main", "master", "develop", "HEAD"];
/// Words that look like an id (`UTF-8`) and are not one.
const NOT_TICKETS: [&str; 8] = ["UTF", "SHA", "ISO", "RFC", "CVE", "TLS", "HTTP", "GPT"];
/// More words that look like an id and are no ticket of anyone's tracker: a session may hold one
/// (`AES-256` in a branch), and it stays its ticket, but it is not opened in a tracker, unless a
/// project of a tracker with keys carries it (`CSS`, `SQL Warehouse`). Kept apart from
/// [`NOT_TICKETS`] so that the ticket of a session that has one is not made again.
const NOT_LINKED: [&str; 13] = [
    "AES", "PEP", "WPA", "COVID", "MD", "RSA", "IPV", "UTC", "CSS", "SSL", "GMT", "HTML", "SQL",
];
const WORKTREES: &str = "/.claude/worktrees/";

/// An id: 2 to 10 capital letters, a dash and up to 18 digits, as a whole word. So `PROJ-12-3`
/// holds `PROJ-12`, while `PROJ-1_2` and `foo_PROJ-1` hold none (`_` is part of a word), and a
/// longer number is no id (it would not fit a database key). The word ends are ASCII.
static ID: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, so it compiles or the first test fails.
    #[allow(clippy::unwrap_used)]
    Regex::new(r"(?-u:\b)([A-Z]{2,10})-[0-9]{1,18}(?-u:\b)").unwrap()
});

/// The most characters of a ticket. A ticket is one word in the log of the time put into a
/// tracker (see `suggest::time_log`), where a longer one is cut.
pub const MAX_TICKET: usize = 40;

/// An issue of a repository by its number: `#148`, or `owner/repo#148` (a GitLab group has
/// subgroups: `group/subgroup/project#148`). The number has no leading zero.
static ISSUE: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, so it compiles or the first test fails.
    #[allow(clippy::unwrap_used)]
    Regex::new(
        r"^(?:[A-Za-z0-9][A-Za-z0-9._-]*(?:/[A-Za-z0-9][A-Za-z0-9._-]*){1,3})?#[1-9][0-9]{0,17}$",
    )
    .unwrap()
});

/// The folder with `\` read as `/`, without a trailing separator.
fn normalized(folder: &str) -> String {
    folder.replace('\\', "/").trim_end_matches('/').to_owned()
}

/// Where a worktree ending starts in a normalized path, and the name of the worktree.
fn worktree_ending(path: &str) -> Option<(usize, &str)> {
    let start = path.find(WORKTREES)?;
    let rest = &path[start + WORKTREES.len()..];
    let name = rest.split('/').next().filter(|n| !n.is_empty())?;
    Some((start, name))
}

/// The project of a working folder: the folder without a worktree ending, written with `/`.
#[must_use]
pub fn project_of(folder: &str) -> String {
    let path = normalized(folder);
    let project = worktree_ending(&path).map_or(path.as_str(), |(start, _)| &path[..start]);
    project.trim_end_matches('/').to_owned()
}

/// Where a session ran, which says whether its folder can name its project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// No folder: work in a chat app.
    NoFolder,
    /// A folder in a git repository: the repository names the project.
    Repository,
    /// A folder of no repository: its name says little of the work done in it.
    Plain,
    /// The home folder, its desktop, documents or downloads, or a temporary folder: work of every
    /// kind starts there, so the folder is no project.
    Shared,
}

/// The folders of the home folder that hold work of every kind.
const SHARED_IN_HOME: [&str; 3] = ["Desktop", "Documents", "Downloads"];
/// The temporary folders of a Mac and of Linux.
const TEMPORARY: [&str; 4] = [
    "/tmp",
    "/private/tmp",
    "/var/folders",
    "/private/var/folders",
];

/// Where a session in `folder` ran, `home` being the person's home folder. A folder is in a
/// repository when it or a folder above it, below `home`, holds `.git`, as a clone and a worktree
/// do, also in a temporary folder; a folder that is gone counts as none.
#[must_use]
pub fn place_of(folder: &str, home: Option<&Path>) -> Place {
    if folder.trim().is_empty() {
        return Place::NoFolder;
    }
    let project = project_of(folder);
    let path = Path::new(&project);
    let shared_in_home = home.is_some_and(|home| {
        path == home || SHARED_IN_HOME.iter().any(|name| path == home.join(name))
    });
    if project.is_empty() || shared_in_home {
        return Place::Shared;
    }
    let in_repository = path
        .ancestors()
        // A `.git` in the home folder or above it is no project's repository.
        .filter(|above| home.is_none_or(|home| !home.starts_with(above)))
        .any(|above| above.join(".git").exists());
    let under_home = home.is_some_and(|home| path.starts_with(home));
    if in_repository {
        Place::Repository
    } else if !under_home && TEMPORARY.iter().any(|t| path.starts_with(t)) {
        Place::Shared
    } else {
        Place::Plain
    }
}

/// The name of the worktree folder a working folder is in, if it is in one.
#[must_use]
pub fn worktree_of(folder: &str) -> Option<String> {
    let path = normalized(folder);
    worktree_ending(&path).map(|(_, name)| name.to_owned())
}

/// What to call each of the projects: its last part, and for projects with one name as many
/// more parts as it takes to tell them apart; the whole path when that is not enough.
#[must_use]
pub fn project_labels<'a>(projects: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, String> {
    let split = |path: &str| -> Vec<String> {
        path.split('/')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let suffix =
        |parts: &[String], depth: usize| parts[parts.len().saturating_sub(depth)..].join("/");
    let all: BTreeMap<&str, Vec<String>> = projects
        .into_iter()
        .map(|path| (path, split(path)))
        .collect();
    all.iter()
        .map(|(path, parts)| {
            let shown = if parts.is_empty() {
                NO_PROJECT.to_owned()
            } else {
                (1..=parts.len())
                    .map(|depth| suffix(parts, depth))
                    .find(|label| {
                        let depth = label.split('/').count();
                        all.iter()
                            .filter(|(other, _)| *other != path)
                            .all(|(_, theirs)| suffix(theirs, depth) != *label)
                    })
                    .unwrap_or_else(|| (*path).to_owned())
            };
            ((*path).to_owned(), shown)
        })
        .collect()
}

fn is_not_a_ticket(letters: &str) -> bool {
    NOT_TICKETS.contains(&letters)
}

/// Whether an id (as [`ticket_id`] gives it) can be opened in a tracker: its letters are none of
/// the words of [`NOT_LINKED`]. A project of a tracker with keys that carries the letters makes
/// them a key all the same; the caller knows the projects, this does not.
#[must_use]
pub fn is_linkable(id: &str) -> bool {
    let letters = id.split('-').next().unwrap_or_default();
    !NOT_LINKED.contains(&letters) && !is_not_a_ticket(letters)
}

/// Every id in a text, in the order they come. Returns the ids only; the text goes nowhere.
#[must_use]
pub fn tickets_in_text(text: &str) -> Vec<String> {
    ID.captures_iter(text)
        .filter(|found| !is_not_a_ticket(&found[1]))
        .map(|found| found[0].to_owned())
        .collect()
}

/// The id a text is as a whole (`ABC-123`, with spaces around it allowed), or `None` when it is
/// anything else: a word, a link, an id with text around it.
#[must_use]
pub fn ticket_id(text: &str) -> Option<String> {
    let text = text.trim();
    let mut found = tickets_in_text(text);
    (found.len() == 1 && found[0] == text).then(|| found.remove(0))
}

/// The ticket of a task as a label gives it: what [`ticket_id`] reads (`ABC-123`), or the number of
/// an issue of a repository (`#148`, `owner/repo#148`); `None` for anything else.
///
/// Only the form is checked. It says nothing of the tracker the ticket is in: an id of the second
/// kind is not read from a text by rules, and has no address (see
/// [`Findings::ticket_url`](super::findings::Findings::ticket_url)), since which tracker holds `#148`
/// is for whoever names it to say, not for its shape to guess.
#[must_use]
pub fn task_ticket(text: &str) -> Option<String> {
    ticket_id(text).or_else(|| {
        let text = text.trim();
        (text.len() <= MAX_TICKET && ISSUE.is_match(text)).then(|| text.to_owned())
    })
}

/// Every id a name (of a worktree folder or a branch) holds, in order.
#[must_use]
pub fn tickets_in_name(name: &str) -> Vec<String> {
    // In a name an underscore separates words, as a dash does.
    tickets_in_text(&name.replace('_', " "))
}

/// The ticket a name (of a worktree folder or a branch) holds: its first id.
fn ticket_in_name(name: &str) -> Option<String> {
    tickets_in_name(name).into_iter().next()
}

/// Whether a branch name can name work: it is not a default branch.
#[must_use]
pub fn branch_names_work(branch: &str) -> bool {
    !DEFAULT_BRANCHES.contains(&branch)
}

/// The ticket a branch names; none for a default branch or an empty name.
fn ticket_of_branch(branch: &str) -> Option<String> {
    if !branch_names_work(branch) {
        return None;
    }
    ticket_in_name(branch)
}

/// The id named most often, given how many times each is named; none when two share the lead.
#[must_use]
pub fn most_named(counts: &[(String, i64)]) -> Option<String> {
    let top = counts.iter().map(|(_, n)| *n).max().filter(|n| *n > 0)?;
    let mut leaders = counts.iter().filter(|(_, n)| *n == top);
    let (ticket, _) = leaders.next()?;
    leaders.next().is_none().then(|| ticket.clone())
}

/// The ticket of a session: its worktree folder, then its branch, then the id its user names
/// most often. Empty when none is found.
#[must_use]
pub fn ticket_for(folder: &str, branch: &str, named: &[(String, i64)]) -> String {
    worktree_of(folder)
        .and_then(|name| ticket_in_name(&name))
        .or_else(|| ticket_of_branch(branch))
        .or_else(|| most_named(named))
        .unwrap_or_default()
}

/// Whether a session's first and last record are more than a day apart. Its branch is stale by
/// then and the ids it names most are those of many pieces of work, so neither names a ticket.
#[must_use]
pub fn spans_a_day(first: &str, last: &str) -> bool {
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;
    match (
        OffsetDateTime::parse(first, &Rfc3339),
        OffsetDateTime::parse(last, &Rfc3339),
    ) {
        (Ok(first), Ok(last)) => last - first > time::Duration::days(1),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_names_a_ticket_by_a_key_or_by_the_number_of_an_issue() {
        for id in [
            "ABC-123",
            " ABC-123 ",
            "#148",
            "owner/repo#148",
            "Owner-1/my_repo.rs#7",
            "group/subgroup/project#12",
            "a/b/c/d#1",
        ] {
            assert_eq!(task_ticket(id).as_deref(), Some(id.trim()), "{id}");
        }
        for text in [
            "",
            "#",
            "#0",
            "#012",
            "# 148",
            "#148 and more",
            "fix #148",
            "148",
            "owner/repo",
            "owner/repo#",
            "owner/repo#1.5",
            "owner//repo#1",
            "/repo#1",
            "owner/.hidden#1",
            "../repo#1",
            "a/b/c/d/e#1",
            "owner/repo#1234567890123456789",
            "https://github.com/owner/repo/issues/148",
            "owner/repo/issues/148",
            "abc-1",
            "UTF-8",
        ] {
            assert_eq!(task_ticket(text), None, "{text:?}");
        }
        // A ticket is one word of a log of time, which cuts one past `MAX_TICKET`.
        let fits = format!("{}/r#1", "o".repeat(MAX_TICKET - 4));
        assert_eq!(fits.len(), MAX_TICKET);
        assert_eq!(task_ticket(&fits), Some(fits.clone()));
        assert_eq!(task_ticket(&format!("o{fits}")), None);
    }

    #[test]
    fn no_rule_reads_the_number_of_an_issue_from_a_text() {
        // The rules take the ids of a worktree, a branch and the person's words by their key
        // only: a `#148` there may be a color, an anchor or a count.
        assert_eq!(
            tickets_in_text("fix #148 in owner/repo#12, color #fff"),
            Vec::<String>::new()
        );
        assert_eq!(ticket_id("#148"), None);
        assert_eq!(ticket_id("owner/repo#148"), None);
        assert_eq!(tickets_in_name("fix-148-login"), Vec::<String>::new());
    }

    #[test]
    fn a_repository_names_its_project_and_a_plain_or_shared_folder_does_not() {
        let home = std::env::temp_dir().join(format!("place-{}", std::process::id()));
        let repo = home.join("work/shop");
        let plain = home.join("notes/2026-11-04-pending-items");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::create_dir_all(&plain).unwrap();
        // A `.git` in the home folder makes no folder below it a repository.
        std::fs::create_dir_all(home.join(".git")).unwrap();
        let place = |folder: &Path| place_of(folder.to_str().unwrap(), Some(&home));
        assert_eq!(place_of("", Some(&home)), Place::NoFolder);
        assert_eq!(place(&repo), Place::Repository);
        assert_eq!(place(&repo.join("src")), Place::Repository);
        assert_eq!(
            place(&repo.join(".claude/worktrees/ABC-1")),
            Place::Repository
        );
        assert_eq!(place(&plain), Place::Plain);
        assert_eq!(place(&home.join("gone")), Place::Plain);
        assert_eq!(place(&home), Place::Shared);
        assert_eq!(place(&home.join("Downloads")), Place::Shared);
        assert_eq!(place_of("/", Some(&home)), Place::Shared);
        assert_eq!(place_of("/tmp/x", Some(&home)), Place::Shared);
        assert_eq!(place_of("/private/var/folders/ab/T", None), Place::Shared);
        // A repository in a temporary folder is still one.
        assert_eq!(
            place_of(repo.to_str().unwrap(), Some(Path::new("/nobody"))),
            Place::Repository
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_session_spans_a_day_when_its_records_are_more_than_a_day_apart() {
        assert!(spans_a_day("2026-11-10T09:00:00Z", "2026-11-11T09:00:01Z"));
        assert!(!spans_a_day("2026-11-10T09:00:00Z", "2026-11-11T09:00:00Z"));
        assert!(!spans_a_day("2026-11-10T09:00:00Z", "not a time"));
    }

    fn named(pairs: &[(&str, i64)]) -> Vec<(String, i64)> {
        pairs.iter().map(|(t, n)| ((*t).to_owned(), *n)).collect()
    }

    #[test]
    fn the_project_is_the_folder_without_a_worktree_ending() {
        assert_eq!(project_of("/work/app"), "/work/app");
        assert_eq!(project_of("/work/app/"), "/work/app");
        assert_eq!(
            project_of("/work/app/.claude/worktrees/PROJ-1-fix"),
            "/work/app"
        );
        assert_eq!(
            project_of("/work/app/.claude/worktrees/PROJ-1-fix/src/lib"),
            "/work/app"
        );
        assert_eq!(project_of(""), "");
    }

    #[test]
    fn a_windows_path_reads_like_a_unix_one() {
        assert_eq!(
            project_of(r"C:\Users\me\app\.claude\worktrees\PROJ-7-x"),
            "C:/Users/me/app"
        );
        assert_eq!(
            worktree_of(r"C:\Users\me\app\.claude\worktrees\PROJ-7-x").as_deref(),
            Some("PROJ-7-x")
        );
        let labels = project_labels([project_of(r"C:\Users\me\app").as_str()]);
        assert_eq!(labels["C:/Users/me/app"], "app");
    }

    #[test]
    fn projects_with_one_name_show_enough_of_the_path() {
        let labels = project_labels(["/a/x/app", "/b/y/app", "/a/x/tool", "/c/z/app"]);
        assert_eq!(labels["/a/x/tool"], "tool");
        assert_eq!(labels["/a/x/app"], "x/app");
        assert_eq!(labels["/b/y/app"], "y/app");
        assert_eq!(labels["/c/z/app"], "z/app");
        let deep = project_labels(["/a/same/app", "/b/same/app"]);
        assert_eq!(deep["/a/same/app"], "a/same/app");
        assert_eq!(deep["/b/same/app"], "b/same/app");
        assert_eq!(project_labels([""])[""], NO_PROJECT);
        // A path that is the end of another one keeps the whole path, so the two differ.
        let ends = project_labels(["/x/app", "/a/x/app"]);
        assert_eq!(ends["/x/app"], "/x/app");
        assert_eq!(ends["/a/x/app"], "a/x/app");
    }

    #[test]
    fn a_worktree_folder_gives_its_ticket() {
        assert_eq!(
            ticket_for("/w/app/.claude/worktrees/PROJ-12-fix-it", "master", &[]),
            "PROJ-12"
        );
        assert_eq!(
            ticket_for("/w/app/.claude/worktrees/fix-PROJ-9", "PROJ-77", &[]),
            "PROJ-9"
        );
        // The worktree wins over the branch and the text.
        assert_eq!(
            ticket_for(
                "/w/app/.claude/worktrees/AB-1-x",
                "CD-2",
                &named(&[("EF-3", 9)])
            ),
            "AB-1"
        );
    }

    #[test]
    fn a_branch_that_names_no_work_gives_nothing_and_the_text_decides() {
        for branch in ["main", "master", "develop", "HEAD", ""] {
            assert_eq!(ticket_of_branch(branch), None, "{branch}");
            assert_eq!(
                ticket_for("/w/app", branch, &named(&[("EF-3", 2), ("GH-4", 1)])),
                "EF-3"
            );
        }
        assert_eq!(ticket_for("/w/app", "feature/PROJ-5-x", &[]), "PROJ-5");
        assert_eq!(ticket_for("/w/app", "feature-PROJ-5", &[]), "PROJ-5");
        assert_eq!(
            ticket_for("/w/app", "feature/AB-12_fix-login", &[]),
            "AB-12"
        );
        assert_eq!(ticket_for("/w/app", "master", &[]), "");
    }

    #[test]
    fn names_in_lower_case_hold_no_ticket() {
        for name in [
            "feature-123",
            "fix-1",
            "release-2026-01",
            "node-18.x",
            "proj-5-x",
        ] {
            assert_eq!(ticket_in_name(name), None, "{name}");
        }
        assert_eq!(
            ticket_for("/w/app/.claude/worktrees/feature-123", "AB-4", &[]),
            "AB-4"
        );
    }

    #[test]
    fn a_tie_gives_none() {
        assert_eq!(most_named(&named(&[("AB-1", 2), ("CD-2", 2)])), None);
        assert_eq!(
            most_named(&named(&[("AB-1", 3), ("CD-2", 2)])).as_deref(),
            Some("AB-1")
        );
        assert_eq!(most_named(&[]), None);
    }

    #[test]
    fn words_that_are_not_tickets_give_none() {
        for text in [
            "UTF-8",
            "SHA-256",
            "CVE-2026-1234",
            "see TLS-1 and HTTP-2 for GPT-4",
        ] {
            assert!(tickets_in_text(text).is_empty(), "{text}");
        }
        assert_eq!(ticket_of_branch("UTF-8-fix"), None);
        assert_eq!(
            ticket_for("/w/.claude/worktrees/SHA-256-x", "ISO-1", &[]),
            ""
        );
    }

    #[test]
    fn an_id_is_a_whole_word_of_capitals() {
        assert_eq!(
            tickets_in_text("Fix AB-12, then (CD-3) and AB-12 again."),
            vec!["AB-12", "CD-3", "AB-12"]
        );
        assert!(tickets_in_text("ab-12 A-1 ABCDEFGHIJK-1 xAB-1 AB-1x AB- AB-x").is_empty());
        assert_eq!(tickets_in_text("ABCDEFGHIJ-10"), vec!["ABCDEFGHIJ-10"]);
        // The ends of a word: a dash, a dot or a bracket end it, an underscore does not.
        assert_eq!(
            tickets_in_text("PROJ-12-3 PROJ-1.5 [PROJ-2]"),
            vec!["PROJ-12", "PROJ-1", "PROJ-2"]
        );
        assert!(tickets_in_text("PROJ-1_2 foo_PROJ-1").is_empty());
        // A long number stays whole, and a letter after it is not a word end.
        let longest = format!("AB-{}", "7".repeat(18));
        assert_eq!(tickets_in_text(&longest), vec![longest.clone()]);
        assert!(tickets_in_text(&format!("{longest}7")).is_empty());
        assert!(tickets_in_text(&format!("AB-{}", "7".repeat(5000))).is_empty());
        assert!(tickets_in_text(&format!("{longest}x")).is_empty());
        // The word ends are ASCII: text glued to an id in a script without spaces still has it.
        assert_eq!(tickets_in_text("修复AB-123问题"), vec!["AB-123"]);
    }
}
