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

use std::collections::{BTreeMap, BTreeSet};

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

/// The trackers whose tickets can be opened by an address: the product decides the form of it.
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

    /// The address of the ticket `id` in the tracker at `base`; `None` for a product whose
    /// address needs the number of the ticket and an id that has none.
    fn address(self, base: &str, id: &str) -> Option<String> {
        let number = id
            .rsplit('-')
            .next()
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        match self {
            Self::YouTrack | Self::Linear => Some(format!("{base}/issue/{id}")),
            Self::Jira => Some(format!("{base}/browse/{id}")),
            Self::GitHub => Some(format!("{base}/issues/{}", number?)),
            Self::GitLab => Some(format!("{base}/-/issues/{}", number?)),
        }
    }
}

/// Trackers the findings may name that no address is known of. A kind that names one of them is
/// not one of the five above, whatever the name says: the name of a Notion page called `Linear
/// algebra course` is no Linear.
const OTHER_TRACKERS: &[&str] = &[
    "notion",
    "asana",
    "trello",
    "monday",
    "clickup",
    "basecamp",
    "bitbucket",
    "redmine",
    "shortcut",
    "wrike",
    "todoist",
    "airtable",
    "azure",
    "devops",
    "bugzilla",
    "mantis",
    "mantisbt",
    "phabricator",
    "taiga",
    "teamwork",
    "zoho",
    "pivotal",
    "height",
    "plane",
    "gitea",
    "forgejo",
    "codeberg",
    "sourcehut",
    "trac",
    "kanboard",
    "openproject",
    "smartsheet",
];

/// The endings of a file or of a language, which are no top-level domain of a tracker: `README.md`.
const FILE_ENDINGS: [&str; 40] = [
    "md", "txt", "json", "yml", "yaml", "toml", "lock", "rs", "py", "js", "jsx", "ts", "tsx", "rb",
    "go", "sh", "java", "kt", "swift", "php", "cs", "cpp", "html", "htm", "css", "xml", "csv",
    "log", "pdf", "doc", "docx", "png", "jpg", "gif", "svg", "zip", "gz", "tar", "ini", "cfg",
];

/// The top-level domains a host is taken for with nothing else to show it is one: `yt.acme.com`
/// in `Acme tasks at yt.acme.com`. Another ending needs a product named before the host.
const COMMON_DOMAINS: &[&str] = &[
    "com", "org", "net", "io", "app", "dev", "cloud", "ai", "co", "eu", "info", "biz", "tech",
    "online", "site", "me", "us", "uk", "de", "fr", "nl", "ru", "pl", "ch", "ca", "au", "jp", "cn",
    "br", "es", "se", "ua", "tv",
];

impl Tracker {
    /// The product of the tracker. Its kind names it, when it does (`GitHub Issues`). A kind that
    /// names another tracker (`Notion`) leaves none: the name of a tracker is not looked at then.
    /// Any other kind (`issue tracker`, `self-hosted`, none) leaves it to the name. The words of
    /// the name name it, and so does the host of an address in it (`linear.app`), but never the
    /// path of the address (`github.com/linear-team/repo` is no Linear). Two products named leave
    /// none.
    fn product(&self) -> Option<Product> {
        let one = |found: Vec<Product>| match found.as_slice() {
            [product] => Some(*product),
            _ => None,
        };
        let by_kind = Product::named_in(&self.kind);
        if !by_kind.is_empty() {
            return one(by_kind);
        }
        let another = self
            .kind
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| OTHER_TRACKERS.contains(&word.to_ascii_lowercase().as_str()));
        if another {
            return None;
        }
        let mut found = Vec::new();
        for (word, _) in words_of(&self.name) {
            let named = match host_of(word) {
                Some(host) => host.split('.').flat_map(Product::named_in).collect(),
                None if word.contains(['.', '/', ':']) => Vec::new(),
                None => Product::named_in(word),
            };
            for product in named {
                if !found.contains(&product) {
                    found.push(product);
                }
            }
        }
        one(found)
    }

    /// Where its tickets are opened: the address the setup found, or else the address the name of
    /// the tracker carries (`Linear (linear.app/team)`).
    fn base(&self) -> Option<String> {
        if self.url.is_empty() {
            address_in(&self.name)
        } else {
            Some(self.url.clone())
        }
    }
}

/// The words of a name, and whether each stands inside brackets. A word ends at a space, a comma,
/// a semicolon or a bracket.
fn words_of(name: &str) -> Vec<(&str, bool)> {
    let mut words = Vec::new();
    let mut depth = 0usize;
    let mut start: Option<(usize, bool)> = None;
    for (at, c) in name.char_indices() {
        let separator = c.is_whitespace() || ",;()[]".contains(c);
        match start {
            None if !separator => start = Some((at, depth > 0)),
            Some((from, inside)) if separator => {
                words.push((&name[from..at], inside));
                start = None;
            }
            _ => {}
        }
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if let Some((from, inside)) = start {
        words.push((&name[from..], inside));
    }
    words
}

/// A word that is a host of the web, with a port and a path or without.
struct Host<'a> {
    /// The word without a dot at its end.
    text: &'a str,
    /// The name of the host: no port, no path.
    name: &'a str,
    /// How many parts the name has: `3` for `yt.acme.com`.
    parts: usize,
    /// Its top-level domain, in lower case.
    domain: String,
}

/// The host a word is, or `None` for any other word: parts of letters, digits and dashes, a
/// top-level domain of letters that no file ends with, and a port of digits when there is one.
/// With two parts it is a host only when written in lower case: `ASP.NET` and `Node.Js` are names.
/// An address of numbers (`10.0.0.5:8080`) and a name with no dot (`localhost:8080`) are none.
fn host_in(word: &str) -> Option<Host<'_>> {
    let text = word.trim_end_matches('.');
    let authority = text.split('/').next().unwrap_or_default();
    let name = match authority.rsplit_once(':') {
        Some((name, port)) => {
            (!port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()))
                .then_some(name)?
        }
        None => authority,
    };
    let parts: Vec<&str> = name.split('.').collect();
    let domain = parts.last()?.to_ascii_lowercase();
    let proper = parts.len() >= 2
        && parts.iter().all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && (2..=24).contains(&domain.len())
        && domain.bytes().all(|b| b.is_ascii_lowercase())
        && !FILE_ENDINGS.contains(&domain.as_str());
    let capitals = name.bytes().any(|b| b.is_ascii_uppercase());
    (proper && (!capitals || parts.len() >= 3)).then_some(Host {
        text,
        name,
        parts: parts.len(),
        domain,
    })
}

/// The name of the host an address or a host word has: `linear.app` in `linear.app/team` and in
/// `https://linear.app/team`.
fn host_of(word: &str) -> Option<&str> {
    let scheme = ["https://", "http://"]
        .into_iter()
        .find(|scheme| {
            word.get(..scheme.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
        })
        .map_or(0, str::len);
    host_in(&word[scheme..]).map(|host| host.name)
}

/// The web address a name carries: one written with its `https://`, or a host: inside brackets
/// (`Jira (jira.acme.com:8443)`), or with nothing else to show it is one, a host that ends in a
/// common domain (`at yt.acme.com`) or has a subdomain and follows the name of a product
/// (`YouTrack tracker.acme.corp`). Any other word with a dot in it is a file, a version or a name
/// (`README.md`, `2024.1`, `Node.js`, `ASP.NET`), not an address.
fn address_in(name: &str) -> Option<String> {
    let words = words_of(name);
    let written = words
        .iter()
        .map(|(word, _)| *word)
        .filter(|word| {
            let word = word.to_ascii_lowercase();
            word.starts_with("https://") || word.starts_with("http://")
        })
        .map(web_address);
    let hosts = words.iter().enumerate().filter_map(|(at, (word, inside))| {
        let host = host_in(word)?;
        let follows_product = host.parts >= 3
            && words[..at]
                .iter()
                .any(|(before, _)| !Product::named_in(before).is_empty());
        (*inside || COMMON_DOMAINS.contains(&host.domain.as_str()) || follows_product)
            .then(|| web_address(&format!("https://{}", host.text)))
    });
    written.chain(hosts).find(|address| !address.is_empty())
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

/// The words of the name of a project that can be its key: the first word and the words in
/// brackets, when they are written as a key is (`PLAT`, not `Platform` or `iOS`).
fn keys_in(project: &str) -> impl Iterator<Item = &str> {
    first_word(project)
        .into_iter()
        .chain(bracketed(project))
        .filter(|word| assign::is_ticket_key(word))
}

/// Whether the name of a project carries `key`: it starts with it as a word (`PLAT Platform`) or
/// has it in brackets (`Platform migration (PLAT)`), written as a key is.
fn project_names(project: &str, key: &str) -> bool {
    !key.is_empty() && keys_in(project).any(|word| word.eq_ignore_ascii_case(key))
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

/// The key of a ticket id, in capitals: `PLAT` for `PLAT-12` and for `PLAT-12 (alpha)`.
fn key_of(ticket: &str) -> String {
    ticket
        .split(|c: char| c == '-' || c.is_whitespace())
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase()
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

    /// The product of the tracker called `name`.
    fn product_of(&self, name: &str) -> Option<Product> {
        self.trackers
            .iter()
            .find(|t| t.name == name)
            .and_then(Tracker::product)
    }

    /// Whether a project of the tracker `name` can be named by the key it starts with: for a
    /// product whose tickets are ids of their own (`KEY-12`), or one the findings do not know. The
    /// issues of a GitHub or GitLab repository are plain numbers, and a name that starts like a
    /// key says nothing of them.
    fn names_projects_by_key(&self, name: &str) -> bool {
        self.product_of(name).is_none_or(Product::keyed)
    }

    /// The tracker of the folder of `project` (as the store keeps it), when the folder says the
    /// ticket is one of its own: the tracker has a project with the key of the ticket. The setup
    /// writes the project of a mapping as the key (`PLAT`) or as a name that carries it (`PLAT
    /// Platform`, `Platform migration (PLAT)`): both have the key. The tracker may have no
    /// address, or be of a product the addresses of which are not known: it is the tracker of the
    /// ticket all the same, and no other tracker's address is lent to it.
    fn claimed_by(&self, project: &str, ticket: &str) -> Option<&str> {
        // A ticket two trackers share a key for is shown as `WEB-4 (alpha)`: the id is the first word.
        let id = ticket.split_whitespace().next()?;
        let name = self.mapping_of(project)?.tracker.as_str();
        let by_name = self.names_projects_by_key(name) && self.names_key(name, id);
        (self.accepts(Some(name), id) || by_name).then_some(name)
    }

    /// The tracker a ticket of a session of `project` is a ticket of, as the folder of the
    /// project says, when its tickets can be opened: the setup found the address of the tracker and
    /// it is a product whose addresses are known (`YouTrack`, Jira, Linear, GitHub, GitLab). `None`
    /// when any of that is missing.
    fn tracker_of(&self, project: &str, ticket: &str) -> Option<usize> {
        self.linkable(self.claimed_by(project, ticket)?)
    }

    /// The tracker called `name`, when its tickets can be opened.
    fn linkable(&self, name: &str) -> Option<usize> {
        self.trackers
            .iter()
            .position(|t| t.name == name && t.base().is_some() && t.product().is_some())
    }

    /// Whether a project of the tracker `tracker` is named by the key of `id`.
    fn names_key(&self, tracker: &str, id: &str) -> bool {
        let key = id.split('-').next().unwrap_or_default();
        self.mappings
            .iter()
            .filter(|m| m.tracker == tracker)
            .any(|m| project_names(&m.project, key))
    }

    /// The address of the ticket `id` in the tracker at `index`.
    fn address_in(&self, index: usize, id: &str) -> Option<String> {
        let tracker = self.trackers.get(index)?;
        tracker.product()?.address(&tracker.base()?, id)
    }

    /// The address that opens a ticket in its tracker, for the ticket of a session of `project`
    /// (as the store keeps it); see [`Findings::tracker_of`]. `None` when the tracker of the folder
    /// is not known, or has no address: a link is never guessed from a ticket alone. (A ticket whose
    /// key other tickets show the tracker of is linked by [`Findings::link_tickets`].)
    #[must_use]
    pub fn ticket_link(&self, project: &str, ticket: &str) -> Option<String> {
        let id = ticket.split_whitespace().next()?;
        self.address_in(self.tracker_of(project, ticket)?, id)
    }

    /// `sessions` with the link of each ticket set (see [`Findings::ticket_link`]).
    ///
    /// A ticket whose folder says no tracker of it (the folder is tied to none, or to a tracker
    /// that has no project of the key, as the work of an assistant in a repository is) takes the
    /// address from the other tickets of its key: when the tickets of that key that the folders
    /// tie to a tracker all belong to one tracker, and no other tracker of the findings has a
    /// project with the key either, the same key is a project of it, and the ticket opens at the
    /// same base address in the same form. A tracker that has the key but no address is a tracker
    /// all the same: it leaves the key to the folder, and no ticket gets another tracker's address.
    pub fn link_tickets(&self, sessions: &mut [super::rules::SessionMinutes]) {
        // The tickets of a session: its own and those of its tasks, each with the folder.
        let tickets = |session: &super::rules::SessionMinutes| -> Vec<String> {
            std::iter::once(session.ticket.clone())
                .chain(session.tasks.iter().map(|t| t.ticket.clone()))
                .filter(|ticket| !ticket.is_empty())
                .collect()
        };
        let mut seen: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for session in sessions.iter() {
            for ticket in tickets(session) {
                if let Some(name) = self.claimed_by(&session.project, &ticket) {
                    seen.entry(key_of(&ticket)).or_default().insert(name);
                }
            }
        }
        let derived = |ticket: &str| -> Option<usize> {
            let key = key_of(ticket);
            let names = seen.get(&key)?;
            let name = match names.iter().collect::<Vec<_>>().as_slice() {
                [name] => **name,
                _ => return None,
            };
            let shown = self.trackers_showing(&key);
            shown.iter().all(|other| *other == name).then_some(())?;
            self.linkable(name)
        };
        let link = |project: &str, ticket: &str| -> String {
            let id = ticket.split_whitespace().next().unwrap_or_default();
            let index = match self.claimed_by(project, ticket) {
                Some(name) => self.linkable(name),
                None => derived(ticket),
            };
            index
                .and_then(|index| self.address_in(index, id))
                .unwrap_or_default()
        };
        for session in sessions {
            session.ticket_url = link(&session.project, &session.ticket);
            for task in session.tasks.iter_mut().filter(|t| !t.ticket.is_empty()) {
                task.ticket_url = link(&session.project, &task.ticket);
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
            .chain(keys_in(project))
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
        let project = assign::project_of(folder);
        if self.mappings.is_empty() {
            return Assigned {
                ticket: assign::ticket_for(folder, branch, named),
                collection: self.collection_of(&project, "", ""),
                project,
                ..Assigned::default()
            };
        }
        let mapping = self.mapping_of(&project);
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
        let collection = self.collection_of(&project, &key, &area);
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

    #[test]
    fn a_ticket_links_to_the_tracker_of_its_project_when_the_address_is_known() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://track.example/"},
                {"name": "beta", "kind": "YouTrack"},
                {"name": "gamma", "kind": "Jira", "url": "https://jira.example"},
                {"name": "delta", "kind": "GitHub", "url": "https://github.com/o/r"},
                {"name": "eps", "kind": "GitLab", "url": "https://gitlab.example/o/r"},
                {"name": "zeta", "kind": "Other", "url": "https://other.example"},
                {"name": "eta", "kind": "YouTrack", "url": "javascript:alert(1)"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "PLAT", "folders": ["shop"]},
                {"tracker": "beta", "project": "BLOG", "folders": ["blog"]},
                {"tracker": "gamma", "project": "JI", "folders": ["jira"]},
                {"tracker": "delta", "project": "GH", "folders": ["gh"]},
                {"tracker": "eps", "project": "GL", "folders": ["gl"]},
                {"tracker": "zeta", "project": "OT", "folders": ["other"]},
                {"tracker": "eta", "project": "BAD", "folders": ["bad"]}
            ]}"#,
        );
        let link = |folder: &str, ticket: &str| found.ticket_link(folder, ticket);
        assert_eq!(
            link("/w/shop", "PLAT-12").as_deref(),
            Some("https://track.example/issue/PLAT-12")
        );
        assert_eq!(
            link("/w/shop", "PLAT-12 (alpha)").as_deref(),
            Some("https://track.example/issue/PLAT-12")
        );
        // No address, no tracker of the folder, no ticket, a kind with no known address, an
        // address that is not a web one: no link.
        assert_eq!(link("/w/blog", "BLOG-3"), None);
        assert_eq!(link("/w/elsewhere", "PLAT-12"), None);
        assert_eq!(link("/w/shop", ""), None);
        assert_eq!(link("/w/other", "OT-1"), None);
        assert_eq!(link("/w/bad", "BAD-1"), None);
        // A key the tracker has no project for is no ticket of it, even when the plain rules took it.
        assert_eq!(link("/w/shop", "ZZ-1"), None);
        assert_eq!(
            link("/w/jira", "JI-5").as_deref(),
            Some("https://jira.example/browse/JI-5")
        );
        assert_eq!(
            link("/w/gh", "GH-7").as_deref(),
            Some("https://github.com/o/r/issues/7")
        );
        assert_eq!(
            link("/w/gl", "GL-8").as_deref(),
            Some("https://gitlab.example/o/r/-/issues/8")
        );
    }

    #[test]
    fn the_kind_decides_the_form_and_the_address_is_made_clean() {
        let found = parse(
            r#"{"trackers": [
                {"name": "jira-board", "kind": "GitHub", "url": "https://github.com/o/r.git"},
                {"name": "dup", "kind": "YouTrack"},
                {"name": "dup", "kind": "YouTrack", "url": "https://t.example/base/?x=1#top"},
                {"name": "jira", "url": "https://j.example"},
                {"name": "YouTrack", "kind": "issue tracker", "url": "https://yt.example"},
                {"name": "secret", "kind": "GitLab", "url": "https://user:token@gitlab.example/o/r.git"},
                {"name": "ssh", "kind": "GitLab", "url": "git@gitlab.example:o/r.git"}
            ],
            "mappings": [
                {"tracker": "jira-board", "project": "GH", "folders": ["gh"]},
                {"tracker": "dup", "project": "DU", "folders": ["dup"]},
                {"tracker": "jira", "project": "JI", "folders": ["ji"]},
                {"tracker": "YouTrack", "project": "YT", "folders": ["yt"]},
                {"tracker": "secret", "project": "SE", "folders": ["se"]},
                {"tracker": "ssh", "project": "SS", "folders": ["ss"]}
            ]}"#,
        );
        let link = |folder: &str, ticket: &str| found.ticket_link(folder, ticket);
        // The kind wins over a name that says another tracker; a `.git` is dropped.
        assert_eq!(
            link("/w/gh", "GH-7").as_deref(),
            Some("https://github.com/o/r/issues/7")
        );
        // The entry that has an address is used, without its query and fragment.
        assert_eq!(
            link("/w/dup", "DU-1").as_deref(),
            Some("https://t.example/base/issue/DU-1")
        );
        // With no kind the name decides, and so with a kind that names no tracker.
        assert_eq!(
            link("/w/ji", "JI-2").as_deref(),
            Some("https://j.example/browse/JI-2")
        );
        assert_eq!(
            link("/w/yt", "YT-5").as_deref(),
            Some("https://yt.example/issue/YT-5")
        );
        // An address with a credential, or one that is not a web address, is not kept.
        assert_eq!(link("/w/se", "SE-3"), None);
        assert_eq!(link("/w/ss", "SS-4"), None);
    }

    #[test]
    fn sessions_get_the_link_of_their_ticket() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://track.example"},
                {"name": "beta", "kind": "YouTrack"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "PLAT", "folders": ["shop"]},
                {"tracker": "beta", "project": "BLOG", "folders": ["blog"]}
            ]}"#,
        );
        let session = |project: &str, ticket: &str| super::super::rules::SessionMinutes {
            tool: "claude".to_owned(),
            session: ticket.to_owned(),
            project: project.to_owned(),
            ticket: ticket.to_owned(),
            ticket_url: "stale".to_owned(),
            area: String::new(),
            collection: String::new(),
            tasks: Vec::new(),
            unattended: false,
            minutes: Vec::new(),
        };
        let mut sessions = vec![
            session("/w/shop", "PLAT-12"),
            session("/w/blog", "BLOG-3"),
            session("/w/shop", ""),
        ];
        found.link_tickets(&mut sessions);
        let urls: Vec<&str> = sessions.iter().map(|s| s.ticket_url.as_str()).collect();
        assert_eq!(urls, ["https://track.example/issue/PLAT-12", "", ""]);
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
                    ticket: (*ticket).to_owned(),
                    ..super::super::tasks::Task::default()
                })
                .collect(),
            unattended: false,
            minutes: Vec::new(),
        }
    }

    /// The setup names the project of a tracker as the work is called, not as its key: `PLAT
    /// Platform` is the project `PLAT`.
    const NAMED_PROJECTS: &str = r#"{"trackers": [
            {"name": "YouTrack (track.example)", "kind": "YouTrack", "url": "https://track.example"},
            {"name": "GitLab (git.example)", "kind": "GitLab", "url": "https://git.example"},
            {"name": "Jira (jira.example)", "kind": "Jira", "url": "https://jira.example/"},
            {"name": "Linear (linear.example/acme)", "kind": "issue tracker"},
            {"name": "GitHub", "kind": "GitHub", "url": "https://github.com/o/assistant"}
        ],
        "mappings": [
            {"tracker": "YouTrack (track.example)", "project": "PLAT Platform", "folders": ["platform"]},
            {"tracker": "YouTrack (track.example)", "project": "PLAT docs / wiki", "folders": ["wiki"]},
            {"tracker": "GitLab (git.example)", "project": "PLAT mirror", "folders": ["mirror"]},
            {"tracker": "Jira (jira.example)", "project": "ACME Shop", "folders": ["shop"]},
            {"tracker": "Linear (linear.example/acme)", "project": "INT Integrations", "folders": ["bank"]},
            {"tracker": "GitHub", "project": "Assistant repo", "folders": ["assistant"]}
        ]}"#;

    #[test]
    fn a_project_named_from_its_key_has_the_key_for_a_product_with_keys() {
        let found = parse(NAMED_PROJECTS);
        let link = |folder: &str, ticket: &str| found.ticket_link(folder, ticket);
        assert_eq!(
            link("/w/platform", "PLAT-12").as_deref(),
            Some("https://track.example/issue/PLAT-12")
        );
        assert_eq!(
            link("/w/wiki", "PLAT-3").as_deref(),
            Some("https://track.example/issue/PLAT-3")
        );
        assert_eq!(
            link("/w/shop", "ACME-7").as_deref(),
            Some("https://jira.example/browse/ACME-7")
        );
        // The address of a tracker with none of its own is the one its name carries.
        assert_eq!(
            link("/w/bank", "INT-5").as_deref(),
            Some("https://linear.example/acme/issue/INT-5")
        );
        // Another key, or a word that only starts like it, is no ticket of the project.
        assert_eq!(link("/w/platform", "PLATFORM-1"), None);
        assert_eq!(link("/w/platform", "ACME-7"), None);
        // The issues of a repository are numbers: a name that starts like a key says nothing of them.
        assert_eq!(link("/w/mirror", "PLAT-12"), None);
        assert_eq!(link("/w/assistant", "ASSISTANT-4"), None);
    }

    #[test]
    fn the_name_of_a_tracker_gives_an_address_only_when_it_carries_one() {
        let found = parse(
            r#"{"trackers": [
                {"name": "Linear (linear.example/acme)", "kind": "issue tracker"},
                {"name": "Jira 2024.1 server", "kind": "Jira"},
                {"name": "Jira e.g. cloud", "kind": "Jira"},
                {"name": "YouTrack", "kind": "YouTrack", "url": "https://yt.example"},
                {"name": "GitHub (github.example/org/repo)", "kind": "GitHub"}
            ],
            "mappings": [
                {"tracker": "Linear (linear.example/acme)", "project": "INT", "folders": ["lin"]},
                {"tracker": "Jira 2024.1 server", "project": "JI", "folders": ["old"]},
                {"tracker": "Jira e.g. cloud", "project": "EG", "folders": ["eg"]},
                {"tracker": "GitHub (github.example/org/repo)", "project": "GH", "folders": ["gh"]}
            ]}"#,
        );
        let link = |folder: &str, ticket: &str| found.ticket_link(folder, ticket);
        assert_eq!(
            link("/w/lin", "INT-1").as_deref(),
            Some("https://linear.example/acme/issue/INT-1")
        );
        assert_eq!(link("/w/old", "JI-1"), None);
        assert_eq!(link("/w/eg", "EG-1"), None);
        assert_eq!(
            link("/w/gh", "GH-9").as_deref(),
            Some("https://github.example/org/repo/issues/9")
        );
    }

    #[test]
    fn a_ticket_takes_the_address_from_the_other_tickets_of_its_key() {
        let found = parse(NAMED_PROJECTS);
        let mut sessions = vec![
            // The folder of the tracker: its own address.
            linked_session("/w/platform", "PLAT-1", &[]),
            // The folder of no tracker, of a repository that is no tracker of the key, of a
            // tracker of another product: the key is the one the first session showed.
            linked_session("/w/elsewhere", "PLAT-2", &["PLAT-9"]),
            linked_session("/w/assistant", "PLAT-3", &[]),
            linked_session("/w/mirror", "PLAT-4", &[]),
            // A key nothing shows the tracker of, and a session with no ticket.
            linked_session("/w/elsewhere", "ZED-1", &[]),
            linked_session("/w/elsewhere", "", &[]),
            // The other trackers are linked by the same rule.
            linked_session("/w/shop", "ACME-1", &[]),
            linked_session("/w/assistant", "ACME-2", &[]),
            linked_session("/w/bank", "INT-1", &[]),
            linked_session("/w/elsewhere", "INT-2", &[]),
        ];
        found.link_tickets(&mut sessions);
        let urls: Vec<&str> = sessions.iter().map(|s| s.ticket_url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://track.example/issue/PLAT-1",
                "https://track.example/issue/PLAT-2",
                "https://track.example/issue/PLAT-3",
                "https://track.example/issue/PLAT-4",
                "",
                "",
                "https://jira.example/browse/ACME-1",
                "https://jira.example/browse/ACME-2",
                "https://linear.example/acme/issue/INT-1",
                "https://linear.example/acme/issue/INT-2",
            ]
        );
        assert_eq!(
            sessions[1].tasks[0].ticket_url,
            "https://track.example/issue/PLAT-9"
        );
    }

    #[test]
    fn issues_of_a_repository_are_linked_by_the_key_the_folder_shows() {
        let found = parse(
            r#"{"trackers": [
                {"name": "repo", "kind": "GitHub", "url": "https://github.com/o/r"}
            ],
            "mappings": [{"tracker": "repo", "project": "SHOP", "folders": ["shop"]}]}"#,
        );
        let mut sessions = vec![
            linked_session("/w/shop", "SHOP-7", &[]),
            linked_session("/w/elsewhere", "SHOP-8", &[]),
        ];
        found.link_tickets(&mut sessions);
        assert_eq!(sessions[0].ticket_url, "https://github.com/o/r/issues/7");
        assert_eq!(sessions[1].ticket_url, "https://github.com/o/r/issues/8");
    }

    #[test]
    fn a_key_two_trackers_show_is_left_to_the_folder() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://a.example"},
                {"name": "beta", "kind": "Jira", "url": "https://b.example"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "WEB", "folders": ["site-a"]},
                {"tracker": "beta", "project": "WEB", "folders": ["site-b"]}
            ]}"#,
        );
        let mut sessions = vec![
            linked_session("/w/site-a", "WEB-1 (alpha)", &[]),
            linked_session("/w/site-b", "WEB-2 (beta)", &[]),
            linked_session("/w/elsewhere", "WEB-3", &[]),
        ];
        found.link_tickets(&mut sessions);
        let urls: Vec<&str> = sessions.iter().map(|s| s.ticket_url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://a.example/issue/WEB-1",
                "https://b.example/browse/WEB-2",
                ""
            ]
        );
    }

    /// The addresses of a list of sessions, in order.
    fn urls_of(
        found: &Findings,
        sessions: &mut [super::super::rules::SessionMinutes],
    ) -> Vec<String> {
        found.link_tickets(sessions);
        sessions.iter().map(|s| s.ticket_url.clone()).collect()
    }

    #[test]
    fn a_tracker_that_has_the_key_but_no_address_lends_nothing_and_borrows_nothing() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack"},
                {"name": "beta", "kind": "Jira", "url": "https://b.example"},
                {"name": "gamma", "kind": "Redmine", "url": "https://g.example"},
                {"name": "delta", "kind": "YouTrack", "url": "https://d.example"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "WEB Site", "folders": ["site-a"]},
                {"tracker": "beta", "project": "WEB", "folders": ["site-b"]},
                {"tracker": "gamma", "project": "OPS", "folders": ["ops"]},
                {"tracker": "delta", "project": "OPS Ops", "folders": ["ops-yt"]}
            ]}"#,
        );
        let mut sessions = vec![
            // The folder of a tracker with no address has the key: no address, not the other's.
            linked_session("/w/site-a", "WEB-1", &[]),
            linked_session("/w/site-b", "WEB-2", &[]),
            linked_session("/w/elsewhere", "WEB-3", &[]),
            // The same for a tracker of a product the addresses of which are not known.
            linked_session("/w/ops", "OPS-1", &[]),
            linked_session("/w/ops-yt", "OPS-2", &[]),
            linked_session("/w/elsewhere", "OPS-3", &[]),
        ];
        assert_eq!(
            urls_of(&found, &mut sessions),
            [
                "",
                "https://b.example/browse/WEB-2",
                "",
                "",
                "https://d.example/issue/OPS-2",
                ""
            ]
        );
    }

    #[test]
    fn a_key_in_brackets_in_the_name_of_a_project_is_its_key() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://a.example"},
                {"name": "beta", "kind": "Jira", "url": "https://b.example"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "PLAT Platform", "folders": ["site-a"]},
                {"tracker": "beta", "project": "Platform migration (PLAT)", "folders": ["site-b"]}
            ]}"#,
        );
        assert_eq!(
            found.ticket_link("/w/site-b", "PLAT-2").as_deref(),
            Some("https://b.example/browse/PLAT-2")
        );
        let mut sessions = vec![
            linked_session("/w/site-a", "PLAT-1", &[]),
            linked_session("/w/site-b", "PLAT-2", &[]),
            // Two trackers have a project of the key: the folder decides, and this one says none.
            linked_session("/w/elsewhere", "PLAT-3", &[]),
        ];
        assert_eq!(
            urls_of(&found, &mut sessions),
            [
                "https://a.example/issue/PLAT-1",
                "https://b.example/browse/PLAT-2",
                ""
            ]
        );
    }

    #[test]
    fn a_key_the_projects_of_two_trackers_name_is_not_taken_from_one_of_them() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://a.example"},
                {"name": "beta", "kind": "Jira", "url": "https://b.example"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "WEB Site", "folders": ["site-a"]},
                {"tracker": "beta", "project": "WEB Shop", "folders": ["site-b"]}
            ]}"#,
        );
        // No session showed beta's key, but its project has it: a ticket of no folder is left alone.
        let mut sessions = vec![
            linked_session("/w/site-a", "WEB-1", &[]),
            linked_session("/w/elsewhere", "WEB-9", &[]),
        ];
        assert_eq!(
            urls_of(&found, &mut sessions),
            ["https://a.example/issue/WEB-1", ""]
        );
        // The two tickets with one id are two rows, as two projects with one key are.
        let ticket = |folder: &str| found.assign(folder, "WEB-1-x", &[]);
        assert_eq!(ticket("/w/site-a").ticket, "WEB-1 (alpha)");
        assert_eq!(ticket("/w/site-b").ticket, "WEB-1 (beta)");
        assert_eq!(ticket("/w/site-a").area, "WEB Site (alpha)");
        assert_eq!(ticket("/w/site-b").area, "WEB Shop (beta)");
        // With one tracker the id and the project stay as they are.
        let one = parse(
            r#"{"trackers": [{"name": "alpha", "kind": "YouTrack", "url": "https://a.example"}],
            "mappings": [{"tracker": "alpha", "project": "WEB Site", "folders": ["site-a"]}]}"#,
        );
        assert_eq!(one.assign("/w/site-a", "WEB-1-x", &[]).ticket, "WEB-1");
        assert_eq!(one.assign("/w/site-a", "", &[]).area, "WEB Site");
    }

    #[test]
    fn a_word_of_a_name_is_a_key_only_when_it_is_written_as_one() {
        // Two names that start with a word of the language are two projects, not one key.
        let found = parse(
            r#"{"trackers": [
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"},
                {"name": "jr", "kind": "Jira", "url": "https://jr.example"}
            ],
            "mappings": [
                {"tracker": "yt", "project": "Platform backend", "folders": ["back"]},
                {"tracker": "jr", "project": "Platform docs", "folders": ["docs"]}
            ]}"#,
        );
        assert_eq!(found.assign("/w/back", "", &[]).area, "Platform backend");
        assert_eq!(found.assign("/w/docs", "", &[]).area, "Platform docs");
        // A word in brackets that is written as a word (`iOS`) is no key of the project beside the
        // other tracker's `IOS`: the stored labels of both stay as they are.
        let found = parse(
            r#"{"trackers": [
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"},
                {"name": "jr", "kind": "Jira", "url": "https://jr.example"}
            ],
            "mappings": [
                {"tracker": "yt", "project": "Mobile app (iOS)", "folders": ["app"]},
                {"tracker": "jr", "project": "IOS", "folders": ["ios"]}
            ]}"#,
        );
        let jira = found.assign("/w/ios", "IOS-5-x", &[]);
        assert_eq!(jira.area, "IOS");
        assert_eq!(jira.ticket, "IOS-5");
        assert_eq!(found.assign("/w/app", "", &[]).area, "Mobile app (iOS)");
        assert_eq!(
            found.ticket_link("/w/ios", "IOS-5").as_deref(),
            Some("https://jr.example/browse/IOS-5")
        );
        // A key written as one still counts, at the start of the name and in brackets, and tells
        // the two trackers apart.
        let found = parse(
            r#"{"trackers": [
                {"name": "yt", "kind": "YouTrack", "url": "https://yt.example"},
                {"name": "jr", "kind": "Jira", "url": "https://jr.example"}
            ],
            "mappings": [
                {"tracker": "yt", "project": "Mobile app (IOS)", "folders": ["app"]},
                {"tracker": "jr", "project": "IOS", "folders": ["ios"]}
            ]}"#,
        );
        assert_eq!(found.assign("/w/ios", "IOS-5-x", &[]).area, "IOS (jr)");
        assert_eq!(found.assign("/w/ios", "IOS-5-x", &[]).ticket, "IOS-5 (jr)");
        assert_eq!(
            found.assign("/w/app", "", &[]).area,
            "Mobile app (IOS) (yt)"
        );
        // The shape is the one of the ids: `ISO` is no key, and a key is 2 to 10 letters.
        assert!(assign::is_ticket_key("PLAT"));
        assert!(assign::is_ticket_key("AB"));
        assert!(!assign::is_ticket_key("A"));
        assert!(!assign::is_ticket_key("ISO"));
        assert!(!assign::is_ticket_key("Platform"));
        assert!(!assign::is_ticket_key("iOS"));
        assert!(!assign::is_ticket_key("PLATFORMING"));
        assert!(!assign::is_ticket_key("PLAT docs"));
    }

    #[test]
    fn the_kind_names_the_product_first_and_by_whole_words() {
        let product = |kind: &str, name: &str| {
            Tracker {
                name: name.to_owned(),
                kind: kind.to_owned(),
                url: String::new(),
            }
            .product()
        };
        assert_eq!(product("GitHub Issues", "x"), Some(Product::GitHub));
        assert_eq!(product("Jira", "Linear mirror"), Some(Product::Jira));
        // The address in a name is not a word of it: `linear` in `linear-team` names no product.
        assert_eq!(
            product("", "GitHub (github.com/linear-team/repo)"),
            Some(Product::GitHub)
        );
        assert_eq!(
            product("issue tracker", "GitHub (github.com/linear-team/repo)"),
            Some(Product::GitHub)
        );
        assert_eq!(product("", "Nonlinear solver"), None);
        // A kind that names another tracker leaves the name alone, and two products name none.
        assert_eq!(product("Notion", "Linear algebra course"), None);
        assert_eq!(product("GitHub or GitLab", "x"), None);
        assert_eq!(product("", "Jira and GitHub"), None);
        assert_eq!(
            product("", "Linear (linear.app/team)"),
            Some(Product::Linear)
        );
        // And so a tracker of the name is not taken for another's.
        let found = parse(
            r#"{"trackers": [
                {"name": "GitHub (github.com/linear-team/repo)", "kind": "tracker"},
                {"name": "Linear algebra course", "kind": "Notion", "url": "https://notion.example/x"}
            ],
            "mappings": [
                {"tracker": "GitHub (github.com/linear-team/repo)", "project": "REPO", "folders": ["repo"]},
                {"tracker": "Linear algebra course", "project": "LA", "folders": ["course"]}
            ]}"#,
        );
        assert_eq!(
            found.ticket_link("/w/repo", "REPO-5").as_deref(),
            Some("https://github.com/linear-team/repo/issues/5")
        );
        assert_eq!(found.ticket_link("/w/course", "LA-1"), None);
    }

    #[test]
    fn a_kind_that_names_no_other_tracker_leaves_the_product_to_the_name() {
        let product = |kind: &str, name: &str| {
            Tracker {
                name: name.to_owned(),
                kind: kind.to_owned(),
                url: String::new(),
            }
            .product()
        };
        // Whatever the kind says that is not a tracker, the name is read.
        for kind in [
            "self-hosted",
            "work tracker",
            "issue tracker",
            "Cloud",
            "on premises",
            "",
        ] {
            assert_eq!(
                product(kind, "YouTrack (yt.acme.com)"),
                Some(Product::YouTrack),
                "{kind}"
            );
            assert_eq!(
                product(kind, "Acme (linear.app/acme)"),
                Some(Product::Linear),
                "{kind}"
            );
        }
        // The host of an address names the product, its path never does.
        assert_eq!(
            product("self-hosted", "Acme (gitlab.acme.com/linear/jira)"),
            Some(Product::GitLab)
        );
        assert_eq!(product("self-hosted", "Acme (tasks.acme.com)"), None);
        // A kind that names another tracker, known or not as a product, leaves the name alone.
        for kind in ["Notion", "Asana board", "Azure DevOps", "Redmine"] {
            assert_eq!(product(kind, "Linear algebra course"), None, "{kind}");
            assert_eq!(product(kind, "YouTrack (yt.acme.com)"), None, "{kind}");
        }
        // And a kind that names a product is that product, whatever the name says.
        assert_eq!(
            product("self-hosted Jira", "YouTrack (yt.acme.com)"),
            Some(Product::Jira)
        );
        // The links follow: a tracker of such a kind has the address its name carries.
        let found = parse(
            r#"{"trackers": [
                {"name": "YouTrack (yt.acme.com)", "kind": "self-hosted"},
                {"name": "Acme (linear.app/acme)", "kind": "issue tracker"},
                {"name": "Jira (jira.acme.com:8443)", "kind": "work tracker"}
            ],
            "mappings": [
                {"tracker": "YouTrack (yt.acme.com)", "project": "YT", "folders": ["yt"]},
                {"tracker": "Acme (linear.app/acme)", "project": "LIN", "folders": ["lin"]},
                {"tracker": "Jira (jira.acme.com:8443)", "project": "JI", "folders": ["ji"]}
            ]}"#,
        );
        let link = |folder: &str, ticket: &str| found.ticket_link(folder, ticket);
        assert_eq!(
            link("/w/yt", "YT-1").as_deref(),
            Some("https://yt.acme.com/issue/YT-1")
        );
        assert_eq!(
            link("/w/lin", "LIN-2").as_deref(),
            Some("https://linear.app/acme/issue/LIN-2")
        );
        assert_eq!(
            link("/w/ji", "JI-3").as_deref(),
            Some("https://jira.acme.com:8443/browse/JI-3")
        );
    }

    #[test]
    fn a_name_gives_an_address_only_when_it_is_written_as_one() {
        let base = |name: &str| {
            Tracker {
                name: name.to_owned(),
                kind: "Jira".to_owned(),
                url: String::new(),
            }
            .base()
        };
        // Files, versions, names of products, numbers and a machine of one's own are no hosts, in
        // brackets or not.
        for name in [
            "Jira (README.md)",
            "Jira (Node.js)",
            "Jira (Node.JS)",
            "Jira (next.js)",
            "Jira (ASP.NET)",
            "Jira (v1.2.3)",
            "Jira (10.0.0.5:8080)",
            "Jira (localhost:8080)",
            "Jira 2024.1 server",
            "Jira e.g. cloud",
            "Jira, see notes.md",
            "Jira ASP.NET",
            "Jira Node.js",
            "Jira (jira.acme.com:port)",
            // A host of an ending nobody knows, with no product named before it.
            "Tasks tasks.acme.corp",
        ] {
            assert_eq!(base(name), None, "{name}");
        }
        // A host in brackets, with a port, in any case; the address is the host in lower case.
        for (name, address) in [
            ("Jira (acme.atlassian.net)", "https://acme.atlassian.net"),
            ("Linear [linear.app/team]", "https://linear.app/team"),
            ("Jira (jira.acme.com:8443)", "https://jira.acme.com:8443"),
            ("Jira (JIRA.ACME.COM)", "https://jira.acme.com"),
            ("Jira (Jira.Acme.com/jira)", "https://jira.acme.com/jira"),
            // A host written outside brackets, when nothing else could be it.
            (
                "YouTrack - youtrack.example.com",
                "https://youtrack.example.com",
            ),
            ("Acme tasks at yt.acme.com", "https://yt.acme.com"),
            (
                "Jira at jira.acme.com:8443/jira",
                "https://jira.acme.com:8443/jira",
            ),
            ("Jira docs.example.com", "https://docs.example.com"),
            ("Jira at jira.acme.com.", "https://jira.acme.com"),
            // A host of an unknown ending, after the name of a product.
            ("YouTrack tracker.acme.corp", "https://tracker.acme.corp"),
            // The address written with its scheme.
            (
                "Jira https://jira.example.com/ cloud",
                "https://jira.example.com",
            ),
            (
                "Jira (http://jira.local:8080/jira)",
                "http://jira.local:8080/jira",
            ),
        ] {
            assert_eq!(base(name).as_deref(), Some(address), "{name}");
        }
        // The address the setup found is the one that counts.
        let found = Tracker {
            name: "Jira (acme.atlassian.net)".to_owned(),
            kind: "Jira".to_owned(),
            url: "https://other.example".to_owned(),
        };
        assert_eq!(found.base().as_deref(), Some("https://other.example"));
    }

    #[test]
    fn a_half_written_file_is_not_findings() {
        assert!(Findings::try_parse("{\"mappings\": [").is_none());
        assert!(Findings::try_parse("[]").is_none());
        assert!(Findings::try_parse("{}").is_some());
    }
}
