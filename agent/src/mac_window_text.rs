//! The text of the front window of a Mac, read through Accessibility, for the looks of
//! [`crate::looks`].
//!
//! It is the same grant as the title of the window (see [`crate::mac_signals`]): a read that the
//! system refuses because the program is not trusted is a missing grant, and nothing else is
//! asked of the person. The walk over the window is bounded three ways, by the number of elements
//! it visits, by the characters it keeps and by a deadline, so a window with a huge page or an
//! application that does not answer holds the look up for a limited time only.
//!
//! Applications built on a web engine (browsers, the Claude app and other Electron programs) build
//! no accessibility tree until they are asked to. The first time the window of a process is read,
//! it is asked for its tree ([`ask_for_the_tree`]), and given a moment to build it; native
//! applications answer the same with or without.
//!
//! The text is handed to the caller and kept nowhere: not logged, not put in an error, not written.
//! The programs of the person that show their text through Accessibility (a terminal's text
//! area, the text of a chat in a web view) are read; a window that shows nothing through it gives
//! an empty text, which names no chat.

use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use accessibility::{AXAttribute, AXUIElement, AXUIElementAttributes};
use accessibility_sys::kAXErrorAPIDisabled;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::string::CFString;

use crate::chat_match::MAX_CHARS;
use crate::looks::WindowText;
use crate::mac_signals::{AX_TIMEOUT_SECONDS, front_app};
use crate::screen::Failure;
use crate::sync::lock;

/// The most elements of a window that are visited.
const MAX_ELEMENTS: usize = 5_000;
/// How long a walk over a window may take: inside the limit the sampler puts on a read.
const WALK_BUDGET: Duration = Duration::from_millis(1_500);

/// How long a process is given to build its tree after it was asked to.
const TREE_WAIT: Duration = Duration::from_millis(1_000);
/// How many processes are remembered as asked: a process that is gone is asked again if its number
/// comes back, which only costs the wait once more.
const MAX_ASKED: usize = 512;

/// The text of the front window of this Mac.
#[derive(Default)]
pub struct MacWindowText {
    /// The processes that were asked for their tree.
    asked: Mutex<HashSet<i32>>,
}

impl MacWindowText {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `pid` was not asked yet; it is counted as asked from now on.
    fn first_time(&self, pid: i32) -> bool {
        let mut asked = lock(&self.asked);
        if asked.len() >= MAX_ASKED {
            asked.clear();
        }
        asked.insert(pid)
    }
}

/// Asks an application to build its accessibility tree: the two attributes that web engines take
/// for that. A refusal (an application that has no such attribute) is no failure.
fn ask_for_the_tree(app: &AXUIElement) {
    for name in ["AXManualAccessibility", "AXEnhancedUserInterface"] {
        let attribute = AXAttribute::new(&CFString::from_static_string(name));
        let _ = app.set_attribute(&attribute, CFBoolean::true_value().as_CFType());
    }
}

impl WindowText for MacWindowText {
    fn supported(&self) -> bool {
        true
    }

    fn read(&self) -> Result<String, Failure> {
        let Some((_, pid)) = front_app() else {
            return Ok(String::new());
        };
        let app = AXUIElement::application(pid);
        // A failed timeout only means the system's own (long) default stays.
        let _ = app.set_messaging_timeout(AX_TIMEOUT_SECONDS);
        if self.first_time(pid) {
            ask_for_the_tree(&app);
            thread::sleep(TREE_WAIT);
        }
        let deadline = Instant::now() + WALK_BUDGET;
        let window = match app.attribute(&AXAttribute::focused_window()) {
            Ok(window) => window,
            Err(accessibility::Error::Ax(code)) if code == kAXErrorAPIDisabled => {
                return Err(Failure::NeedsPermission);
            }
            // An application with no window in front shows no text.
            Err(_) => return Ok(String::new()),
        };
        Ok(walk(window, deadline))
    }
}

/// The strings the elements of a window hold (their value, their title and their description),
/// each on a line of its own, breadth first, until the bounds say stop.
fn walk(window: AXUIElement, deadline: Instant) -> String {
    let mut text = String::new();
    let mut queue = VecDeque::from([window]);
    let mut visited = 0;
    while let Some(element) = queue.pop_front() {
        visited += 1;
        if visited > MAX_ELEMENTS || Instant::now() >= deadline || text.chars().count() >= MAX_CHARS
        {
            break;
        }
        if let Ok(value) = element.value()
            && let Some(string) = string_of(&value)
        {
            push_line(&mut text, &string);
        }
        for title in [element.title(), element.description()]
            .into_iter()
            .flatten()
        {
            push_line(&mut text, &title.to_string());
        }
        if let Ok(children) = element.children() {
            queue.extend(children.iter().map(|child| (*child).clone()));
        }
    }
    text
}

fn string_of(value: &CFType) -> Option<String> {
    value.downcast::<CFString>().map(|s| s.to_string())
}

fn push_line(text: &mut String, line: &str) {
    if !line.is_empty() {
        text.push_str(line);
        text.push('\n');
    }
}
