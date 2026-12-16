//! The reader of the other apps on a Mac, for the tools of [`crate::ax_tools`]: the apps from the
//! workspace, and their windows and elements through Accessibility.
//!
//! It acts only the way an accessibility tool does: an element performs an action it lists
//! (`AXPress`, `AXScrollToVisible`), or has an attribute set (`AXValue`, `AXFocused`). It sends no
//! key or mouse event of its own, which would reach whatever is in front instead of the element.
//! The system's elements are not safe to move between threads, so the reader lives on the one
//! thread [`start`] makes (see [`crate::ax_tools::Worker`]).
//!
//! The grant is the one the window text reads use (see [`crate::mac_signals`]); the value of a
//! password field is never asked for.

use std::cell::RefCell;
use std::collections::HashSet;
use std::io;
use std::thread;
use std::time::Instant;

use accessibility::{AXAttribute, AXUIElement, AXUIElementAttributes};
use accessibility_sys::{
    kAXErrorAPIDisabled, kAXErrorActionUnsupported, kAXErrorAttributeUnsupported,
    kAXErrorCannotComplete, kAXErrorInvalidUIElement, kAXErrorNoValue, kAXErrorNotImplemented,
};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};

use crate::ax_tools::{AppInfo, Backend, Fault, Node, Permit, Worker};
use crate::mac_signals::{AX_TIMEOUT_SECONDS, HEADER_BUDGET, accessibility_granted};
use crate::mac_window_text::{TREE_WAIT, ask_for_the_tree};
use crate::window_walk::header_text;

/// How long an action or a write may wait for the app: an app may be busy with what the action
/// starts (a sheet that opens), so it gets longer than a read.
const ACTION_TIMEOUT_SECONDS: f32 = 2.0;
/// How many processes are remembered as asked for their tree.
const MAX_ASKED: usize = 512;
/// The role and the subrole of a field that holds a password.
const SECURE: &str = "AXSecureTextField";

/// Start the reader on a thread of its own, over the apps `permit` says yes to (every app with
/// none).
///
/// # Errors
/// When the thread cannot be started.
pub fn start(permit: Option<Permit>) -> io::Result<Worker> {
    // The first generation of the refs is a random 64-bit number, so a ref kept from an agent that
    // was started before this one does not name another element.
    let first = uuid::Uuid::new_v4().as_u64_pair().0;
    match permit {
        Some(permit) => Worker::start_permitting(MacAx::new, first, permit),
        None => Worker::start(MacAx::new, first),
    }
}

/// The reader of this Mac.
#[derive(Default)]
struct MacAx {
    /// The processes that were asked for their tree.
    asked: RefCell<HashSet<i32>>,
}

impl MacAx {
    fn new() -> Self {
        // The timeout of the system-wide element is the default of every element of every app, so
        // it is set once here and not on each app. A failure only means the system's own (long)
        // default stays.
        let _ = AXUIElement::system_wide().set_messaging_timeout(AX_TIMEOUT_SECONDS);
        Self::default()
    }

    fn app(pid: i32) -> AXUIElement {
        AXUIElement::application(pid)
    }
}

/// The kind of failure the system's error is.
fn fault(error: &accessibility::Error) -> Fault {
    let accessibility::Error::Ax(code) = error else {
        return Fault::Refused;
    };
    let unsupported = [
        kAXErrorActionUnsupported,
        kAXErrorAttributeUnsupported,
        kAXErrorNotImplemented,
    ];
    if *code == kAXErrorAPIDisabled {
        Fault::NoGrant
    } else if *code == kAXErrorInvalidUIElement {
        Fault::Gone
    } else if *code == kAXErrorCannotComplete {
        Fault::Busy
    } else if unsupported.contains(code) {
        Fault::Unsupported
    } else {
        Fault::Refused
    }
}

/// Whether the error only says the element has nothing under that attribute.
fn is_empty_answer(error: &accessibility::Error) -> bool {
    matches!(
        error,
        accessibility::Error::Ax(code)
            if *code == kAXErrorNoValue || *code == kAXErrorAttributeUnsupported
    )
}

/// Whether the value of an element may be asked for: its role and its subrole were both answered
/// (or answered that there is none), and neither is a password field's. An element that did not
/// say what it is may be one, so its value is not asked for.
fn may_read_value(answered: bool, role: &str, subrole: &str) -> bool {
    answered && role != SECURE && subrole != SECURE
}

/// The text a value shows as: a string, a number or a switch; anything else has none.
fn text_of(value: &CFType) -> Option<String> {
    if let Some(string) = value.downcast::<CFString>() {
        return Some(string.to_string());
    }
    if let Some(number) = value.downcast::<CFNumber>() {
        return number
            .to_i64()
            .map(|n| n.to_string())
            .or_else(|| number.to_f64().map(|n| n.to_string()));
    }
    value
        .downcast::<CFBoolean>()
        .map(|switch| bool::from(switch).to_string())
}

impl Backend for MacAx {
    type Element = AXUIElement;

    fn trusted(&self) -> Option<bool> {
        accessibility_granted()
    }

    fn apps(&self) -> Vec<AppInfo> {
        let workspace = NSWorkspace::sharedWorkspace();
        let front = workspace
            .frontmostApplication()
            .map(|app| app.processIdentifier());
        let running = workspace.runningApplications();
        let mut apps: Vec<AppInfo> = (0..running.count())
            .map(|at| running.objectAtIndex(at))
            .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|app| {
                let pid = app.processIdentifier();
                (pid > 0).then(|| AppInfo {
                    pid,
                    name: app
                        .localizedName()
                        .map(|name| name.to_string())
                        .unwrap_or_default(),
                    bundle_id: app
                        .bundleIdentifier()
                        .map(|id| id.to_string())
                        .unwrap_or_default(),
                    front: front == Some(pid),
                })
            })
            .collect();
        // The app in front first: it is the one the person means most often.
        apps.sort_by_key(|app| !app.front);
        apps
    }

    fn windows(&self, pid: i32) -> Result<Vec<AXUIElement>, Fault> {
        match Self::app(pid).windows() {
            Ok(windows) => Ok(windows.iter().map(|window| (*window).clone()).collect()),
            Err(e) if is_empty_answer(&e) => Ok(Vec::new()),
            Err(e) => Err(fault(&e)),
        }
    }

    fn front_window(&self, pid: i32) -> Result<Option<AXUIElement>, Fault> {
        let app = Self::app(pid);
        match app.focused_window() {
            Ok(window) => return Ok(Some(window)),
            Err(e) if fault(&e) == Fault::NoGrant => return Err(Fault::NoGrant),
            Err(_) => {}
        }
        match app.main_window() {
            Ok(window) => Ok(Some(window)),
            Err(e) if fault(&e) == Fault::NoGrant => Err(Fault::NoGrant),
            Err(_) => Ok(None),
        }
    }

    fn node(&self, element: &AXUIElement) -> Result<Node, Fault> {
        // Whether the role and the subrole were both answered (or answered that there is none):
        // when one was not, it is not known that the element is not a password field.
        let mut known = true;
        let mut text_attribute = |read: Result<CFString, accessibility::Error>| match read {
            Ok(text) => Ok(text.to_string()),
            Err(e) if is_empty_answer(&e) => Ok(String::new()),
            Err(e) => {
                let why = fault(&e);
                if matches!(why, Fault::NoGrant | Fault::Gone | Fault::Busy) {
                    return Err(why);
                }
                known = false;
                Ok(String::new())
            }
        };
        let role = text_attribute(element.role())?;
        let subrole = text_attribute(element.subrole())?;
        let text = |read: Result<CFString, accessibility::Error>| {
            read.map(|text| text.to_string()).unwrap_or_default()
        };
        // A password is never asked for: not here, so it is in no result and no log. Nor is the
        // value of an element that did not say what it is.
        let value = if may_read_value(known, &role, &subrole) {
            element.value().ok().and_then(|value| text_of(&value))
        } else {
            None
        };
        Ok(Node {
            role,
            subrole,
            title: text(element.title()),
            description: text(element.description()),
            identifier: text(element.identifier()),
            value,
            disabled: element.enabled().is_ok_and(|enabled| !bool::from(enabled)),
            actions: element
                .action_names()
                .map(|names| names.iter().map(|name| name.to_string()).collect())
                .unwrap_or_default(),
        })
    }

    fn title(&self, element: &AXUIElement) -> Result<String, Fault> {
        match element.title() {
            Ok(title) => Ok(title.to_string()),
            Err(e) if is_empty_answer(&e) => Ok(String::new()),
            Err(e) => Err(fault(&e)),
        }
    }

    fn header(&self, window: &AXUIElement) -> String {
        header_text(window, Instant::now() + HEADER_BUDGET)
    }

    fn children(&self, element: &AXUIElement) -> Result<Vec<AXUIElement>, Fault> {
        match element.children() {
            Ok(children) => Ok(children.iter().map(|child| (*child).clone()).collect()),
            Err(e) if is_empty_answer(&e) => Ok(Vec::new()),
            Err(e) => Err(fault(&e)),
        }
    }

    fn act(&self, element: &AXUIElement, action: &str) -> Result<(), Fault> {
        let _ = element.set_messaging_timeout(ACTION_TIMEOUT_SECONDS);
        element
            .perform_action(&CFString::new(action))
            .map_err(|e| fault(&e))
    }

    fn set_text(&self, element: &AXUIElement, text: &str) -> Result<(), Fault> {
        let _ = element.set_messaging_timeout(ACTION_TIMEOUT_SECONDS);
        // A field takes its text as the one that has the focus does; a refusal to be focused is no
        // failure, the write says whether it worked.
        let _ = element.set_attribute(&AXAttribute::focused(), CFBoolean::true_value());
        element
            .set_value(CFString::new(text).as_CFType())
            .map_err(|e| fault(&e))
    }

    fn prepare(&self, pid: i32) {
        let first = {
            let mut asked = self.asked.borrow_mut();
            if asked.len() >= MAX_ASKED {
                asked.clear();
            }
            asked.insert(pid)
        };
        if first {
            ask_for_the_tree(&Self::app(pid));
            thread::sleep(TREE_WAIT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_asked_for_only_when_the_element_is_known_not_to_be_a_password_field() {
        assert!(may_read_value(true, "AXTextField", ""));
        assert!(may_read_value(true, "AXTextField", "AXSearchField"));
        assert!(!may_read_value(true, "AXTextField", SECURE));
        assert!(!may_read_value(true, SECURE, ""));
        // The read of the role or the subrole failed for another reason than "there is none".
        assert!(!may_read_value(false, "AXTextField", ""));
    }

    #[test]
    fn only_an_answer_of_no_value_is_an_empty_one() {
        let ax = accessibility::Error::Ax;
        assert!(is_empty_answer(&ax(kAXErrorNoValue)));
        assert!(is_empty_answer(&ax(kAXErrorAttributeUnsupported)));
        assert!(!is_empty_answer(&ax(kAXErrorCannotComplete)));
        assert!(!is_empty_answer(&ax(kAXErrorInvalidUIElement)));
    }
}
