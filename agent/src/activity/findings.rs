//! What the setup session found out about the user's work, as far as it changes how a session is
//! assigned: which folder belongs to which project of which tracker, and the groupings that suit
//! their work. With nothing found, a session is assigned by the plain rules of [`assign`].
//!
//! * An id still has to look like an id to [`assign`] (capital letters, a dash, digits, and not a
//!   word such as `ISO`). Of those, a session in a folder tied to a tracker takes the ids whose
//!   key is a project of that tracker; an id whose key belongs to another tracker is left out.
//! * A folder is tied to a project by a name in the `folders` of a mapping, or, when a mapping
//!   names no folder, by the name of the repository (the first such mapping wins). A name matches
//!   the end of the folder path, whole parts only, so a subfolder of a tied folder is not tied.
//! * A session belongs to the first grouping that lists its project (by the key, the label or
//!   the folder name).
//! * A ticket of the shape `KEY-12` opens at the address of the one tracker of the findings whose
//!   product has ids of that shape and which has an address ([`Findings::ticket_url`]); with none
//!   such tracker, or two, it has no address.

use std::collections::BTreeSet;

use serde_json::Value;

use super::assign;

/// What a report calls the sessions that belong to no grouping.
pub const NO_GROUP: &str = "No group";

/// A project of a tracker and the folders that belong to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mapping {
    pub tracker: String,
    pub project: String,
    pub repository: String,
    pub folders: Vec<String>,
}

/// A task tracker the person works with: where its tickets can be opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracker {
    pub name: String,
    pub kind: String,
    /// The address of the tracker, empty when the files did not show one.
    pub url: String,
}

/// The product a tracker is of, as far as its kind or the host of its address say. A ticket is
/// opened by an address only in a product whose ids are of the shape `KEY-12` (see
/// [`Product::keyed`]); the issues of a GitHub or GitLab are numbers, which a key does not name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Product {
    YouTrack,
    Jira,
    Linear,
    GitHub,
    GitLab,
}

impl Product {
    /// The products the words of `text` name. Whole words only: `linear` in `linear-team` or in
    /// `Linear algebra` is a word, `nonlinear` is not.
    fn named_in(text: &str) -> Vec<Self> {
        let mut found = Vec::new();
        for word in text.split(|c: char| !c.is_alphanumeric()) {
            let product = match word.to_ascii_lowercase().as_str() {
                "youtrack" => Self::YouTrack,
                "jira" => Self::Jira,
                "linear" => Self::Linear,
                "github" => Self::GitHub,
                "gitlab" => Self::GitLab,
                _ => continue,
            };
            if !found.contains(&product) {
                found.push(product);
            }
        }
        found
    }

    /// Whether its tickets are ids of a project of its own (`KEY-12`), where the issues of a GitHub
    /// or GitLab repository are plain numbers that a key only names by the person's own habit.
    fn keyed(self) -> bool {
        matches!(self, Self::YouTrack | Self::Jira | Self::Linear)
    }

    /// The address of the ticket `id` in the tracker at `base`, in the form of its product; `None`
    /// for a product whose issues are numbers, which an id of the shape `KEY-12` is not.
    fn address(self, base: &str, id: &str) -> Option<String> {
        match self {
            Self::YouTrack | Self::Linear => Some(format!("{base}/issue/{id}")),
            Self::Jira => Some(format!("{base}/browse/{id}")),
            Self::GitHub | Self::GitLab => None,
        }
    }
}

impl Tracker {
    /// The product of the tracker: the one its kind names (`GitHub Issues`), or, when its kind
    /// names none, the one the host of its own address names (`youtrack.example.com`). Its name is
    /// free text and says nothing. Two products named leave none.
    fn product(&self) -> Option<Product> {
        let one = |found: Vec<Product>| match found.as_slice() {
            [product] => Some(*product),
            _ => None,
        };
        let by_kind = Product::named_in(&self.kind);
        if !by_kind.is_empty() {
            return one(by_kind);
        }
        let url = url::Url::parse(&self.url).ok()?;
        one(Product::named_in(url.host_str()?))
    }
}

/// What stands inside the brackets of a text: `PLAT` in `Platform migration (PLAT)`.
fn bracketed(text: &str) -> impl Iterator<Item = &str> {
    text.split(['(', '['])
        .skip(1)
        .filter_map(|rest| rest.split([')', ']']).next())
        .map(str::trim)
}

/// The first word of a name: `PLAT` in `PLAT Platform`.
fn first_word(name: &str) -> Option<&str> {
    name.split(|c: char| !c.is_alphanumeric())
        .find(|word| !word.is_empty())
}

/// Whether the name of a project carries `key`: it starts with it as a word (`PLAT Platform`) or
/// has it in brackets (`Platform migration (PLAT)`).
fn project_names(project: &str, key: &str) -> bool {
    !key.is_empty()
        && (first_word(project).is_some_and(|word| word.eq_ignore_ascii_case(key))
            || bracketed(project).any(|inside| inside.eq_ignore_ascii_case(key)))
}

/// A named set of projects that belong together: the work of one client, one course, one topic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub projects: Vec<String>,
}

/// What the setup found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    trackers: Vec<Tracker>,
    mappings: Vec<Mapping>,
    collections: Vec<Collection>,
    tasks: super::tasks::Tasks,
}

/// What the findings say about one session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assigned {
    /// The project of the session: its working folder without a worktree ending.
    pub project: String,
    /// The ticket, empty when the session has none.
    pub ticket: String,
    /// What a report calls the project of the tracker the folder is tied to, empty when it is
    /// tied to none.
    pub area: String,
    /// The grouping the session belongs to, empty when it belongs to none.
    pub collection: String,
}

pub(crate) fn text(value: &Value, member: &str) -> String {
    value
        .get(member)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

pub(crate) fn list(value: &Value, member: &str) -> Vec<String> {
    value
        .get(member)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The address of a tracker as the links are made from it: a web address with no credentials,
/// query or fragment, without a trailing `/` or the `.git` of a repository. Empty for anything else.
fn web_address(address: &str) -> String {
    let Ok(mut url) = url::Url::parse(address) else {
        return String::new();
    };
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return String::new();
    }
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).to_owned();
    url.set_path(&path);
    url.as_str().trim_end_matches('/').to_owned()
}

/// A path with `\` read as `/`, without a trailing separator.
fn normalized(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

/// Whether `name` is the end of `path`, whole parts only: `shop` and `team/shop` end
/// `/w/team/shop`, `hop` does not.
fn ends_with_parts(path: &str, name: &str) -> bool {
    let name = normalized(name);
    let name = name.trim_start_matches('/');
    !name.is_empty()
        && (path == name
            || path
                .strip_suffix(name)
                .is_some_and(|rest| rest.ends_with('/')))
}

/// The name of a repository in its address: `git@host:team/shop.git` is `shop`.
fn repository_name(address: &str) -> &str {
    let name = address.trim_end_matches('/');
    let name = name.rsplit(['/', ':']).next().unwrap_or(name);
    name.strip_suffix(".git").unwrap_or(name)
}

impl Findings {
    /// The findings in the text of `findings.json`, or `None` when it is not a JSON object, for
    /// example a file that is half written. An entry that is not what it should be is left out
    /// and the rest is used.
    #[must_use]
    pub fn try_parse(source: &str) -> Option<Self> {
        let root = serde_json::from_str::<Value>(source).ok()?;
        root.is_object().then_some(())?;
        let items = |member: &str| -> Vec<Value> {
            root.get(member)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let mappings = items("mappings")
            .iter()
            .map(|m| Mapping {
                tracker: text(m, "tracker"),
                project: text(m, "project"),
                repository: text(m, "repository"),
                folders: list(m, "folders"),
            })
            // A mapping with no project ties nothing to a tracker.
            .filter(|m| !m.project.is_empty())
            .collect();
        let trackers = items("trackers")
            .iter()
            .map(|t| Tracker {
                name: text(t, "name"),
                kind: text(t, "kind"),
                url: web_address(&text(t, "url")),
            })
            .filter(|t| !t.name.is_empty())
            .collect();
        let collections = items("groupings")
            .iter()
            .map(|g| Collection {
                name: text(g, "name"),
                projects: list(g, "projects"),
            })
            .filter(|g| !g.name.is_empty())
            .collect();
        Some(Self {
            trackers,
            mappings,
            collections,
            tasks: super::tasks::parse(&root),
        })
    }

    /// The tasks the setup named, by tool and session.
    #[must_use]
    pub fn tasks(&self) -> &super::tasks::Tasks {
        &self.tasks
    }

    /// These findings with the tasks of `labels` for the sessions they do not name already, for
    /// those whose tasks hold an activity the list does not ([`super::tasks::is_stale`]): the
    /// labeller asks about those again, and for those the setup named as a whole when the labels
    /// hold the parts of the session ([`super::tasks::has_parts`]): the tasks of a whole session
    /// take every minute of it, hours it may have spent on other work, and the tasks of its parts
    /// take only their own. What the setup labelled otherwise stays as it is.
    #[must_use]
    pub fn with_labels(mut self, labels: super::tasks::Tasks) -> Self {
        for (key, list) in labels {
            match self.tasks.entry(key) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(list);
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    let whole = !super::tasks::has_parts(entry.get());
                    if super::tasks::is_stale(entry.get())
                        || (whole && super::tasks::has_parts(&list))
                    {
                        entry.insert(list);
                    }
                }
            }
        }
        self
    }

    /// These findings without the activity of the tasks that were forgotten: such a task stays, and
    /// counts as not classified.
    #[must_use]
    pub fn without_forgotten(mut self, forgotten: &super::forgotten::Forgotten) -> Self {
        for ((tool, session), list) in &mut self.tasks {
            for task in list.iter_mut() {
                if forgotten.has(tool, session, &task.activity) {
                    task.activity.clear();
                    task.unclear = false;
                }
            }
        }
        self
    }

    /// The `(tool, session)` of the sessions that have a task of this activity, by the letters in
    /// any case.
    #[must_use]
    pub fn sessions_of_activity(&self, activity: &str) -> Vec<(String, String)> {
        let wanted = activity.trim();
        self.tasks
            .iter()
            .filter(|(_, list)| {
                list.iter()
                    .any(|t| !t.activity.is_empty() && t.activity.eq_ignore_ascii_case(wanted))
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// The mapping a folder (as [`assign::project_of`] gives it) is tied to. A named folder beats
    /// a repository name, and a longer name beats a shorter one.
    /// A folder inside a folder of a mapping belongs to that mapping: the folder itself is tried
    /// first, then each folder above it.
    fn mapping_of(&self, project: &str) -> Option<&Mapping> {
        let mut path = normalized(project);
        loop {
            if let Some(found) = self.mapping_at(&path) {
                return Some(found);
            }
            let parent = path.rsplit_once('/')?.0;
            if parent.is_empty() {
                return None;
            }
            path = parent.to_owned();
        }
    }

    /// The mapping a folder is tied to, without looking above it.
    fn mapping_at(&self, path: &str) -> Option<&Mapping> {
        let mut best: Option<(&Mapping, usize)> = None;
        for mapping in &self.mappings {
            for folder in &mapping.folders {
                let len = normalized(folder).len();
                if ends_with_parts(path, folder) && best.is_none_or(|(_, longest)| len > longest) {
                    best = Some((mapping, len));
                }
            }
        }
        if let Some((mapping, _)) = best {
            return Some(mapping);
        }
        let name = path.rsplit('/').next().filter(|n| !n.is_empty())?;
        self.mappings
            .iter()
            .find(|m| m.folders.is_empty() && repository_name(&m.repository) == name)
    }

    /// Whether a project of the tracker `name` can be named by the key it starts with: for a
    /// product whose tickets are ids of their own (`KEY-12`), or one the findings do not know. The
    /// issues of a GitHub or GitLab repository are plain numbers, and a name that starts like a
    /// key says nothing of them.
    fn names_projects_by_key(&self, name: &str) -> bool {
        self.trackers
            .iter()
            .find(|t| t.name == name)
            .and_then(Tracker::product)
            .is_none_or(Product::keyed)
    }

    /// The address that opens a ticket, as far as the findings know it: the id is of the shape
    /// `KEY-12` (a `WEB-4 (alpha)` is read by its first word), and the findings have exactly one
    /// tracker of a product whose ids are of that shape (`YouTrack`, Jira, Linear), and it has an
    /// address. The address is its own, in the form of its product. With none such tracker, with
    /// two, or with one that has no address, the ticket has no address: a wrong link costs more
    /// than none. Two records of one tracker (the same product at the same address) are one, and a
    /// record that names no product (`issue tracker`) is none of them.
    ///
    /// An id of another shape (`#148`, `owner/repo#148`, see [`assign::task_ticket`]) has none: its
    /// shape does not tell which tracker holds it.
    ///
    /// Two kinds of id have none either, unless a tracker with keys has a project the key names
    /// (see [`Findings::trackers_showing`]): one whose key only the projects of a GitHub or GitLab
    /// carry, where it is the number of an issue, which this does not open; and one whose letters
    /// are no key of anyone's tracker (`AES-256`, see [`assign::is_linkable`]).
    #[must_use]
    pub fn ticket_url(&self, ticket: &str) -> String {
        let Some(id) = ticket.split_whitespace().next().and_then(assign::ticket_id) else {
            return String::new();
        };
        let showing = self.trackers_showing(id.split('-').next().unwrap_or_default());
        let of_a_keyed_tracker = showing.iter().any(|name| self.names_projects_by_key(name));
        if !of_a_keyed_tracker && (!showing.is_empty() || !assign::is_linkable(&id)) {
            return String::new();
        }
        let mut keyed: Vec<(Product, &str)> = Vec::new();
        for tracker in &self.trackers {
            if let Some(product) = tracker.product().filter(|product| product.keyed()) {
                let found = (product, tracker.url.as_str());
                if !keyed.contains(&found) {
                    keyed.push(found);
                }
            }
        }
        match keyed.as_slice() {
            [(product, base)] if !base.is_empty() => product.address(base, &id).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// `sessions` with the address of each ticket set, for the ticket of the session and for those of
    /// its tasks (see [`Findings::ticket_url`]).
    pub fn link_tickets(&self, sessions: &mut [super::rules::SessionMinutes]) {
        for session in sessions {
            session.ticket_url = self.ticket_url(&session.ticket);
            for ticket in session.tasks.iter_mut().flat_map(|t| &mut t.tickets) {
                ticket.url = self.ticket_url(&ticket.id);
            }
        }
    }

    /// The trackers that have a project the key `key` names: the project is the key, or, where a
    /// name can carry a key (see [`Findings::names_projects_by_key`]), its name has it.
    fn trackers_showing(&self, key: &str) -> BTreeSet<&str> {
        self.mappings
            .iter()
            .filter(|m| {
                m.project.eq_ignore_ascii_case(key)
                    || (self.names_projects_by_key(&m.tracker) && project_names(&m.project, key))
            })
            .map(|m| m.tracker.as_str())
            .collect()
    }

    /// The trackers that have `prefix` as a project key.
    fn trackers_of_key(&self, prefix: &str) -> BTreeSet<&str> {
        self.mappings
            .iter()
            .filter(|m| m.project.eq_ignore_ascii_case(prefix))
            .map(|m| m.tracker.as_str())
            .collect()
    }

    /// Whether an id belongs to the tracker the session works with, or, when its folder is tied
    /// to none, to any tracker the findings know.
    fn accepts(&self, tracker: Option<&str>, id: &str) -> bool {
        let owners = self.trackers_of_key(id.split('-').next().unwrap_or_default());
        match tracker {
            Some(tracker) => owners.contains(tracker),
            None => !owners.is_empty(),
        }
    }

    /// Whether no tracker of the findings has a project with the key of the id.
    fn unclaimed(&self, id: &str) -> bool {
        self.trackers_of_key(id.split('-').next().unwrap_or_default())
            .is_empty()
    }

    /// What a report calls a ticket: the id, and the tracker after it when two trackers have a
    /// project with the key of the id (see [`Findings::trackers_showing`]). A saved filter names
    /// the ticket as the report shows it.
    fn qualified(&self, tracker: &str, id: &str) -> String {
        let prefix = id.split('-').next().unwrap_or_default();
        if tracker.is_empty() || self.trackers_showing(prefix).len() < 2 {
            id.to_owned()
        } else {
            format!("{id} ({tracker})")
        }
    }

    /// What a report calls a project of a tracker: its key, and the tracker after it when two
    /// trackers have a project with that key (see [`Findings::trackers_showing`]), so the two are
    /// not one row.
    fn area_label(&self, tracker: &str, project: &str) -> String {
        // The project itself is the key, or its name carries one: the same rule as for a ticket.
        let shared = std::iter::once(project)
            .chain(first_word(project))
            .chain(bracketed(project))
            .any(|key| self.trackers_showing(key).len() >= 2);
        if shared {
            format!("{project} ({tracker})")
        } else {
            project.to_owned()
        }
    }

    /// The project, the ticket, the tracker and the grouping of a session, from its working
    /// folder, its branch and how often its user named each id.
    #[must_use]
    pub fn assign(&self, folder: &str, branch: &str, named: &[(String, i64)]) -> Assigned {
        let of_folder = assign::project_of(folder);
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        // A folder that is there, holds no repository and is tied to no project by the findings
        // names none: a session whose only sign of a project is a new folder gives no project. A
        // folder that is gone cannot be looked at, so it keeps the name it had.
        let named_by_folder = !std::path::Path::new(&of_folder).exists()
            || assign::place_of(folder, home.as_deref()) == assign::Place::Repository
            || self.mapping_of(&of_folder).is_some();
        let project = if named_by_folder {
            of_folder.clone()
        } else {
            String::new()
        };
        if self.mappings.is_empty() {
            return Assigned {
                ticket: assign::ticket_for(folder, branch, named),
                collection: self.collection_of(&of_folder, "", ""),
                project,
                ..Assigned::default()
            };
        }
        let mapping = self.mapping_of(&of_folder);
        let tracker = mapping.map(|m| m.tracker.as_str());
        // The ids of the tracker first; then the ids no tracker has a project for, which the
        // findings say nothing about, so the plain rules take them as they are.
        let chain = |keep: &dyn Fn(&str) -> bool| {
            let from_name = |name: &str| {
                assign::tickets_in_name(name)
                    .into_iter()
                    .find(|id| keep(id))
            };
            assign::worktree_of(folder)
                .and_then(|name| from_name(&name))
                .or_else(|| {
                    assign::branch_names_work(branch)
                        .then(|| from_name(branch))
                        .flatten()
                })
                .or_else(|| {
                    let counts: Vec<(String, i64)> =
                        named.iter().filter(|(id, _)| keep(id)).cloned().collect();
                    assign::most_named(&counts)
                })
        };
        let ticket = chain(&|id| self.accepts(tracker, id))
            .or_else(|| chain(&|id| self.unclaimed(id)))
            .unwrap_or_default();
        let tracker = mapping.map(|m| m.tracker.clone()).unwrap_or_default();
        let key = mapping.map(|m| m.project.clone()).unwrap_or_default();
        let area = if key.is_empty() {
            String::new()
        } else {
            self.area_label(&tracker, &key)
        };
        let collection = self.collection_of(&of_folder, &key, &area);
        let ticket = if ticket.is_empty() {
            ticket
        } else {
            self.qualified(&tracker, &ticket)
        };
        Assigned {
            project,
            ticket,
            area,
            collection,
        }
    }

    /// The first grouping that lists the key of the tracker project, its label (`WEB (alpha)`) or
    /// the last part of the folder. A grouping that lists the bare key takes every tracker's
    /// project with it; to tell clients that share a key apart it lists the label or the folders.
    fn collection_of(&self, project: &str, key: &str, label: &str) -> String {
        let last = normalized(project);
        let last = last.rsplit('/').next().unwrap_or_default();
        self.collections
            .iter()
            .find(|c| {
                c.projects.iter().any(|p| {
                    (!key.is_empty() && (p == key || p == label)) || (!last.is_empty() && p == last)
                })
            })
            .map(|c| c.name.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Findings {
        Findings::try_parse(source).unwrap()
    }

    const TEXT: &str = r#"{
        "trackers": [{"name": "alpha"}, {"name": "beta"}],
        "mappings": [
            {"tracker": "alpha", "project": "PLAT", "repository": "git@h:t/shop.git", "folders": ["shop"]},
            {"tracker": "beta", "project": "BLOG", "repository": "git@h:t/blog.git", "folders": []},
            {"tracker": "", "project": "", "repository": "git@h:t/lab.git", "folders": ["lab"]}
        ],
        "groupings": [{"name": "work", "projects": ["PLAT", "BLOG"]}]
    }"#;

    #[test]
    fn a_label_fills_a_session_the_setup_left_out_and_replaces_a_dead_setup_label_only() {
        let found = parse(
            r#"{"tasks": [
                {"tool": "claude", "session": "live", "name": "Size the market", "activity": "Market analysis"},
                {"tool": "claude", "session": "dead", "name": "Plan it", "activity": "Planning"}
            ]}"#,
        );
        let labels = crate::activity::tasks::parse(&serde_json::json!({ "tasks": [
            {"tool": "claude", "session": "live", "name": "Other", "activity": "Development"},
            {"tool": "claude", "session": "dead", "name": "Plan the quarter", "activity": "Roadmap planning"},
            {"tool": "claude", "session": "new", "name": "Fix login", "activity": "Development"}
        ]}));
        let merged = found.with_labels(labels);
        let name = |session: &str| {
            merged.tasks()[&("claude".to_owned(), session.to_owned())][0]
                .name
                .clone()
        };
        assert_eq!(name("live"), "Size the market");
        assert_eq!(name("dead"), "Plan the quarter");
        assert_eq!(name("new"), "Fix login");
    }

    #[test]
    fn labels_of_the_parts_of_a_session_replace_the_setups_label_of_the_whole_of_it() {
        let found = parse(
            r#"{"tasks": [
                {"tool": "claude", "session": "long", "name": "Set up the export", "activity": "Development"},
                {"tool": "claude", "session": "short", "name": "Write the brief", "activity": "Requirements writing"}
            ]}"#,
        );
        let labels = crate::activity::tasks::parse(&serde_json::json!({ "tasks": [
            {"tool": "claude", "session": "long", "name": "Fix the export", "activity": "Development",
             "from": 100, "to": 400},
            {"tool": "claude", "session": "long", "name": "Review the pull requests", "activity": "PM review",
             "from": 400, "to": 900},
            {"tool": "claude", "session": "short", "name": "Other", "activity": "Development"}
        ]}));
        let merged = found.with_labels(labels);
        let names = |session: &str| {
            merged.tasks()[&("claude".to_owned(), session.to_owned())]
                .iter()
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
        };
        // The tasks of the parts hold their own hours; a whole session's task would hold them all.
        assert_eq!(
            names("long"),
            ["Fix the export", "Review the pull requests"]
        );
        assert_eq!(names("short"), ["Write the brief"]);
    }

    #[test]
    fn a_forgotten_activity_leaves_its_tasks_and_a_later_session_keeps_it() {
        use super::super::forgotten::Forgotten;
        let found = parse(
            r#"{"tasks": [
                {"tool": "claude", "session": "old", "name": "Size the market", "activity": "Market analysis"},
                {"tool": "claude", "session": "old", "name": "Fix login", "activity": "Development"},
                {"tool": "claude", "session": "new", "name": "Look at rivals", "activity": "Market analysis"}
            ]}"#,
        );
        let key = |session: &str| ("claude".to_owned(), session.to_owned());
        assert_eq!(
            found.sessions_of_activity("market ANALYSIS"),
            vec![key("new"), key("old")]
        );
        // Forgotten for the session that had it then; the later session is not in it.
        let mut forgotten = Forgotten::default();
        forgotten.add("Market analysis", [key("old")]);
        let after = found.without_forgotten(&forgotten);
        let old = &after.tasks()[&key("old")];
        assert_eq!(old[0].activity_key(), crate::activity::tasks::NO_ACTIVITY);
        assert_eq!(old[0].name, "Size the market");
        assert_eq!(old[1].activity, "Development");
        assert_eq!(after.tasks()[&key("new")][0].activity, "Market analysis");
        assert_eq!(
            after.sessions_of_activity("Market analysis"),
            vec![key("new")]
        );
    }

    #[test]
    fn a_mapping_without_a_project_and_a_file_that_is_not_json_say_nothing() {
        let found = parse(TEXT);
        assert_eq!(found.mappings.len(), 2);
        assert!(Findings::try_parse("not json").is_none());
        assert_eq!(
            parse(r#"{"mappings": "x", "groupings": [1]}"#),
            Findings::default()
        );
    }

    #[test]
    fn a_folder_matches_whole_parts_and_a_repository_name_is_the_fallback() {
        let found = parse(TEXT);
        assert_eq!(found.mapping_of("/w/shop").unwrap().project, "PLAT");
        assert_eq!(found.mapping_of("/w/team/shop").unwrap().project, "PLAT");
        assert!(found.mapping_of("/w/workshop").is_none());
        assert_eq!(found.mapping_of("/w/blog").unwrap().project, "BLOG");
        assert!(found.mapping_of("/w/lab").is_none());
        assert!(found.mapping_of("").is_none());
    }

    #[test]
    fn a_folder_inside_a_mapped_folder_belongs_to_its_mapping() {
        let found = parse(TEXT);
        assert_eq!(found.mapping_of("/w/shop/tasks").unwrap().project, "PLAT");
        assert_eq!(
            found.mapping_of("/w/team/shop/a/b").unwrap().project,
            "PLAT"
        );
        // By the repository name too, and a folder beside a mapped one is not inside it.
        assert_eq!(found.mapping_of("/w/blog/docs").unwrap().project, "BLOG");
        assert!(found.mapping_of("/w/workshop/tasks").is_none());
        assert_eq!(
            found.assign("/w/shop/tasks", "", &[]).area,
            found.assign("/w/shop", "", &[]).area
        );
    }

    #[test]
    fn the_longest_folder_name_wins() {
        let found = parse(
            r#"{"mappings": [
                {"tracker": "a", "project": "ONE", "folders": ["app"]},
                {"tracker": "b", "project": "TWO", "folders": ["client/app"]}
            ]}"#,
        );
        assert_eq!(found.mapping_of("/w/client/app").unwrap().project, "TWO");
        assert_eq!(found.mapping_of("/w/other/app").unwrap().project, "ONE");
    }

    #[test]
    fn two_trackers_with_one_key_are_told_apart_by_the_folder() {
        let found = parse(
            r#"{"mappings": [
                {"tracker": "alpha", "project": "WEB", "folders": ["a-site"]},
                {"tracker": "beta", "project": "WEB", "folders": ["b-site"]}
            ]}"#,
        );
        assert_eq!(
            found.assign("/w/a-site", "WEB-4", &[]).ticket,
            "WEB-4 (alpha)"
        );
        assert_eq!(
            found.assign("/w/b-site", "WEB-4", &[]).ticket,
            "WEB-4 (beta)"
        );
        // The projects are told apart too, so two organizations are two rows.
        assert_eq!(found.assign("/w/a-site", "", &[]).area, "WEB (alpha)");
        assert_eq!(found.assign("/w/b-site", "", &[]).area, "WEB (beta)");
    }

    #[test]
    fn a_tied_session_leaves_the_ids_of_another_tracker() {
        let found = parse(TEXT);
        // The shop is alpha's and its branch names only an id of beta's: no ticket.
        assert_eq!(found.assign("/w/shop", "BLOG-3-x", &[]).ticket, "");
        // The id of its own tracker, named once, beats another tracker's, named more often.
        let named = [("PLAT-12".to_owned(), 5), ("BLOG-3".to_owned(), 1)];
        assert_eq!(found.assign("/w/blog", "main", &named).ticket, "BLOG-3");
        // A key no tracker has is no claim, and the plain rules take the id.
        assert_eq!(found.assign("/w/shop", "ZZ-1-x", &[]).ticket, "ZZ-1");
        // A folder tied to none takes the id of any tracker.
        assert_eq!(found.assign("/w/other", "BLOG-3-x", &[]).ticket, "BLOG-3");
    }

    #[test]
    fn a_grouping_lists_a_key_for_every_tracker_or_a_label_for_one() {
        let found = parse(
            r#"{"mappings": [
                {"tracker": "alpha", "project": "WEB", "folders": ["site-a"]},
                {"tracker": "beta", "project": "WEB", "folders": ["site-b"]}
            ],
            "groupings": [
                {"name": "client a", "projects": ["WEB (alpha)"]},
                {"name": "everyone", "projects": ["WEB"]}
            ]}"#,
        );
        assert_eq!(found.assign("/w/site-a", "", &[]).collection, "client a");
        assert_eq!(found.assign("/w/site-b", "", &[]).collection, "everyone");
    }

    /// A session of `project` with the ticket and the tickets of its tasks, and no address yet.
    fn linked_session(
        project: &str,
        ticket: &str,
        task_tickets: &[&str],
    ) -> super::super::rules::SessionMinutes {
        super::super::rules::SessionMinutes {
            tool: "claude".to_owned(),
            session: format!("{project}{ticket}"),
            project: project.to_owned(),
            ticket: ticket.to_owned(),
            ticket_url: String::new(),
            area: String::new(),
            collection: String::new(),
            tasks: task_tickets
                .iter()
                .map(|ticket| super::super::tasks::Task {
                    tickets: vec![super::super::tasks::TaskTicket {
                        id: (*ticket).to_owned(),
                        url: String::new(),
                    }],
                    ..super::super::tasks::Task::default()
                })
                .collect(),
            unattended: false,
            minutes: Vec::new(),
        }
    }

    /// The trackers of one person, with the names made up: a `YouTrack`, a GitHub and a GitLab with an
    /// address each, and five records the setup wrote that name no product and have no address. The
    /// projects of the `YouTrack` and of the GitLab are named from the same key.
    const MANY_TRACKERS: &str = r#"{"trackers": [
            {"name": "Tracker Y", "kind": "YouTrack", "url": "https://track.example"},
            {"name": "Tracker H", "kind": "GitHub", "url": "https://github.com/org/repo"},
            {"name": "Tracker L", "kind": "GitLab", "url": "https://git.example"},
            {"name": "Coordination board", "kind": "coordination and bot review tracker"},
            {"name": "Linear board", "kind": "issue tracker"},
            {"name": "Course board", "kind": "local teaching tracker"},
            {"name": "Checklist", "kind": "onboarding/checklist tracker"},
            {"name": "Drafts", "kind": "email draft and coordination tracker"}
        ],
        "mappings": [
            {"tracker": "Tracker Y", "project": "PLAT Platform", "folders": ["platform"]},
            {"tracker": "Tracker Y", "project": "PLAT docs", "folders": ["docs"]},
            {"tracker": "Tracker Y", "project": "PLAT mobile", "folders": ["mobile"]},
            {"tracker": "Tracker Y", "project": "OPS Operations", "folders": ["ops"]},
            {"tracker": "Tracker H", "project": "Assistant repo", "folders": ["assistant"]},
            {"tracker": "Tracker H", "project": "Site repo", "folders": ["site"]},
            {"tracker": "Tracker L", "project": "PLAT mirror", "folders": ["mirror"]},
            {"tracker": "Tracker L", "project": "PLAT tools", "folders": ["tools"]},
            {"tracker": "Tracker L", "project": "Lab", "folders": ["lab"]},
            {"tracker": "Linear board", "project": "Integrations", "folders": ["bank"]},
            {"tracker": "Course board", "project": "Algebra", "folders": ["algebra"]},
            {"tracker": "Course board", "project": "Geometry", "folders": ["geometry"]},
            {"tracker": "Course board", "project": "Logic", "folders": ["logic"]},
            {"tracker": "Checklist", "project": "Onboarding", "folders": ["onboarding"]},
            {"tracker": "Drafts", "project": "Letters", "folders": ["letters"]}
        ]}"#;

    #[test]
    fn the_ids_and_the_labels_of_sessions_stay_as_they_were_with_many_trackers() {
        // The stored ticket and project of a session are made from these, and a new version of the
        // agent must not give an old session another one.
        let found = parse(MANY_TRACKERS);
        let assigned = |folder: &str, branch: &str| {
            let a = found.assign(folder, branch, &[]);
            (a.ticket, a.area)
        };
        let pair = |ticket: &str, area: &str| (ticket.to_owned(), area.to_owned());
        // The key of the YouTrack's projects is named by the GitLab's projects too, but the issues
        // of a GitLab are numbers: the ticket is not told apart by a tracker, nor the project.
        assert_eq!(
            assigned("/w/platform", "PLAT-12-x"),
            pair("PLAT-12", "PLAT Platform")
        );
        assert_eq!(assigned("/w/docs", "PLAT-3"), pair("PLAT-3", "PLAT docs"));
        assert_eq!(
            assigned("/w/mirror", "PLAT-4"),
            pair("PLAT-4", "PLAT mirror")
        );
        assert_eq!(assigned("/w/ops", "OPS-1"), pair("OPS-1", "OPS Operations"));
        // No tracker has a project that is the bare key, so no id is another tracker's: the plain
        // rules take it, as they did before.
        assert_eq!(
            assigned("/w/assistant", "PLAT-5"),
            pair("PLAT-5", "Assistant repo")
        );
        assert_eq!(assigned("/w/lab", "OPS-9"), pair("OPS-9", "Lab"));
        // A key no tracker has is no claim, and a folder tied to none takes the id of any tracker.
        assert_eq!(assigned("/w/lab", "ZZ-1"), pair("ZZ-1", "Lab"));
        assert_eq!(assigned("/w/elsewhere", "PLAT-6"), pair("PLAT-6", ""));
        // The records that name no product and have no address are trackers like the others.
        assert_eq!(assigned("/w/bank", "INT-2"), pair("INT-2", "Integrations"));
    }

    #[test]
    fn the_projects_of_two_trackers_named_from_one_key_are_two_rows() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://a.example"},
                {"name": "beta", "kind": "Jira", "url": "https://b.example"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "WEB Site", "folders": ["site-a"]},
                {"tracker": "beta", "project": "Web shop (WEB)", "folders": ["site-b"]}
            ]}"#,
        );
        // The key is the first word of one project's name and in the brackets of the other's.
        let ticket = |folder: &str| found.assign(folder, "WEB-1-x", &[]);
        assert_eq!(ticket("/w/site-a").ticket, "WEB-1 (alpha)");
        assert_eq!(ticket("/w/site-b").ticket, "WEB-1 (beta)");
        assert_eq!(ticket("/w/site-a").area, "WEB Site (alpha)");
        assert_eq!(ticket("/w/site-b").area, "Web shop (WEB) (beta)");
        // With one tracker the id and the project stay as they are.
        let one = parse(
            r#"{"trackers": [{"name": "alpha", "kind": "YouTrack", "url": "https://a.example"}],
            "mappings": [{"tracker": "alpha", "project": "WEB Site", "folders": ["site-a"]}]}"#,
        );
        assert_eq!(one.assign("/w/site-a", "WEB-1-x", &[]).ticket, "WEB-1");
        assert_eq!(one.assign("/w/site-a", "", &[]).area, "WEB Site");
    }

    /// The address of `ticket` with the trackers of `findings` (the `trackers` list of the file).
    fn url_with(trackers: &str, ticket: &str) -> String {
        parse(&format!(r#"{{"trackers": {trackers}}}"#)).ticket_url(ticket)
    }

    #[test]
    fn a_key_shaped_ticket_opens_in_the_one_keyed_tracker_that_has_an_address() {
        let youtrack =
            r#"[{"name": "alpha", "kind": "YouTrack", "url": "https://track.example/"}]"#;
        assert_eq!(
            url_with(youtrack, "PLAT-12"),
            "https://track.example/issue/PLAT-12"
        );
        // A ticket two trackers share a key for is shown with the tracker after the id.
        assert_eq!(
            url_with(youtrack, "PLAT-12 (alpha)"),
            "https://track.example/issue/PLAT-12"
        );
        assert_eq!(
            url_with(
                r#"[{"name": "j", "kind": "Jira", "url": "https://jira.example/jira"}]"#,
                "AB-5"
            ),
            "https://jira.example/jira/browse/AB-5"
        );
        assert_eq!(
            url_with(
                r#"[{"name": "l", "kind": "Linear", "url": "https://linear.app/team"}]"#,
                "AB-5"
            ),
            "https://linear.app/team/issue/AB-5"
        );
        // The address is made clean: no query, fragment or trailing slash.
        assert_eq!(
            url_with(
                r#"[{"name": "y", "kind": "YouTrack", "url": "https://t.example/base/?x=1#top"}]"#,
                "AB-5"
            ),
            "https://t.example/base/issue/AB-5"
        );
    }

    #[test]
    fn the_number_of_an_issue_has_no_address_whatever_trackers_the_findings_have() {
        // Which tracker holds `#148` is for whoever names it to say; the shape does not tell, so
        // a GitHub at the very repository, a YouTrack and a Linear do not make it theirs.
        let trackers = r#"[
            {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"},
            {"name": "gh", "kind": "GitHub", "url": "https://github.com/owner/repo"}
        ]"#;
        for ticket in [
            "#148",
            "owner/repo#148",
            "group/sub/project#148",
            "#148 (alpha)",
        ] {
            assert_eq!(url_with(trackers, ticket), "", "{ticket}");
        }
        assert_eq!(
            url_with(trackers, "PLAT-12"),
            "https://yt.example/issue/PLAT-12"
        );
    }

    #[test]
    fn a_ticket_has_no_address_when_the_findings_cannot_tell_it() {
        let youtrack = r#"[{"name": "alpha", "kind": "YouTrack", "url": "https://track.example"}]"#;
        // Not an id of the shape `KEY-12`.
        for ticket in ["", "not an id", "#12", "12", "plat-12", "PLAT-"] {
            assert_eq!(url_with(youtrack, ticket), "", "{ticket:?}");
        }
        let none = |trackers: &str| url_with(trackers, "PLAT-12");
        // No tracker, a tracker with no address, an address that is not a web one.
        assert_eq!(none("[]"), "");
        assert_eq!(none(r#"[{"name": "a", "kind": "YouTrack"}]"#), "");
        assert_eq!(
            none(r#"[{"name": "a", "kind": "YouTrack", "url": "javascript:alert(1)"}]"#),
            ""
        );
        assert_eq!(
            none(r#"[{"name": "a", "kind": "YouTrack", "url": "https://u:p@track.example"}]"#),
            ""
        );
        assert_eq!(
            none(r#"[{"name": "a", "kind": "YouTrack", "url": "git@track.example:o/r.git"}]"#),
            ""
        );
        // A product whose issues are numbers, or one that is not known.
        assert_eq!(
            none(r#"[{"name": "a", "kind": "GitHub", "url": "https://github.com/o/r"}]"#),
            ""
        );
        assert_eq!(
            none(r#"[{"name": "a", "kind": "GitLab", "url": "https://git.example/o/r"}]"#),
            ""
        );
        assert_eq!(
            none(r#"[{"name": "a", "kind": "Redmine", "url": "https://red.example"}]"#),
            ""
        );
        // Two keyed trackers with an address: it is not told which one the ticket is of.
        assert_eq!(
            none(
                r#"[{"name": "a", "kind": "YouTrack", "url": "https://a.example"},
                    {"name": "b", "kind": "Jira", "url": "https://b.example"}]"#
            ),
            ""
        );
        assert_eq!(
            none(
                r#"[{"name": "a", "kind": "YouTrack", "url": "https://a.example"},
                    {"name": "b", "kind": "YouTrack", "url": "https://b.example"}]"#
            ),
            ""
        );
        // The same product at the same address is one tracker, however the records say it.
        assert_eq!(
            none(
                r#"[{"name": "a", "kind": "YouTrack", "url": "https://YouTrack.example/"},
                    {"name": "b", "kind": "time tracker", "url": "https://youtrack.example"},
                    {"name": "c", "kind": "YouTrack", "url": "https://youtrack.example/?x=1#top"}]"#
            ),
            "https://youtrack.example/issue/PLAT-12"
        );
        // A keyed tracker with no address is one of the two too; a record that names no product,
        // as the setup writes them, is none; two records of one tracker are one.
        assert_eq!(
            none(
                r#"[{"name": "a", "kind": "YouTrack"},
                    {"name": "b", "kind": "Jira", "url": "https://b.example"}]"#
            ),
            ""
        );
        assert_eq!(
            none(
                r#"[{"name": "a", "kind": "issue tracker"},
                    {"name": "b", "kind": "Jira", "url": "https://b.example"}]"#
            ),
            "https://b.example/browse/PLAT-12"
        );
        assert_eq!(
            none(
                r#"[{"name": "a", "kind": "YouTrack", "url": "https://a.example"},
                    {"name": "a again", "kind": "YouTrack", "url": "https://a.example/"}]"#
            ),
            "https://a.example/issue/PLAT-12"
        );
    }

    #[test]
    fn the_kind_names_the_product_and_else_the_host_of_its_own_address() {
        let product = |kind: &str, name: &str, url: &str| {
            parse(&format!(
                r#"{{"trackers": [{{"name": "{name}", "kind": "{kind}", "url": "{url}"}}]}}"#
            ))
            .trackers[0]
                .product()
        };
        assert_eq!(product("GitHub Issues", "x", ""), Some(Product::GitHub));
        assert_eq!(product("youtrack", "x", ""), Some(Product::YouTrack));
        // The kind decides, also against the host and the name.
        assert_eq!(
            product("Jira", "GitHub", "https://github.com/o/r"),
            Some(Product::Jira)
        );
        assert_eq!(product("GitHub or GitLab", "x", ""), None);
        // A kind that names no product leaves it to the host of the address, whole words only.
        assert_eq!(
            product("time tracker", "x", "https://youtrack.example.dev"),
            Some(Product::YouTrack)
        );
        assert_eq!(
            product("", "x", "https://gitlab.example/org"),
            Some(Product::GitLab)
        );
        assert_eq!(product("", "x", "https://nonlinear.example"), None);
        // The name of a tracker, and the path of its address, are no word of its product.
        assert_eq!(product("issue tracker", "Linear board", ""), None);
        assert_eq!(product("", "GitHub", "https://work.example/github"), None);
        assert_eq!(product("issue tracker", "x", ""), None);
    }

    #[test]
    fn a_person_with_a_youtrack_a_github_and_a_gitlab_gets_a_link_for_every_key_shaped_ticket() {
        // The shape of a real setup: three trackers with an address, the others written by the
        // model and with none. Only the YouTrack's ids look like `KEY-12`.
        let found = parse(MANY_TRACKERS);
        let mut sessions = vec![
            linked_session("/w/platform", "PLAT-1", &["PLAT-2", "OPS-3"]),
            linked_session("/w/mirror", "PLAT-4", &[]),
            linked_session("/w/assistant", "PLAT-5 (Tracker Y)", &[]),
            linked_session("/w/elsewhere", "ZZ-9", &["", "#7"]),
            linked_session("/w/elsewhere", "", &[]),
        ];
        found.link_tickets(&mut sessions);
        let urls: Vec<&str> = sessions.iter().map(|s| s.ticket_url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://track.example/issue/PLAT-1",
                "https://track.example/issue/PLAT-4",
                "https://track.example/issue/PLAT-5",
                "https://track.example/issue/ZZ-9",
                "",
            ]
        );
        let task_urls: Vec<&str> = sessions[0]
            .tasks
            .iter()
            .chain(&sessions[3].tasks)
            .flat_map(|t| &t.tickets)
            .map(|t| t.url.as_str())
            .collect();
        assert_eq!(
            task_urls,
            [
                "https://track.example/issue/PLAT-2",
                "https://track.example/issue/OPS-3",
                "",
                "",
            ]
        );
    }

    #[test]
    fn a_new_folder_alone_gives_no_project_and_a_repository_or_a_tied_folder_does() {
        let base = std::env::temp_dir().join(format!("folder-project-{}", std::process::id()));
        let repository = base.join("shop");
        std::fs::create_dir_all(repository.join(".git")).unwrap();
        let fresh = base.join("fresh");
        std::fs::create_dir_all(&fresh).unwrap();
        let none = Findings::default();
        let repo_folder = repository.to_string_lossy().into_owned();
        let fresh_folder = fresh.to_string_lossy().into_owned();
        // Under the temporary folder every folder is shared; a repository is still one.
        assert_eq!(none.assign(&repo_folder, "", &[]).project, repo_folder);
        assert_eq!(none.assign(&fresh_folder, "", &[]).project, "");
        // A folder that is gone is not looked at: the sessions of an old folder keep their project.
        assert_eq!(none.assign("/w/gone", "", &[]).project, "/w/gone");
        let tied = parse(TEXT);
        assert_eq!(tied.assign("/w/shop", "", &[]).project, "/w/shop");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_key_that_is_a_project_of_a_github_only_is_not_taken_for_a_ticket_of_the_youtrack() {
        let found = parse(
            r#"{"trackers": [
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"},
                {"name": "gh", "kind": "GitHub", "url": "https://github.com/o/construct"},
                {"name": "gl", "kind": "GitLab", "url": "https://git.example/o/lab"}
            ],
            "mappings": [
                {"tracker": "gh", "project": "CON", "folders": ["construct"]},
                {"tracker": "gl", "project": "LAB", "folders": ["lab"]},
                {"tracker": "gl", "project": "WEB", "folders": ["web-gl"]},
                {"tracker": "yt", "project": "WEB", "folders": ["web-yt"]},
                {"tracker": "yt", "project": "WEBS Site", "folders": ["site"]},
                {"tracker": "gh", "project": "WEBS repo", "folders": ["repo"]}
            ]}"#,
        );
        // The branch `CON-12-fix` of the folder `construct` names a GitHub issue, not a YouTrack's.
        assert_eq!(
            found.assign("/w/construct", "CON-12-fix", &[]).ticket,
            "CON-12"
        );
        assert_eq!(found.ticket_url("CON-12"), "");
        assert_eq!(found.ticket_url("LAB-3"), "");
        // A key the YouTrack has a project for as well, or only a name that carries it, or none at
        // all, is the YouTrack's.
        assert_eq!(found.ticket_url("WEB-1"), "https://yt.example/issue/WEB-1");
        assert_eq!(
            found.ticket_url("WEBS-1"),
            "https://yt.example/issue/WEBS-1"
        );
        assert_eq!(found.ticket_url("ABC-1"), "https://yt.example/issue/ABC-1");
        // A key of a record that names no product is not known to be a number.
        let unknown = parse(
            r#"{"trackers": [
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"},
                {"name": "board", "kind": "issue tracker"}
            ],
            "mappings": [{"tracker": "board", "project": "CON", "folders": ["construct"]}]}"#,
        );
        assert_eq!(
            unknown.ticket_url("CON-12"),
            "https://yt.example/issue/CON-12"
        );
    }

    #[test]
    fn an_id_that_is_no_ticket_of_anyones_tracker_is_not_linked_and_stays_the_ticket_of_its_session()
     {
        let youtrack = r#"[{"name": "alpha", "kind": "YouTrack", "url": "https://track.example"}]"#;
        for id in [
            "AES-256", "PEP-8", "WPA-2", "COVID-19", "MD-5", "RSA-2048", "IPV-6", "UTC-3", "CSS-3",
            "SSL-3", "GMT-5", "HTML-5", "SQL-92",
            // And those the plain rules do not take for an id at all.
            "SHA-256", "UTF-8", "ISO-8859", "RFC-2616", "CVE-2024", "TLS-1", "HTTP-2", "GPT-4",
        ] {
            assert_eq!(url_with(youtrack, id), "", "{id}");
        }
        // The plain rules still give such a session this ticket: it is not made again.
        let none = Findings::default();
        assert_eq!(none.assign("/w/x", "AES-256-test", &[]).ticket, "AES-256");
        assert_eq!(none.assign("/w/x", "MD-5", &[]).ticket, "MD-5");
        // A key that only starts like one of them is a key.
        assert_eq!(
            url_with(youtrack, "MDX-5"),
            "https://track.example/issue/MDX-5"
        );
    }

    #[test]
    fn a_word_on_the_list_is_a_key_when_a_project_of_a_tracker_with_keys_carries_it() {
        let found = parse(
            r#"{"trackers": [{"name": "yt", "kind": "YouTrack", "url": "https://yt.example"}],
            "mappings": [
                {"tracker": "yt", "project": "CSS", "folders": ["styles"]},
                {"tracker": "yt", "project": "SQL Warehouse", "folders": ["warehouse"]},
                {"tracker": "yt", "project": "Utilities (UTC)", "folders": ["utils"]},
                {"tracker": "yt", "project": "MD", "folders": ["notes"]}
            ]}"#,
        );
        for id in ["CSS-12", "SQL-3", "UTC-7", "MD-1"] {
            assert_eq!(
                found.ticket_url(id),
                format!("https://yt.example/issue/{id}"),
                "{id}"
            );
        }
        // No mapping carries these, so they are words and not keys.
        for id in ["AES-256", "COVID-19", "HTML-5"] {
            assert_eq!(found.ticket_url(id), "", "{id}");
        }
        assert_eq!(found.ticket_url("ZZ-9"), "https://yt.example/issue/ZZ-9");
        // A GitHub project of that name does not make it a key of the YouTrack.
        let github = parse(
            r#"{"trackers": [
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"},
                {"name": "gh", "kind": "GitHub", "url": "https://github.com/o/styles"}
            ],
            "mappings": [{"tracker": "gh", "project": "CSS", "folders": ["styles"]}]}"#,
        );
        assert_eq!(github.ticket_url("CSS-12"), "");
    }

    #[test]
    fn a_key_the_youtrack_names_is_its_own_though_a_gitlab_project_has_the_same_letters() {
        for youtrack_project in ["PLAT Platform", "Platform (PLAT)", "PLAT"] {
            let found = parse(&format!(
                r#"{{"trackers": [
                    {{"name": "yt", "kind": "YouTrack", "url": "https://yt.example"}},
                    {{"name": "gl", "kind": "GitLab", "url": "https://git.example/o/platform"}}
                ],
                "mappings": [
                    {{"tracker": "yt", "project": "{youtrack_project}", "folders": ["work"]}},
                    {{"tracker": "gl", "project": "PLAT", "folders": ["platform"]}}
                ]}}"#
            ));
            for id in ["PLAT-4", "PLAT-7"] {
                assert_eq!(
                    found.ticket_url(id),
                    format!("https://yt.example/issue/{id}"),
                    "{youtrack_project} {id}"
                );
            }
        }
    }

    #[test]
    fn a_generic_kind_leaves_the_product_to_the_host_and_never_to_the_name() {
        // Two differences from reading the name, accepted: a record whose kind says nothing and
        // whose name says GitHub is of no product, so its projects are named by a key as any
        // unknown tracker's; and one whose kind says nothing and whose address is a GitLab's is a
        // GitLab, whose projects a key does not name.
        let by_name = parse(
            r#"{"trackers": [
                {"name": "GitHub board", "kind": "issue tracker"},
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"}
            ],
            "mappings": [
                {"tracker": "GitHub board", "project": "WEB Site", "folders": ["site-a"]},
                {"tracker": "yt", "project": "WEB Shop", "folders": ["site-b"]}
            ]}"#,
        );
        assert_eq!(
            by_name.assign("/w/site-a", "WEB-1-x", &[]).ticket,
            "WEB-1 (GitHub board)"
        );
        let by_host = parse(
            r#"{"trackers": [
                {"name": "board", "kind": "issue tracker", "url": "https://gitlab.example/o/r"},
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"}
            ],
            "mappings": [
                {"tracker": "board", "project": "WEB Site", "folders": ["site-a"]},
                {"tracker": "yt", "project": "WEB Shop", "folders": ["site-b"]}
            ]}"#,
        );
        assert_eq!(by_host.assign("/w/site-a", "WEB-1-x", &[]).ticket, "WEB-1");
    }

    #[test]
    fn a_half_written_file_is_not_findings() {
        assert!(Findings::try_parse("{\"mappings\": [").is_none());
        assert!(Findings::try_parse("[]").is_none());
        assert!(Findings::try_parse("{}").is_some());
    }
}
