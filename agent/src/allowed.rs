//! What the person allows the agent to read from the screen: applications (by bundle id), the
//! websites of Chrome and Safari (by host), and for each of them the chats to read.
//!
//! The lists are in their own field of the settings file. Everything is on until the person
//! switches it off: an application or a host that is not in the lists is read, and the lists hold
//! what is switched off, and the chats an entry is narrowed to. Chrome and Safari are judged by
//! the host of the open tab alone; the application switch of a browser does not count. A window
//! with no tab address, and a private window, is not read.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::activity::screen_time::{epoch, site_of};
use crate::browser_tabs::Browser;
use crate::screen::{self, Reading};
use crate::settings::Error;

/// How far back the applications and hosts seen in front are offered.
pub const SEEN_DAYS: u64 = 7;
/// The most applications, and the most hosts, the lists hold.
const MAX_ENTRIES: usize = 1000;
/// The most chats one entry holds, and the longest one.
const MAX_CHATS: usize = 100;
const MAX_TEXT: usize = 200;

/// The bundle ids of the system processes and of this app, which are never listed and never read,
/// whatever the lists say: the login and lock screen, the password and keychain prompts, the screen
/// saver, the system alerts, and Construct's own windows.
const NEVER_READ: [&str; 5] = [
    "com.apple.loginwindow",
    "com.apple.SecurityAgent",
    "com.apple.ScreenSaver.Engine",
    "com.apple.UserNotificationCenter",
    "cf.construct.browser",
];

fn never_read(bundle_id: &str) -> bool {
    NEVER_READ
        .iter()
        .any(|id| id.eq_ignore_ascii_case(bundle_id))
}

/// One application or website the person has made a choice about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// The bundle id of an application, or the host of a website.
    pub id: String,
    /// The name the person knows it by.
    pub name: String,
    /// Whether it is read; an entry that does not say is on.
    pub on: bool,
    /// The chats to read: a window or tab whose title holds one of them (case ignored) is read;
    /// with none, every window is.
    pub chats: Vec<String>,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            on: true,
            chats: Vec::new(),
        }
    }
}

/// The lists, as the settings file holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Allowed {
    pub apps: Vec<Entry>,
    pub hosts: Vec<Entry>,
}

/// A change of one entry; what is `None` stays as it is.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EntryUpdate {
    /// The bundle id (applications) or the host (websites).
    #[serde(alias = "bundle_id", alias = "host")]
    id: String,
    name: Option<String>,
    on: Option<bool>,
    chats: Option<Vec<String>>,
}

/// The change of the lists a settings request holds.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AllowedUpdate {
    apps: Vec<EntryUpdate>,
    hosts: Vec<EntryUpdate>,
}

fn clean(text: &str) -> Result<String, Error> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT || text.chars().any(char::is_control) {
        return Err(Error::InvalidRequest);
    }
    Ok(text.to_owned())
}

/// A host as it is kept: lower case, no `www.`.
fn clean_host(host: &str) -> Result<String, Error> {
    let host = clean(host)?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    let legal = host
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if host.is_empty() || !legal {
        return Err(Error::InvalidRequest);
    }
    Ok(host)
}

fn clean_app(id: &str) -> Result<String, Error> {
    let id = clean(id)?;
    if id.chars().any(char::is_whitespace) {
        return Err(Error::InvalidRequest);
    }
    Ok(id)
}

fn clean_chats(chats: &[String]) -> Result<Vec<String>, Error> {
    let mut kept: Vec<String> = Vec::new();
    for chat in chats {
        if chat.trim().is_empty() {
            continue;
        }
        let chat = clean(chat)?;
        if !kept.iter().any(|k| k.to_lowercase() == chat.to_lowercase()) {
            kept.push(chat);
        }
    }
    if kept.len() > MAX_CHATS {
        return Err(Error::InvalidRequest);
    }
    Ok(kept)
}

fn upsert(
    list: &mut Vec<Entry>,
    updates: &[EntryUpdate],
    key: fn(&str) -> Result<String, Error>,
) -> Result<(), Error> {
    for update in updates {
        let id = key(&update.id)?;
        let found = list.iter().position(|e| e.id.eq_ignore_ascii_case(&id));
        let at = found.unwrap_or_else(|| {
            list.push(Entry {
                name: id.clone(),
                id: id.clone(),
                ..Entry::default()
            });
            list.len() - 1
        });
        let entry = &mut list[at];
        if let Some(name) = &update.name {
            entry.name = clean(name)?;
        }
        if let Some(on) = update.on {
            entry.on = on;
        }
        if let Some(chats) = &update.chats {
            entry.chats = clean_chats(chats)?;
        }
    }
    if list.len() > MAX_ENTRIES {
        return Err(Error::InvalidRequest);
    }
    Ok(())
}

impl Allowed {
    /// These lists with `update` applied.
    ///
    /// # Errors
    /// [`Error::InvalidRequest`] for an empty or odd id, a text too long or too many entries.
    pub fn changed(&self, update: &AllowedUpdate) -> Result<Self, Error> {
        let mut next = self.clone();
        upsert(&mut next.apps, &update.apps, clean_app)?;
        upsert(&mut next.hosts, &update.hosts, clean_host)?;
        Ok(next)
    }

    fn app(&self, bundle_id: &str) -> Option<&Entry> {
        self.apps
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(bundle_id))
    }

    /// Whether the window `reading` describes may be read: its application, or for Chrome and
    /// Safari its host, is not switched off, and so is a chat when chats are typed.
    #[must_use]
    pub fn permits(&self, reading: &Reading) -> bool {
        let Some(app) = &reading.app else {
            return false;
        };
        if never_read(&app.bundle_id) {
            return false;
        }
        let (entry, titles) = if Browser::from_bundle_id(&app.bundle_id).is_some() {
            let Some(tab) = reading.tab.as_ref().filter(|tab| !tab.private) else {
                return false;
            };
            let host = site_of(&tab.url);
            if host.is_empty() {
                return false;
            }
            (
                self.hosts.iter().find(|e| e.id == host),
                [Some(tab.title.as_str()), reading.window_title.as_deref()],
            )
        } else {
            (
                self.app(&app.bundle_id),
                [
                    reading.window_title.as_deref(),
                    reading.tab.as_ref().map(|tab| tab.title.as_str()),
                ],
            )
        };
        entry.is_none_or(|entry| {
            entry.on
                && (entry.chats.is_empty()
                    || entry.chats.iter().any(|chat| {
                        let chat = chat.to_lowercase();
                        titles
                            .iter()
                            .flatten()
                            .any(|title| title.to_lowercase().contains(&chat))
                    }))
        })
    }

    /// Whether the chat's tools may use the application `bundle_id`: it is not switched off.
    /// Chrome and Safari count as on here: the tools judge them by the tab, with [`Self::permits`].
    /// The chats of the application narrow the tools by window, see [`Self::app_chats`].
    #[must_use]
    pub fn permits_app(&self, bundle_id: &str) -> bool {
        !never_read(bundle_id)
            && (Browser::from_bundle_id(bundle_id).is_some()
                || self.app(bundle_id).is_none_or(|e| e.on))
    }

    /// The chats typed for the application `bundle_id`; with none, every window is read.
    #[must_use]
    pub fn app_chats(&self, bundle_id: &str) -> Vec<String> {
        self.app(bundle_id)
            .map(|entry| entry.chats.clone())
            .unwrap_or_default()
    }

    /// The `reads` part of the settings answer: every entry of the lists, and every application
    /// and host in `seen` that they lack, on.
    #[must_use]
    pub fn answer(&self, seen: &Seen) -> Value {
        let mut apps = self.apps.clone();
        for (id, name) in &seen.apps {
            if !apps.iter().any(|e| e.id.eq_ignore_ascii_case(id)) {
                apps.push(Entry {
                    id: id.clone(),
                    name: name.clone(),
                    ..Entry::default()
                });
            }
        }
        let mut hosts = self.hosts.clone();
        for host in &seen.hosts {
            if !hosts.iter().any(|e| e.id == *host) {
                hosts.push(Entry {
                    id: host.clone(),
                    name: host.clone(),
                    ..Entry::default()
                });
            }
        }
        apps.sort_by_key(|e| e.name.to_lowercase());
        hosts.sort_by_key(|e| e.id.clone());
        json!({
            "apps": apps.iter().map(|e| json!({
                "bundle_id": e.id, "name": e.name, "on": e.on, "chats": e.chats,
            })).collect::<Vec<_>>(),
            "hosts": hosts.iter().map(|e| json!({
                "host": e.id, "on": e.on, "chats": e.chats,
            })).collect::<Vec<_>>(),
        })
    }
}

/// What the chat's tools ask of the lists.
pub trait Reads {
    /// See [`Allowed::permits`].
    fn permits(&self, reading: &Reading) -> bool;
    /// See [`Allowed::permits_app`].
    fn permits_app(&self, bundle_id: &str) -> bool;
    /// See [`Allowed::app_chats`].
    fn app_chats(&self, bundle_id: &str) -> Vec<String>;
}

impl Reads for Allowed {
    fn permits(&self, reading: &Reading) -> bool {
        Allowed::permits(self, reading)
    }

    fn permits_app(&self, bundle_id: &str) -> bool {
        Allowed::permits_app(self, bundle_id)
    }

    fn app_chats(&self, bundle_id: &str) -> Vec<String> {
        Allowed::app_chats(self, bundle_id)
    }
}

/// The applications (bundle id and name) and the hosts that were in front lately.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub apps: BTreeMap<String, String>,
    pub hosts: Vec<String>,
}

/// What the screen samples under `dir` (the `screen` folder of the records) show in front in the
/// [`SEEN_DAYS`] before `now`. Browsers are listed by host only, and a private tab by nothing.
#[must_use]
pub fn seen(dir: &Path, now: SystemTime) -> Seen {
    let mut found = Seen::default();
    let Some(since) = now
        .checked_sub(Duration::from_hours(24 * SEEN_DAYS))
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok())
    else {
        return found;
    };
    let Ok(files) = std::fs::read_dir(dir) else {
        return found;
    };
    let mut paths: Vec<_> = files
        .filter_map(Result::ok)
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    // The days are named by date: the newest last, so a name seen later wins.
    paths.sort();
    // A day's file may hold times of the day before (the days are local): look one more back.
    let keep = usize::try_from(SEEN_DAYS).unwrap_or(7) + 2;
    let from = paths.len().saturating_sub(keep);
    for path in &paths[from..] {
        for line in screen::read_file(path).unwrap_or_default() {
            if epoch(&line.until).is_none_or(|until| until < since) {
                continue;
            }
            let Some(app) = line
                .reading
                .app
                .as_ref()
                .filter(|a| !never_read(&a.bundle_id))
            else {
                continue;
            };
            if Browser::from_bundle_id(&app.bundle_id).is_some() {
                let host = line
                    .reading
                    .tab
                    .as_ref()
                    .filter(|tab| !tab.private)
                    .map(|tab| site_of(&tab.url))
                    .filter(|host| !host.is_empty());
                if let Some(host) = host
                    && !found.hosts.contains(&host)
                {
                    found.hosts.push(host);
                }
            } else {
                found.apps.insert(app.bundle_id.clone(), app.name.clone());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{App, Tab};

    fn lists(json: &str) -> Allowed {
        Allowed::default()
            .changed(&serde_json::from_str(json).unwrap())
            .unwrap()
    }

    fn window(bundle_id: &str, title: &str, tab: Option<(&str, bool)>) -> Reading {
        Reading {
            app: Some(App {
                name: bundle_id.into(),
                bundle_id: bundle_id.into(),
            }),
            window_title: Some(title.into()),
            tab: tab.map(|(url, private)| Tab {
                title: title.into(),
                url: url.into(),
                private,
            }),
            ..Reading::default()
        }
    }

    const LISTS: &str = r#"{
        "apps":[
            {"bundle_id":"test.Mail","on":false},
            {"bundle_id":"test.Zulip","chats":["Ann"]},
            {"bundle_id":"com.google.Chrome","on":false}],
        "hosts":[
            {"host":"b.example","on":false},
            {"host":"c.example","chats":["Plan"]}]}"#;

    #[test]
    fn an_application_is_read_unless_it_is_switched_off() {
        let allowed = lists(LISTS);
        for (bundle_id, expected) in [
            ("test.Notes", true),
            ("TEST.NOTES", true),
            ("test.Mail", false),
            ("TEST.mail", false),
        ] {
            assert_eq!(
                allowed.permits(&window(bundle_id, "Title", None)),
                expected,
                "{bundle_id}"
            );
        }
        assert!(!Allowed::default().permits(&Reading::default()));
    }

    #[test]
    fn system_prompts_and_the_app_itself_are_never_read() {
        let allowed = Allowed::default();
        for bundle_id in [
            "com.apple.loginwindow",
            "com.apple.SecurityAgent",
            "COM.APPLE.screensaver.engine",
            "com.apple.UserNotificationCenter",
            "cf.construct.browser",
        ] {
            assert!(
                !allowed.permits(&window(bundle_id, "Title", None)),
                "{bundle_id}"
            );
            assert!(!allowed.permits_app(bundle_id), "{bundle_id}");
        }
        assert!(allowed.permits(&window("com.apple.Notes", "Title", None)));
        assert!(allowed.permits_app("com.apple.Notes"));
    }

    #[test]
    fn system_prompts_are_not_listed_as_seen() {
        let dir = std::env::temp_dir().join(format!("construct-seen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = time::OffsetDateTime::now_utc();
        let stamp = now
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let lines: Vec<String> = [
            "com.apple.loginwindow",
            "cf.construct.browser",
            "test.Notes",
        ]
        .iter()
        .map(|id| {
            json!({
                "time": stamp, "until": stamp, "samples": 1,
                    "idle_seconds": 0, "call": false, "locked": false,
                "app": {"name": id, "bundle_id": id},
            })
            .to_string()
        })
        .collect();
        std::fs::write(dir.join("2026-01-01.jsonl"), lines.join("\n") + "\n").unwrap();
        let found = seen(&dir, now.into());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found.apps,
            BTreeMap::from([("test.Notes".to_owned(), "test.Notes".to_owned())])
        );
    }

    #[test]
    fn typed_chats_narrow_an_entry_that_is_on() {
        let allowed = lists(LISTS);
        for (title, expected) in [("with ANN", true), ("Bob", false), ("", false)] {
            assert_eq!(
                allowed.permits(&window("test.Zulip", title, None)),
                expected,
                "{title}"
            );
        }
    }

    #[test]
    fn a_browser_is_judged_by_the_host_of_its_tab_alone() {
        let allowed = lists(LISTS);
        let chrome = |url, title, private| {
            allowed.permits(&window("com.google.Chrome", title, Some((url, private))))
        };
        assert!(chrome("https://a.example/x", "A", false));
        assert!(chrome("https://www.A.example/x", "A", false));
        assert!(!chrome("https://b.example/x", "A", false));
        assert!(chrome("https://c.example/x", "Q4 plan", false));
        assert!(!chrome("https://c.example/x", "Notes", false));
        assert!(!chrome("https://a.example/x", "A", true));
        assert!(!chrome("about:blank", "A", false));
        assert!(!allowed.permits(&window("com.google.Chrome", "A", None)));
    }

    #[test]
    fn the_tools_use_every_application_that_is_not_switched_off() {
        let allowed = lists(LISTS);
        assert!(allowed.permits_app("test.Notes"));
        assert!(allowed.permits_app("test.Zulip"));
        assert!(!allowed.permits_app("test.mail"));
        assert!(allowed.permits_app("com.google.Chrome"));
        assert!(allowed.permits_app("com.apple.Safari"));
    }

    #[test]
    fn an_entry_made_with_no_on_is_on() {
        let allowed = lists(
            r#"{"apps":[{"bundle_id":"test.Notes","chats":["Ann"]}],"hosts":[{"host":"a.example"}]}"#,
        );
        assert!(allowed.apps[0].on && allowed.hosts[0].on);
    }

    #[test]
    fn the_answer_lists_what_was_seen_and_is_not_in_the_lists_as_on() {
        let allowed = lists(LISTS);
        let seen = Seen {
            apps: BTreeMap::from([
                ("test.Notes".to_owned(), "Notes".to_owned()),
                ("test.mail".to_owned(), "Mail".to_owned()),
            ]),
            hosts: vec!["d.example".to_owned(), "b.example".to_owned()],
        };
        let answer = allowed.answer(&seen);
        let on = |list: &str, key: &str, id: &str| {
            answer[list]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e[key] == id)
                .map(|e| e["on"].as_bool().unwrap())
        };
        assert_eq!(on("apps", "bundle_id", "test.Notes"), Some(true));
        assert_eq!(on("apps", "bundle_id", "test.Mail"), Some(false));
        assert_eq!(on("apps", "bundle_id", "test.mail"), None);
        assert_eq!(on("hosts", "host", "d.example"), Some(true));
        assert_eq!(on("hosts", "host", "b.example"), Some(false));
        assert_eq!(answer["apps"].as_array().unwrap().len(), 4);
    }
}
