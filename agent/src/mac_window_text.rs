//! The text of the front window of a Mac, read through Accessibility, for the looks of
//! [`crate::looks`] and the window reads of [`crate::screen_reads`].
//!
//! It is the same grant as the title of the window (see [`crate::mac_signals`]): a read that the
//! system refuses because the program is not trusted is a missing grant, and nothing else is
//! asked of the person. The walk over the window ([`crate::window_walk`]: depth first, so a message
//! is read in one piece) is bounded three ways, by the number of elements it visits, by the
//! characters it keeps and by a deadline, so a window with a huge page or an application that does
//! not answer holds the read up for a limited time only.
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

use std::collections::HashSet;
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
use crate::window_walk::{Bounds, CutNotice, MAX_ELEMENTS, Node, walk};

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
    /// Which cut reads were told on stderr, so that a run of reads cut for the same reason is told
    /// once. The Time tracker and the screen reader share it, and the line names no window.
    cuts: Mutex<CutNotice>,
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
        let bounds = Bounds {
            elements: MAX_ELEMENTS,
            chars: MAX_CHARS,
            deadline,
        };
        let walked = walk(window, bounds);
        if lock(&self.cuts).should_tell(walked.stop) {
            // The numbers only: the text is never logged.
            eprintln!(
                "screen text: a window was read in part, up to {}: {} elements, {} characters",
                walked.stop,
                walked.visited,
                walked.text.chars().count()
            );
        }
        Ok(walked.text)
    }
}

impl Node for AXUIElement {
    /// The value (when it is a string), the title and the description of the element.
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Ok(value) = self.value()
            && let Some(string) = string_of(&value)
        {
            lines.push(string);
        }
        for title in [self.title(), self.description()].into_iter().flatten() {
            lines.push(title.to_string());
        }
        lines
    }

    fn below(&self) -> Vec<Self> {
        self.children()
            .map(|children| children.iter().map(|child| (*child).clone()).collect())
            .unwrap_or_default()
    }
}

fn string_of(value: &CFType) -> Option<String> {
    value.downcast::<CFString>().map(|s| s.to_string())
}
