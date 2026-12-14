use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Who said it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

/// Who wrote a message, as far as the session log says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    /// The log marks it as typed by a person.
    Person,
    /// A task notification, a script or an SDK prompt.
    Unattended,
    /// The log has no mark. Never guessed.
    #[default]
    Unknown,
}

/// One message of a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub tool: String,
    pub session: String,
    /// RFC 3339, UTC (`2026-11-11T10:15:30Z`).
    pub time: String,
    pub folder: String,
    /// Empty when unknown.
    #[serde(default)]
    pub branch: String,
    pub role: Role,
    /// Records written before this field existed read as `unknown`.
    #[serde(default)]
    pub author: Author,
    pub text: String,
    /// The names of the tools the message asked to run. Not stored on the turn: they go on
    /// its [`Mark`], which is the sign of the minute.
    #[serde(default, skip)]
    pub tools: Vec<String>,
}

impl Turn {
    /// The mark of the minute this turn was said in.
    #[must_use]
    pub fn mark(&self) -> Mark {
        Mark {
            tool: self.tool.clone(),
            session: self.session.clone(),
            time: self.time.clone(),
            folder: self.folder.clone(),
            branch: self.branch.clone(),
            tools: self.tools.clone(),
        }
    }
}

/// A sign that a session was active at a time, without the text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub tool: String,
    pub session: String,
    /// RFC 3339, UTC.
    pub time: String,
    pub folder: String,
    /// Empty when unknown.
    #[serde(default)]
    pub branch: String,
    /// The names of the tools the session asked to run in this minute, without their
    /// arguments or output. Records written before this field existed read as none, and none
    /// are left out of the stored line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

/// A tool the model asked to run, in a chat. Written by the chat only, never by a reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// The source the session belongs to (`chat`).
    pub tool: String,
    pub session: String,
    /// RFC 3339, UTC.
    pub time: String,
    pub call_id: String,
    pub name: String,
    /// The arguments as the JSON text the model sent, byte for byte: never parsed and
    /// written again, because that would sort the keys and change the bytes.
    pub arguments: String,
}

/// What a tool answered, in a chat. Written by the chat only, never by a reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResult {
    /// The source the session belongs to (`chat`).
    pub tool: String,
    pub session: String,
    /// RFC 3339, UTC.
    pub time: String,
    pub call_id: String,
    pub text: String,
}

/// The source of the text of the windows the person reads. It has no session log to read: the
/// agent reads the text from the screen and stores each read as one [`ScreenText`] record.
pub const SCREEN_TEXT: &str = "screen-text";

/// One read of the text of the window in front. It belongs to the source [`SCREEN_TEXT`], and its
/// session is its [`day`](ScreenText::day): one file for each day.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenText {
    /// RFC 3339, UTC.
    pub time: String,
    /// The name of the application the window belongs to.
    pub application: String,
    /// The bundle id of the application; empty in a record kept before it was noted.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bundle_id: String,
    /// The title of the window; empty when it has none.
    pub title: String,
    /// The address of the open tab when the window is a browser's and the agent has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The window is a private browser window.
    #[serde(default)]
    pub private: bool,
    pub text: String,
}

impl ScreenText {
    /// The day the text was read on (`2026-11-11`, UTC).
    #[must_use]
    pub fn day(&self) -> &str {
        self.time.get(..10).unwrap_or(&self.time)
    }
}

// Never prints the application, the title, the address or the text: only whether each is there
// and how long the text is, so that a log line or a failed assertion cannot leak what was read.
impl fmt::Debug for ScreenText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScreenText")
            .field("time", &self.time)
            .field("application", &!self.application.is_empty())
            .field("bundle_id", &!self.bundle_id.is_empty())
            .field("title", &!self.title.is_empty())
            .field("address", &self.address.is_some())
            .field("private", &self.private)
            .field("text_chars", &self.text.chars().count())
            .finish()
    }
}

/// What a line of a session file turns into. On disk the variant is the `kind` field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Record {
    Turn(Turn),
    Mark(Mark),
    ToolCall(ToolCall),
    ToolResult(ToolResult),
    ScreenText(ScreenText),
}

impl Record {
    #[must_use]
    pub fn tool(&self) -> &str {
        match self {
            Record::Turn(t) => &t.tool,
            Record::Mark(m) => &m.tool,
            Record::ToolCall(c) => &c.tool,
            Record::ToolResult(r) => &r.tool,
            Record::ScreenText(_) => SCREEN_TEXT,
        }
    }

    #[must_use]
    pub fn session(&self) -> &str {
        match self {
            Record::Turn(t) => &t.session,
            Record::Mark(m) => &m.session,
            Record::ToolCall(c) => &c.session,
            Record::ToolResult(r) => &r.session,
            Record::ScreenText(s) => s.day(),
        }
    }

    #[must_use]
    pub fn time(&self) -> &str {
        match self {
            Record::Turn(t) => &t.time,
            Record::Mark(m) => &m.time,
            Record::ToolCall(c) => &c.time,
            Record::ToolResult(r) => &r.time,
            Record::ScreenText(s) => &s.time,
        }
    }
}

/// The minute of a UTC RFC 3339 time (`2026-11-11T10:15`).
#[must_use]
pub fn minute_of(time: &str) -> &str {
    time.get(..16).unwrap_or(time)
}

/// Orders UTC RFC 3339 times, with or without a fraction of a second.
#[must_use]
pub fn compare_times(a: &str, b: &str) -> Ordering {
    fn split(t: &str) -> (&str, &str) {
        let (whole, rest) = t.split_at_checked(19).unwrap_or((t, ""));
        let fraction = rest.trim_start_matches('.').trim_end_matches('Z');
        (whole, fraction.trim_end_matches('0'))
    }
    split(a).cmp(&split(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_with_fractions_are_ordered() {
        let a = "2026-11-11T10:00:00Z";
        let b = "2026-11-11T10:00:00.5Z";
        assert_eq!(compare_times(a, b), Ordering::Less);
        assert_eq!(
            compare_times(a, "2026-11-11T10:00:00.000Z"),
            Ordering::Equal
        );
        assert_eq!(compare_times(b, "2026-11-11T10:00:01Z"), Ordering::Less);
        assert_eq!(minute_of(b), "2026-11-11T10:00");
    }

    #[test]
    fn tool_records_are_one_json_object_with_kind_and_keep_the_arguments_text() {
        let arguments = r#"{ "b": 1,  "a": 2 }"#;
        let call = Record::ToolCall(ToolCall {
            tool: "chat".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00.001Z".into(),
            call_id: "call_1".into(),
            name: "search".into(),
            arguments: arguments.into(),
        });
        let json = serde_json::to_string(&call).unwrap();
        assert!(!json.contains('\n') && json.contains(r#""kind":"toolcall""#));
        match serde_json::from_str::<Record>(&json).unwrap() {
            Record::ToolCall(c) => assert_eq!(c.arguments, arguments),
            other => panic!("{other:?}"),
        }
        let result = Record::ToolResult(ToolResult {
            tool: "chat".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00.002Z".into(),
            call_id: "call_1".into(),
            text: "line 1\nline 2".into(),
        });
        let json = serde_json::to_string(&result).unwrap();
        assert!(!json.contains('\n') && json.contains(r#""kind":"toolresult""#));
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), result);
        assert_eq!(result.session(), "s");
        assert_eq!(call.tool(), "chat");
    }

    #[test]
    fn turn_is_one_json_object_with_kind() {
        let r = Record::Turn(Turn {
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            folder: "/f".into(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: "hi".into(),
            tools: Vec::new(),
        });
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains(r#""kind":"turn""#) && json.contains(r#""role":"user""#));
        assert!(json.contains(r#""author":"person""#));
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), r);
    }

    #[test]
    fn a_turn_stored_without_an_author_reads_as_unknown() {
        let old = r#"{"kind":"turn","tool":"t","session":"s","time":"2026-11-11T10:00:00Z","folder":"/f","role":"user","text":"hi"}"#;
        let Record::Turn(t) = serde_json::from_str::<Record>(old).unwrap() else {
            panic!("not a turn")
        };
        assert_eq!(t.author, Author::Unknown);
        assert_eq!((t.role, t.text.as_str()), (Role::User, "hi"));
        assert_eq!(t.time, "2026-11-11T10:00:00Z");
    }
}

#[cfg(test)]
mod screen_text_tests {
    use super::*;

    fn read() -> ScreenText {
        ScreenText {
            bundle_id: "com.apple.Safari".into(),
            time: "2026-11-11T10:15:30Z".into(),
            application: "Safari".into(),
            title: "Issue 7".into(),
            address: Some("https://example.org/issues/7".into()),
            private: true,
            text: "first line\nsecond \"line\"".into(),
        }
    }

    #[test]
    fn a_read_is_one_json_line_of_the_source_and_reads_back_the_same() {
        let record = Record::ScreenText(read());
        let json = serde_json::to_string(&record).unwrap();
        assert!(!json.contains('\n') && json.contains(r#""kind":"screentext""#));
        assert!(json.contains(r#""private":true"#));
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), record);
        assert_eq!(record.tool(), SCREEN_TEXT);
        assert_eq!(SCREEN_TEXT, "screen-text");
        assert_eq!(record.time(), "2026-11-11T10:15:30Z");
    }

    #[test]
    fn its_session_is_the_day_it_was_read_on() {
        let record = Record::ScreenText(read());
        assert_eq!(record.session(), "2026-11-11");
        let torn = Record::ScreenText(ScreenText {
            time: "2026".into(),
            ..read()
        });
        assert_eq!(torn.session(), "2026");
    }

    #[test]
    fn a_read_without_an_address_leaves_the_field_out_and_a_line_without_it_reads_as_none() {
        let read = ScreenText {
            address: None,
            private: false,
            ..read()
        };
        let json = serde_json::to_string(&Record::ScreenText(read.clone())).unwrap();
        assert!(!json.contains("address") && json.contains(r#""private":false"#));
        let bare = r#"{"kind":"screentext","time":"2026-11-11T10:15:30Z","application":"Mail","title":"","text":"hi"}"#;
        let Record::ScreenText(parsed) = serde_json::from_str::<Record>(bare).unwrap() else {
            panic!("not a screen text")
        };
        assert_eq!((parsed.address, parsed.private), (None, false));
        assert_eq!(parsed.text, "hi");
        assert_eq!(parsed.bundle_id, "");
    }

    #[test]
    fn what_was_read_is_never_printed() {
        let shown = format!("{:?}", Record::ScreenText(read()));
        for secret in ["Safari", "Issue 7", "example.org", "first line"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("text_chars: 24"), "{shown}");
    }
}

#[cfg(test)]
mod mark_tests {
    use super::*;

    #[test]
    fn a_mark_without_tools_is_stored_without_the_field_and_old_ones_read_the_same() {
        let old = r#"{"kind":"mark","tool":"t","session":"s","time":"2026-11-11T10:00:00Z","folder":"/f"}"#;
        let Record::Mark(m) = serde_json::from_str::<Record>(old).unwrap() else {
            panic!("not a mark")
        };
        assert!(m.tools.is_empty() && m.branch.is_empty());
        assert!(
            !serde_json::to_string(&Record::Mark(m.clone()))
                .unwrap()
                .contains("tools")
        );
        let with = Mark {
            tools: vec!["Bash".into(), "bash:gh".into()],
            ..m
        };
        let json = serde_json::to_string(&Record::Mark(with.clone())).unwrap();
        assert!(json.contains(r#""tools":["Bash","bash:gh"]"#));
        assert_eq!(
            serde_json::from_str::<Record>(&json).unwrap(),
            Record::Mark(with)
        );
    }

    #[test]
    fn the_mark_of_a_turn_carries_its_tool_names_but_the_turn_does_not_store_them() {
        let turn = Turn {
            tool: "t".into(),
            session: "s".into(),
            time: "2026-11-11T10:00:00Z".into(),
            folder: "/f".into(),
            branch: String::new(),
            role: Role::Assistant,
            author: Author::Unknown,
            text: "x".into(),
            tools: vec!["Read".into()],
        };
        assert_eq!(turn.mark().tools, ["Read"]);
        assert!(
            !serde_json::to_string(&Record::Turn(turn))
                .unwrap()
                .contains("Read")
        );
    }
}
