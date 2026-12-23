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

use connectors::ScreenText;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::activity::screen_time::{epoch, site_of};
use crate::browser_tabs::Browser;
use crate::screen::{self, Reading};
use crate::settings::Error;

/// How far back the applications and hosts seen in front are offered.
pub const SEEN_DAYS: u64 = 7;
/// The shortest title of a tab that is taken out of the text of its window: a shorter one would
/// take out lines that only share a word with it.
const MIN_HIDDEN_TITLE: usize = 3;

/// The most applications, and the most hosts, the lists hold.
const MAX_ENTRIES: usize = 1000;
/// The most chats one entry holds, and the longest one.
const MAX_CHATS: usize = 100;
const MAX_TEXT: usize = 200;

/// The bundle ids that are never listed and never read from the screen, whatever the lists say: the
/// login and lock screen, the password and keychain prompts, the screen saver, the system alerts,
/// Construct's own windows, and the Claude and ChatGPT apps, whose chats are sources of their own
/// with their own switches.
const NEVER_READ: [&str; 8] = [
    "com.apple.loginwindow",
    "com.apple.SecurityAgent",
    "com.apple.ScreenSaver.Engine",
    "com.apple.UserNotificationCenter",
    "cf.construct.browser",
    "com.anthropic.claudefordesktop",
    "com.openai.chat",
    "com.openai.codex",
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
    sampled: &BTreeMap<String, String>,
) -> Result<(), Error> {
    for update in updates {
        let id = key(&update.id)?;
        let found = list.iter().position(|e| e.id.eq_ignore_ascii_case(&id));
        let at = if let Some(at) = found {
            at
        } else {
            // The name of a new entry is the one the samples gave the application: the
            // windows are matched by it, and the settings show another one.
            let name = match (sampled.get(&id), &update.name) {
                (Some(name), _) => name.clone(),
                (None, Some(name)) => clean(name)?,
                (None, None) => id.clone(),
            };
            list.push(Entry {
                name,
                id: id.clone(),
                ..Entry::default()
            });
            list.len() - 1
        };
        let entry = &mut list[at];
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
        self.changed_seen(update, &Seen::default())
    }

    /// Like [`Self::changed`]; an application new to the list is named as the samples in `seen`
    /// name it, not as the request does, and an entry keeps its name: the settings show the
    /// name the system gives, which is not the one the windows are matched by.
    ///
    /// # Errors
    /// As [`Self::changed`].
    pub fn changed_seen(&self, update: &AllowedUpdate, seen: &Seen) -> Result<Self, Error> {
        let mut next = self.clone();
        upsert(&mut next.apps, &update.apps, clean_app, &seen.apps)?;
        upsert(&mut next.hosts, &update.hosts, clean_host, &BTreeMap::new())?;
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
        let host = reading
            .tab
            .as_ref()
            .filter(|tab| !tab.private)
            .map(|tab| site_of(&tab.url));
        self.judge(&Window {
            bundle_id: &app.bundle_id,
            application: &app.name,
            host: host.as_deref(),
            titles: [
                reading.window_title.as_deref(),
                reading.tab.as_ref().map(|tab| tab.title.as_str()),
            ],
        })
    }

    /// The titles of the tabs of the window of `reading` that may not be read: a website switched
    /// off, or a page that is none of the typed chats of its website. The text of a browser window
    /// shows the titles of all its tabs, so these are taken out of it (see [`without_titles`]).
    #[must_use]
    pub fn hidden_titles(&self, reading: &Reading) -> Vec<String> {
        let (Some(app), Some(tab)) = (reading.app.as_ref(), reading.tab.as_ref()) else {
            return Vec::new();
        };
        tab.others
            .iter()
            .filter(|(title, url)| {
                let host = site_of(url);
                // A tab with no website (a new tab, the start page) holds nothing to keep back.
                !host.is_empty()
                    && title.trim().chars().count() >= MIN_HIDDEN_TITLE
                    && !self.judge(&Window {
                        bundle_id: &app.bundle_id,
                        application: &app.name,
                        host: Some(&host),
                        titles: [Some(title), None],
                    })
            })
            .map(|(title, _)| title.clone())
            .collect()
    }

    /// Whether the window a kept text was read from may be read: what [`Self::permits`] says of
    /// that window. A text kept before the bundle id was noted is judged by its application name.
    #[must_use]
    pub fn permits_text(&self, read: &ScreenText) -> bool {
        let host = (!read.private)
            .then(|| read.address.as_deref().map(site_of))
            .flatten();
        self.judge(&Window {
            bundle_id: &read.bundle_id,
            application: &read.application,
            host: host.as_deref(),
            titles: [Some(&read.title), None],
        })
    }

    /// Whether the place of a window (see [`place_of`](crate::suggest)) may be read: its
    /// application, address and title as [`Self::permits_text`] judges them, by the application
    /// name, for a place has no bundle id.
    #[must_use]
    pub fn permits_place(&self, place: &str) -> bool {
        let place = Place::parse(place);
        let host = (!place.private)
            .then(|| place.address.map(site_of))
            .flatten();
        self.judge(&Window {
            bundle_id: "",
            application: place.application,
            host: host.as_deref(),
            titles: [Some(place.title), None],
        })
    }

    /// The one rule the read gate and the forgetting share.
    fn judge(&self, window: &Window<'_>) -> bool {
        if never_read(window.bundle_id) {
            return false;
        }
        let browser = if window.bundle_id.is_empty() {
            Browser::from_name(window.application)
        } else {
            Browser::from_bundle_id(window.bundle_id)
        };
        let entry = if browser.is_some() {
            let Some(host) = window.host.filter(|host| !host.is_empty()) else {
                return false;
            };
            self.hosts.iter().find(|e| e.id == host)
        } else if window.bundle_id.is_empty() {
            self.apps.iter().find(|e| {
                !window.application.is_empty() && e.name.eq_ignore_ascii_case(window.application)
            })
        } else {
            self.app(window.bundle_id)
        };
        entry.is_none_or(|entry| {
            entry.on
                && (entry.chats.is_empty()
                    || entry.chats.iter().any(|chat| {
                        let chat = chat.to_lowercase();
                        window
                            .titles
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
    pub fn answer(&self, seen: &Seen, names: impl Fn(&str) -> Option<String>) -> Value {
        let mut apps = self.apps.clone();
        // What was only seen is shown up to the same count as the lists, so the answer stays
        // bounded however many applications and sites the screen has shown.
        for (id, name) in &seen.apps {
            if apps.len() >= MAX_ENTRIES {
                break;
            }
            if !apps.iter().any(|e| e.id.eq_ignore_ascii_case(id)) {
                apps.push(Entry {
                    id: id.clone(),
                    name: name.clone(),
                    ..Entry::default()
                });
            }
        }
        for entry in &mut apps {
            if let Some(name) = names(&entry.id) {
                entry.name = name;
            }
        }
        let mut hosts = self.hosts.clone();
        for host in &seen.hosts {
            if hosts.len() >= MAX_ENTRIES {
                break;
            }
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

/// Ends the place of a private window.
pub const PRIVATE_NOTE: &str = " (private window)";

/// A window as the lists judge it.
struct Window<'a> {
    /// Empty when only the application name is known.
    bundle_id: &'a str,
    application: &'a str,
    /// The host of the open tab; none with no address, or in a private window.
    host: Option<&'a str>,
    /// The titles a chat is looked for in.
    titles: [Option<&'a str>; 2],
}

/// A place as `place_of` writes it: `Application, "title" <address> (private window)`, each part
/// left out when it is empty.
struct Place<'a> {
    application: &'a str,
    title: &'a str,
    address: Option<&'a str>,
    private: bool,
}

impl<'a> Place<'a> {
    fn parse(place: &'a str) -> Self {
        let place = place.trim();
        let (rest, private) = match place.strip_suffix(PRIVATE_NOTE) {
            Some(rest) => (rest, true),
            None => (place, false),
        };
        let (rest, address) = match rest
            .strip_suffix('>')
            .and_then(|r| r.rfind('<').map(|at| (&r[..at], &r[at + 1..])))
        {
            Some((rest, address)) => (rest.trim_end(), Some(address)),
            None => (rest, None),
        };
        let (application, title) = match rest.strip_suffix('"') {
            Some(quoted) if quoted.starts_with('"') => ("", &quoted[1..]),
            Some(quoted) => quoted
                .split_once(", \"")
                .map_or((rest, ""), |(application, title)| (application, title)),
            None => (rest, ""),
        };
        Self {
            application,
            title,
            address,
            private,
        }
    }
}

/// What the chat's tools ask of the lists.
pub trait Reads {
    /// See [`Allowed::permits`].
    fn permits(&self, reading: &Reading) -> bool;
    /// See [`Allowed::hidden_titles`].
    fn hidden_titles(&self, reading: &Reading) -> Vec<String>;
    /// See [`Allowed::permits_app`].
    fn permits_app(&self, bundle_id: &str) -> bool;
    /// See [`Allowed::app_chats`].
    fn app_chats(&self, bundle_id: &str) -> Vec<String>;
}

impl Reads for Allowed {
    fn permits(&self, reading: &Reading) -> bool {
        Allowed::permits(self, reading)
    }

    fn hidden_titles(&self, reading: &Reading) -> Vec<String> {
        Allowed::hidden_titles(self, reading)
    }

    fn permits_app(&self, bundle_id: &str) -> bool {
        Allowed::permits_app(self, bundle_id)
    }

    fn app_chats(&self, bundle_id: &str) -> Vec<String> {
        Allowed::app_chats(self, bundle_id)
    }
}

/// `text` without the lines that hold one of `titles`: the tabs of a browser window that may not
/// be read show their titles in the text of the window, each on a line of its own. A line is left
/// out when it holds the title as given, which is at most what the tab script returns of it.
#[must_use]
pub fn without_titles(text: &str, titles: &[String]) -> String {
    let titles: Vec<&str> = titles
        .iter()
        .map(|title| title.trim())
        .filter(|title| !title.is_empty())
        .collect();
    if titles.is_empty() {
        return text.to_owned();
    }
    let mut kept = String::with_capacity(text.len());
    for line in text.lines() {
        if !titles.iter().any(|title| line.contains(title)) {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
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
    seen_within(dir, now, SEEN_DAYS)
}

/// Like [`seen`], over `days` days: a change of the lists looks a day further back than the
/// answer that listed them, so what the answer listed is still known when the change comes.
#[must_use]
pub fn seen_within(dir: &Path, now: SystemTime, days: u64) -> Seen {
    let mut found = Seen::default();
    let Some(since) = now
        .checked_sub(Duration::from_hours(24 * days))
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
    let keep = usize::try_from(days).unwrap_or(7) + 2;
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

    fn read(application: &str, bundle_id: &str, title: &str, address: Option<&str>) -> ScreenText {
        ScreenText {
            time: "2026-12-05T10:00:00Z".into(),
            application: application.into(),
            bundle_id: bundle_id.into(),
            title: title.into(),
            address: address.map(Into::into),
            private: false,
            text: "text".into(),
        }
    }

    const LISTS: &str = r#"{
        "apps":[
            {"bundle_id":"test.Notes","name":"Notes","on":true},
            {"bundle_id":"test.Mail","name":"Mail","on":false},
            {"bundle_id":"test.Zulip","name":"Zulip","on":true,"chats":["Ann"]}],
        "hosts":[
            {"host":"a.example","on":true},
            {"host":"b.example","on":false},
            {"host":"c.example","on":true,"chats":["Plan"]}]}"#;

    #[test]
    fn a_record_is_read_unless_its_bundle_id_or_when_it_has_none_its_name_is_switched_off() {
        let allowed = lists(LISTS);
        for (application, bundle_id, expected) in [
            ("Notes", "test.Notes", true),
            ("Anything", "test.notes", true),
            ("Notes", "", true),
            ("NOTES", "", true),
            ("Mail", "test.Mail", false),
            ("Mail", "", false),
            ("Chess", "test.Chess", true),
            ("Chess", "", true),
            // The bundle id decides when there is one, whatever the name says.
            ("Notes", "test.Mail", false),
            ("Mail", "test.Chess", true),
            ("", "", true),
        ] {
            assert_eq!(
                allowed.permits_text(&read(application, bundle_id, "", None)),
                expected,
                "{application} {bundle_id}"
            );
        }
    }

    #[test]
    fn the_tabs_of_switched_off_sites_and_of_untyped_chats_are_hidden() {
        let allowed = Allowed::default()
            .changed(
                &serde_json::from_str(
                    r#"{"hosts":[{"host":"off.example","on":false},{"host":"chat.example","chats":["Ann"]}]}"#,
                )
                .unwrap(),
            )
            .unwrap();
        let tab = |title: &str, url: &str| (title.to_owned(), url.to_owned());
        let reading = Reading {
            app: Some(screen::App {
                name: "Safari".to_owned(),
                bundle_id: "com.apple.Safari".to_owned(),
            }),
            tab: Some(screen::Tab {
                title: "Docs".to_owned(),
                url: "https://on.example/docs".to_owned(),
                private: false,
                others: vec![
                    tab("Docs", "https://on.example/docs"),
                    tab("Secret plans", "https://off.example/plans"),
                    tab("Ann - Chat", "https://chat.example/ann"),
                    tab("Bob - Chat", "https://chat.example/bob"),
                    tab("Start Page", ""),
                ],
            }),
            ..Reading::default()
        };
        assert_eq!(
            allowed.hidden_titles(&reading),
            vec!["Secret plans".to_owned(), "Bob - Chat".to_owned()]
        );
        assert_eq!(
            without_titles(
                "Docs\nSecret plans\nBob - Chat\nQuarterly numbers\n",
                &allowed.hidden_titles(&reading)
            ),
            "Docs\nQuarterly numbers\n"
        );
    }

    #[test]
    fn a_title_of_under_three_characters_is_not_hidden() {
        let allowed = Allowed::default()
            .changed(
                &serde_json::from_str(r#"{"hosts":[{"host":"off.example","on":false}]}"#).unwrap(),
            )
            .unwrap();
        let reading = |title: &str| Reading {
            app: Some(screen::App {
                name: "Safari".to_owned(),
                bundle_id: "com.apple.Safari".to_owned(),
            }),
            tab: Some(screen::Tab {
                title: "Docs".to_owned(),
                url: "https://on.example/docs".to_owned(),
                private: false,
                others: vec![(title.to_owned(), "https://off.example/x".to_owned())],
            }),
            ..Reading::default()
        };
        assert!(allowed.hidden_titles(&reading("ab")).is_empty());
        assert_eq!(
            allowed.hidden_titles(&reading("abc")),
            vec!["abc".to_owned()]
        );
    }

    #[test]
    fn system_prompts_the_app_itself_and_the_ai_apps_are_never_read() {
        let allowed = Allowed::default();
        for bundle_id in [
            "com.apple.loginwindow",
            "com.apple.SecurityAgent",
            "COM.APPLE.screensaver.engine",
            "com.apple.UserNotificationCenter",
            "cf.construct.browser",
            "com.anthropic.claudefordesktop",
            "com.openai.chat",
            "com.openai.codex",
        ] {
            assert!(
                !allowed.permits_text(&read("Any", bundle_id, "Title", None)),
                "{bundle_id}"
            );
            assert!(!allowed.permits_app(bundle_id), "{bundle_id}");
        }
        assert!(allowed.permits_text(&read("Notes", "com.apple.Notes", "Title", None)));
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
    fn a_browser_record_is_allowed_by_the_host_of_its_address_alone() {
        let allowed = lists(LISTS);
        for (application, bundle_id, address, private, expected) in [
            (
                "Safari",
                "com.apple.Safari",
                Some("https://a.example/x"),
                false,
                true,
            ),
            (
                "Safari",
                "com.apple.Safari",
                Some("https://www.A.example/x"),
                false,
                true,
            ),
            (
                "Google Chrome",
                "",
                Some("https://a.example/x"),
                false,
                true,
            ),
            ("Chrome", "", Some("https://a.example/x"), false, true),
            ("Safari", "", Some("https://b.example/x"), false, false),
            ("Safari", "", Some("https://d.example/x"), false, true),
            ("Safari", "", None, false, false),
            ("Safari", "", Some("about:blank"), false, false),
            (
                "Safari",
                "com.apple.Safari",
                Some("https://a.example/x"),
                true,
                false,
            ),
        ] {
            let mut text = read(application, bundle_id, "", address);
            text.private = private;
            assert_eq!(
                allowed.permits_text(&text),
                expected,
                "{application} {address:?} {private}"
            );
        }
    }

    #[test]
    fn a_record_of_an_application_with_typed_chats_needs_one_in_its_title() {
        let allowed = lists(LISTS);
        for (title, expected) in [
            ("Ann", true),
            ("with ANN", true),
            ("Bob", false),
            ("", false),
        ] {
            assert_eq!(
                allowed.permits_text(&read("Zulip", "test.Zulip", title, None)),
                expected,
                "{title}"
            );
        }
        let page = |title| read("Safari", "", title, Some("https://c.example/p"));
        assert!(allowed.permits_text(&page("Q4 plan")));
        assert!(!allowed.permits_text(&page("Notes")));
    }

    #[test]
    fn a_place_is_judged_by_its_application_name_address_and_title() {
        let allowed = lists(LISTS);
        for (place, expected) in [
            ("Notes", true),
            (r#"Notes, "Shopping""#, true),
            (r#"notes, "Shopping, with a ""#, true),
            ("Mail", false),
            (r#"Mail, "Inbox""#, false),
            (r#"Chess, "Game""#, true),
            (r#"Zulip, "Ann""#, true),
            (r#"Zulip, "Bob""#, false),
            ("Zulip", false),
            (r#"Safari, "A" <https://a.example/x>"#, true),
            (r#"Google Chrome, "A" <https://a.example/x>"#, true),
            (r#"Safari, "A" <https://b.example/x>"#, false),
            (r#"Safari, "Plan" <https://c.example/x>"#, true),
            (r#"Safari, "Other" <https://c.example/x>"#, false),
            (
                r#"Safari, "A" <https://a.example/x> (private window)"#,
                false,
            ),
            (r#"Safari, "A""#, false),
            ("a window", true),
        ] {
            assert_eq!(allowed.permits_place(place), expected, "{place}");
        }
    }

    #[test]
    fn the_read_gate_and_the_forgetting_agree_on_every_window() {
        let allowed = lists(LISTS);
        let windows = [
            ("Notes", "test.Notes", "Shopping", None, false),
            ("Mail", "test.Mail", "Inbox", None, false),
            ("Chess", "test.Chess", "Game", None, false),
            (
                "Safari",
                "com.apple.Safari",
                "D",
                Some("https://d.example/x"),
                false,
            ),
            ("Zulip", "test.Zulip", "Ann", None, false),
            ("Zulip", "test.Zulip", "Bob", None, false),
            (
                "Safari",
                "com.apple.Safari",
                "A",
                Some("https://a.example/x"),
                false,
            ),
            (
                "Safari",
                "com.apple.Safari",
                "A",
                Some("https://b.example/x"),
                false,
            ),
            (
                "Safari",
                "com.apple.Safari",
                "A",
                Some("https://a.example/x"),
                true,
            ),
            (
                "Google Chrome",
                "com.google.Chrome",
                "Plan",
                Some("https://c.example/x"),
                false,
            ),
            (
                "Google Chrome",
                "com.google.Chrome",
                "Nope",
                Some("https://c.example/x"),
                false,
            ),
            ("Google Chrome", "com.google.Chrome", "A", None, false),
        ];
        for (name, bundle_id, title, address, private) in windows {
            let reading = Reading {
                app: Some(App {
                    name: name.into(),
                    bundle_id: bundle_id.into(),
                }),
                window_title: Some(title.into()),
                tab: address.map(|url| Tab {
                    title: title.into(),
                    url: url.into(),
                    private,
                    others: Vec::new(),
                }),
                ..Reading::default()
            };
            let mut text = read(name, bundle_id, title, address);
            text.private = private;
            assert_eq!(
                allowed.permits(&reading),
                allowed.permits_text(&text),
                "{name} {title} {address:?}"
            );
        }
    }

    #[test]
    fn the_tools_use_every_application_that_is_not_switched_off() {
        let allowed = lists(LISTS);
        assert!(allowed.permits_app("test.Notes"));
        assert!(allowed.permits_app("test.Zulip"));
        assert!(allowed.permits_app("test.Chess"));
        assert!(!allowed.permits_app("TEST.mail"));
        assert!(allowed.permits_app("com.google.Chrome"));
        assert!(allowed.permits_app("com.apple.Safari"));
    }

    #[test]
    fn an_entry_made_with_no_on_is_on() {
        let allowed = lists(
            r#"{"apps":[{"bundle_id":"test.Chess","chats":["Ann"]}],"hosts":[{"host":"d.example"}]}"#,
        );
        assert!(allowed.apps[0].on && allowed.hosts[0].on);
    }

    #[test]
    fn the_answer_lists_what_was_seen_and_is_not_in_the_lists_as_on() {
        let allowed = lists(LISTS);
        let seen = Seen {
            apps: BTreeMap::from([
                ("test.Chess".to_owned(), "Chess".to_owned()),
                ("test.mail".to_owned(), "Mail".to_owned()),
            ]),
            hosts: vec!["d.example".to_owned(), "b.example".to_owned()],
        };
        let answer = allowed.answer(&seen, |_| None);
        let on = |list: &str, key: &str, id: &str| {
            answer[list]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e[key] == id)
                .map(|e| e["on"].as_bool().unwrap())
        };
        assert_eq!(on("apps", "bundle_id", "test.Chess"), Some(true));
        assert_eq!(on("apps", "bundle_id", "test.Mail"), Some(false));
        assert_eq!(on("apps", "bundle_id", "test.mail"), None);
        assert_eq!(on("hosts", "host", "d.example"), Some(true));
        assert_eq!(on("hosts", "host", "b.example"), Some(false));
        assert_eq!(answer["apps"].as_array().unwrap().len(), 4);
    }

    /// The app reads a `settings-get` answer of at most 1 MiB (`settingsReadLimits`).
    #[test]
    fn the_answer_stays_inside_what_the_app_reads_however_much_was_seen() {
        let allowed = lists(LISTS);
        let seen = Seen {
            apps: (0..5000)
                .map(|n| {
                    (
                        format!("com.example.application{n}"),
                        format!("Application {n}"),
                    )
                })
                .collect(),
            hosts: (0..5000).map(|n| format!("site{n}.example.com")).collect(),
        };
        let answer = allowed.answer(&seen, |_| None);
        assert_eq!(answer["apps"].as_array().unwrap().len(), MAX_ENTRIES);
        assert_eq!(answer["hosts"].as_array().unwrap().len(), MAX_ENTRIES);
        assert!(answer.to_string().len() < 1024 * 1024);
    }

    #[test]
    fn an_application_is_listed_by_the_name_the_system_shows() {
        let allowed = lists(LISTS);
        let seen = Seen {
            apps: BTreeMap::from([("test.code".to_owned(), "Code".to_owned())]),
            hosts: Vec::new(),
        };
        let answer = allowed.answer(&seen, |id| match id {
            "test.code" => Some("Visual Studio Code".to_owned()),
            "test.Mail" => Some("Mail Client".to_owned()),
            _ => None,
        });
        let name = |id: &str| {
            answer["apps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["bundle_id"] == id)
                .map(|e| e["name"].as_str().unwrap().to_owned())
        };
        assert_eq!(name("test.code").as_deref(), Some("Visual Studio Code"));
        assert_eq!(name("test.Mail").as_deref(), Some("Mail Client"));
        assert_eq!(name("test.Notes").as_deref(), Some("Notes"));
    }

    #[test]
    fn a_name_the_settings_show_does_not_replace_the_name_the_windows_are_matched_by() {
        let seen = Seen {
            apps: BTreeMap::from([("test.code".to_owned(), "Code".to_owned())]),
            hosts: Vec::new(),
        };
        let off = |name: &str| {
            serde_json::from_str::<AllowedUpdate>(&format!(
                r#"{{"apps":[{{"bundle_id":"test.code","name":"{name}","on":false}}]}}"#
            ))
            .unwrap()
        };
        // Switched off from the displayed name: a new entry is named as the samples name it.
        let allowed = Allowed::default()
            .changed_seen(&off("Visual Studio Code"), &seen)
            .unwrap();
        assert!(!allowed.permits_place(r#"Code, "an editor""#));
        // And once stored, a later request does not rename it.
        let allowed = allowed
            .changed_seen(&off("Visual Studio Code"), &seen)
            .unwrap();
        assert!(!allowed.permits_place(r#"Code, "an editor""#));
    }
}
