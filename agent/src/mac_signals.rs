//! The screen signals of a Mac: the seconds since the last input, the front application, the
//! title of its front window, whether the screen is locked or off, and whether the front window
//! is a call window.
//!
//! This is the macOS code of the agent's screen signals (the screenshots of [`crate::mac_screenshot`]
//! are its own file), kept in a file of its own the way the login service is, and built on macOS
//! only. It uses safe bindings only (the workspace forbids unsafe code).
//!
//! * The idle time, the front application, the lock state and the display state need no
//!   permission.
//! * The window title is read through Accessibility, which the person grants to the agent in
//!   System Settings. The grant is read without asking: a read that the system refuses because
//!   the program is not trusted is how a missing grant shows. A missing grant is reported as
//!   [`Failure::NeedsPermission`] and as a denied grant, never as an empty title that looks
//!   healthy. The system's own prompt cannot be raised without unsafe code, so
//!   [`open_accessibility_settings`] opens the pane where the person adds the agent.
//! * The grant is read from the title of Finder, which always runs: the system answers when the
//!   agent has the grant and refuses with "not trusted" when it has not (the agent's own process
//!   is no probe, it answers "not implemented" either way). For the grant shown, an answer that
//!   says nothing keeps the last clear one, and before any clear answer the grant is reported as
//!   not asked; a read that was refused while the probe says nothing fails instead of storing an
//!   empty title.
//! * Every Accessibility call has a time limit of its own ([`AX_TIMEOUT_SECONDS`]), on top of the
//!   limit the sampler puts on the whole read.
//!
//! * The open tab of Chrome or Safari, when one of them is in front, comes from
//!   [`crate::browser_tabs`] through the browser's own Automation grant, which the person gives
//!   to the agent for each browser. The grants are shown as one `automation` row with the state
//!   of each installed browser; one allowed browser is enough for the row, so a browser the
//!   person does not use and did not allow is no alarm. A browser that is not running is never
//!   started.
//!   A tab that cannot be read leaves the window title alone as the reading.
//! * The browsers are touched only by a read, which the sampler makes only while the person has
//!   collection on, and never while the screen is locked: touching one is what makes the system
//!   ask the person, and it must not ask before they chose to collect. The grants shown come
//!   from what the reads learned, so before the first read they read as not asked.
//! * The browser calls share one deadline ([`BROWSER_BUDGET`]) counted from the start of the
//!   read, so that the whole read stays inside the limit the sampler puts on it, whatever the
//!   Accessibility calls before them took.
//!
//! A title, an address, a name or a bundle id is never logged or put in an error.

use std::io;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use accessibility::{AXAttribute, AXUIElement};
use accessibility_sys::{kAXErrorAPIDisabled, kAXErrorAttributeUnsupported, kAXErrorNoValue};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayIsAsleep, CGEventSource, CGEventSourceStateID, CGEventType,
    CGMainDisplayID, CGSessionCopyCurrentDictionary,
};
use objc2_foundation::{NSDate, NSFileManager, NSRunLoop, NSString};

use crate::activity::screen_time::CALL_APPS;
use crate::browser_tabs::{self, Browser, Osascript, Reach, ScriptRunner, TabRead};
use crate::screen::{
    App, BrowserGrant, Failure, Grant, GrantState, Reading, Signals, Tab, at_computer,
};
use crate::sync::lock;
use crate::window_walk::{header_text, titled_by_header, with_header};

/// How long the header of a window may take to read, inside the limit the sampler puts on a read.
pub(crate) const HEADER_BUDGET: Duration = Duration::from_millis(300);

/// The name of the grant in the status row.
pub const ACCESSIBILITY: &str = "accessibility";
/// How long after the start of a read the browser calls may still run: the sampler's limit for a
/// read, less room for the thread to answer.
const BROWSER_BUDGET: Duration = Duration::from_millis(1_700);
/// The name of the browsers' grant in the status row.
pub const AUTOMATION: &str = "automation";
/// The longest one Accessibility call may wait for the program it asks.
pub const AX_TIMEOUT_SECONDS: f32 = 0.5;
/// The Settings pane where the person adds the agent to Accessibility.
const ACCESSIBILITY_PANE: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
/// The name of the default run loop mode (the value of `NSDefaultRunLoopMode`, a constant the
/// bindings give only through an unsafe read).
const DEFAULT_RUN_LOOP_MODE: &str = "kCFRunLoopDefaultMode";
/// How long the main thread runs its loop at a time.
const RUN_LOOP_SECONDS: f64 = 0.1;
/// The bundle id of the application the grant is probed on: Finder always runs in a session and
/// answers Accessibility whatever else is open.
const PROBE_APP: &str = "com.apple.finder";
/// The bundle id of the login window, which is in front while the screen is locked.
const LOGIN_WINDOW: &str = "com.apple.loginwindow";
/// The key of the session dictionary that is true while the screen is locked.
const LOCKED_KEY: &str = "CGSSessionScreenIsLocked";

/// Run the loop of the calling thread, which must be the main thread, until `done` says so.
///
/// The system tells a program that the front application changed through the main thread's run
/// loop. A program that never runs it keeps reading the front application it saw first, whatever
/// thread asks. The agent runs on a thread of its own on a Mac, and the main thread calls this.
pub fn run_main_loop_until(done: impl Fn() -> bool) {
    while !done() {
        let ran = NSRunLoop::currentRunLoop().runMode_beforeDate(
            &NSString::from_str(DEFAULT_RUN_LOOP_MODE),
            &NSDate::dateWithTimeIntervalSinceNow(RUN_LOOP_SECONDS),
        );
        // The call returns at once when the loop has nothing attached yet (before the first
        // read of the front application), so the wait is ours then.
        if !ran {
            thread::sleep(Duration::from_secs_f64(RUN_LOOP_SECONDS));
        }
    }
}

/// Open the Accessibility pane of System Settings. The person's Settings button calls this; the
/// sampler never does.
///
/// # Errors
/// Fails when `open` cannot be run or refuses the address.
pub fn open_accessibility_settings() -> io::Result<()> {
    let status = Command::new("open").arg(ACCESSIBILITY_PANE).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("open"))
    }
}

/// The signals of this Mac.
///
/// It remembers the last clear answer about the grant, so that one probe that says nothing (the
/// probe application busy for a moment) neither alarms a person who granted it nor hides a
/// missing grant that was seen.
pub struct MacSignals {
    last_trust: AtomicU8,
    runner: Box<dyn ScriptRunner>,
    /// The last clear answer about each browser, in the order of [`Browser::ALL`].
    browsers: Mutex<[Reach; 2]>,
    /// Whether the system has the browser installed. A browser that is not has nothing to ask.
    installed: fn(Browser) -> bool,
}

impl Default for MacSignals {
    fn default() -> Self {
        Self::with_runner(Box::new(Osascript))
    }
}

impl MacSignals {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Signals that ask the browsers through `runner`.
    #[must_use]
    pub fn with_runner(runner: Box<dyn ScriptRunner>) -> Self {
        Self {
            last_trust: AtomicU8::new(0),
            runner,
            browsers: Mutex::new([Reach::Unknown; 2]),
            installed: browser_installed,
        }
    }

    /// The same, with the system's answer about what is installed given by `installed`.
    #[cfg(test)]
    fn with_installed(mut self, installed: fn(Browser) -> bool) -> Self {
        self.installed = installed;
        self
    }

    fn remember(&self, browser: Browser, reach: Reach) {
        if reach != Reach::Unknown {
            lock(&self.browsers)[browser_index(browser)] = reach;
        }
    }

    /// The `automation` grant, from what the reads learned about each installed browser.
    fn automation_grant(&self) -> Grant {
        let known = *lock(&self.browsers);
        let installed: Vec<(Browser, Reach)> = Browser::ALL
            .into_iter()
            .zip(known)
            .filter(|(browser, _)| (self.installed)(*browser))
            .collect();
        let (state, browsers) = automation_state(&installed);
        Grant {
            name: AUTOMATION,
            state,
            browsers,
        }
    }

    /// The open tab of `browser`, which is in front, and what the answer says of its grant.
    fn front_tab(&self, browser: Browser, deadline: Instant) -> Option<Tab> {
        let (tab, reach) = match browser_tabs::read_tab(self.runner.as_ref(), browser, deadline) {
            TabRead::Tab(tab) => (Some(tab), Reach::Allowed),
            TabRead::NoTab => (None, Reach::Allowed),
            TabRead::NotRunning => (None, Reach::NotRunning),
            TabRead::NotAllowed => (None, Reach::NotAllowed),
            TabRead::Unavailable => (None, Reach::Unknown),
        };
        self.remember(browser, reach);
        tab
    }

    /// What the browsers give in one read: the tab of the one in front, and the grant of the
    /// others learned by touching them. Nothing is asked of a browser while the screen is locked.
    fn browser_signals(
        &self,
        front_bundle: Option<&str>,
        locked: bool,
        deadline: Instant,
    ) -> Option<Tab> {
        if locked {
            return None;
        }
        let front = front_bundle.and_then(Browser::from_bundle_id);
        let tab = front.and_then(|browser| self.front_tab(browser, deadline));
        for browser in Browser::ALL.into_iter().filter(|b| Some(*b) != front) {
            let reach = if (self.installed)(browser) {
                browser_tabs::probe(self.runner.as_ref(), browser, deadline)
            } else {
                Reach::NotRunning
            };
            self.remember(browser, reach);
        }
        tab
    }

    /// The probe's answer now, remembered when it is clear.
    fn trust_now(&self) -> Trust {
        let now = this_program_trust();
        if now != Trust::Unknown {
            self.last_trust.store(now.to_u8(), Ordering::Relaxed);
        }
        now
    }

    /// The grant to show: the probe's answer when it is clear, else the last clear answer, else
    /// unknown. A read never uses this: a refused read with an unclear probe fails.
    fn trust(&self) -> Trust {
        settle(
            self.trust_now(),
            Trust::from_u8(self.last_trust.load(Ordering::Relaxed)),
        )
    }
}

/// Whether the system knows an application with the browser's bundle id.
fn browser_installed(browser: Browser) -> bool {
    NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(browser.bundle_id()))
        .is_some()
}

fn browser_index(browser: Browser) -> usize {
    Browser::ALL
        .iter()
        .position(|b| *b == browser)
        .unwrap_or_default()
}

/// The one state of the browsers' grant, and the state of each browser. One allowed browser is
/// enough, whatever the others say; else a refused browser shows, then one never asked; with
/// every browser closed there is nothing to ask.
fn automation_state(reaches: &[(Browser, Reach)]) -> (GrantState, Vec<BrowserGrant>) {
    let any = |wanted: Reach| reaches.iter().any(|(_, reach)| *reach == wanted);
    let state = if any(Reach::Allowed) {
        GrantState::Granted
    } else if any(Reach::NotAllowed) {
        GrantState::Denied
    } else if any(Reach::Unknown) {
        GrantState::NotAsked
    } else {
        GrantState::BrowserNotRunning
    };
    let browsers = reaches
        .iter()
        .map(|(browser, reach)| BrowserGrant {
            name: browser.label(),
            state: browser_state(*reach),
        })
        .collect();
    (state, browsers)
}

fn browser_state(reach: Reach) -> GrantState {
    match reach {
        Reach::Allowed => GrantState::Granted,
        Reach::NotAllowed => GrantState::Denied,
        Reach::NotRunning => GrantState::BrowserNotRunning,
        Reach::Unknown => GrantState::NotAsked,
    }
}

/// What reading the front window's title gave.
#[derive(Debug, PartialEq, Eq)]
enum Title {
    Read(String),
    /// The program is not trusted for Accessibility.
    NotTrusted,
    /// Trusted, but the application has no window with a title.
    None,
}

/// Whole seconds from the system's idle answer; `None` for a negative or not-a-number one, which
/// is not an idle time (it would read as "just had input").
fn idle_from(seconds: f64) -> Option<u64> {
    if seconds < 0.0 {
        return None;
    }
    Duration::try_from_secs_f64(seconds)
        .ok()
        .map(|d| d.as_secs())
}

/// Seconds since the last keyboard, mouse or other input of the session, `None` when the system
/// gives no usable answer.
#[must_use]
pub fn idle_seconds() -> Option<u64> {
    idle_from(CGEventSource::seconds_since_last_event_type(
        CGEventSourceStateID::CombinedSessionState,
        // The "any input" type, all bits set.
        CGEventType(u32::MAX),
    ))
}

/// The front application and its process id, `None` when no application is in front.
#[must_use]
pub fn front_app() -> Option<(App, i32)> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let pid = app.processIdentifier();
    let name = app
        .localizedName()
        .map(|n| n.to_string())
        .unwrap_or_default();
    let bundle_id = app
        .bundleIdentifier()
        .map(|b| b.to_string())
        .unwrap_or_default();
    if pid <= 0 || (name.is_empty() && bundle_id.is_empty()) {
        return None;
    }
    Some((App { name, bundle_id }, pid))
}

#[must_use]
pub fn app_display_name(bundle_id: &str) -> Option<String> {
    let url = NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))?;
    let path = url.path()?;
    let shown = NSFileManager::defaultManager()
        .displayNameAtPath(&path)
        .to_string();
    let name = shown.strip_suffix(".app").unwrap_or(&shown);
    (!name.is_empty()).then(|| name.to_owned())
}

/// Whether the screen is locked or the main display is off.
#[must_use]
pub fn screen_locked_or_off(front_bundle: Option<&str>) -> bool {
    display_asleep(CGMainDisplayID()) || session_locked() || front_bundle == Some(LOGIN_WINDOW)
}

fn display_asleep(display: CGDirectDisplayID) -> bool {
    CGDisplayIsAsleep(display)
}

/// The session dictionary says the screen is locked (the key is absent while it is not).
///
/// The dictionary has no safe typed reader in the bindings, so its own description is read: one
/// `key = value;` line per entry.
fn session_locked() -> bool {
    CGSessionCopyCurrentDictionary().is_some_and(|session| locked_in(&format!("{session:?}")))
}

/// Whether the description of the session dictionary holds the lock key set to true.
fn locked_in(description: &str) -> bool {
    description.lines().any(|line| {
        let line = line.trim();
        line.strip_prefix(LOCKED_KEY)
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .is_some_and(|value| matches!(value.trim().trim_end_matches(';').trim(), "1" | "true"))
    })
}

/// The title of the front window of the process `pid`, read through Accessibility. An application
/// that names the open chat only in the header of its window (see [`titled_by_header`]) has the
/// header put in front of the title, so the chats typed for it are found.
fn window_title(pid: i32, bundle_id: &str) -> Title {
    let app = AXUIElement::application(pid);
    // A failed timeout only means the system's own (long) default stays.
    let _ = app.set_messaging_timeout(AX_TIMEOUT_SECONDS);
    let window = match app.attribute(&AXAttribute::focused_window()) {
        Ok(window) => window,
        Err(e) => return classify(&e),
    };
    match window.attribute(&AXAttribute::title()) {
        Ok(title) => {
            let mut title = title.to_string();
            if titled_by_header(bundle_id) {
                title = with_header(
                    &title,
                    &header_text(&window, Instant::now() + HEADER_BUDGET),
                );
            }
            if title.is_empty() {
                Title::None
            } else {
                Title::Read(title)
            }
        }
        Err(e) => classify(&e),
    }
}

fn classify(error: &accessibility::Error) -> Title {
    match error {
        accessibility::Error::Ax(code) if *code == kAXErrorAPIDisabled => Title::NotTrusted,
        _ => Title::None,
    }
}

/// Whether the front window of a call application is a call window, from its bundle id and title.
///
/// A call application has windows that are not a call (its home window, a chat list), so the
/// title decides: the call windows of these applications name a meeting or a webinar.
/// `FaceTime`'s window is the call itself. With no title nothing is known, so it is not a call.
#[must_use]
pub fn is_call_window(bundle_id: &str, title: Option<&str>) -> bool {
    let bundle = bundle_id.to_lowercase();
    if !CALL_APPS.contains(&bundle.as_str()) {
        return false;
    }
    if bundle == "com.apple.facetime" {
        return true;
    }
    let title = title.unwrap_or_default().to_lowercase();
    ["meeting", "webinar"]
        .iter()
        .any(|word| title.contains(word))
}

impl Signals for MacSignals {
    fn supported(&self) -> bool {
        true
    }

    fn grants(&self) -> Vec<Grant> {
        let state = match self.trust() {
            Trust::Trusted => GrantState::Granted,
            Trust::NotTrusted => GrantState::Denied,
            Trust::Unknown => GrantState::NotAsked,
        };
        vec![
            Grant {
                name: ACCESSIBILITY,
                state,
                browsers: Vec::new(),
            },
            self.automation_grant(),
        ]
    }

    fn read(&self) -> Result<Reading, Failure> {
        let deadline = Instant::now() + BROWSER_BUDGET;
        let front = front_app();
        let bundle = front.as_ref().map(|(app, _)| app.bundle_id.as_str());
        let locked = screen_locked_or_off(bundle);
        // A locked or dark screen counts nothing, so its window is not read: the grant is not in
        // question there, and the reading says only that the screen is locked.
        let title = title_to_read(locked, || {
            front
                .as_ref()
                .map(|(app, pid)| window_title(*pid, &app.bundle_id))
        });
        let window_title = front_title(title, || self.trust_now())?;
        let idle_seconds = idle_seconds().ok_or(Failure::Failed("idle"))?;
        let tab = self
            .browser_signals(bundle, locked, deadline)
            .map(|tab| tab_in_window(bundle, window_title.as_deref(), tab));
        let call = !locked && bundle.is_some_and(|b| is_call_window(b, window_title.as_deref()));
        Ok(Reading {
            idle_seconds,
            call,
            locked,
            window_title,
            app: front.map(|(app, _)| app),
            tab,
        })
    }

    // The lock, the display and the idle time only: no window, no browser, so no grant is asked.
    fn present(&self) -> Result<bool, Failure> {
        let front = front_app();
        let locked = screen_locked_or_off(front.as_ref().map(|(app, _)| app.bundle_id.as_str()));
        let idle = idle_seconds().ok_or(Failure::Failed("idle"))?;
        Ok(at_computer(locked, idle))
    }
}

/// What the front window gave: nothing is read while the screen is locked or off.
fn title_to_read(locked: bool, read: impl FnOnce() -> Option<Title>) -> Option<Title> {
    if locked { Some(Title::None) } else { read() }
}

/// Whether this program has the Accessibility grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trust {
    Trusted,
    NotTrusted,
    /// The probe gave no clear answer (no probe application, or an error that says nothing about
    /// the grant): neither a grant nor a missing one is claimed.
    Unknown,
}

/// The grant, read from the title of the probe application. The system refuses with "not trusted"
/// when this program has no grant and answers when it has, whatever the front application is.
/// (A program's own process is no probe: it answers "not implemented" in both cases.)
fn this_program_trust() -> Trust {
    let Some(pid) = probe_pid() else {
        return Trust::Unknown;
    };
    let app = AXUIElement::application(pid);
    // A failed timeout only means the system's own (long) default stays.
    let _ = app.set_messaging_timeout(AX_TIMEOUT_SECONDS);
    trust_from(app.attribute(&AXAttribute::title()).err().as_ref())
}

/// Whether this program has the Accessibility grant, probed on Finder without asking
/// the person: `None` when the probe gives no clear answer.
#[must_use]
pub fn accessibility_granted() -> Option<bool> {
    match this_program_trust() {
        Trust::Trusted => Some(true),
        Trust::NotTrusted => Some(false),
        Trust::Unknown => None,
    }
}

impl Trust {
    fn from_u8(n: u8) -> Self {
        match n {
            1 => Trust::Trusted,
            2 => Trust::NotTrusted,
            _ => Trust::Unknown,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Trust::Unknown => 0,
            Trust::Trusted => 1,
            Trust::NotTrusted => 2,
        }
    }
}

/// A clear answer of the probe stands; one that says nothing leaves the last clear answer.
fn settle(probe: Trust, last: Trust) -> Trust {
    if probe == Trust::Unknown { last } else { probe }
}

/// "Attribute not supported" and "no value": the application answered, which an untrusted
/// program never gets (it gets [`kAXErrorAPIDisabled`] first).
const ANSWERED_WITHOUT_VALUE: [i32; 2] = [kAXErrorAttributeUnsupported, kAXErrorNoValue];

fn trust_from(error: Option<&accessibility::Error>) -> Trust {
    match error {
        None => Trust::Trusted,
        Some(accessibility::Error::Ax(code)) if *code == kAXErrorAPIDisabled => Trust::NotTrusted,
        Some(accessibility::Error::Ax(code)) if ANSWERED_WITHOUT_VALUE.contains(code) => {
            Trust::Trusted
        }
        Some(_) => Trust::Unknown,
    }
}

fn probe_pid() -> Option<i32> {
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(
        PROBE_APP,
    ));
    let pid = apps.firstObject()?.processIdentifier();
    (pid > 0).then_some(pid)
}

/// The title to store from a read of the front window (`None` when no application is in front).
/// A refusal is a missing grant only when this program is not trusted (`trust` says, and is
/// asked when no application is in front too); an application that refuses by itself while the
/// program is trusted just has no title, and a probe with no clear answer fails the read.
fn front_title(
    title: Option<Title>,
    trust: impl FnOnce() -> Trust,
) -> Result<Option<String>, Failure> {
    match title {
        Some(Title::Read(title)) => return Ok(Some(title)),
        Some(Title::None) => return Ok(None),
        Some(Title::NotTrusted) | None => {}
    }
    match trust() {
        Trust::Trusted => Ok(None),
        Trust::NotTrusted => Err(Failure::NeedsPermission),
        Trust::Unknown => Err(Failure::Failed("accessibility")),
    }
}

/// The tab of the browser in front, marked private when its window is one: the window title that
/// Accessibility gave is what tells a private Safari window.
fn tab_in_window(bundle: Option<&str>, window_title: Option<&str>, mut tab: Tab) -> Tab {
    if let (Some(browser), Some(title)) = (bundle.and_then(Browser::from_bundle_id), window_title) {
        tab.private = browser_tabs::in_private_window(browser, title, &tab);
    }
    tab
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_safari_tab_is_private_by_the_title_of_its_window() {
        let tab = || Tab {
            title: "Example Domain".to_owned(),
            url: "https://example.com/".to_owned(),
            private: false,
            others: Vec::new(),
        };
        let safari = Some("com.apple.Safari");
        let private = |bundle, window| tab_in_window(bundle, window, tab()).private;
        assert!(private(safari, Some("Example Domain, Private Browsing")));
        assert!(!private(safari, Some("Example Domain")));
        assert!(!private(safari, None));
        // The title says it for Safari only; another application's window has none to tell.
        assert!(!private(
            Some("com.example.Other"),
            Some("Example Domain, Private Browsing")
        ));
        assert!(!private(None, Some("Example Domain, Private Browsing")));
    }
    use super::*;

    /// `kAXErrorNotImplemented`: what a program's own process answers, with or without a grant.
    const NOT_IMPLEMENTED: i32 = -25208;

    #[test]
    fn idle_time_is_read_without_a_grant() {
        // Any session has had input within a day.
        assert!(idle_seconds().is_some_and(|s| s < 24 * 3600));
    }

    #[test]
    fn an_idle_answer_that_is_not_a_time_is_no_reading() {
        assert_eq!(idle_from(7.9), Some(7));
        assert_eq!(idle_from(0.0), Some(0));
        assert_eq!(idle_from(-1.0), None);
        assert_eq!(idle_from(f64::NAN), None);
        assert_eq!(idle_from(f64::INFINITY), None);
    }

    #[test]
    fn a_refusal_is_a_missing_grant_only_when_this_program_is_not_trusted() {
        let refused = |trust| front_title(Some(Title::NotTrusted), move || trust);
        assert_eq!(refused(Trust::NotTrusted), Err(Failure::NeedsPermission));
        // An application that refuses by itself while this program is trusted has no title.
        assert_eq!(refused(Trust::Trusted), Ok(None));
        // A probe that says nothing claims neither.
        assert_eq!(
            refused(Trust::Unknown),
            Err(Failure::Failed("accessibility"))
        );
    }

    #[test]
    fn no_front_application_and_no_grant_is_still_a_missing_grant() {
        assert_eq!(
            front_title(None, || Trust::NotTrusted),
            Err(Failure::NeedsPermission)
        );
        assert_eq!(front_title(None, || Trust::Trusted), Ok(None));
    }

    #[test]
    fn a_title_or_no_title_needs_no_grant_check() {
        let never = || -> Trust { unreachable!("the grant is not asked") };
        assert_eq!(
            front_title(Some(Title::Read("a".into())), never),
            Ok(Some("a".into()))
        );
        assert_eq!(front_title(Some(Title::None), never), Ok(None));
    }

    #[test]
    fn only_the_not_trusted_error_of_the_probe_is_a_missing_grant() {
        assert_eq!(trust_from(None), Trust::Trusted);
        let refused = accessibility::Error::Ax(kAXErrorAPIDisabled);
        assert_eq!(trust_from(Some(&refused)), Trust::NotTrusted);
        // "Not implemented" (what a program's own process answers) says nothing.
        let other = accessibility::Error::Ax(NOT_IMPLEMENTED);
        assert_eq!(trust_from(Some(&other)), Trust::Unknown);
        assert_eq!(
            trust_from(Some(&accessibility::Error::NotFound)),
            Trust::Unknown
        );
        // An application that answers without a value did answer.
        for code in ANSWERED_WITHOUT_VALUE {
            assert_eq!(
                trust_from(Some(&accessibility::Error::Ax(code))),
                Trust::Trusted
            );
        }
    }

    #[test]
    fn an_application_is_named_as_the_system_shows_it() {
        // Finder is on every Mac, under a name that follows the system language.
        let name = app_display_name("com.apple.finder").expect("Finder is installed");
        assert!(!name.is_empty() && !name.to_lowercase().ends_with(".app"));
        assert_eq!(app_display_name("test.no.such.application"), None);
    }

    #[test]
    fn front_app_is_read_without_a_grant() {
        let Some((app, pid)) = front_app() else {
            // A session with no application in front (a login screen) has none to read.
            return;
        };
        assert!(pid > 0);
        assert!(!app.name.is_empty() || !app.bundle_id.is_empty());
    }

    #[test]
    fn the_lock_and_display_reads_run_without_a_grant() {
        // A smoke check only: the state differs from one session to the next (the test may run on
        // a locked screen), so no value is asserted. The parsing of the lock key is tested on the
        // text of a locked Mac below.
        let _ = (session_locked(), screen_locked_or_off(None));
    }

    #[test]
    fn the_lock_key_is_found_only_when_it_is_true() {
        // The lines of the dictionary of a locked Mac, as read from one (the id is left out).
        let locked = concat!(
            "{\n",
            "    CGSSessionScreenIsLocked = 1;\n",
            "    CGSSessionScreenLockedTime = 1795124185;\n",
            "    kCGSSessionOnConsoleKey = 1;\n",
            "}"
        );
        let unlocked = "{\n    kCGSSessionOnConsoleKey = 1;\n}";
        let off = "{\n    CGSSessionScreenIsLocked = 0;\n}";
        assert!(locked_in(locked));
        assert!(!locked_in(unlocked));
        assert!(!locked_in(off));
    }

    use crate::browser_tabs::Answer;
    use std::sync::Arc;

    /// A runner that answers by the script it is given (the bundle id in it says which browser),
    /// counts its calls, and so lets no test ask a real browser (which would raise the system's
    /// prompt).
    struct Scripted {
        chrome: fn() -> Answer,
        safari: fn() -> Answer,
        calls: Arc<Mutex<usize>>,
    }

    impl Scripted {
        fn new(chrome: fn() -> Answer, safari: fn() -> Answer) -> (Box<Self>, Arc<Mutex<usize>>) {
            let calls = Arc::new(Mutex::new(0));
            let runner = Box::new(Self {
                chrome,
                safari,
                calls: Arc::clone(&calls),
            });
            (runner, calls)
        }
    }

    impl ScriptRunner for Scripted {
        fn run(&self, script: &str, _limit: Duration) -> Answer {
            *self.calls.lock().unwrap() += 1;
            if script.contains(Browser::Chrome.bundle_id()) {
                (self.chrome)()
            } else {
                (self.safari)()
            }
        }
    }

    fn same(answer: fn() -> Answer) -> MacSignals {
        MacSignals::with_runner(Scripted::new(answer, answer).0).with_installed(|_| true)
    }

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    fn states(grant: &Grant) -> Vec<(&'static str, GrantState)> {
        grant.browsers.iter().map(|b| (b.name, b.state)).collect()
    }

    fn chrome_window(mode: &str) -> Answer {
        Answer::Text(format!(
            "window\u{1f}{mode}\u{1f}Docs\u{1f}https://example.org/d"
        ))
    }

    #[test]
    fn the_computer_is_supported_and_names_its_two_grants() {
        let signals = same(|| Answer::Unavailable);
        assert!(signals.supported());
        let grants = signals.grants();
        assert_eq!(grants.len(), 2);
        assert_eq!(grants[0].name, ACCESSIBILITY);
        assert_eq!(grants[1].name, AUTOMATION);
    }

    #[test]
    fn asking_for_the_grants_touches_no_browser() {
        let (runner, calls) = Scripted::new(|| Answer::NotAllowed, || Answer::NotAllowed);
        let signals = MacSignals::with_runner(runner).with_installed(|_| true);
        let grants = signals.grants();
        assert_eq!(*calls.lock().unwrap(), 0);
        // Nothing is learned yet: not asked, for each browser.
        assert_eq!(grants[1].state, GrantState::NotAsked);
        assert_eq!(
            states(&grants[1]),
            [
                ("Chrome", GrantState::NotAsked),
                ("Safari", GrantState::NotAsked)
            ]
        );
    }

    #[test]
    fn the_automation_grant_follows_what_a_read_of_the_browsers_learns() {
        let grant_for = |answer: fn() -> Answer| {
            let signals = same(answer);
            let _ = signals.browser_signals(None, false, far());
            signals.automation_grant()
        };
        let closed = grant_for(|| Answer::Text("not-running".into()));
        assert_eq!(closed.state, GrantState::BrowserNotRunning);
        assert_eq!(
            states(&closed),
            [
                ("Chrome", GrantState::BrowserNotRunning),
                ("Safari", GrantState::BrowserNotRunning)
            ]
        );
        let allowed = grant_for(|| Answer::Text("1".into()));
        assert_eq!(allowed.state, GrantState::Granted);
        let refused = grant_for(|| Answer::NotAllowed);
        assert_eq!(refused.state, GrantState::Denied);
        assert_eq!(
            states(&refused),
            [
                ("Chrome", GrantState::Denied),
                ("Safari", GrantState::Denied)
            ]
        );
        // Nothing clear: not asked.
        let unknown = grant_for(|| Answer::Unavailable);
        assert_eq!(unknown.state, GrantState::NotAsked);
    }

    #[test]
    fn a_browser_that_is_not_installed_is_not_asked_and_counts_as_not_running() {
        let (runner, calls) = Scripted::new(|| Answer::Unavailable, || Answer::Text("1".into()));
        let signals =
            MacSignals::with_runner(runner).with_installed(|browser| browser != Browser::Chrome);
        let _ = signals.browser_signals(None, false, far());
        // Only Safari was asked, and a Mac with only Safari reads by Safari.
        assert_eq!(*calls.lock().unwrap(), 1);
        let grant = signals.automation_grant();
        assert_eq!(grant.state, GrantState::Granted);
        // Only the installed browser is listed.
        assert_eq!(states(&grant), [("Safari", GrantState::Granted)]);
    }

    #[test]
    fn the_front_browser_gives_its_tab_and_private_flag() {
        let (runner, _) = Scripted::new(|| chrome_window("incognito"), || Answer::NotAllowed);
        let signals = MacSignals::with_runner(runner).with_installed(|_| true);
        let tab = signals
            .browser_signals(Some("com.google.Chrome"), false, far())
            .expect("a tab");
        assert!(tab.private);
        assert_eq!(tab.title, "Docs");
        // The other browser was touched, and its refusal shows on its own line.
        let grant = signals.automation_grant();
        assert_eq!(grant.state, GrantState::Granted);
        assert_eq!(
            states(&grant),
            [
                ("Chrome", GrantState::Granted),
                ("Safari", GrantState::Denied)
            ]
        );
    }

    #[test]
    fn no_browser_is_asked_for_a_tab_unless_it_is_in_front() {
        let (runner, _) = Scripted::new(|| chrome_window("normal"), || chrome_window("normal"));
        let signals = MacSignals::with_runner(runner).with_installed(|_| true);
        assert!(
            signals
                .browser_signals(Some("org.mozilla.firefox"), false, far())
                .is_none()
        );
        assert!(signals.browser_signals(None, false, far()).is_none());
    }

    #[test]
    fn nothing_is_asked_of_a_browser_while_the_screen_is_locked() {
        let (runner, calls) = Scripted::new(|| chrome_window("normal"), || chrome_window("normal"));
        let signals = MacSignals::with_runner(runner).with_installed(|_| true);
        assert!(
            signals
                .browser_signals(Some("com.google.Chrome"), true, far())
                .is_none()
        );
        assert_eq!(*calls.lock().unwrap(), 0);
    }

    #[test]
    fn a_refusal_of_the_front_browser_shows_on_its_line_while_the_other_one_reads() {
        // Safari in front is refused, Chrome answers.
        let (runner, _) = Scripted::new(|| Answer::Text("2".into()), || Answer::NotAllowed);
        let signals = MacSignals::with_runner(runner).with_installed(|_| true);
        assert!(
            signals
                .browser_signals(Some("com.apple.Safari"), false, far())
                .is_none()
        );
        let grant = signals.automation_grant();
        assert_eq!(grant.state, GrantState::Granted);
        assert_eq!(
            states(&grant),
            [
                ("Chrome", GrantState::Granted),
                ("Safari", GrantState::Denied)
            ]
        );

        // And the other way: Chrome in front is refused, Safari answers.
        let (runner, _) = Scripted::new(|| Answer::NotAllowed, || Answer::Text("2".into()));
        let signals = MacSignals::with_runner(runner).with_installed(|_| true);
        assert!(
            signals
                .browser_signals(Some("com.google.Chrome"), false, far())
                .is_none()
        );
        let grant = signals.automation_grant();
        assert_eq!(grant.state, GrantState::Granted);
        assert_eq!(
            states(&grant),
            [
                ("Chrome", GrantState::Denied),
                ("Safari", GrantState::Granted)
            ]
        );
    }

    #[test]
    fn a_front_browser_that_is_not_running_does_not_hide_the_other_ones_grant() {
        let (runner, _) = Scripted::new(
            || Answer::Text("not-running".into()),
            || Answer::Text("2".into()),
        );
        let signals = MacSignals::with_runner(runner).with_installed(|_| true);
        let _ = signals.browser_signals(Some("com.google.Chrome"), false, far());
        assert_eq!(signals.automation_grant().state, GrantState::Granted);
    }

    #[test]
    fn a_refused_or_missing_tab_read_leaves_no_tab_and_says_why() {
        let tab_with = |answer: fn() -> Answer| {
            let signals = same(answer);
            let tab = signals.browser_signals(Some("com.apple.Safari"), false, far());
            (tab.is_none(), signals.automation_grant())
        };
        let (none, grant) = tab_with(|| Answer::NotAllowed);
        assert!(none);
        assert_eq!(grant.state, GrantState::Denied);
        let (none, grant) = tab_with(|| Answer::Text("no-window".into()));
        assert!(none);
        assert_eq!(grant.state, GrantState::Granted);
        let (none, grant) = tab_with(|| Answer::Text("not-running".into()));
        assert!(none);
        assert_eq!(grant.state, GrantState::BrowserNotRunning);
    }

    #[test]
    fn one_allowed_browser_is_enough_and_each_browser_keeps_its_own_state() {
        use Reach::{Allowed, NotAllowed, NotRunning, Unknown};
        let state = |chrome, safari| {
            automation_state(&[(Browser::Chrome, chrome), (Browser::Safari, safari)]).0
        };
        assert_eq!(state(Allowed, NotAllowed), GrantState::Granted);
        assert_eq!(state(NotAllowed, Allowed), GrantState::Granted);
        assert_eq!(state(Allowed, Unknown), GrantState::Granted);
        assert_eq!(state(Allowed, NotRunning), GrantState::Granted);
        assert_eq!(state(NotAllowed, NotRunning), GrantState::Denied);
        assert_eq!(state(NotAllowed, Unknown), GrantState::Denied);
        assert_eq!(state(Unknown, NotRunning), GrantState::NotAsked);
        assert_eq!(state(NotRunning, NotRunning), GrantState::BrowserNotRunning);
        assert_eq!(
            automation_state(&[(Browser::Chrome, Allowed), (Browser::Safari, NotAllowed)]).1,
            [
                BrowserGrant {
                    name: "Chrome",
                    state: GrantState::Granted
                },
                BrowserGrant {
                    name: "Safari",
                    state: GrantState::Denied
                },
            ]
        );
    }

    #[test]
    fn a_probe_that_says_nothing_keeps_the_last_clear_answer_of_a_browser() {
        let signals = same(|| Answer::Unavailable);
        signals.remember(Browser::Chrome, Reach::NotAllowed);
        signals.remember(Browser::Safari, Reach::NotRunning);
        signals.remember(Browser::Chrome, Reach::Unknown);
        let grant = signals.automation_grant();
        assert_eq!(grant.state, GrantState::Denied);
        assert_eq!(
            states(&grant),
            [
                ("Chrome", GrantState::Denied),
                ("Safari", GrantState::BrowserNotRunning)
            ]
        );
    }

    #[test]
    fn a_read_is_a_reading_or_a_missing_grant_never_an_empty_healthy_one() {
        match same(|| Answer::Unavailable).read() {
            Ok(reading) => {
                // With the grant, a title may be missing (no window), but a front application is
                // never stored without being named.
                if let Some(app) = reading.app {
                    assert!(!app.name.is_empty() || !app.bundle_id.is_empty());
                }
                assert!(reading.tab.is_none());
            }
            // No Finder to probe (a session with none) is the one other answer.
            Err(failure) => assert!(
                failure == Failure::NeedsPermission || failure == Failure::Failed("accessibility")
            ),
        }
    }

    #[test]
    fn a_locked_screen_reads_no_window() {
        let never = || -> Option<Title> { unreachable!("the window is not read") };
        assert_eq!(title_to_read(true, never), Some(Title::None));
        assert_eq!(
            title_to_read(false, || Some(Title::Read("a".into()))),
            Some(Title::Read("a".into()))
        );
    }

    #[test]
    fn a_probe_that_says_nothing_keeps_the_last_clear_answer() {
        assert_eq!(settle(Trust::Unknown, Trust::Trusted), Trust::Trusted);
        assert_eq!(settle(Trust::Unknown, Trust::NotTrusted), Trust::NotTrusted);
        assert_eq!(settle(Trust::Unknown, Trust::Unknown), Trust::Unknown);
        assert_eq!(settle(Trust::NotTrusted, Trust::Trusted), Trust::NotTrusted);
        assert_eq!(settle(Trust::Trusted, Trust::NotTrusted), Trust::Trusted);
        for trust in [Trust::Unknown, Trust::Trusted, Trust::NotTrusted] {
            assert_eq!(Trust::from_u8(trust.to_u8()), trust);
        }
    }

    #[test]
    fn a_refused_read_is_a_missing_grant_and_another_error_is_not() {
        let refused = accessibility::Error::Ax(kAXErrorAPIDisabled);
        assert_eq!(classify(&refused), Title::NotTrusted);
        assert_eq!(classify(&accessibility::Error::NotFound), Title::None);
        assert_eq!(
            classify(&accessibility::Error::Ax(kAXErrorNoValue)),
            Title::None
        );
    }

    #[test]
    fn a_call_window_is_a_call_application_with_a_call_title() {
        assert!(is_call_window("us.zoom.xos", Some("Zoom Meeting")));
        assert!(is_call_window("US.ZOOM.XOS", Some("Zoom Webinar")));
        assert!(!is_call_window("us.zoom.xos", Some("Zoom Workplace")));
        assert!(!is_call_window("us.zoom.xos", None));
        assert!(is_call_window("com.apple.FaceTime", None));
        assert!(!is_call_window("com.apple.Safari", Some("Meeting notes")));
    }
}
