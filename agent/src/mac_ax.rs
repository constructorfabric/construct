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
use std::time::{SystemTime, UNIX_EPOCH};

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

use crate::ax_tools::{AppInfo, Backend, Fault, Node, Worker};
use crate::mac_signals::{AX_TIMEOUT_SECONDS, accessibility_granted};
use crate::mac_window_text::{TREE_WAIT, ask_for_the_tree};

/// How long an action or a write may wait for the app: an app may be busy with what the action
/// starts (a sheet that opens), so it gets longer than a read.
const ACTION_TIMEOUT_SECONDS: f32 = 2.0;
/// How many processes are remembered as asked for their tree.
const MAX_ASKED: usize = 512;
/// The role and the subrole of a field that holds a password.
const SECURE: &str = "AXSecureTextField";

/// Start the reader on a thread of its own.
///
/// # Errors
/// When the thread cannot be started.
pub fn start() -> io::Result<Worker> {
    // The first generation of the refs depends on the time, so a ref kept from an agent that was
    // started before this one does not name another element.
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let first = u32::try_from(seconds % 9_000 + 1_000).unwrap_or(1_000);
    Worker::start(MacAx::default, first)
}

/// The reader of this Mac.
#[derive(Default)]
struct MacAx {
    /// The processes that were asked for their tree.
    asked: RefCell<HashSet<i32>>,
}

impl MacAx {
    fn app(pid: i32) -> AXUIElement {
        let app = AXUIElement::application(pid);
        // A failed timeout only means the system's own (long) default stays.
        let _ = app.set_messaging_timeout(AX_TIMEOUT_SECONDS);
        app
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
        let role = match element.role() {
            Ok(role) => role.to_string(),
            Err(e) => match fault(&e) {
                lost @ (Fault::NoGrant | Fault::Gone | Fault::Busy) => return Err(lost),
                _ => String::new(),
            },
        };
        let text = |read: Result<CFString, accessibility::Error>| {
            read.map(|text| text.to_string()).unwrap_or_default()
        };
        let subrole = text(element.subrole());
        // A password is never asked for: not here, so it is in no result and no log.
        let value = if role == SECURE || subrole == SECURE {
            None
        } else {
            element.value().ok().and_then(|value| text_of(&value))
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
