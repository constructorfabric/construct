//! The tasks of the Time tracker: what a session was, as the setup session names it.
//!
//! A task has a name the setup session gives from the session, a product, and an activity. The
//! activity is one of the common list the app ships when the work is one of them (for example
//! market research), and otherwise one of the [`TYPES`]. It follows what the person did and never
//! their role. The ticket and the project of a task are the ones the session already has.
//!
//! The labels come in `findings.json`, in `tasks`, one entry per session. The setup session writes
//! them: the instruction in [`crate::chat::setup`] asks for them. A label is unvetted text of a
//! model that read the user's history, so it is cut and cleaned here ([`short`]) and never trusted
//! further: a name reaches the chat model in the numbers, as data. A session without a label is
//! still counted, as [`NO_ACTIVITY`] and [`NO_PRODUCT`].

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use super::assign::NO_TICKET;

use serde_json::Value;

/// The types of the Time tracker, for the work that is none of the common activities.
pub const TYPES: [&str; 6] = [
    "Development",
    "Planning",
    "Meetings",
    "Documentation",
    "Communication",
    "Hiring",
];

/// The common list shipped with the app: the activities of one list for every user. A label names
/// one of them in any case and is kept as written here.
pub const COMMON: [&str; 3] = [
    "Market research",
    "Competitor analysis",
    "Customer research",
];

/// What a report calls the time of a session with no activity given.
pub const NO_ACTIVITY: &str = "Not classified";
/// What a report calls the time of a session with no product given.
pub const NO_PRODUCT: &str = "No product";
/// What a report calls a session that has no name given.
pub const UNNAMED: &str = "Unnamed task";
/// The longest name or product kept, in characters.
pub const MAX_NAME: usize = 80;

/// What the model says of a session, once checked. Empty text means it said nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub product: String,
    pub activity: String,
}

/// The tasks of the sessions, by tool and session.
pub type Tasks = BTreeMap<(String, String), Task>;

/// What is taken out of a label: the control characters and the format characters (the bidirectional
/// marks and isolates, the invisible operators, the soft hyphen, the tag characters), by Unicode
/// general category. The joiners of real text, ZWJ and ZWNJ, stay.
#[allow(clippy::expect_used)] // A constant pattern.
static HIDDEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}--[\u{200C}\u{200D}]]").expect("a fixed pattern"));

/// The text on one line, with the hidden characters out, cut to [`MAX_NAME`].
fn short(text: &str) -> String {
    // Whitespace becomes a space first, so a line break is not taken out with the controls; the
    // hidden characters go next, and the words are joined last, so no stray space is left.
    let spaced: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let clean = HIDDEN.replace_all(&spaced, "");
    let one_line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(MAX_NAME).collect()
}

/// The activity as the list and the types spell it, or empty when it is none of them.
#[must_use]
pub fn activity_of(text: &str) -> String {
    let wanted = text.trim();
    COMMON
        .iter()
        .chain(TYPES.iter())
        .find(|a| a.eq_ignore_ascii_case(wanted))
        .map(|a| (*a).to_owned())
        .unwrap_or_default()
}

/// Reads the `tasks` of the findings. An entry without a tool and a session is left out.
#[must_use]
pub fn parse(root: &Value) -> Tasks {
    let text = |entry: &Value, member: &str| {
        entry
            .get(member)
            .and_then(Value::as_str)
            .map(short)
            .unwrap_or_default()
    };
    // The keys of a session are trimmed and not shortened, so they match the ids of the store.
    let key = |entry: &Value, member: &str| {
        entry
            .get(member)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    root.get("tasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let (tool, session) = (key(entry, "tool"), key(entry, "session"));
            if tool.is_empty() || session.is_empty() {
                return None;
            }
            Some((
                (tool, session),
                Task {
                    name: text(entry, "name"),
                    product: text(entry, "product"),
                    activity: activity_of(&text(entry, "activity")),
                },
            ))
        })
        .collect()
}

impl Task {
    /// The activity a report groups by.
    #[must_use]
    pub fn activity_key(&self) -> &str {
        if self.activity.is_empty() {
            NO_ACTIVITY
        } else {
            &self.activity
        }
    }

    /// The product a report groups by.
    #[must_use]
    pub fn product_key(&self) -> &str {
        if self.product.is_empty() {
            NO_PRODUCT
        } else {
            &self.product
        }
    }

    /// The task a report groups by: the name, the product and the ticket, as
    /// `name · product · ticket`, with [`UNNAMED`], [`NO_PRODUCT`] and [`NO_TICKET`] for what is
    /// missing.
    #[must_use]
    pub fn key(&self, ticket: &str) -> String {
        let ticket = if ticket.is_empty() { NO_TICKET } else { ticket };
        format!("{} · {} · {ticket}", self.name_key(), self.product_key())
    }

    /// The name a report groups by.
    #[must_use]
    pub fn name_key(&self) -> &str {
        if self.name.is_empty() {
            UNNAMED
        } else {
            &self.name
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_setup_instruction_names_every_activity_and_the_tasks() {
        let instruction = crate::chat::setup::INSTRUCTION;
        assert!(instruction.contains("`tasks`"));
        for activity in COMMON.iter().chain(TYPES.iter()) {
            assert!(instruction.contains(activity), "{activity}");
        }
    }

    #[test]
    fn a_label_is_checked_and_kept_short() {
        let long = "x".repeat(300);
        assert_eq!(short("a \u{200B} b"), "a b");
        assert_eq!(short("\u{200B} x \u{200B}"), "x");
        assert_eq!(short("a\u{202E}b\u{0007}c\u{200B}"), "abc");
        // Format characters a hand-made list misses: Arabic letter mark, invisible operators, soft
        // hyphen and a tag character. A joiner of real text stays.
        assert_eq!(
            short("a\u{061C}b\u{2060}c\u{2064}d\u{00AD}e\u{E0041}f"),
            "abcdef"
        );
        assert_eq!(
            short("\u{0915}\u{094D}\u{200D}\u{0937}"),
            "\u{0915}\u{094D}\u{200D}\u{0937}"
        );
        let tasks = parse(&json!({ "tasks": [
            { "tool": "claude", "session": "a", "name": "Size the\nmarket", "product": "Atlas",
              "activity": "market RESEARCH" },
            { "tool": "claude", "session": "b", "name": long, "activity": "Plumbing" },
            { "session": "c", "name": "no tool" },
        ]}));
        assert_eq!(tasks.len(), 2);
        let a = &tasks[&("claude".to_owned(), "a".to_owned())];
        assert_eq!(a.name, "Size the market");
        assert_eq!(a.activity, "Market research");
        let b = &tasks[&("claude".to_owned(), "b".to_owned())];
        assert_eq!(b.name.chars().count(), MAX_NAME);
        assert_eq!(b.activity_key(), NO_ACTIVITY);
        assert_eq!(b.product_key(), NO_PRODUCT);
        assert_eq!(
            b.key(""),
            format!("{} · No product · {NO_TICKET}", "x".repeat(MAX_NAME))
        );
        assert_eq!(
            Task::default().key("AT-1"),
            "Unnamed task · No product · AT-1"
        );
    }
}
