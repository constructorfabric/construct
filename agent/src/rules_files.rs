//! The rules the person's agents keep, copied as plain text into the run's folder, next to the
//! session files: `history/rules`.
//!
//! What is copied: the user-level `CLAUDE.md` and `AGENTS.md`, the skills and the `memory` folders
//! of Claude Code, and the `CLAUDE.md`, `AGENTS.md` and skills of each repository named in
//! `history/folders.json`. Files are only read: no program is run, and nothing is written into the
//! folders of Claude Code or Codex. What looks like a secret is hidden as in the session files.
//!
//! The copies live as long as the session files do: `history` is removed with them.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::ipc::absolute_env_path;
use crate::session_files::mask_secrets;
use crate::workspace::{Error, Workspace};

/// The folder of the copies, inside the workspace.
pub const RULES_DIR: &str = "history/rules";
/// The list of the copies and where each came from, inside the workspace.
pub const RULES_INDEX: &str = "history/rules/index.json";

/// The most of one file that is read.
const MAX_FILE: u64 = 256 * 1024;
/// The most files copied in a run.
const MAX_FILES: usize = 400;
/// The most bytes copied in a run.
const MAX_BYTES: u64 = 8 << 20;
/// How deep below a skill or memory folder files are looked for.
const MAX_DEPTH: usize = 3;
/// The extensions of the files copied from a skill or memory folder.
const TEXT_EXTENSIONS: [&str; 3] = ["md", "markdown", "txt"];

/// Where the person's agents keep their state.
#[derive(Clone, Debug)]
pub struct Roots {
    /// The folder of the user's Claude Code: `$CLAUDE_CONFIG_DIR` or `~/.claude`.
    pub claude: PathBuf,
    /// The folder of the user's Codex: `$CODEX_HOME` or `~/.codex`.
    pub codex: PathBuf,
    /// Whether the person lets Claude Code's files be read (as for its sessions).
    pub claude_on: bool,
    /// Whether the person lets Codex's files be read.
    pub codex_on: bool,
}

impl Roots {
    /// The folders for `home`, as the environment names them.
    #[must_use]
    pub fn in_home(home: &Path) -> Self {
        Self {
            claude: absolute_env_path("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")),
            codex: absolute_env_path("CODEX_HOME").unwrap_or_else(|| home.join(".codex")),
            claude_on: true,
            codex_on: true,
        }
    }

    /// The folders of this machine's user; `None` when `HOME` is not set.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        absolute_env_path("HOME").map(|home| Self::in_home(&home))
    }
}

#[derive(Serialize)]
struct Entry {
    /// The workspace path of the copy.
    copy: String,
    /// `user` or `repository`.
    scope: &'static str,
    /// `claude-code` or `codex`: the switch that allowed the copy.
    tool: &'static str,
    /// `rules`, `skill` or `memory`.
    kind: &'static str,
    /// The folder of the repository, or empty for a user file.
    folder: String,
    /// Where the file was read from.
    original: String,
}

#[derive(Serialize)]
struct Index {
    /// True when a limit or a write error stopped the copy, so some files are not here.
    truncated: bool,
    files: Vec<Entry>,
}

/// What one run copies, and the limits it keeps.
struct Copier<'a> {
    workspace: &'a Workspace,
    entries: Vec<Entry>,
    bytes: u64,
    truncated: bool,
    /// The real paths already copied, so the same file is copied once.
    seen: HashSet<PathBuf>,
    /// The destinations used, so two files never share one.
    used: HashSet<String>,
    /// The real path of the repository being copied: a file must stay inside it.
    within: Option<PathBuf>,
}

/// Copies the rules files into `history/rules` and lists them in `history/rules/index.json`.
/// `folders` are the working folders of the sessions. Returns the workspace paths of the copies.
///
/// # Errors
/// The workspace cannot be written.
pub fn write(
    workspace: &Workspace,
    roots: &Roots,
    folders: &[String],
) -> Result<Vec<String>, Error> {
    let mut job = Copier {
        workspace,
        entries: Vec::new(),
        bytes: 0,
        truncated: false,
        seen: HashSet::new(),
        used: HashSet::new(),
        within: None,
    };
    // A failure midway still leaves an index that says the copy is not whole.
    let done = copy_all(&mut job, roots, folders);
    if done.is_err() {
        job.truncated = true;
    }
    let copies: Vec<String> = job.entries.iter().map(|e| e.copy.clone()).collect();
    let json = serde_json::to_string_pretty(&Index {
        truncated: job.truncated,
        files: job.entries,
    })
    .map_err(|_| Error::NotText)?;
    workspace.write(RULES_INDEX, &json)?;
    done?;
    Ok(copies)
}

/// Copies the repositories' files first, then the user's.
fn copy_all(job: &mut Copier<'_>, roots: &Roots, folders: &[String]) -> Result<(), Error> {
    for (n, folder) in folders.iter().enumerate() {
        let path = Path::new(folder);
        if !path.is_absolute() {
            continue;
        }
        job.within = path.canonicalize().ok();
        if job.within.is_none() {
            continue;
        }
        let into = format!("{RULES_DIR}/repositories/{:03}-{}", n + 1, plain(folder));
        for (name, tool, on) in [
            ("CLAUDE.md", "claude-code", roots.claude_on),
            ("AGENTS.md", "codex", roots.codex_on),
        ] {
            if on {
                job.file(
                    &path.join(name),
                    &format!("{into}/{name}"),
                    ("repository", tool, "rules", folder),
                )?;
            }
        }
        if !roots.claude_on {
            continue;
        }
        job.file(
            &path.join(".claude").join("CLAUDE.md"),
            &format!("{into}/dot-claude/CLAUDE.md"),
            ("repository", "claude-code", "rules", folder),
        )?;
        job.tree(
            &path.join(".claude").join("skills"),
            &format!("{into}/dot-claude/skills"),
            ("repository", "claude-code", "skill", folder),
            0,
        )?;
    }
    job.within = None;
    let user_dir = format!("{RULES_DIR}/user");
    if roots.claude_on {
        job.file(
            &roots.claude.join("CLAUDE.md"),
            &format!("{user_dir}/claude-code/CLAUDE.md"),
            ("user", "claude-code", "rules", ""),
        )?;
        job.tree(
            &roots.claude.join("skills"),
            &format!("{user_dir}/claude-code/skills"),
            ("user", "claude-code", "skill", ""),
            0,
        )?;
        job.memory(
            &roots.claude.join("projects"),
            &format!("{user_dir}/claude-code"),
        )?;
    }
    if roots.codex_on {
        job.file(
            &roots.codex.join("AGENTS.md"),
            &format!("{user_dir}/codex/AGENTS.md"),
            ("user", "codex", "rules", ""),
        )?;
        job.tree(
            &roots.codex.join("skills"),
            &format!("{user_dir}/codex/skills"),
            ("user", "codex", "skill", ""),
            0,
        )?;
    }
    Ok(())
}

type Label<'a> = (&'static str, &'static str, &'static str, &'a str);

impl Copier<'_> {
    /// Copies one file when it is a readable text file and the limits allow.
    fn file(&mut self, from: &Path, to: &str, label: Label<'_>) -> Result<(), Error> {
        // Once the limits stopped the copy, nothing more is opened.
        if self.truncated {
            return Ok(());
        }
        // The real path: a link out of the repository is not a rule of it, and one file is
        // copied once however many ways lead to it.
        let Ok(real) = from.canonicalize() else {
            return Ok(());
        };
        if self
            .within
            .as_ref()
            .is_some_and(|root| !real.starts_with(root))
            || self.seen.contains(&real)
        {
            return Ok(());
        }
        let Some(text) = read_text(from) else {
            return Ok(());
        };
        // Only a file that would have been copied counts against the limits.
        if self.entries.len() >= MAX_FILES || self.bytes >= MAX_BYTES {
            self.truncated = true;
            return Ok(());
        }
        self.seen.insert(real);
        let mut dest = to.to_owned();
        let mut n = 1;
        while !self.used.insert(dest.clone()) {
            n += 1;
            // The counter goes before the extension of the file name, not of a folder.
            let (dir, name) = to.rsplit_once('/').map_or(("", to), |(d, f)| (d, f));
            let name = match name.rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() => format!("{stem}-{n}.{ext}"),
                _ => format!("{name}-{n}"),
            };
            dest = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
        }
        let to = dest.as_str();
        let text = mask_secrets(&text.replace('\0', ""));
        self.workspace.write(to, &text)?;
        self.bytes += text.len() as u64;
        let (scope, tool, kind, folder) = label;
        self.entries.push(Entry {
            copy: to.to_owned(),
            scope,
            tool,
            kind,
            folder: mask_secrets(folder),
            original: mask_secrets(&from.display().to_string()),
        });
        Ok(())
    }

    /// Copies the text files below `from`, to the same relative place below `to`.
    fn tree(&mut self, from: &Path, to: &str, label: Label<'_>, depth: usize) -> Result<(), Error> {
        for (path, name, is_dir) in children(from) {
            let name = plain(&name);
            if is_dir {
                if depth < MAX_DEPTH {
                    self.tree(&path, &format!("{to}/{name}"), label, depth + 1)?;
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| TEXT_EXTENSIONS.iter().any(|t| e.eq_ignore_ascii_case(t)))
            {
                self.file(&path, &format!("{to}/{name}"), label)?;
            }
        }
        Ok(())
    }

    /// Copies the `memory` folder of each project of Claude Code, which is
    /// `<projects>/<project>/memory`.
    fn memory(&mut self, projects: &Path, to: &str) -> Result<(), Error> {
        for (path, name, is_dir) in children(projects) {
            if is_dir {
                self.tree(
                    &path.join("memory"),
                    &format!("{to}/memory/{}", plain(&name)),
                    ("user", "claude-code", "memory", ""),
                    1,
                )?;
            }
        }
        Ok(())
    }
}

/// The entries of a folder in name order: the path, the name and whether it is a folder. A link
/// is followed once, to a file or a folder, and one that leads nowhere is left out.
fn children(dir: &Path) -> Vec<(PathBuf, String, bool)> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<_> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = fs::metadata(entry.path()).ok()?;
            Some((
                entry.path(),
                entry.file_name().to_string_lossy().into_owned(),
                meta.is_dir(),
            ))
        })
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// The text of a regular file of up to [`MAX_FILE`] bytes; `None` when it is longer, is not UTF-8
/// or cannot be read. Not blocking, so that a named pipe in its place cannot hold the run.
fn read_text(path: &Path) -> Option<String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_FILE).read_to_string(&mut text).ok()?;
    Some(text)
}

/// A name part of a copy: plain characters only, and short.
fn plain(part: &str) -> String {
    let clean: String = part
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    // A name of dots only would lead out of its folder.
    if clean.is_empty() || clean.chars().all(|c| c == '.') {
        "_".to_owned()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    static NEXT: AtomicU32 = AtomicU32::new(0);

    struct Temp(PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp() -> Temp {
        let dir = std::env::temp_dir().join(format!(
            "rules-files-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn the_rules_of_a_home_land_in_the_run_folder() {
        let dir = temp();
        let home = dir.0.join("home");
        let repo = dir.0.join("repo");
        let claude = home.join(".claude");
        put(&claude.join("CLAUDE.md"), "Answer briefly.\n");
        put(&repo.join("AGENTS.md"), "Run the tests first.\n");
        put(
            &claude.join("skills/review/SKILL.md"),
            "Review: use token=abc123def456 to log in.\n",
        );
        put(
            &claude.join("projects/-repo/memory/MEMORY.md"),
            "- likes tabs\n",
        );
        put(
            &claude.join("projects/-repo/session.jsonl"),
            "{\"not\":\"copied\"}",
        );
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let roots = Roots {
            claude: claude.clone(),
            codex: home.join(".codex"),
            claude_on: true,
            codex_on: true,
        };

        let copies = write(&workspace, &roots, &[repo.display().to_string()]).unwrap();

        let read = |ends: &str| {
            let path = copies.iter().find(|c| c.ends_with(ends)).unwrap();
            workspace.read_whole(path, 1 << 20).unwrap()
        };
        assert_eq!(read("claude-code/CLAUDE.md"), "Answer briefly.\n");
        assert_eq!(read("AGENTS.md"), "Run the tests first.\n");
        assert_eq!(read("MEMORY.md"), "- likes tabs\n");
        let skill = read("review/SKILL.md");
        assert!(skill.contains("[secret removed]") && !skill.contains("abc123def456"));
        assert_eq!(copies.len(), 4, "{copies:?}");
        assert!(copies.iter().all(|c| c.starts_with(RULES_DIR)));
        let index = workspace.read_whole(RULES_INDEX, 1 << 20).unwrap();
        assert!(
            index.contains("\"kind\": \"memory\"") && index.contains("\"scope\": \"repository\"")
        );
        // The person's own folders are as they were.
        assert_eq!(
            fs::read_to_string(claude.join("CLAUDE.md")).unwrap(),
            "Answer briefly.\n"
        );
        assert_eq!(fs::read_dir(&claude).unwrap().count(), 3);
    }

    #[test]
    fn a_home_with_no_rules_gives_an_empty_list() {
        let dir = temp();
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let nobody = dir.0.join("nobody");
        let roots = Roots {
            claude: nobody.join(".claude"),
            codex: nobody.join(".codex"),
            claude_on: true,
            codex_on: true,
        };
        let copies = write(
            &workspace,
            &roots,
            &["relative/folder".into(), "/gone".into()],
        )
        .unwrap();
        assert!(copies.is_empty());
    }

    #[test]
    fn a_file_that_is_too_long_or_not_text_is_left_out() {
        let dir = temp();
        let repo = dir.0.join("repo");
        put(&repo.join("CLAUDE.md"), &"x".repeat(300_000));
        fs::write(repo.join("AGENTS.md"), [0xff, 0xfe, 0x00]).unwrap();
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let nobody = dir.0.join("nobody");
        let roots = Roots {
            claude: nobody.join(".claude"),
            codex: nobody.join(".codex"),
            claude_on: true,
            codex_on: true,
        };
        let copies = write(&workspace, &roots, &[repo.display().to_string()]).unwrap();
        assert!(copies.is_empty(), "{copies:?}");
    }

    #[test]
    fn a_link_out_of_the_repository_a_twin_name_and_a_tool_that_is_off() {
        let dir = temp();
        let repo = dir.0.join("repo");
        let secret = dir.0.join("private.md");
        put(&secret, "private\n");
        fs::create_dir_all(&repo).unwrap();
        std::os::unix::fs::symlink(&secret, repo.join("CLAUDE.md")).unwrap();
        put(&repo.join("AGENTS.md"), "own\n");
        let claude = dir.0.join("c");
        put(&claude.join("skills/a/\u{43f}.md"), "one\n");
        put(&claude.join("skills/a/\u{44f}.md"), "two\n");
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let mut roots = Roots {
            claude,
            codex: dir.0.join("x"),
            claude_on: true,
            codex_on: true,
        };
        let folders = [repo.display().to_string()];
        let copies = write(&workspace, &roots, &folders).unwrap();
        assert_eq!(copies.len(), 3, "{copies:?}");
        assert!(
            copies
                .iter()
                .all(|c| !c.ends_with("repositories/CLAUDE.md"))
        );
        let texts: Vec<String> = copies
            .iter()
            .map(|c| workspace.read_whole(c, 1 << 20).unwrap())
            .collect();
        assert!(!texts.iter().any(|t| t == "private\n"));
        assert!(texts.iter().any(|t| t == "one\n") && texts.iter().any(|t| t == "two\n"));
        let index: serde_json::Value =
            serde_json::from_str(&workspace.read_whole(RULES_INDEX, 1 << 20).unwrap()).unwrap();
        assert_eq!(index["truncated"], false);
        assert_eq!(index["files"].as_array().unwrap().len(), 3);
        roots.claude_on = false;
        let copies = write(&workspace, &roots, &folders).unwrap();
        assert_eq!(copies.len(), 1, "{copies:?}");
    }

    fn roots(dir: &Path, claude_on: bool, codex_on: bool) -> Roots {
        Roots {
            claude: dir.join("c"),
            codex: dir.join("x"),
            claude_on,
            codex_on,
        }
    }

    #[test]
    fn each_repository_file_follows_its_own_tool_and_the_index_names_it() {
        let dir = temp();
        let repo = dir.0.join("repo");
        put(&repo.join("CLAUDE.md"), "claude\n");
        put(&repo.join("AGENTS.md"), "codex\n");
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let folders = [repo.display().to_string()];
        for (claude_on, codex_on, want) in [(true, false, "claude\n"), (false, true, "codex\n")] {
            let copies = write(&workspace, &roots(&dir.0, claude_on, codex_on), &folders).unwrap();
            assert_eq!(copies.len(), 1, "{copies:?}");
            assert_eq!(workspace.read_whole(&copies[0], 1 << 20).unwrap(), want);
        }
        let none = write(&workspace, &roots(&dir.0, false, false), &folders).unwrap();
        assert!(none.is_empty());
        let both = write(&workspace, &roots(&dir.0, true, true), &folders).unwrap();
        assert_eq!(both.len(), 2);
        let index: serde_json::Value =
            serde_json::from_str(&workspace.read_whole(RULES_INDEX, 1 << 20).unwrap()).unwrap();
        let tools: Vec<&str> = index["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["tool"].as_str().unwrap())
            .collect();
        assert_eq!(tools, ["claude-code", "codex"]);
    }

    #[test]
    fn a_linked_folder_out_of_the_repository_a_repeat_and_the_cap() {
        let dir = temp();
        let repo = dir.0.join("repo");
        let outside = dir.0.join("outside");
        put(&outside.join("secret.md"), "private\n");
        fs::create_dir_all(repo.join(".claude")).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join(".claude/skills")).unwrap();
        put(&repo.join("CLAUDE.md"), "own\n");
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        // The same folder twice, and a link to it: one copy.
        let link = dir.0.join("link");
        std::os::unix::fs::symlink(&repo, &link).unwrap();
        let folders = [
            repo.display().to_string(),
            repo.display().to_string(),
            link.display().to_string(),
        ];
        let copies = write(&workspace, &roots(&dir.0, true, true), &folders).unwrap();
        assert_eq!(copies.len(), 1, "{copies:?}");

        // More files than the cap: the copy stops and says so.
        let many = dir.0.join("many");
        for i in 0..=MAX_FILES {
            put(&many.join(format!("c/skills/s/{i}.md")), "x\n");
        }
        let all = roots(&dir.0.join("many"), true, false);
        let copies = write(&workspace, &all, &[]).unwrap();
        assert_eq!(copies.len(), MAX_FILES);
        let index: serde_json::Value =
            serde_json::from_str(&workspace.read_whole(RULES_INDEX, 1 << 20).unwrap()).unwrap();
        assert_eq!(index["truncated"], true);
    }

    #[test]
    fn a_twin_name_keeps_its_extension() {
        let dir = temp();
        let claude = dir.0.join("c");
        put(&claude.join("skills/a/\u{43f}.md"), "one\n");
        put(&claude.join("skills/a/\u{44f}.md"), "two\n");
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let copies = write(&workspace, &roots(&dir.0, true, false), &[]).unwrap();
        assert_eq!(copies.len(), 2, "{copies:?}");
        assert!(
            copies
                .iter()
                .all(|c| Path::new(c).extension().is_some_and(|e| e == "md")),
            "{copies:?}"
        );
    }

    #[test]
    fn a_write_that_fails_midway_still_leaves_an_index_marked_truncated() {
        let dir = temp();
        let claude = dir.0.join("c");
        put(&claude.join("CLAUDE.md"), "first\n");
        put(&claude.join("skills/a/SKILL.md"), "second\n");
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        // A copy of the user's CLAUDE.md lands first; make the skill's destination a folder.
        let probe = write(&workspace, &roots(&dir.0, true, false), &[]).unwrap();
        let skill = probe.iter().find(|c| c.contains("skill")).unwrap().clone();
        workspace.remove_all("history").unwrap();
        workspace.write(&format!("{skill}/x"), "x").unwrap();
        let err = write(&workspace, &roots(&dir.0, true, false), &[]);
        assert!(err.is_err());
        let index: serde_json::Value =
            serde_json::from_str(&workspace.read_whole(RULES_INDEX, 1 << 20).unwrap()).unwrap();
        assert_eq!(index["truncated"], true);
        assert!(!index["files"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_file_that_is_not_copied_after_the_cap_does_not_mark_the_copy_truncated() {
        let dir = temp();
        // Exactly the cap of copyable files, then one that is not text and a repeat by link.
        for i in 0..MAX_FILES {
            put(&dir.0.join(format!("c/skills/s/{i:04}.md")), "x\n");
        }
        fs::write(dir.0.join("c/skills/s/zzzz.md"), [0xff, 0xfe, 0x00]).unwrap();
        std::os::unix::fs::symlink(
            dir.0.join("c/skills/s/0000.md"),
            dir.0.join("c/skills/s/zzzz-link.md"),
        )
        .unwrap();
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let copies = write(&workspace, &roots(&dir.0, true, false), &[]).unwrap();
        assert_eq!(copies.len(), MAX_FILES);
        let index: serde_json::Value =
            serde_json::from_str(&workspace.read_whole(RULES_INDEX, 1 << 20).unwrap()).unwrap();
        assert_eq!(index["truncated"], false);
    }

    #[test]
    fn the_counter_goes_into_the_file_name_not_a_dotted_folder() {
        let dir = temp();
        put(&dir.0.join("one"), "1\n");
        put(&dir.0.join("two"), "2\n");
        let workspace = Workspace::open(&dir.0.join("data")).unwrap();
        let mut job = Copier {
            workspace: &workspace,
            entries: Vec::new(),
            bytes: 0,
            truncated: false,
            seen: HashSet::new(),
            used: HashSet::new(),
            within: None,
        };
        let label = ("user", "claude-code", "rules", "");
        job.file(&dir.0.join("one"), "001-my.repo/README", label)
            .unwrap();
        job.file(&dir.0.join("two"), "001-my.repo/README", label)
            .unwrap();
        let copies: Vec<&str> = job.entries.iter().map(|e| e.copy.as_str()).collect();
        assert_eq!(copies, ["001-my.repo/README", "001-my.repo/README-2"]);
    }
}
