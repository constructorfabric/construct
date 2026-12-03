//! Urgent requests: a request the PM says came in at a time and cut into the work. It shows apart
//! in the Time tracker, as the activity [`ACTIVITY`], and takes the work after it that clearly
//! belongs to it.
//!
//! Work belongs to a request only when the request names its ticket or its project and the
//! session has that ticket or that project: no guess from words. Work that only looks like it
//! (the title mentions a project the request does not name) is a question for the PM, which
//! [`doubts`] lists. A request takes the minutes of AI sessions and uploads in the [`WINDOW`]
//! after it, never more, and it never takes the time on screen: the time in Zulip or in the mail
//! stays where it was.
//!
//! A request is kept in a file of the agent, `urgent.json`, with its title: the title stays on
//! this computer, and `memory-erase` removes the file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::assign::{self, NO_TICKET};
use super::rules::{SessionMinutes, minute_number};
use super::tasks::Task;
use crate::sync::lock;

/// Where urgent minutes were taken from: project, ticket, address of the ticket, area, grouping.
type Origin = (String, String, String, String, String);

/// The activity the Time tracker gives the time of an urgent request.
pub const ACTIVITY: &str = "Urgent request";
/// The source of the time an urgent request takes.
pub const SOURCE: &str = "urgent";
/// How long after a request the work still belongs to it, in minutes: 24 hours.
pub const WINDOW: i64 = 24 * 60;
/// The most requests kept.
pub const MAX_REQUESTS: usize = 200;
const FILE: &str = "urgent.json";

/// One urgent request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub title: String,
    /// When it came in, UTC RFC 3339.
    pub received: String,
    /// The ticket the work is on, empty when the PM did not name one.
    #[serde(default)]
    pub ticket: String,
    /// The project the work is in, by its name or its folder; empty when none was named.
    #[serde(default)]
    pub project: String,
}

impl Request {
    /// The id of a request: its time and title, so telling it again changes it, not adds one.
    #[must_use]
    pub fn id_of(title: &str, received: &str) -> String {
        format!("{:016x}", crate::records::fnv(&[received, title]))
    }
}

/// The requests of this computer, kept in a file.
#[derive(Clone, Default)]
pub struct Urgent {
    path: Option<PathBuf>,
    list: Arc<Mutex<Vec<Request>>>,
}

impl Urgent {
    /// The requests kept under `data_dir`; none when the file is not there or cannot be read.
    #[must_use]
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE);
        let list = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            list: Arc::new(Mutex::new(list)),
        }
    }

    /// The requests now.
    #[must_use]
    pub fn list(&self) -> Vec<Request> {
        lock(&self.list).clone()
    }

    /// Adds `request`, or replaces the one with its id.
    ///
    /// # Errors
    /// When the file cannot be written; the list is then not changed.
    pub fn put(&self, request: Request) -> io::Result<()> {
        let mut list = lock(&self.list);
        let mut next = list.clone();
        if let Some(known) = next.iter_mut().find(|r| r.id == request.id) {
            *known = request;
        } else if next.len() >= MAX_REQUESTS {
            return Err(io::Error::other("too many urgent requests"));
        } else {
            next.push(request);
        }
        self.write(&next)?;
        *list = next;
        Ok(())
    }

    fn write(&self, list: &[Request]) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            crate::ipc::create_private_dir(dir)?;
        }
        crate::host::write_private(path, &serde_json::to_vec(list).map_err(io::Error::other)?)
    }
}

/// The agent's own store of what the PM told it: the urgent requests, and the records of the
/// uploads, which are kept in the folder of their source under the same data folder. Erasing
/// removes both. It goes before the activity time in the list, which is made from the records.
impl crate::erase::OwnStore for Urgent {
    fn name(&self) -> &'static str {
        "the uploads and the urgent requests"
    }

    fn erase(&self) -> Result<(), String> {
        let mut list = lock(&self.list);
        list.clear();
        let Some(path) = &self.path else {
            return Ok(());
        };
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err("the file of the requests could not be removed".to_owned()),
        }
        if let Some(dir) = path.parent() {
            crate::records::FileSink::new(dir)
                .delete_source(super::upload::SOURCE)
                .map_err(|_| "the uploaded texts could not be removed".to_owned())?;
        }
        Ok(())
    }
}

/// The last part of a project folder, which is what a report calls it.
fn label(project: &str) -> &str {
    project
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
}

/// Whether the session is the work of the request: its ticket, or its project, is the one the
/// request names.
#[must_use]
pub fn belongs(request: &Request, session: &SessionMinutes) -> bool {
    let ticket = request.ticket.trim();
    let project = request.project.trim().trim_end_matches('/');
    (!ticket.is_empty()
        && !session.ticket.is_empty()
        && session.ticket.eq_ignore_ascii_case(ticket))
        || (!project.is_empty()
            && !session.project.is_empty()
            && (assign::project_of(project) == session.project
                || label(&session.project).eq_ignore_ascii_case(label(project))))
}

/// Whether a request may take from the session: not the time of a request taken already, and not
/// a session that ran unattended, which is not the person's time.
fn takes_from(session: &SessionMinutes) -> bool {
    session.tool != SOURCE && !session.unattended
}

/// The sessions with the time of each request moved out of them into a session of its own, shown
/// as the activity [`ACTIVITY`]. A minute goes to the earliest request that claims it. The sessions
/// that no request touches are returned as they were.
#[must_use]
pub fn split(mut sessions: Vec<SessionMinutes>, requests: &[Request]) -> Vec<SessionMinutes> {
    let mut ordered: Vec<(i64, &Request)> = requests
        .iter()
        .filter_map(|r| Some((minute_number(&r.received)?, r)))
        .collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let mut apart: Vec<SessionMinutes> = Vec::new();
    for (from, request) in ordered {
        let until = from + WINDOW;
        // What was taken, by where it came from, so a split of the urgent time by project or by
        // ticket follows the work and not one session of it.
        let mut taken: BTreeMap<Origin, Vec<i64>> = BTreeMap::new();
        for session in &mut sessions {
            if !takes_from(session) || !belongs(request, session) {
                continue;
            }
            let (mine, rest): (Vec<i64>, Vec<i64>) = session
                .minutes
                .iter()
                .partition(|m| (from..until).contains(*m));
            if mine.is_empty() {
                continue;
            }
            session.minutes = rest;
            // The session's link is of its own ticket: another ticket of the request has none.
            let (ticket, ticket_url) =
                if request.ticket.is_empty() || request.ticket == session.ticket {
                    (session.ticket.clone(), session.ticket_url.clone())
                } else {
                    (request.ticket.clone(), String::new())
                };
            taken
                .entry((
                    session.project.clone(),
                    ticket,
                    ticket_url,
                    session.area.clone(),
                    session.collection.clone(),
                ))
                .or_default()
                .extend(mine);
        }
        for (at, ((project, ticket, ticket_url, area, collection), mut minutes)) in
            taken.into_iter().enumerate()
        {
            minutes.sort_unstable();
            minutes.dedup();
            apart.push(SessionMinutes {
                tool: SOURCE.to_owned(),
                session: format!("{}-{at}", request.id),
                project,
                ticket,
                ticket_url,
                area,
                collection,
                tasks: vec![Task {
                    name: request.title.clone(),
                    product: String::new(),
                    activity: ACTIVITY.to_owned(),
                    ..Task::default()
                }],
                unattended: false,
                minutes,
            });
        }
    }
    sessions.retain(|s| !s.minutes.is_empty());
    sessions.extend(apart);
    sessions
}

/// What the PM should be asked about a request that was told: the work after it that the request
/// does not name and may still be its own. The answer is a list of `project` or `ticket` names to
/// ask about, empty when there is nothing to ask.
///
/// A name is a doubt when the title says it (a project's name, a ticket) and the request does not
/// name the same, or when the request names nothing and there is later work at all.
#[must_use]
pub fn doubts(request: &Request, sessions: &[SessionMinutes]) -> Vec<String> {
    let Some(from) = minute_number(&request.received) else {
        return Vec::new();
    };
    let later: Vec<&SessionMinutes> = sessions
        .iter()
        .filter(|s| takes_from(s) && s.minutes.iter().any(|m| (from..from + WINDOW).contains(m)))
        .collect();
    let named = !request.ticket.trim().is_empty() || !request.project.trim().is_empty();
    let title = request.title.to_lowercase();
    let mut by_name: BTreeSet<String> = BTreeSet::new();
    for session in &later {
        if belongs(request, session) {
            continue;
        }
        let name = label(&session.project).to_lowercase();
        let ticket = session.ticket.to_lowercase();
        let mentioned = (!name.is_empty() && name.len() > 2 && title.contains(&name))
            || (!ticket.is_empty() && title.contains(&ticket));
        if mentioned || !named {
            let shown = if session.ticket.is_empty() || session.ticket == NO_TICKET {
                label(&session.project).to_owned()
            } else {
                session.ticket.clone()
            };
            if !shown.is_empty() {
                by_name.insert(shown);
            }
        }
    }
    by_name.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(tool: &str, project: &str, ticket: &str, minutes: &[&str]) -> SessionMinutes {
        SessionMinutes {
            tool: tool.to_owned(),
            session: format!("{project}-{ticket}"),
            project: project.to_owned(),
            ticket: ticket.to_owned(),
            ticket_url: String::new(),
            area: String::new(),
            collection: String::new(),
            tasks: Vec::new(),
            unattended: false,
            minutes: minutes.iter().map(|m| minute_number(m).unwrap()).collect(),
        }
    }

    fn request(title: &str, ticket: &str, project: &str) -> Request {
        let received = "2026-11-12T10:00:00Z";
        Request {
            id: Request::id_of(title, received),
            title: title.to_owned(),
            received: received.to_owned(),
            ticket: ticket.to_owned(),
            project: project.to_owned(),
        }
    }

    #[test]
    fn a_request_takes_the_later_work_of_its_ticket_and_shows_apart() {
        let sessions = vec![
            session(
                "claude",
                "/w/shop",
                "SHOP-7",
                &["2026-11-12T09:58", "2026-11-12T10:05", "2026-11-12T10:06"],
            ),
            session("claude", "/w/blog", "BLOG-1", &["2026-11-12T10:05"]),
        ];
        let out = split(sessions, &[request("Fix the cart", "shop-7", "")]);
        assert_eq!(out.len(), 3);
        let shop = out
            .iter()
            .find(|s| s.tool == "claude" && s.project == "/w/shop")
            .unwrap();
        assert_eq!(shop.minutes.len(), 1, "the minute before the request stays");
        let apart = out.iter().find(|s| s.tool == SOURCE).unwrap();
        assert_eq!(apart.minutes.len(), 2);
        assert_eq!(apart.tasks[0].activity, ACTIVITY);
        assert_eq!(apart.tasks[0].name, "Fix the cart");
        assert_eq!(apart.ticket, "shop-7");
        assert!(
            out.iter()
                .any(|s| s.project == "/w/blog" && s.minutes.len() == 1)
        );
    }

    #[test]
    fn a_request_that_names_nothing_takes_nothing() {
        let sessions = vec![session(
            "claude",
            "/w/shop",
            "SHOP-7",
            &["2026-11-12T10:05"],
        )];
        let out = split(sessions.clone(), &[request("Urgent: the cart", "", "")]);
        assert_eq!(out, sessions);
        assert_eq!(
            doubts(&request("Urgent: the cart", "", ""), &sessions),
            ["SHOP-7"]
        );
    }

    #[test]
    fn a_project_the_title_mentions_and_the_request_does_not_name_is_a_question() {
        let sessions = vec![
            session("claude", "/w/shop", "", &["2026-11-12T10:05"]),
            session("claude", "/w/blog", "", &["2026-11-12T10:07"]),
        ];
        let told = request("Fix the shop cart", "", "blog");
        assert_eq!(doubts(&told, &sessions), ["shop"]);
        let out = split(sessions, &[told]);
        assert!(
            out.iter()
                .any(|s| s.tool == SOURCE && s.project == "/w/blog")
        );
        assert!(
            out.iter()
                .any(|s| s.tool == "claude" && s.project == "/w/shop")
        );
    }

    #[test]
    fn the_urgent_time_keeps_the_project_of_the_work_it_took() {
        let sessions = vec![
            session("claude", "/w/shop", "SHOP-7", &["2026-11-12T10:05"]),
            session(
                "claude",
                "/w/admin",
                "SHOP-7",
                &["2026-11-12T10:06", "2026-11-12T10:07"],
            ),
        ];
        let out = split(sessions, &[request("Fix the cart", "SHOP-7", "")]);
        let mut apart: Vec<(&str, usize)> = out
            .iter()
            .filter(|s| s.tool == SOURCE)
            .map(|s| (s.project.as_str(), s.minutes.len()))
            .collect();
        apart.sort_unstable();
        assert_eq!(apart, [("/w/admin", 2), ("/w/shop", 1)]);
        let ids: BTreeSet<&str> = out.iter().map(|s| s.session.as_str()).collect();
        assert_eq!(ids.len(), out.len(), "every session has its own id");
    }

    #[test]
    fn a_split_keeps_the_link_of_its_ticket_and_not_for_another_ticket() {
        let linked = || SessionMinutes {
            ticket_url: "https://track.example/issue/SHOP-7".to_owned(),
            ..session("claude", "/w/shop", "SHOP-7", &["2026-11-12T10:05"])
        };
        let url_of = |out: Vec<SessionMinutes>| -> String {
            out.into_iter()
                .find(|s| s.tool == SOURCE)
                .unwrap()
                .ticket_url
        };
        // The request names the session's own ticket, or none: the link stays.
        assert_eq!(
            url_of(split(vec![linked()], &[request("Fix", "SHOP-7", "")])),
            "https://track.example/issue/SHOP-7"
        );
        assert_eq!(
            url_of(split(vec![linked()], &[request("Fix", "", "/w/shop")])),
            "https://track.example/issue/SHOP-7"
        );
        // It names another ticket: the session's link is not that ticket's.
        assert_eq!(
            url_of(split(
                vec![linked()],
                &[request("Fix", "OTHER-1", "/w/shop")]
            )),
            ""
        );
    }

    #[test]
    fn an_unattended_session_is_not_taken() {
        let mut script = session("claude", "/w/shop", "SHOP-7", &["2026-11-12T10:05"]);
        script.unattended = true;
        let sessions = vec![script];
        assert_eq!(
            split(sessions.clone(), &[request("Fix", "SHOP-7", "")]),
            sessions
        );
    }

    #[test]
    fn work_after_the_window_is_not_taken() {
        let sessions = vec![session(
            "claude",
            "/w/shop",
            "SHOP-7",
            &["2026-11-13T10:05"],
        )];
        let out = split(sessions.clone(), &[request("Fix", "SHOP-7", "")]);
        assert_eq!(out, sessions);
    }
}
