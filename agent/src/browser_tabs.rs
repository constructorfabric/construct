//! The open tab of Chrome and Safari, asked through `AppleScript`.
//!
//! Each browser is asked with `osascript` and answers one short text: whether it runs, and for its
//! front window, or the window of a number, the title and address of the open tab. Chrome also
//! says whether the window is a private one. Safari does not, so the caller tells its private
//! window by the window's title, see [`in_private_window`]; a window behind is marked by its name
//! and mode, see [`read_tab_of`]. The text is parsed here,
//! on any system, so the parsing is tested everywhere; only the call itself needs a Mac.
//!
//! * A browser that is not running is never started: the script asks `is running` first, and the
//!   `tell` that would launch it is inside the answer's `then`.
//! * Every call has a time limit ([`CALL_LIMIT`], or what is left of the caller's deadline); a call
//!   that does not answer in time is killed and counts as no answer. An empty answer is asked
//!   once more while there is time. An answer longer than [`MAX_OUTPUT`] is no answer.
//! * A window or a tab that is not there (a browser with only a settings window open) gives no
//!   tab, in the script itself; any other failure of the script is no answer.
//! * The system refuses with error -1743 when the person has not allowed the agent to control the
//!   browser; that is a missing grant, said as such.
//!
//! A title or an address is never logged or put in an error: nothing here prints them, and the
//! errors are fixed words.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::screen::Tab;

/// The longest one call to a browser may take.
pub const CALL_LIMIT: Duration = Duration::from_millis(400);
/// A call is not started with less time than this left.
const MIN_CALL: Duration = Duration::from_millis(50);
/// How long to wait between looks at a program that has written nothing new.
const PIPE_POLL: Duration = Duration::from_millis(5);
/// How long to wait before a program that is "text file busy" is started again.
const SPAWN_RETRY: Duration = Duration::from_millis(10);
/// The most a program may print. A longer answer is not stored cut: it is no answer.
pub(crate) const MAX_OUTPUT: u64 = 32 * 1024;
/// Separates the fields of an answer (never in a title or an address).
const FIELD: char = '\u{1f}';
/// The most tabs of a window whose titles and addresses are asked for. With [`MAX_TAB_CHARS`]
/// the answer is mostly well inside [`MAX_OUTPUT`], but 50 tabs of 100 characters of four bytes
/// each, twice (title and address), can pass it: such an answer is no answer, and the read is
/// refused.
const MAX_TABS: usize = 50;
/// The most characters of the title and of the address of one tab that are asked for.
const MAX_TAB_CHARS: usize = 100;
/// What ends each tab in the list of the tabs of a window: character id 30.
const TAB: char = '\u{1e}';
/// What ends the list of tabs that is not whole: more tabs than [`MAX_TABS`], or one that gave no
/// title or address. A list that is not whole cannot say which titles to keep out of a read, so the
/// window is not read: character id 28.
const INCOMPLETE: char = '\u{1c}';
/// What parts the title of a tab from its address: character id 29.
const TAB_FIELD: char = '\u{1d}';
/// What the script answers when the browser is not running.
const NOT_RUNNING: &str = "not-running";
/// What the script answers when the browser has no window.
const NO_WINDOW: &str = "no-window";
/// What the script answers for a window that was read.
const WINDOW: &str = "window";
/// What opens the answer of [`Browser::names_script`].
const WINDOWS: &str = "windows";
/// The system's error number for "not allowed to send Apple events".
const NOT_ALLOWED_CODE: &str = "-1743";
/// The numbers of the errors that say a window or a tab is not there ("can't get", "invalid
/// index"), for the script.
const CANT_GET: i32 = -1728;
const INVALID_INDEX: i32 = -1719;

/// A browser whose tab can be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Safari,
}

impl Browser {
    pub const ALL: [Browser; 2] = [Browser::Chrome, Browser::Safari];

    /// The browser whose bundle id this is.
    #[must_use]
    pub fn from_bundle_id(bundle_id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|b| b.bundle_id().eq_ignore_ascii_case(bundle_id))
    }

    /// The browser an application name belongs to, case ignored: the names the screen samples
    /// carry when there is no bundle id.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|b| b.names().iter().any(|n| n.eq_ignore_ascii_case(name)))
    }

    fn names(self) -> &'static [&'static str] {
        match self {
            Browser::Chrome => &["Google Chrome", "Chrome"],
            Browser::Safari => &["Safari"],
        }
    }

    #[must_use]
    pub fn bundle_id(self) -> &'static str {
        match self {
            Browser::Chrome => "com.google.Chrome",
            Browser::Safari => "com.apple.Safari",
        }
    }

    /// The name the person knows it by.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Browser::Chrome => "Chrome",
            Browser::Safari => "Safari",
        }
    }

    /// The script that reads the open tab of the front window, and the title and the address of
    /// each of its tabs.
    fn tab_script(self) -> String {
        self.tab_script_of("front window")
    }

    /// The script that lists the name of each window, front first: the name is the title of its
    /// open tab, most of the time (a page may count unread messages in the two apart).
    fn names_script(self) -> String {
        let id = self.bundle_id();
        format!(
            r#"if application id "{id}" is not running then return "{NOT_RUNNING}"
tell application id "{id}"
    set out to ""
    repeat with w in windows
        try
            set out to out & (name of w) & (character id 30)
        on error
            set out to out & (character id 30)
        end try
    end repeat
    return "{WINDOWS}" & (character id 31) & (count of windows) & (character id 31) & out
end tell"#
        )
    }

    /// [`Self::tab_script`] for the window `window` names: `front window`, or `window <n>`.
    fn tab_script_of(self, window: &str) -> String {
        let id = self.bundle_id();
        // Chrome says the mode of a window ("normal" or "incognito"); Safari has no such property.
        let (mode, title, url, tab_title) = match self {
            Browser::Chrome => (
                "mode of w",
                "title of active tab of w",
                "URL of active tab of w",
                "title of t",
            ),
            Browser::Safari => (
                "\"normal\"",
                "name of current tab of w",
                "URL of current tab of w",
                "name of t",
            ),
        };
        format!(
            r#"if application id "{id}" is not running then return "{NOT_RUNNING}"
tell application id "{id}"
    try
        if (count of windows) is 0 then return "{NO_WINDOW}"
        set w to {window}
        set sep to (character id 31)
        -- Up to {MAX_TABS} tabs, each title and address cut to {MAX_TAB_CHARS} characters: the
        -- start of a title still finds it in the text, and the start of an address names its site.
        set others to ""
        set n to 0
        repeat with t in tabs of w
            set n to n + 1
            if n > {MAX_TABS} then
                set others to others & (character id 28)
                exit repeat
            end if
            -- A tab that gives no title or no address (one still loading) makes the list not whole.
            try
                set tt to ({tab_title}) as text
                set tu to (URL of t) as text
                if (length of tt) > {MAX_TAB_CHARS} then set tt to text 1 thru {MAX_TAB_CHARS} of tt
                if (length of tu) > {MAX_TAB_CHARS} then set tu to text 1 thru {MAX_TAB_CHARS} of tu
                set others to others & tt & (character id 29) & tu & (character id 30)
            on error
                set others to others & (character id 28)
            end try
        end repeat
        return "{WINDOW}" & sep & ({mode}) & sep & ({title}) & sep & ({url}) & sep & others
    on error errText number errCode
        -- A window with no tab to read (only a settings window open) is no tab: the browser
        -- says it cannot get the window or the tab. Any other failure (a refusal, a browser that
        -- quit in the middle) goes on to the caller as it is.
        if errCode is {CANT_GET} or errCode is {INVALID_INDEX} then return "{NO_WINDOW}"
        error errText number errCode
    end try
end tell"#
        )
    }

    /// The script that only touches the browser, to learn whether it may be asked.
    fn probe_script(self) -> String {
        let id = self.bundle_id();
        format!(
            r#"if application id "{id}" is not running then return "{NOT_RUNNING}"
tell application id "{id}" to return count of windows"#
        )
    }
}

/// What a call to `osascript` gave.
#[derive(PartialEq, Eq)]
pub enum Answer {
    /// What the script printed, without the closing line break.
    Text(String),
    /// The person has not allowed the agent to control the browser.
    NotAllowed,
    /// No answer in time, a failure to run, or any other error.
    Unavailable,
}

// The text is a title and an address: it is never printed, so a failed assertion cannot leak one.
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Answer::Text(_) => "Text",
            Answer::NotAllowed => "NotAllowed",
            Answer::Unavailable => "Unavailable",
        })
    }
}

/// Runs a script, giving it up after `limit`. The system's program is [`Osascript`]; the tests give
/// their own.
pub trait ScriptRunner: Send + Sync {
    fn run(&self, script: &str, limit: Duration) -> Answer;
}

/// Runs scripts with `osascript`, killing a call that takes longer than its limit.
///
/// The call is made here and not with the chat tool's runner because that one is asynchronous and
/// meant for the model's commands; the signals are read on a thread of their own and need a plain
/// blocking call.
pub struct Osascript;

impl ScriptRunner for Osascript {
    fn run(&self, script: &str, limit: Duration) -> Answer {
        run_osascript(script, limit)
    }
}

/// The time one call may have: [`CALL_LIMIT`], or what is left before `deadline` when that is
/// less. `None` when too little is left to ask.
fn budget(deadline: Instant) -> Option<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    (left >= MIN_CALL).then(|| left.min(CALL_LIMIT))
}

fn run_osascript(script: &str, limit: Duration) -> Answer {
    run_limited("osascript", &["-e", script], limit)
}

/// What a finished call left: its exit status and what it wrote to each pipe.
pub(crate) struct Ran {
    pub status: std::process::ExitStatus,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

/// Runs `command` (its pipes are set here) and gives up on it, killing it, after `limit`. `None`
/// when it cannot start, outlives the limit, or writes more than [`MAX_OUTPUT`] to stdout.
///
/// The answer is what the program wrote by the time it ended, not what comes before the pipes
/// close: a pipe closes only when every process that holds its write end has ended, and a process
/// started by another thread at the same moment may hold it (the pipe is made close-on-exec in a
/// second step, which is not atomic everywhere), as may a child the program leaves running. So the
/// pipes are read without blocking, and once the program has ended and nothing more is to be read
/// they are let go, closed or not.
pub(crate) fn run_command(mut command: Command, limit: Duration) -> Option<Ran> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let deadline = Instant::now() + limit;
    let mut child = spawn(&mut command, deadline)?;
    let (Some(mut out), Some(mut err)) = (
        Pipe::new(child.stdout.take(), MAX_OUTPUT + 1),
        Pipe::new(child.stderr.take(), MAX_OUTPUT + 1),
    ) else {
        // Pipes that cannot be read without blocking would hold up the call past its limit.
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    loop {
        // Whether it has ended is asked before the pipes are read, so what it wrote before it
        // ended is all in them when the answer is that it has.
        let Ok(status) = child.try_wait() else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        let more = out.read() | err.read();
        if out.bytes.len() as u64 > MAX_OUTPUT {
            // The program may still be writing into a pipe nobody reads.
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        if let Some(status) = status {
            if !more {
                return Some(Ran {
                    status,
                    out: out.bytes,
                    err: err.bytes,
                });
            }
        } else if Instant::now() >= deadline {
            // A hung program: the call is given up, and the program with it.
            let _ = child.kill();
            let _ = child.wait();
            return None;
        } else if !more {
            thread::sleep(PIPE_POLL);
        }
    }
}

/// Starts `command`. A program that another thread has open for writing at that moment (a script
/// just written, or an update being installed) is "text file busy" on Linux until that thread
/// starts its own program or closes it, which is a moment; it is asked again until `deadline`.
fn spawn(command: &mut Command, deadline: Instant) -> Option<std::process::Child> {
    loop {
        match command.spawn() {
            Ok(child) => return Some(child),
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && Instant::now() < deadline => {
                thread::sleep(SPAWN_RETRY);
            }
            Err(_) => return None,
        }
    }
}

/// A pipe read without blocking, up to a most of bytes.
pub(crate) struct Pipe {
    open: Option<Box<dyn Read + Send>>,
    /// What has been read.
    pub(crate) bytes: Vec<u8>,
    most: u64,
}

impl Pipe {
    /// `pipe` (none: an empty one) read for at most `most` bytes. `None` when it cannot be made
    /// non-blocking: a read of it would hold up the caller.
    pub(crate) fn new<P: Read + Send + std::os::fd::AsFd + 'static>(
        pipe: Option<P>,
        most: u64,
    ) -> Option<Self> {
        let pipe = match pipe {
            Some(pipe) => {
                let flags = rustix::fs::fcntl_getfl(&pipe).ok()?;
                rustix::fs::fcntl_setfl(&pipe, flags | rustix::fs::OFlags::NONBLOCK).ok()?;
                Some(Box::new(pipe) as Box<dyn Read + Send>)
            }
            None => None,
        };
        Some(Self {
            open: pipe,
            bytes: Vec::new(),
            most,
        })
    }

    /// Takes what is there to be read. Whether it took anything; a pipe at its end, or one that
    /// has given the most, is let go.
    pub(crate) fn read(&mut self) -> bool {
        let mut took = false;
        while let Some(pipe) = self.open.as_mut() {
            let room = self.most.saturating_sub(self.bytes.len() as u64);
            if room == 0 {
                self.open = None;
                break;
            }
            let mut chunk = [0u8; 4096];
            let want = chunk.len().min(usize::try_from(room).unwrap_or(usize::MAX));
            match pipe.read(&mut chunk[..want]) {
                Ok(0) => self.open = None,
                Ok(n) => {
                    self.bytes.extend_from_slice(&chunk[..n]);
                    took = true;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                // Nothing now (`WouldBlock`), or the pipe is broken.
                Err(e) => {
                    if e.kind() != std::io::ErrorKind::WouldBlock {
                        self.open = None;
                    }
                    break;
                }
            }
        }
        took
    }
}

/// Runs `program` and gives up on it, killing it, after `limit`.
fn run_limited(program: &str, args: &[&str], limit: Duration) -> Answer {
    let mut command = Command::new(program);
    command.args(args);
    let Some(ran) = run_command(command, limit) else {
        return Answer::Unavailable;
    };
    let err = String::from_utf8_lossy(&ran.err);
    if ran.status.success() {
        Answer::Text(trim_line_break(&String::from_utf8_lossy(&ran.out)).to_owned())
    } else if err.contains(NOT_ALLOWED_CODE) {
        Answer::NotAllowed
    } else {
        Answer::Unavailable
    }
}

fn trim_line_break(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
}

/// What asking a browser for its open tab gave.
#[derive(PartialEq, Eq)]
pub enum TabRead {
    Tab(Tab),
    /// The browser runs and answered, with no window or no readable tab.
    NoTab,
    NotRunning,
    NotAllowed,
    Unavailable,
}

// Never prints a title or an address, so a failed assertion cannot leak one either.
impl std::fmt::Debug for TabRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TabRead::Tab(_) => "Tab",
            TabRead::NoTab => "NoTab",
            TabRead::NotRunning => "NotRunning",
            TabRead::NotAllowed => "NotAllowed",
            TabRead::Unavailable => "Unavailable",
        })
    }
}

/// The open tab of the front window of `browser`, asked before `deadline`. An empty answer is
/// asked once more, when there is time left.
#[must_use]
pub fn read_tab(runner: &dyn ScriptRunner, browser: Browser, deadline: Instant) -> TabRead {
    read_script(runner, &browser.tab_script(), deadline)
}

/// Whether the window that Accessibility titles `title` is the browser's window named `name`:
/// Chrome puts its own name after the page's, and a private window of Safari its mode.
#[must_use]
pub fn names_window(browser: Browser, title: &str, name: &str) -> bool {
    match browser {
        Browser::Chrome => title == name || chrome_page_titles(title).contains(&name),
        Browser::Safari => {
            title == name
                || title
                    .strip_prefix(name)
                    .and_then(|rest| rest.strip_prefix(", "))
                    .is_some_and(|mode| !mode.is_empty())
        }
    }
}

/// What Chrome adds after a page's title in the title of its window, besides its name: a note of
/// what the page is doing.
const CHROME_NOTES: [&str; 6] = [
    "Audio playing",
    "Audio muted",
    "Camera recording",
    "Microphone recording",
    "Recording",
    "Sharing your screen",
];

/// The page's title in the Accessibility title of a Chrome window, as it may be read: what comes
/// before ` - Google Chrome` (the last one in the title), which a profile may follow
/// (` - Person 1`); and that with a note of what the page does (` - Audio playing`) taken off its
/// end too. A page may end its own title like a note, so both readings are names a window may
/// have: two windows that one title names are not told apart, and neither is read. Nothing else is
/// taken off, so a title that holds more than that names no window. Empty when the title does not
/// end like a Chrome window's.
fn chrome_page_titles(title: &str) -> Vec<&str> {
    const CHROME: &str = " - Google Chrome";
    let Some(at) = title.rfind(CHROME) else {
        return Vec::new();
    };
    let after = &title[at + CHROME.len()..];
    if !after.is_empty() && !after.starts_with(" - ") {
        return Vec::new();
    }
    let page = &title[..at];
    let mut titles = vec![page];
    for note in CHROME_NOTES {
        if let Some(rest) = page
            .strip_suffix(note)
            .and_then(|rest| rest.strip_suffix(" - "))
        {
            titles.push(rest);
            break;
        }
    }
    titles
}

/// The open tab of the window of `browser` that Accessibility titles `window`, or of its front
/// window with no title; each call to the browser gets `limit`. A window that is not in front is
/// found among the browser's windows by its name and then asked by its number, so no title ever
/// goes into a script, and its name is asked again after the tab. One that no window names, or
/// that two name, or that moved meanwhile, is not known: `Unavailable`.
#[must_use]
pub fn read_tab_of(
    runner: &dyn ScriptRunner,
    browser: Browser,
    window: Option<&str>,
    limit: Duration,
) -> TabRead {
    let Some(title) = window else {
        return read_tab(runner, browser, Instant::now() + limit);
    };
    // The windows are always listed and the one named must be exactly one: the front window is
    // not taken for the one asked for because the two share a title.
    let (at, name) = match window_named(runner, browser, title, limit) {
        Ok(found) => found,
        Err(read) => return read,
    };
    let read = if at == 0 {
        read_tab(runner, browser, Instant::now() + limit)
    } else {
        let script = browser.tab_script_of(&format!("window {}", at + 1));
        read_script(runner, &script, Instant::now() + limit)
    };
    // The windows may have moved between the calls: the window of that number must still be the
    // one named. A window's name is not always its open tab's title (a page that counts unread
    // messages in both may count them apart), so it is the name that is asked again.
    match (read, window_named(runner, browser, title, limit)) {
        (TabRead::Tab(mut tab), Ok((again, _))) if again == at => {
            // A window of Safari whose title is its name and a mode is a private one, whatever its
            // open tab's title is: the title of the tab is not always the name of the window.
            if browser == Browser::Safari && title != name {
                tab.private = true;
            }
            TabRead::Tab(tab)
        }
        (TabRead::Tab(_), _) => TabRead::Unavailable,
        (other, _) => other,
    }
}

/// The number, from 0 for the front, of the one window of `browser` that Accessibility titles
/// `title`; the answer to give when there is not exactly one.
fn window_named(
    runner: &dyn ScriptRunner,
    browser: Browser,
    title: &str,
    limit: Duration,
) -> Result<(usize, String), TabRead> {
    let names = match runner.run(&browser.names_script(), limit) {
        Answer::Text(text) => {
            let fields: Vec<&str> = text.split(FIELD).collect();
            let [WINDOWS, count, names] = fields[..] else {
                return Err(TabRead::Unavailable);
            };
            let mut names: Vec<String> = names.split(TAB).map(str::to_owned).collect();
            // Each name ends with the separator: what follows the last is nothing. A name that
            // held the separator would shift every number after it, so the entries must be as
            // many as the browser says it has windows.
            if names.pop().is_none_or(|rest| !rest.is_empty())
                || count.parse::<usize>().ok() != Some(names.len())
            {
                return Err(TabRead::Unavailable);
            }
            names
        }
        Answer::NotAllowed => return Err(TabRead::NotAllowed),
        Answer::Unavailable => return Err(TabRead::Unavailable),
    };
    let found: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty() && names_window(browser, title, name))
        .map(|(at, _)| at)
        .collect();
    match found[..] {
        [at] => Ok((at, names[at].clone())),
        _ => Err(TabRead::Unavailable),
    }
}

/// What `script` answers of a tab, asked before `deadline`. An empty answer is asked once more,
/// when there is time left.
fn read_script(runner: &dyn ScriptRunner, script: &str, deadline: Instant) -> TabRead {
    for _ in 0..2 {
        let Some(limit) = budget(deadline) else {
            return TabRead::Unavailable;
        };
        match runner.run(script, limit) {
            Answer::Text(text) if text.is_empty() => {}
            Answer::Text(text) => return parse_tab(&text),
            Answer::NotAllowed => return TabRead::NotAllowed,
            Answer::Unavailable => return TabRead::Unavailable,
        }
    }
    TabRead::Unavailable
}

/// What the browser's grant is, learned by touching it. The very first touch is what makes the
/// system ask the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    Allowed,
    NotAllowed,
    /// Not running, or not installed: there is nothing to ask.
    NotRunning,
    #[default]
    Unknown,
}

/// Touches `browser` to learn its grant, before `deadline`.
#[must_use]
pub fn probe(runner: &dyn ScriptRunner, browser: Browser, deadline: Instant) -> Reach {
    let Some(limit) = budget(deadline) else {
        return Reach::Unknown;
    };
    match runner.run(&browser.probe_script(), limit) {
        Answer::Text(text) if text == NOT_RUNNING => Reach::NotRunning,
        Answer::Text(text) if !text.is_empty() => Reach::Allowed,
        Answer::NotAllowed => Reach::NotAllowed,
        Answer::Text(_) | Answer::Unavailable => Reach::Unknown,
    }
}

/// Whether the window of `tab` is a private one. Chrome says so itself. Safari does not: its
/// private window is titled `<title of the tab>, <name of the mode>` in Accessibility, so a
/// window title that is the tab's title and a non-empty tail after `", "` is private. Only the
/// tab asked for is known, and a title that does not match (a page title cut differently, a tab
/// switched between the two reads) is not private here: for a window behind, `read_tab_of` marks
/// a Safari window private by its name and mode.
#[must_use]
pub fn in_private_window(browser: Browser, window_title: &str, tab: &Tab) -> bool {
    tab.private
        || (browser == Browser::Safari
            && window_title
                .strip_prefix(tab.title.as_str())
                .and_then(|rest| rest.strip_prefix(", "))
                .is_some_and(|mode| !mode.is_empty()))
}

/// The tab in an answer of [`Browser::tab_script`].
#[must_use]
pub fn parse_tab(text: &str) -> TabRead {
    match text {
        NOT_RUNNING => return TabRead::NotRunning,
        NO_WINDOW => return TabRead::NoTab,
        _ => {}
    }
    let fields: Vec<&str> = text.split(FIELD).collect();
    let (kind, mode, title, url, others) = match fields.as_slice() {
        [kind, mode, title, url] => (kind, mode, title, url, ""),
        [kind, mode, title, url, others] => (kind, mode, title, url, *others),
        _ => return TabRead::NoTab,
    };
    // A tab with no address (a new tab page that has none yet) has nothing to count. A list of tabs
    // that is not whole is no answer: the titles to keep out of the read are not all known.
    if *kind != WINDOW || url.is_empty() || others.contains(INCOMPLETE) {
        return TabRead::NoTab;
    }
    TabRead::Tab(Tab {
        title: (*title).to_owned(),
        url: (*url).to_owned(),
        private: *mode == "incognito",
        others: others
            .split(TAB)
            .filter_map(|tab| tab.split_once(TAB_FIELD))
            .map(|(title, url)| (title.to_owned(), url.to_owned()))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn a_program_is_answered_when_it_ends_though_another_holds_its_pipes() {
        // `sleep` inherits the pipes and outlives `sh`, as a process started at the same moment by
        // another thread may when the pipes are not yet close-on-exec: the pipes do not close
        // until it ends, which is long after the answer.
        let started = Instant::now();
        let ran = run_command(
            sh("sleep 3 & echo $!; echo no >&2"),
            Duration::from_secs(10),
        )
        .expect("the program ended with its answer");
        // The `sleep` is stopped here, not left to hold pipes of tests that run after.
        let pid = String::from_utf8(ran.out.clone()).unwrap();
        let _ = Command::new("kill").arg(pid.trim()).status();
        assert!(ran.status.success());
        assert!(pid.trim().parse::<u32>().is_ok(), "{pid:?}");
        assert_eq!(ran.err.as_slice(), b"no\n");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn what_a_program_wrote_before_it_ended_is_all_of_its_answer() {
        let ran = run_command(
            sh("i=0; while [ $i -lt 2000 ]; do echo line-$i; i=$((i+1)); done"),
            Duration::from_secs(10),
        )
        .unwrap();
        let text = String::from_utf8(ran.out).unwrap();
        assert_eq!(text.lines().count(), 2000);
        assert!(text.ends_with("line-1999\n"));
    }

    #[test]
    fn a_hung_program_is_killed_at_the_limit_and_a_flood_is_no_answer() {
        let started = Instant::now();
        assert!(run_command(sh("exec sleep 30"), Duration::from_millis(200)).is_none());
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(run_command(sh("yes"), Duration::from_secs(10)).is_none());
    }

    /// Answers one after another, and counts the calls and keeps the limits they were given.
    struct Fake(Mutex<Vec<Answer>>, Mutex<Vec<Duration>>, Mutex<Vec<String>>);

    impl Fake {
        fn new(mut answers: Vec<Answer>) -> Self {
            answers.reverse();
            Fake(
                Mutex::new(answers),
                Mutex::new(Vec::new()),
                Mutex::new(Vec::new()),
            )
        }
        /// The scripts that were run, in order.
        fn scripts(&self) -> Vec<String> {
            self.2.lock().unwrap().clone()
        }
        fn calls(&self) -> usize {
            self.1.lock().unwrap().len()
        }
    }

    impl ScriptRunner for Fake {
        fn run(&self, script: &str, limit: Duration) -> Answer {
            self.1.lock().unwrap().push(limit);
            self.2.lock().unwrap().push(script.to_owned());
            self.0.lock().unwrap().pop().unwrap_or(Answer::Unavailable)
        }
    }

    /// A time far enough off that no budget is short.
    fn later() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    fn window(mode: &str, title: &str, url: &str) -> String {
        format!("window\u{1f}{mode}\u{1f}{title}\u{1f}{url}")
    }

    #[test]
    fn a_window_is_known_by_its_name_as_each_browser_titles_it() {
        assert!(names_window(Browser::Safari, "Docs", "Docs"));
        assert!(names_window(
            Browser::Safari,
            "Docs, Private Browsing",
            "Docs"
        ));
        assert!(!names_window(Browser::Safari, "Docs, ", "Docs"));
        assert!(names_window(
            Browser::Chrome,
            "Docs - Google Chrome",
            "Docs"
        ));
        assert!(names_window(Browser::Chrome, "Docs", "Docs"));
        assert!(!names_window(
            Browser::Chrome,
            "Plans - Google Chrome",
            "Docs"
        ));
    }

    /// The answer of the names script for `list`: the count, then each name ended by the separator.
    fn names(list: &[&str]) -> Answer {
        let out: String = list.iter().flat_map(|name| [name, "\u{1e}"]).collect();
        Answer::Text(format!("windows\u{1f}{}\u{1f}{out}", list.len()))
    }

    fn tab_answer(title: &str, url: &str) -> Answer {
        Answer::Text(window("normal", title, url))
    }

    #[test]
    fn a_window_is_asked_by_its_number_and_must_still_be_that_window() {
        let limit = Duration::from_secs(5);
        // The front window is named: the names, its tab, the names again, the front script.
        let front = Fake::new(vec![
            names(&["Docs"]),
            tab_answer("Docs", "https://on.example/"),
            names(&["Docs"]),
        ]);
        let TabRead::Tab(tab) =
            read_tab_of(&front, Browser::Chrome, Some("Docs - Google Chrome"), limit)
        else {
            panic!("no tab");
        };
        assert_eq!(
            (tab.url.as_str(), front.calls()),
            ("https://on.example/", 3)
        );
        assert!(front.scripts()[1].contains("front window"));
        // A window behind: the names, that window by its number (the third), the names again. Its
        // name need not be its tab's title.
        let behind = Fake::new(vec![
            names(&["Docs", "Mail", "(3) Plans"]),
            tab_answer("(5) Plans", "https://off.example/"),
            names(&["Docs", "Mail", "(3) Plans"]),
        ]);
        let TabRead::Tab(tab) = read_tab_of(
            &behind,
            Browser::Chrome,
            Some("(3) Plans - Google Chrome"),
            limit,
        ) else {
            panic!("no tab");
        };
        assert_eq!(
            (tab.url.as_str(), behind.calls()),
            ("https://off.example/", 3)
        );
        assert!(
            behind.scripts()[1].contains("window 3"),
            "{}",
            behind.scripts()[1]
        );
    }

    #[test]
    fn a_window_that_shares_its_title_with_the_front_one_is_not_judged_by_the_front_tab() {
        // Two windows are named "Inbox": the front one on an allowed site, the one behind on a
        // switched-off site. The answer that would succeed is there, and is not taken.
        let limit = Duration::from_secs(5);
        let runner = Fake::new(vec![
            names(&["Inbox", "Inbox"]),
            tab_answer("Inbox", "https://on.example/"),
            names(&["Inbox", "Inbox"]),
        ]);
        assert_eq!(
            read_tab_of(
                &runner,
                Browser::Chrome,
                Some("Inbox - Google Chrome"),
                limit
            ),
            TabRead::Unavailable
        );
        // With one of them named differently the one behind is its own: asked by its number.
        let runner = Fake::new(vec![
            names(&["Inbox", "Inbox (2)"]),
            tab_answer("Inbox (2)", "https://off.example/"),
            names(&["Inbox", "Inbox (2)"]),
        ]);
        let TabRead::Tab(tab) = read_tab_of(
            &runner,
            Browser::Chrome,
            Some("Inbox (2) - Google Chrome"),
            limit,
        ) else {
            panic!("no tab");
        };
        assert_eq!(tab.url, "https://off.example/");
    }

    #[test]
    fn a_private_window_of_safari_behind_is_private_whatever_its_tab_is_titled() {
        let limit = Duration::from_secs(5);
        let runner = Fake::new(vec![
            names(&["Docs", "(3) Plans"]),
            tab_answer("(5) Plans", "https://on.example/"),
            names(&["Docs", "(3) Plans"]),
        ]);
        let TabRead::Tab(tab) = read_tab_of(
            &runner,
            Browser::Safari,
            Some("(3) Plans, Private Browsing"),
            limit,
        ) else {
            panic!("no tab");
        };
        assert!(tab.private);
        let runner = Fake::new(vec![
            names(&["Docs", "(3) Plans"]),
            tab_answer("(5) Plans", "https://on.example/"),
            names(&["Docs", "(3) Plans"]),
        ]);
        let TabRead::Tab(tab) = read_tab_of(&runner, Browser::Safari, Some("(3) Plans"), limit)
        else {
            panic!("no tab");
        };
        assert!(!tab.private);
    }

    #[test]
    fn a_chrome_window_with_a_profile_or_audio_playing_is_still_known_by_its_name() {
        let limit = Duration::from_secs(5);
        for title in [
            "Docs - Google Chrome - Person 1",
            "Docs - Audio playing - Google Chrome",
        ] {
            let runner = Fake::new(vec![
                names(&["Docs", "Mail"]),
                tab_answer("Docs", "https://on.example/"),
                names(&["Docs", "Mail"]),
            ]);
            assert!(
                matches!(
                    read_tab_of(&runner, Browser::Chrome, Some(title), limit),
                    TabRead::Tab(_)
                ),
                "{title}"
            );
        }
        // The window is named by the page's title in full: "Docs" is not taken for it, though the
        // longer title starts with it.
        let runner = Fake::new(vec![
            names(&["Docs", "Docs - Plans"]),
            tab_answer("Docs - Plans", "https://off.example/"),
            names(&["Docs", "Docs - Plans"]),
        ]);
        let TabRead::Tab(tab) = read_tab_of(
            &runner,
            Browser::Chrome,
            Some("Docs - Plans - Google Chrome"),
            limit,
        ) else {
            panic!("no tab");
        };
        assert_eq!(tab.url, "https://off.example/");
        assert!(runner.scripts()[1].contains("window 2"));
    }

    #[test]
    fn a_page_that_ends_its_title_like_a_note_does_not_hide_another_window() {
        let limit = Duration::from_secs(5);
        // "Docs - Audio playing" (a page) and "Docs" (playing audio) have the same window title,
        // so each name matches it, and neither window is read, whichever order they are in.
        for (list, title) in [
            (
                &["Docs - Audio playing", "Docs"],
                "Docs - Audio playing - Google Chrome",
            ),
            (
                &["Docs", "Docs - Audio playing"],
                "Docs - Audio playing - Google Chrome",
            ),
            (
                &["Docs - Recording", "Docs"],
                "Docs - Recording - Google Chrome - Person 1",
            ),
        ] {
            let runner = Fake::new(vec![
                names(list),
                tab_answer("Docs", "https://on.example/"),
                names(list),
            ]);
            assert_eq!(
                read_tab_of(&runner, Browser::Chrome, Some(title), limit),
                TabRead::Unavailable,
                "{title}"
            );
        }
        // With no window by the other name, the one that is there is read.
        let runner = Fake::new(vec![
            names(&["Docs - Audio playing", "Mail"]),
            tab_answer("Docs - Audio playing", "https://on.example/"),
            names(&["Docs - Audio playing", "Mail"]),
        ]);
        assert!(matches!(
            read_tab_of(
                &runner,
                Browser::Chrome,
                Some("Docs - Audio playing - Google Chrome"),
                limit
            ),
            TabRead::Tab(_)
        ));
    }

    #[test]
    fn a_chrome_title_that_holds_more_than_a_known_decoration_is_not_a_window_name() {
        let limit = Duration::from_secs(5);
        // A name that drifted from the title ("(3)" against "(5)"), a title that no window is
        // named, a title with no Chrome in it and an unknown note: the answers that would be read
        // follow, and are not taken.
        for (list, title) in [
            (
                &["Docs", "Docs - Plans (3)"],
                "Docs - Plans (5) - Google Chrome",
            ),
            (
                &["Docs", "Docs - Secret"],
                "Docs - Plans - Audio playing - Google Chrome",
            ),
            (&["Docs", "Mail"], "Docs - Plans - Google Chrome"),
            (&["Docs", "Mail"], "Docs - Person 1"),
            (&["Docs", "Mail"], "Docs - Google Chrome and more"),
        ] {
            let runner = Fake::new(vec![
                names(list),
                tab_answer("Docs", "https://on.example/"),
                names(list),
            ]);
            assert_eq!(
                read_tab_of(&runner, Browser::Chrome, Some(title), limit),
                TabRead::Unavailable,
                "{title}"
            );
        }
        assert_eq!(chrome_page_titles("Docs - Google Chrome"), ["Docs"]);
        assert_eq!(
            chrome_page_titles("Docs - Google Chrome - Person 1"),
            ["Docs"]
        );
        assert_eq!(
            chrome_page_titles("Docs - Audio playing - Google Chrome"),
            ["Docs - Audio playing", "Docs"]
        );
        // One note only, the last Chrome, and the note as a whole word after " - ".
        assert_eq!(
            chrome_page_titles("X - Audio playing - Audio muted - Google Chrome"),
            ["X - Audio playing - Audio muted", "X - Audio playing"]
        );
        assert_eq!(
            chrome_page_titles("A - Google Chrome - Google Chrome"),
            ["A - Google Chrome"]
        );
        assert_eq!(
            chrome_page_titles("DocsAudio playing - Google Chrome"),
            ["DocsAudio playing"]
        );
        assert!(chrome_page_titles("Docs - Google Chromium").is_empty());
        assert!(chrome_page_titles("Docs - Google Chrome and more").is_empty());
    }

    #[test]
    fn a_window_that_no_window_names_or_that_moved_is_not_known() {
        let limit = Duration::from_secs(5);
        for answers in [
            vec![names(&["Plans", "Plans"])],
            vec![names(&["Docs"])],
            vec![
                names(&["Docs", "Plans"]),
                tab_answer("Plans", "https://off.example/"),
                names(&["Plans", "Docs"]),
            ],
            // A name that held the separator shifts the numbers: the count does not match. The
            // answers that would otherwise be read follow, and are not taken.
            vec![
                Answer::Text("windows\u{1f}2\u{1f}a\u{1e}b\u{1e}Plans\u{1e}".to_owned()),
                tab_answer("Plans", "https://on.example/"),
                Answer::Text("windows\u{1f}2\u{1f}a\u{1e}b\u{1e}Plans\u{1e}".to_owned()),
            ],
        ] {
            let runner = Fake::new(answers);
            assert_eq!(
                read_tab_of(
                    &runner,
                    Browser::Chrome,
                    Some("Plans - Google Chrome"),
                    limit
                ),
                TabRead::Unavailable
            );
        }
    }

    #[test]
    fn a_chrome_answer_is_a_tab() {
        let text = window("normal", "Pull requests", "https://example.org/pulls");
        assert_eq!(
            parse_tab(&text),
            TabRead::Tab(Tab {
                title: "Pull requests".into(),
                url: "https://example.org/pulls".into(),
                private: false,
                others: Vec::new(),
            })
        );
    }

    #[test]
    fn a_list_of_tabs_that_is_not_whole_is_no_tab() {
        let text = format!(
            "{}{FIELD}Mail{TAB_FIELD}https://mail.example/inbox{TAB}{INCOMPLETE}",
            window("normal", "Pull requests", "https://example.org/pulls")
        );
        assert_eq!(parse_tab(&text), TabRead::NoTab);
    }

    #[test]
    fn the_tabs_of_the_window_come_with_the_open_one() {
        let text = format!(
            "{}{FIELD}Mail{TAB_FIELD}https://mail.example/inbox{TAB}Pull requests{TAB_FIELD}https://example.org/pulls{TAB}",
            window("normal", "Pull requests", "https://example.org/pulls")
        );
        let TabRead::Tab(tab) = parse_tab(&text) else {
            panic!("no tab");
        };
        assert_eq!(
            tab.others,
            vec![
                ("Mail".to_owned(), "https://mail.example/inbox".to_owned()),
                (
                    "Pull requests".to_owned(),
                    "https://example.org/pulls".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_safari_window_is_private_when_its_title_names_a_mode_after_the_tab() {
        for (browser, window_title, tab_title, private) in [
            (
                Browser::Safari,
                "Example Domain, Private Browsing",
                "Example Domain",
                true,
            ),
            (
                Browser::Safari,
                "Example Domain, Частный доступ",
                "Example Domain",
                true,
            ),
            (
                Browser::Safari,
                "Start Page, Private Browsing",
                "Start Page",
                true,
            ),
            (Browser::Safari, "Example Domain", "Example Domain", false),
            (Browser::Safari, "Paris, France", "Paris, France", false),
            (Browser::Safari, "Example Domain, ", "Example Domain", false),
            (
                Browser::Safari,
                "Another page, Private Browsing",
                "Example Domain",
                false,
            ),
            (
                Browser::Chrome,
                "Example Domain, Private Browsing",
                "Example Domain",
                false,
            ),
        ] {
            let tab = Tab {
                title: tab_title.to_owned(),
                url: "https://example.org/".to_owned(),
                private: false,
                others: Vec::new(),
            };
            assert_eq!(
                in_private_window(browser, window_title, &tab),
                private,
                "{window_title:?} over {tab_title:?}"
            );
        }
    }

    #[test]
    fn a_chrome_incognito_window_is_private() {
        let text = window("incognito", "Secret", "https://example.org/s");
        let TabRead::Tab(tab) = parse_tab(&text) else {
            panic!("a tab");
        };
        assert!(tab.private);
    }

    #[test]
    fn a_safari_answer_is_a_tab_that_is_not_private() {
        let text = window("normal", "Docs", "https://example.org/docs");
        let TabRead::Tab(tab) = parse_tab(&text) else {
            panic!("a tab");
        };
        assert_eq!((tab.title.as_str(), tab.private), ("Docs", false));
    }

    #[test]
    fn a_title_with_commas_quotes_and_line_breaks_is_kept_whole() {
        let text = window("normal", "a, \"b\"\nc", "https://example.org/?q=1&r=2");
        let TabRead::Tab(tab) = parse_tab(&text) else {
            panic!("a tab");
        };
        assert_eq!(tab.title, "a, \"b\"\nc");
        assert_eq!(tab.url, "https://example.org/?q=1&r=2");
    }

    #[test]
    fn the_fixed_answers_and_odd_ones_are_read_as_what_they_say() {
        assert_eq!(parse_tab("not-running"), TabRead::NotRunning);
        assert_eq!(parse_tab("no-window"), TabRead::NoTab);
        // A tab with no address, a short answer and a stranger's text are no tab.
        assert_eq!(parse_tab(&window("normal", "New Tab", "")), TabRead::NoTab);
        assert_eq!(parse_tab("window\u{1f}normal"), TabRead::NoTab);
        assert_eq!(parse_tab("something else"), TabRead::NoTab);
        assert_eq!(
            parse_tab(&format!("{}\u{1f}x\u{1f}y", window("a", "b", "c"))),
            TabRead::NoTab
        );
    }

    #[test]
    fn a_browser_is_found_by_its_bundle_id() {
        assert_eq!(
            Browser::from_bundle_id("com.google.Chrome"),
            Some(Browser::Chrome)
        );
        assert_eq!(
            Browser::from_bundle_id("com.apple.safari"),
            Some(Browser::Safari)
        );
        assert_eq!(Browser::from_bundle_id("org.mozilla.firefox"), None);
        assert_eq!(Browser::from_bundle_id("com.google.Chrome.canary"), None);
    }

    #[test]
    fn every_script_opens_with_the_running_check_so_no_browser_is_started() {
        for browser in Browser::ALL {
            let guard = format!(
                "if application id \"{}\" is not running then return \"not-running\"\n",
                browser.bundle_id()
            );
            for script in [browser.tab_script(), browser.probe_script()] {
                assert!(script.starts_with(&guard), "{script}");
                // The one `tell` comes after it, so nothing talks to the browser before.
                assert_eq!(script.matches("tell application").count(), 1);
            }
        }
    }

    #[test]
    fn each_browser_asks_for_its_own_properties() {
        let chrome = Browser::Chrome.tab_script();
        assert!(chrome.contains("(mode of w)"));
        assert!(chrome.contains("title of active tab of w"));
        let safari = Browser::Safari.tab_script();
        assert!(safari.contains("(\"normal\")"));
        assert!(safari.contains("name of current tab of w"));
        assert!(!safari.contains("mode of"));
    }

    #[test]
    fn an_empty_answer_is_asked_once_more() {
        let good = window("normal", "T", "https://example.org/");
        let runner = Fake::new(vec![Answer::Text(String::new()), Answer::Text(good)]);
        assert!(matches!(
            read_tab(&runner, Browser::Chrome, later()),
            TabRead::Tab(_)
        ));
        assert_eq!(runner.calls(), 2);

        let runner = Fake::new(vec![
            Answer::Text(String::new()),
            Answer::Text(String::new()),
        ]);
        assert_eq!(
            read_tab(&runner, Browser::Chrome, later()),
            TabRead::Unavailable
        );
        assert_eq!(runner.calls(), 2);
    }

    #[test]
    fn a_missing_grant_or_no_answer_is_not_asked_again() {
        let runner = Fake::new(vec![Answer::NotAllowed]);
        assert_eq!(
            read_tab(&runner, Browser::Safari, later()),
            TabRead::NotAllowed
        );
        assert_eq!(runner.calls(), 1);
        let runner = Fake::new(vec![Answer::Unavailable]);
        assert_eq!(
            read_tab(&runner, Browser::Safari, later()),
            TabRead::Unavailable
        );
        assert_eq!(runner.calls(), 1);
    }

    #[test]
    fn a_probe_tells_the_grant_apart() {
        let probe_of = |answer| probe(&Fake::new(vec![answer]), Browser::Chrome, later());
        assert_eq!(probe_of(Answer::Text("2".into())), Reach::Allowed);
        assert_eq!(
            probe_of(Answer::Text("not-running".into())),
            Reach::NotRunning
        );
        assert_eq!(probe_of(Answer::NotAllowed), Reach::NotAllowed);
        assert_eq!(probe_of(Answer::Unavailable), Reach::Unknown);
        assert_eq!(probe_of(Answer::Text(String::new())), Reach::Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_call_is_given_up_at_the_limit() {
        // `osascript` is not here (or not a Mac), so any program stands in: the limit is the
        // runner's own, applied to a program that does not end.
        let started = Instant::now();
        let answer = run_limited("sleep", &["30"], Duration::from_millis(150));
        assert_eq!(answer, Answer::Unavailable);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_answers_gives_its_text_and_a_refusal_its_code() {
        let ok = run_limited("sh", &["-c", "printf 'hello\\n'"], Duration::from_secs(5));
        assert_eq!(ok, Answer::Text("hello".into()));
        let refused = run_limited(
            "sh",
            &["-c", "echo 'not allowed (-1743)' >&2; exit 1"],
            Duration::from_secs(5),
        );
        assert_eq!(refused, Answer::NotAllowed);
        let failed = run_limited(
            "sh",
            &["-c", "echo boom >&2; exit 1"],
            Duration::from_secs(5),
        );
        assert_eq!(failed, Answer::Unavailable);
    }

    #[test]
    fn no_call_is_made_without_time_and_a_call_gets_no_more_than_is_left() {
        let runner = Fake::new(vec![Answer::Text("not-running".into())]);
        let over = Instant::now();
        assert_eq!(
            read_tab(&runner, Browser::Chrome, over),
            TabRead::Unavailable
        );
        assert_eq!(probe(&runner, Browser::Chrome, over), Reach::Unknown);
        assert_eq!(runner.calls(), 0);

        // With plenty of time a call has the usual limit; with less left, what is left.
        let _ = read_tab(&runner, Browser::Chrome, later());
        let short = Instant::now() + Duration::from_millis(200);
        let _ = probe(&runner, Browser::Chrome, short);
        let limits = runner.1.lock().unwrap().clone();
        assert_eq!(limits[0], CALL_LIMIT);
        assert!(limits[1] <= Duration::from_millis(200) && limits[1] >= MIN_CALL);
    }

    #[test]
    fn the_debug_of_an_answer_shows_no_text() {
        let answer = Answer::Text("https://example.org/secret".into());
        assert_eq!(format!("{answer:?}"), "Text");
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_program_is_killed_and_not_left_running() {
        let dir = std::env::temp_dir().join(format!("browser-tabs-pid-{}", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        let script = format!("echo $$ > {}; exec sleep 30", dir.display());
        let answer = run_limited("sh", &["-c", &script], Duration::from_millis(300));
        assert_eq!(answer, Answer::Unavailable);
        let pid = std::fs::read_to_string(&dir).unwrap();
        let _ = std::fs::remove_file(&dir);
        let alive = std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "the program was killed");
    }

    #[cfg(unix)]
    #[test]
    fn an_answer_longer_than_the_most_is_no_answer() {
        let long = format!("head -c {} /dev/zero | tr '\\0' a", MAX_OUTPUT + 10);
        let answer = run_limited("sh", &["-c", &long], Duration::from_secs(5));
        assert_eq!(answer, Answer::Unavailable);
        let exact = format!("head -c {MAX_OUTPUT} /dev/zero | tr '\\0' a");
        let Answer::Text(text) = run_limited("sh", &["-c", &exact], Duration::from_secs(5)) else {
            panic!("an answer at the most is kept");
        };
        assert_eq!(text.len() as u64, MAX_OUTPUT);
    }

    #[test]
    fn the_tab_script_gives_no_tab_for_a_missing_window_and_passes_every_other_failure_on() {
        for browser in Browser::ALL {
            let script = browser.tab_script();
            assert!(script.contains("on error errText number errCode"));
            assert!(
                script
                    .contains("if errCode is -1728 or errCode is -1719 then return \"no-window\"")
            );
            assert!(script.contains("error errText number errCode"));
        }
    }

    /// Compiles each script with the system's own compiler (nothing is run, so no browser is
    /// asked and nothing is started): a name that clashes with a word of a browser's scripting
    /// dictionary, or a property the browser does not have, fails here.
    #[cfg(target_os = "macos")]
    #[test]
    fn every_script_compiles_on_a_mac() {
        let dir = std::env::temp_dir().join(format!("browser-tabs-compile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut compiled = 0;
        for (browser, app) in [
            (Browser::Chrome, "/Applications/Google Chrome.app"),
            (Browser::Safari, "/Applications/Safari.app"),
        ] {
            // A browser that is not here has no dictionary to compile against.
            if !std::path::Path::new(app).exists() {
                continue;
            }
            for (name, script) in [
                ("tab", browser.tab_script()),
                ("probe", browser.probe_script()),
                ("names", browser.names_script()),
                ("tab of window 2", browser.tab_script_of("window 2")),
            ] {
                let out = Command::new("osacompile")
                    .arg("-o")
                    .arg(dir.join("out.scpt"))
                    .args(["-e", &script])
                    .output()
                    .unwrap();
                assert!(
                    out.status.success(),
                    "the {name} script of {}",
                    browser.label()
                );
                compiled += 1;
            }
        }
        eprintln!("compiled {compiled} scripts");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
