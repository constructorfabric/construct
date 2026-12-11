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
//! Only what the person sees is read. The tree of a window holds the rows of a chat or a feed that
//! are scrolled out of view as well, so each element is asked where it is (`AXPosition` and
//! `AXSize`) and the walk leaves out what lies outside the window and outside the scroll areas and
//! web pages it is in, and what Chrome reports as a strip a point thick, which is how it reports
//! an element out of view. A row scrolled out of an element of the page that scrolls on its own,
//! which Chrome reports as a plain group and not as a scroll area, is still read while Chrome gives
//! its true frame inside the page. The system hands the two over as `AXValue`s, which the safe
//! bindings cannot open (the workspace forbids unsafe code), so they are read from the description
//! the system prints for them ([`point_of`], [`size_of`]). A value that does not read that way
//! gives no frame, and an element with no frame is read wherever it is, as before.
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
use crate::window_walk::{Bounds, CutNotice, Frame, MAX_ELEMENTS, Node, walk};

/// How long a walk over a window may take: inside the limit the sampler puts on a read.
const WALK_BUDGET: Duration = Duration::from_millis(1_500);

/// How long a process is given to build its tree after it was asked to.
pub(crate) const TREE_WAIT: Duration = Duration::from_millis(1_000);
/// How many processes are remembered as asked: a process that is gone is asked again if its number
/// comes back, which only costs the wait once more.
const MAX_ASKED: usize = 512;

/// The roles of the elements that show what is under them only inside their frame: a scroll area
/// (native lists, tables and text areas) and the page of a web view, whose frame is what the page
/// shows of itself.
const CLIPPING_ROLES: [&str; 2] = ["AXScrollArea", "AXWebArea"];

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
pub(crate) fn ask_for_the_tree(app: &AXUIElement) {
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
                "screen text: a window was read in part, up to {}: {} elements, {} characters, \
                 {} left out as off screen",
                walked.stop,
                walked.visited,
                walked.text.chars().count(),
                walked.skipped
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

    /// The position and the size of the element on the screen.
    fn frame(&self) -> Option<Frame> {
        let (x, y) = point_of(&description_of(self, "AXPosition")?)?;
        let (width, height) = size_of(&description_of(self, "AXSize")?)?;
        Frame::new(x, y, width, height)
    }

    fn clips(&self) -> bool {
        self.role()
            .is_ok_and(|role| CLIPPING_ROLES.contains(&role.to_string().as_str()))
    }
}

/// What the system prints for the `AXValue` an attribute of `element` holds, or `None` when the
/// element has no such attribute or it holds something else.
fn description_of(element: &AXUIElement, attribute: &'static str) -> Option<String> {
    let attribute = AXAttribute::new(&CFString::from_static_string(attribute));
    let value = element.attribute(&attribute).ok()?;
    Some(format!("{value:?}"))
}

/// The number that follows `key` in `description`, up to the next space.
fn number_after(description: &str, key: &str) -> Option<f64> {
    let (_, rest) = description.split_once(key)?;
    rest.split(|c: char| c.is_whitespace() || c == '}')
        .next()?
        .parse()
        .ok()
}

/// The point an `AXValue` holds, from its description:
/// `{value = x:12.000000 y:-3.500000 type = kAXValueCGPointType}`.
fn point_of(description: &str) -> Option<(f64, f64)> {
    if !description.contains("kAXValueCGPointType") {
        return None;
    }
    Some((
        number_after(description, " x:")?,
        number_after(description, " y:")?,
    ))
}

/// The size an `AXValue` holds, from its description:
/// `{value = w:800.000000 h:600.000000 type = kAXValueCGSizeType}`.
fn size_of(description: &str) -> Option<(f64, f64)> {
    if !description.contains("kAXValueCGSizeType") {
        return None;
    }
    Some((
        number_after(description, " w:")?,
        number_after(description, " h:")?,
    ))
}

fn string_of(value: &CFType) -> Option<String> {
    value.downcast::<CFString>().map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The descriptions are what `CFCopyDescription` printed for the `AXValue`s of a point and a
    // size on macOS 27.2.

    #[test]
    fn a_point_is_read_from_its_description() {
        let point = "<AXValue 0x10153b080> {value = x:123.500000 y:-4567.250000 \
                     type = kAXValueCGPointType}";
        assert_eq!(point_of(point), Some((123.5, -4567.25)));
    }

    #[test]
    fn a_size_is_read_from_its_description() {
        let size = "<AXValue 0x10153b0e0> {value = w:800.000000 h:600.000000 \
                    type = kAXValueCGSizeType}";
        assert_eq!(size_of(size), Some((800.0, 600.0)));
    }

    #[test]
    fn a_description_that_is_quoted_is_read_as_well() {
        let point = "\"<AXValue 0x1> {value = x:1.000000 y:2.000000 type = kAXValueCGPointType}\"";
        assert_eq!(point_of(point), Some((1.0, 2.0)));
    }

    #[test]
    fn a_value_of_the_other_kind_or_of_no_kind_gives_nothing() {
        let point = "<AXValue 0x1> {value = x:1.000000 y:2.000000 type = kAXValueCGPointType}";
        let size = "<AXValue 0x1> {value = w:1.000000 h:2.000000 type = kAXValueCGSizeType}";
        let rect = "<AXValue 0x1> {value = x:1.000000 y:2.000000 w:3.000000 h:4.000000 \
                    type = kAXValueCGRectType}";
        assert_eq!(size_of(point), None);
        assert_eq!(point_of(size), None);
        assert_eq!(point_of(rect), None);
        assert_eq!(point_of("a title"), None);
        assert_eq!(size_of(""), None);
    }

    #[test]
    fn a_description_with_no_number_gives_nothing() {
        let point = "<AXValue 0x1> {value = x:abc y:2.000000 type = kAXValueCGPointType}";
        let size = "<AXValue 0x1> {value = w:1.000000 type = kAXValueCGSizeType}";
        assert_eq!(point_of(point), None);
        assert_eq!(size_of(size), None);
    }

    #[test]
    fn a_value_that_is_not_a_number_gives_no_frame() {
        let point = "<AXValue 0x1> {value = x:nan y:inf type = kAXValueCGPointType}";
        let (x, y) = point_of(point).expect("the numbers are read");
        assert!(Frame::new(x, y, 10.0, 10.0).is_none());
    }
}
