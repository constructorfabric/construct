//! The walk over the elements of a window: which strings it keeps, in which order, and where it
//! stops.
//!
//! The tree of a window is walked depth first, in the order the window shows its elements: an
//! element's own strings, then everything under its first child, then everything under its second,
//! and so on. A message of a chat, a comment of an issue, a sentence with a piece of code or a link
//! in the middle of it, are one run of lines in the text, next to each other and in reading order.
//!
//! The tree holds more than the person sees: the rows of a chat or a feed that are scrolled out of
//! view are in it too, and so is anything outside the frame of the window. Only what is on the
//! screen is read. The visible area of an element is the frame of the window cut by the frame of
//! every clipping element above it (a scroll area, the page of a web view); an element that lies
//! wholly outside that area is left out with everything under it, and so is one that shares no
//! more than a strip one point thick with it: Chrome reports an element out of view as such a
//! strip on an edge of the page, and on a Retina display the strip on the bottom or the right edge
//! has no thickness at all. An element that does not say where it is, and a window that does not
//! say where anything is, are read as before: the walk never gives an empty text for a tree that
//! reports no frames. An element that is partly in view is kept, and what is under it is judged
//! element by element.
//!
//! What an element shows can lie outside its own frame. The body of the page of Zulip is as high as
//! the view and the messages overflow it, so in a chat scrolled to its newest message the body is
//! out of view and all that the person sees is under it. So when none of the elements under one is
//! in view, the walk looks under them, level by level, until something is in view. The strings of
//! the elements out of view stay out. One element in view is enough to leave the others out with
//! everything under them: the rows of a long chat that are scrolled away are never looked into.
//!
//! The walk is bounded three ways: by the elements it visits, by the characters it keeps and by a
//! deadline. Each bound is checked between elements, before the next one is visited, so a window
//! that is bigger than the bounds is cut at its end, which is the bottom of the window: in a chat,
//! its newest message. The messages before the one the cut falls in are whole; that one ends with
//! the last element visited, so it can be partial. An element is never cut inside: what it holds
//! is kept whole, so the walk can hold more characters than the bound by the strings of one
//! element (the text area of an editor, say). The elements left out as off screen are not visited,
//! so they cost none of the bounds. [`Walk::stop`] says which bound ended the walk. What the walk
//! holds is the text of the window, so it is handed to the caller and kept nowhere here.
//!
//! This module knows nothing of the system: [`Node`] is what the platform's reader implements.

use std::fmt;
use std::time::Instant;

/// The most elements of a window that are visited: a bound on a tree that has no end. A topic of
/// 71 long chat messages is 9,404 elements.
pub const MAX_ELEMENTS: usize = 20_000;

/// Where an element is on the screen: a rectangle in points. Its width, its height or both can be
/// zero: such a frame has no area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Frame {
    /// The frame of the rectangle with its top left corner at `x`, `y`. An element that reports no
    /// number, an infinite one or a side below zero says nothing of where it is, so there is no
    /// frame then.
    #[must_use]
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Option<Self> {
        let finite = [x, y, width, height].iter().all(|n| n.is_finite());
        (finite && width >= 0.0 && height >= 0.0).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }

    /// Whether both sides are above zero.
    #[must_use]
    pub fn has_area(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// The area both frames hold, or `None` when they share none: frames that only touch along an
    /// edge are apart.
    #[must_use]
    pub fn cut(self, other: Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        Self::new(left, top, right - left, bottom - top).filter(Self::has_area)
    }

    /// Whether the person sees any of the element at `self` in `area`: what the two frames share
    /// is more than [`EDGE_STRIP`] thick. Chrome does not say where an element out of view is: it
    /// puts it on the nearest edge of the page or of the element that scrolls it, as a strip that
    /// thick, which holds nothing a person can read.
    #[must_use]
    pub fn seen_in(self, area: Self) -> bool {
        area.cut(self)
            .is_some_and(|shared| shared.width > EDGE_STRIP && shared.height > EDGE_STRIP)
    }

    /// Whether the element at `self`, which has no area, is one that Chrome puts on the bottom or
    /// the right edge of `area` because it is out of view past that edge: on a Retina display the
    /// strip it makes of such an element has no thickness (see [`Self::seen_in`]).
    fn flat_on_far_edge_of(self, area: Self) -> bool {
        let on = |at: f64, edge: f64| (at - edge).abs() <= EDGE_STRIP;
        let on_bottom = self.height <= 0.0 && on(self.y, area.y + area.height);
        let on_right = self.width <= 0.0 && on(self.x, area.x + area.width);
        // One that is flat both ways says where it is only when it is on both edges.
        (on_bottom || self.height > 0.0) && (on_right || self.width > 0.0)
    }
}

/// How thick, in points, Chrome makes an element out of view.
const EDGE_STRIP: f64 = 1.0;

/// One element of the tree of a window.
pub trait Node: Sized {
    /// The strings the element holds itself (its value, its title and its description), in the
    /// order they are to be read.
    fn lines(&self) -> Vec<String>;

    /// The elements under this one, in the order the window shows them.
    fn below(&self) -> Vec<Self>;

    /// Where the element is on the screen, when it says; a frame with no area says so only on an
    /// edge of what clips the element. The default is an element that does not say.
    fn frame(&self) -> Option<Frame> {
        None
    }

    /// Whether what is under the element shows only inside its frame: a scroll area, the page of a
    /// web view. It is asked of an element that has elements under it. The default is one that
    /// does not clip.
    fn clips(&self) -> bool {
        false
    }
}

/// The bounds of one walk.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// The most elements that are visited.
    pub elements: usize,
    /// The walk stops before the next element once it holds this many characters. The element it
    /// is in is kept whole, so the text can be longer by the strings of that one element.
    pub chars: usize,
    /// The walk stops at this moment.
    pub deadline: Instant,
}

/// Why a walk ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Every element was visited.
    Done,
    /// The bound on elements was reached.
    Elements,
    /// The bound on characters was reached.
    Chars,
    /// The deadline came.
    Time,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Done => "done",
            Self::Elements => "the bound on elements",
            Self::Chars => "the bound on characters",
            Self::Time => "the deadline",
        })
    }
}

/// Which of a series of walks is worth a line in the log. A walk that was cut is told when the
/// walk before it was whole or was cut for another reason, so a window that stays too big for the
/// bounds is told once while it stays, as the other failures of the reads are. It follows the run
/// of the walks, not the window: it knows the reason a walk stopped and nothing of which window it
/// walked, so a second window cut for the same reason right after the first, with no whole walk
/// between, is not told again.
#[derive(Debug, Default)]
pub struct CutNotice {
    told: Option<Stop>,
}

impl CutNotice {
    /// Whether a walk that ended with `stop` is to be told now.
    pub fn should_tell(&mut self, stop: Stop) -> bool {
        let cut = (stop != Stop::Done).then_some(stop);
        let new = cut.is_some() && cut != self.told;
        self.told = cut;
        new
    }
}

/// What a walk found.
#[derive(Debug)]
pub struct Walk {
    /// The strings of the elements, each on a line of its own.
    pub text: String,
    /// How many elements were visited.
    pub visited: usize,
    /// How many elements were left out because the person sees none of them (see
    /// [`Frame::seen_in`]). What is under such an element is not counted when it is left out with
    /// it; when the walk looked under the element, each one there is counted by itself.
    pub skipped: usize,
    /// Why the walk ended.
    pub stop: Stop,
}

/// The lines kept so far.
struct Lines {
    text: String,
    chars: usize,
    /// Where the last line starts in `text`.
    last_start: usize,
}

impl Lines {
    /// The last line kept, without its end of line.
    fn last(&self) -> &str {
        self.text[self.last_start..]
            .strip_suffix('\n')
            .unwrap_or_default()
    }

    /// Keeps `line`, unless it is empty or the same as the line before: an element that holds a
    /// string as its value and as its description, or whose first child holds what it is titled,
    /// shows it once.
    fn push(&mut self, line: &str) {
        if line.is_empty() || line == self.last() {
            return;
        }
        self.last_start = self.text.len();
        self.text.push_str(line);
        self.text.push('\n');
        self.chars += line.chars().count() + 1;
    }
}

/// The area the elements under an element are seen in: what the element is seen in, cut by its own
/// frame when it clips them. `None` is no limit: nothing above has said where it is.
fn visible_under(area: Option<Frame>, frame: Option<Frame>) -> Option<Frame> {
    match (area, frame) {
        (Some(area), Some(frame)) => area.cut(frame).or(Some(area)),
        (area, None) => area,
        (None, frame) => frame,
    }
}

/// Elements that wait to be walked as one group: those under one element, or, when none of a group
/// is in view, those under all of its elements.
struct Group<N> {
    /// The area the elements are seen in.
    area: Option<Frame>,
    /// Whether the elements above are out of view, so one that does not say where it is counts as
    /// out of view too.
    under_unseen: bool,
    /// Whether one of the elements was in view.
    seen: bool,
    /// The elements out of view, while none was in view.
    unseen: Vec<N>,
}

/// What the walk does next.
enum Step<N> {
    /// Looks at an element of the last group.
    Element(N),
    /// Every element of the last group was looked at, and all that is under them.
    GroupEnd,
}

/// The groups the walk is in, from the root to the one it looks at, and the steps ahead of it.
struct Ahead<N> {
    groups: Vec<Group<N>>,
    steps: Vec<Step<N>>,
}

impl<N: Node> Ahead<N> {
    /// Puts the group of `elements` before everything else that is ahead.
    fn push(&mut self, elements: Vec<N>, area: Option<Frame>, under_unseen: bool) {
        if elements.is_empty() {
            return;
        }
        self.groups.push(Group {
            area,
            under_unseen,
            seen: false,
            unseen: Vec::new(),
        });
        self.steps.push(Step::GroupEnd);
        // The last step pushed is the next one: the elements go on from the last to the first.
        self.steps
            .extend(elements.into_iter().rev().map(Step::Element));
    }

    /// Ends the last group. When none of its elements was in view, what is under them is next:
    /// the content of an element can lie outside its frame. An element that clips shows nothing
    /// there. Gives whether `deadline` was kept.
    fn end_group(&mut self, deadline: Instant) -> bool {
        let Some(group) = self.groups.pop() else {
            return true;
        };
        if group.seen {
            return true;
        }
        let mut below = Vec::new();
        for element in group.unseen {
            if Instant::now() >= deadline {
                return false;
            }
            if !element.clips() {
                below.extend(element.below());
            }
        }
        self.push(below, group.area, true);
        true
    }
}

/// The strings of the tree under `root` and `root` itself, one per line, in reading order, until
/// the tree is done or a bound says stop. The frame of `root`, the window, is the area it is
/// seen in.
pub fn walk<N: Node>(root: N, bounds: Bounds) -> Walk {
    let mut lines = Lines {
        text: String::new(),
        chars: 0,
        last_start: 0,
    };
    let mut visited = 0;
    let mut skipped = 0;
    let mut stop = Stop::Done;
    let mut ahead = Ahead {
        groups: Vec::new(),
        steps: Vec::new(),
    };
    ahead.push(vec![root], None, false);
    while let Some(step) = ahead.steps.pop() {
        let Step::Element(node) = step else {
            if ahead.end_group(bounds.deadline) {
                continue;
            }
            stop = Stop::Time;
            break;
        };
        // The time is checked before the frame is read: a frame is a call to the program of the
        // window, and a long row of elements that are all outside must not hold the walk up.
        if Instant::now() >= bounds.deadline {
            stop = Stop::Time;
            break;
        }
        // An element always has its group: the group ends after the last of its elements.
        let Some(group) = ahead.groups.last_mut() else {
            break;
        };
        let area = group.area;
        let reported = node.frame();
        let frame = reported.filter(Frame::has_area);
        let in_view = match (area, reported) {
            (Some(area), Some(reported)) if reported.has_area() => reported.seen_in(area),
            (Some(area), Some(reported)) if reported.flat_on_far_edge_of(area) => false,
            _ => frame.is_some() || !group.under_unseen,
        };
        if !in_view {
            skipped += 1;
            if !group.seen {
                group.unseen.push(node);
            }
            continue;
        }
        group.seen = true;
        group.unseen.clear();
        if visited >= bounds.elements {
            stop = Stop::Elements;
            break;
        }
        if lines.chars >= bounds.chars {
            stop = Stop::Chars;
            break;
        }
        let is_window = visited == 0;
        visited += 1;
        for line in node.lines() {
            lines.push(&line);
        }
        let below = node.below();
        let under = if is_window || (!below.is_empty() && node.clips()) {
            visible_under(area, frame)
        } else {
            area
        };
        ahead.push(below, under, false);
    }
    Walk {
        text: lines.text,
        visited,
        skipped,
        stop,
    }
}

/// The applications that name the open chat only in the header of the window, never in its title:
/// the Telegram of the Mac App Store titles every window "Telegram".
const TITLED_BY_HEADER: [&str; 1] = ["ru.keepcoder.Telegram"];

/// How tall, in points, the band at the top of a window is that holds the header of a chat: the
/// header of Telegram 13.5 ends 84 points below the top of its window.
pub const HEADER_BAND: f64 = 100.0;

/// The most elements of a window that are visited for its header.
const HEADER_ELEMENTS: usize = 2_000;

/// How tall, as a share of the window, the pane of the open chat is at least.
const PANE_HEIGHT: f64 = 0.6;

/// How wide, as a share of the window, the pane of the open chat is at least: wider than the list
/// of chats and than the panel of a profile.
const PANE_WIDTH: f64 = 0.4;

/// Whether the application `bundle_id` names the open chat only in the header of its window.
#[must_use]
pub fn titled_by_header(bundle_id: &str) -> bool {
    TITLED_BY_HEADER
        .iter()
        .any(|id| id.eq_ignore_ascii_case(bundle_id))
}

/// The title of a window with the strings of its header in front of it: `Ann — Telegram`. With no
/// header, the title alone.
#[must_use]
pub fn with_header(title: &str, header: &str) -> String {
    if header.is_empty() {
        title.to_owned()
    } else {
        format!("{header} \u{2014} {title}")
    }
}

/// The strings of the header of `window`, joined by spaces, in the order the window shows them:
/// those of the elements that lie wholly in the band [`HEADER_BAND`] points tall at its top, over
/// the pane of the open chat. That pane is the rightmost element that is at least
/// [`PANE_HEIGHT`] of the window tall and [`PANE_WIDTH`] of it wide, so the list of chats on its
/// left is left out. The header is empty, so no chat of the window can be found, whenever it
/// cannot be told from the list: the window does not say where it is, no such pane is in it, or
/// the walk stopped before it was whole. The walk goes only into elements that reach into the band,
/// and stops after [`HEADER_ELEMENTS`] elements or at `deadline`.
pub fn header_text<N: Node>(window: &N, deadline: Instant) -> String {
    let Some(area) = window.frame().filter(Frame::has_area) else {
        return String::new();
    };
    let Some(band) = Frame::new(area.x, area.y, area.width, HEADER_BAND.min(area.height)) else {
        return String::new();
    };
    let mut pane = area.x;
    let mut pane_found = false;
    let mut found: Vec<(Frame, Vec<String>)> = Vec::new();
    let mut stack = window.below();
    stack.reverse();
    let mut visited = 0;
    while let Some(node) = stack.pop() {
        visited += 1;
        if visited > HEADER_ELEMENTS || Instant::now() >= deadline {
            // Cut short: the pane may be among what was not reached, and then the list of chats
            // would pass for the header.
            return String::new();
        }
        if let Some(frame) = node.frame().filter(Frame::has_area) {
            if frame.cut(band).is_none() {
                continue;
            }
            if frame.height >= area.height * PANE_HEIGHT && frame.width >= area.width * PANE_WIDTH {
                pane = pane.max(frame.x);
                pane_found = true;
            }
            if frame.y >= band.y && frame.y + frame.height <= band.y + band.height {
                found.push((frame, node.lines()));
            }
        }
        let mut below = node.below();
        below.reverse();
        stack.extend(below);
    }
    if !pane_found {
        return String::new();
    }
    let mut strings: Vec<String> = Vec::new();
    for (frame, lines) in found {
        if frame.x + EDGE_STRIP < pane {
            continue;
        }
        for line in lines {
            if !line.is_empty() && !strings.contains(&line) {
                strings.push(line);
            }
        }
    }
    strings.join(" ")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A window made of plain data.
    #[derive(Clone)]
    struct Fake {
        lines: Vec<String>,
        below: Vec<Fake>,
        frame: Option<Frame>,
        clips: bool,
    }

    impl Node for Fake {
        fn lines(&self) -> Vec<String> {
            self.lines.clone()
        }

        fn below(&self) -> Vec<Self> {
            self.below.clone()
        }

        fn frame(&self) -> Option<Frame> {
            self.frame
        }

        fn clips(&self) -> bool {
            self.clips
        }
    }

    impl Fake {
        /// The element at `x`, `y` with the size `width` by `height`.
        fn at(mut self, x: f64, y: f64, width: f64, height: f64) -> Self {
            self.frame = Frame::new(x, y, width, height);
            self
        }

        /// The element is a scroll area: it shows what is under it only inside its frame.
        fn clipping(mut self) -> Self {
            self.clips = true;
            self
        }
    }

    fn leaf(line: &str) -> Fake {
        Fake {
            lines: vec![line.to_owned()],
            below: Vec::new(),
            frame: None,
            clips: false,
        }
    }

    fn group(lines: &[&str], below: Vec<Fake>) -> Fake {
        Fake {
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
            below,
            frame: None,
            clips: false,
        }
    }

    /// A topic of `messages` messages. Each is a sender, a sentence of `parts` pieces and a time:
    /// `parts + 4` elements, and every line is different.
    fn topic(messages: usize, parts: usize) -> Fake {
        let message = |n: usize| {
            let pieces = (0..parts).map(|p| leaf(&format!("m{n} p{p}"))).collect();
            group(
                &[],
                vec![
                    leaf(&format!("sender {n}")),
                    group(&[], pieces),
                    leaf(&format!("time {n}")),
                ],
            )
        };
        group(&["Topic"], (0..messages).map(message).collect())
    }

    /// A window that is one chain of `last` levels, made as it is walked: no tree to build or drop.
    struct Chain {
        depth: usize,
        last: usize,
    }

    impl Node for Chain {
        fn lines(&self) -> Vec<String> {
            vec![self.depth.to_string()]
        }

        fn below(&self) -> Vec<Self> {
            if self.depth < self.last {
                vec![Self {
                    depth: self.depth + 1,
                    last: self.last,
                }]
            } else {
                Vec::new()
            }
        }
    }

    fn roomy() -> Bounds {
        Bounds {
            elements: 1_000,
            chars: 100_000,
            deadline: Instant::now() + Duration::from_secs(60),
        }
    }

    /// Two messages, each a sender, a sentence with a piece of code in the middle of it, and a time.
    fn chat() -> Fake {
        let message = |sender, before, code, after, time| {
            group(
                &[],
                vec![
                    leaf(sender),
                    group(&[], vec![leaf(before), leaf(code), leaf(after)]),
                    leaf(time),
                ],
            )
        };
        group(
            &["Topic"],
            vec![
                message("Ann", "Call", "walk()", "before the read", "10:01"),
                message("Bob", "Then check", "limit", "in the status", "10:02"),
            ],
        )
    }

    #[test]
    fn a_message_is_one_run_of_lines_in_reading_order() {
        let walk = walk(chat(), roomy());
        assert_eq!(
            walk.text,
            "Topic\nAnn\nCall\nwalk()\nbefore the read\n10:01\n\
             Bob\nThen check\nlimit\nin the status\n10:02\n"
        );
        assert_eq!(walk.stop, Stop::Done);
        assert_eq!(walk.visited, 15);
    }

    #[test]
    fn what_is_under_an_element_is_read_before_the_next_element() {
        // Level by level, "bar" would come before "row".
        let tree = group(
            &["window"],
            vec![
                group(&["list", "a list"], vec![leaf("row")]),
                group(&["bar"], vec![leaf("button")]),
            ],
        );
        assert_eq!(
            walk(tree, roomy()).text,
            "window\nlist\na list\nrow\nbar\nbutton\n"
        );
    }

    #[test]
    fn a_string_shown_twice_in_a_row_is_kept_once() {
        // The value is the description; the title of the list is the first row's value.
        let tree = group(
            &["same", "same"],
            vec![group(&["Rows"], vec![leaf("Rows"), leaf("ok")]), leaf("ok")],
        );
        assert_eq!(walk(tree, roomy()).text, "same\nRows\nok\n");
    }

    #[test]
    fn a_string_that_comes_again_later_is_kept_again() {
        let tree = group(&[], vec![leaf("ok"), leaf("Reply"), leaf("ok")]);
        assert_eq!(walk(tree, roomy()).text, "ok\nReply\nok\n");
    }

    #[test]
    fn a_string_with_line_breaks_is_compared_whole() {
        // "b" is the end of the string before it, not the same string; the second "a\nb" is.
        let tree = group(
            &[],
            vec![leaf("a\nb"), leaf("b"), leaf("a\nb"), leaf("a\nb")],
        );
        assert_eq!(walk(tree, roomy()).text, "a\nb\nb\na\nb\n");
    }

    #[test]
    fn empty_strings_are_not_kept() {
        let tree = group(&["", "x", ""], vec![leaf(""), leaf("y")]);
        assert_eq!(walk(tree, roomy()).text, "x\ny\n");
    }

    #[test]
    fn the_bound_on_elements_cuts_the_end_of_the_window() {
        let tree = group(&["0"], vec![leaf("1"), leaf("2"), leaf("3"), leaf("4")]);
        let bounds = Bounds {
            elements: 3,
            ..roomy()
        };
        let walk = walk(tree, bounds);
        assert_eq!(walk.text, "0\n1\n2\n");
        assert_eq!(walk.visited, 3);
        assert_eq!(walk.stop, Stop::Elements);
    }

    #[test]
    fn a_tree_of_just_the_bound_is_done() {
        let tree = group(&["0"], vec![leaf("1"), leaf("2")]);
        let bounds = Bounds {
            elements: 3,
            ..roomy()
        };
        let walk = walk(tree, bounds);
        assert_eq!(walk.text, "0\n1\n2\n");
        assert_eq!(walk.stop, Stop::Done);
    }

    #[test]
    fn the_bound_on_characters_stops_before_the_next_element() {
        // Each line is ten characters and its end of line: 11. After two the walk holds 22 (under
        // 25), the third takes it to 33, and the fourth is not visited.
        let tree = group(
            &[],
            vec![
                leaf("aaaaaaaaaa"),
                leaf("bbbbbbbbbb"),
                leaf("cccccccccc"),
                leaf("dddddddddd"),
            ],
        );
        let bounds = Bounds {
            chars: 25,
            ..roomy()
        };
        let walk = walk(tree, bounds);
        assert_eq!(walk.text, "aaaaaaaaaa\nbbbbbbbbbb\ncccccccccc\n");
        assert_eq!(walk.stop, Stop::Chars);
    }

    #[test]
    fn the_bound_on_characters_cuts_the_message_it_falls_in_and_keeps_those_before_it_whole() {
        // A message is 33 characters with its ends of line. The bound of 50 is passed by the
        // second line of the second message.
        let message = |n: u32| {
            group(
                &[],
                vec![
                    leaf(&format!("sender {n}")),
                    leaf(&format!("first {n}")),
                    leaf(&format!("second {n}")),
                    leaf(&format!("time {n}")),
                ],
            )
        };
        let tree = group(&[], vec![message(1), message(2), message(3)]);
        let bounds = Bounds {
            chars: 50,
            ..roomy()
        };
        let walk = walk(tree, bounds);
        assert_eq!(
            walk.text,
            "sender 1\nfirst 1\nsecond 1\ntime 1\nsender 2\nfirst 2\n"
        );
        assert_eq!(walk.stop, Stop::Chars);
    }

    #[test]
    fn a_topic_of_the_size_that_was_measured_is_read_whole() {
        // 71 messages of 132 elements, and the topic's own element: 9,373.
        let bounds = Bounds {
            elements: MAX_ELEMENTS,
            ..roomy()
        };
        let walk = walk(topic(71, 128), bounds);
        assert_eq!(walk.visited, 9_373);
        assert_eq!(walk.stop, Stop::Done);
        assert!(walk.text.ends_with("m70 p127\ntime 70\n"));
    }

    #[test]
    fn a_topic_over_the_bound_on_elements_is_cut_at_its_end() {
        // 160 messages of 132 elements are 21,121.
        let bounds = Bounds {
            elements: MAX_ELEMENTS,
            chars: usize::MAX,
            ..roomy()
        };
        let walk = walk(topic(160, 128), bounds);
        assert_eq!(walk.visited, MAX_ELEMENTS);
        assert_eq!(walk.stop, Stop::Elements);
        assert!(walk.text.starts_with("Topic\nsender 0\nm0 p0\n"));
        assert!(walk.text.contains("sender 151\n"));
        assert!(!walk.text.contains("time 159\n"));
    }

    #[test]
    fn characters_are_counted_not_bytes() {
        let tree = group(&[], vec![leaf("ёёёёё"), leaf("яяяяя"), leaf("юююю")]);
        let bounds = Bounds {
            chars: 12,
            ..roomy()
        };
        // 6 + 6 = 12 characters after two elements, though 22 bytes.
        let walk = walk(tree, bounds);
        assert_eq!(walk.text, "ёёёёё\nяяяяя\n");
        assert_eq!(walk.stop, Stop::Chars);
    }

    #[test]
    fn a_deadline_that_has_come_stops_the_walk() {
        let bounds = Bounds {
            deadline: Instant::now(),
            ..roomy()
        };
        let walk = walk(chat(), bounds);
        assert_eq!(walk.text, "");
        assert_eq!(walk.visited, 0);
        assert_eq!(walk.stop, Stop::Time);
    }

    #[test]
    fn a_window_with_nothing_in_it_gives_an_empty_text() {
        let walk = walk(group(&[], Vec::new()), roomy());
        assert_eq!(walk.text, "");
        assert_eq!(walk.visited, 1);
        assert_eq!(walk.stop, Stop::Done);
    }

    #[test]
    fn a_window_fifty_thousand_levels_deep_is_walked_without_recursion() {
        // A walk that calls itself once per level overflows the 2 MiB stack of a test thread at
        // some thousands of levels.
        let bounds = Bounds {
            elements: 100_000,
            chars: usize::MAX,
            ..roomy()
        };
        let walk = walk(
            Chain {
                depth: 0,
                last: 50_000,
            },
            bounds,
        );
        assert_eq!(walk.visited, 50_001);
        assert_eq!(walk.stop, Stop::Done);
        assert!(walk.text.ends_with("50000\n"));
    }

    #[test]
    fn an_element_that_holds_more_than_the_bound_is_kept_whole() {
        // The bound is checked between elements: the first element is visited, and holds 40
        // characters with its end of line against a bound of 10, so the walk stops before the
        // second.
        let tree = group(&[], vec![leaf(&"a".repeat(39)), leaf("never visited")]);
        let bounds = Bounds {
            chars: 10,
            ..roomy()
        };
        let walk = walk(tree, bounds);
        assert_eq!(walk.text, format!("{}\n", "a".repeat(39)));
        assert_eq!(walk.stop, Stop::Chars);
    }

    #[test]
    fn a_cut_that_stays_is_told_once_and_again_after_a_whole_walk_or_another_cut() {
        let mut notice = CutNotice::default();
        assert!(!notice.should_tell(Stop::Done));
        assert!(notice.should_tell(Stop::Chars));
        assert!(!notice.should_tell(Stop::Chars));
        assert!(!notice.should_tell(Stop::Chars));
        // Another reason is another thing to tell.
        assert!(notice.should_tell(Stop::Elements));
        assert!(!notice.should_tell(Stop::Elements));
        // A whole walk ends the stay: the next cut is told again.
        assert!(!notice.should_tell(Stop::Done));
        assert!(notice.should_tell(Stop::Elements));
    }

    /// A chat window of 1000 by 800 points: a title bar down to y = 100, then a scroll area down to
    /// y = 700 that holds `messages` messages of 100 points, the first at `top`, so a message
    /// shows in the area when its `top + 100 * n` is from 100 to 600. Each is a sender and a text.
    fn scrolled_chat(messages: u32, top: f64) -> Fake {
        let message = |n: u32| {
            let y = top + 100.0 * f64::from(n);
            group(
                &[],
                vec![
                    leaf(&format!("sender {n}")).at(0.0, y, 1000.0, 20.0),
                    leaf(&format!("text {n}")).at(0.0, y + 20.0, 1000.0, 80.0),
                ],
            )
            .at(0.0, y, 1000.0, 100.0)
        };
        let area = group(&["Messages"], (0..messages).map(message).collect())
            .at(0.0, 100.0, 1000.0, 600.0)
            .clipping();
        group(
            &["Window"],
            vec![leaf("Title").at(0.0, 0.0, 1000.0, 100.0), area],
        )
        .at(0.0, 0.0, 1000.0, 800.0)
    }

    /// The text of the messages `first` to `last` of a [`scrolled_chat`], with the window's own
    /// strings before them.
    fn shown(first: u32, last: u32) -> String {
        let rows: String = (first..=last)
            .flat_map(|n| [format!("sender {n}\n"), format!("text {n}\n")])
            .collect();
        format!("Window\nTitle\nMessages\n{rows}")
    }

    #[test]
    fn rows_scrolled_out_of_the_area_are_not_in_the_text() {
        // Messages 0 to 2 are above the window, 3 is in the title bar's band (inside the window,
        // outside the area), 10 starts where the area ends and 11 is below the window.
        let walk = walk(scrolled_chat(12, -300.0), roomy());
        assert_eq!(walk.text, shown(4, 9));
        assert_eq!(walk.stop, Stop::Done);
        assert_eq!(walk.skipped, 6);
        // The window, the title and the area, and six messages of three elements.
        assert_eq!(walk.visited, 3 + 6 * 3);
    }

    #[test]
    fn the_same_page_scrolled_to_the_top_and_to_the_bottom_gives_different_texts() {
        let at_the_top = walk(scrolled_chat(12, 100.0), roomy());
        let at_the_bottom = walk(scrolled_chat(12, 100.0 - 600.0), roomy());
        assert_eq!(at_the_top.text, shown(0, 5));
        assert_eq!(at_the_bottom.text, shown(6, 11));
        assert_ne!(at_the_top.text, at_the_bottom.text);
    }

    #[test]
    fn a_page_over_the_bounds_keeps_what_is_on_screen_at_its_end() {
        // 200 messages are 600 elements, and 40 are allowed, with 200 characters. The last six are
        // in view. Read in full, the walk would stop in the first dozen messages and hold none.
        let bounds = Bounds {
            elements: 40,
            chars: 200,
            ..roomy()
        };
        let walk = walk(scrolled_chat(200, 100.0 - 100.0 * 194.0), bounds);
        assert_eq!(walk.text, shown(194, 199));
        assert_eq!(walk.stop, Stop::Done);
        assert_eq!(walk.skipped, 194);
    }

    #[test]
    fn an_element_outside_the_window_is_left_out_with_everything_under_it() {
        let tree = group(
            &["Window"],
            vec![
                leaf("in").at(10.0, 10.0, 50.0, 20.0),
                group(&["panel"], vec![leaf("under it, with no frame of its own")])
                    .at(500.0, 0.0, 100.0, 100.0),
                leaf("after").at(10.0, 40.0, 50.0, 20.0),
            ],
        )
        .at(0.0, 0.0, 200.0, 200.0);
        let walk = walk(tree, roomy());
        assert_eq!(walk.text, "Window\nin\nafter\n");
        assert_eq!(walk.visited, 3);
        assert_eq!(walk.skipped, 1);
    }

    #[test]
    fn a_row_partly_in_view_is_kept_and_what_is_under_it_is_judged_one_by_one() {
        let row = group(
            &["row"],
            vec![
                leaf("above").at(0.0, 50.0, 1000.0, 20.0),
                leaf("below the edge").at(0.0, 100.0, 1000.0, 50.0),
            ],
        )
        .at(0.0, 50.0, 1000.0, 100.0);
        let area = group(&["Messages"], vec![row])
            .at(0.0, 100.0, 1000.0, 600.0)
            .clipping();
        let tree = group(&["Window"], vec![area]).at(0.0, 0.0, 1000.0, 800.0);
        assert_eq!(
            walk(tree, roomy()).text,
            "Window\nMessages\nrow\nbelow the edge\n"
        );
    }

    #[test]
    fn what_chrome_puts_on_an_edge_out_of_view_is_not_in_the_text() {
        // The page shows x 0 to 1000 and y 100 to 700. Chrome gives a row above the view, a pane
        // off its left side, and what is below and to the right, as strips a point thick on the
        // edge of the page; a row in view by a few points is on screen.
        let page = group(
            &["Page"],
            vec![
                leaf("above").at(10.0, 100.0, 400.0, 1.0),
                leaf("left").at(0.0, 150.0, 1.0, 17.0),
                leaf("below").at(10.0, 699.0, 400.0, 1.0),
                leaf("right").at(999.0, 150.0, 1.0, 17.0),
                leaf("in view").at(10.0, 300.0, 400.0, 17.0),
                leaf("barely in view").at(10.0, 97.0, 400.0, 6.0),
                leaf("narrow in view").at(500.0, 300.0, 2.0, 17.0),
            ],
        )
        .at(0.0, 100.0, 1000.0, 600.0)
        .clipping();
        let tree = group(&["Window"], vec![page]).at(0.0, 0.0, 1000.0, 800.0);
        let walk = walk(tree, roomy());
        assert_eq!(
            walk.text,
            "Window\nPage\nin view\nbarely in view\nnarrow in view\n"
        );
        assert_eq!(walk.skipped, 4);
    }

    #[test]
    fn what_chrome_puts_on_an_edge_out_of_view_with_no_area_is_not_in_the_text() {
        // As the same probe of Zulip measured it on a Retina display: there the strip of what is
        // below the view, or to the right of it, has no thickness at all. The page shows x 360 to
        // 1206 and y 223 to 791.
        let page = group(
            &["Page"],
            vec![
                leaf("in view").at(650.0, 420.0, 549.0, 60.0),
                leaf("below").at(650.0, 791.0, 549.0, 0.0),
                leaf("right").at(1206.0, 300.0, 0.0, 17.0),
                leaf("below and right").at(1206.0, 791.0, 0.0, 0.0),
                leaf("flat in the page").at(650.0, 500.0, 549.0, 0.0),
                leaf("nowhere").at(0.0, 791.0, 0.0, 0.0),
            ],
        )
        .at(360.0, 223.0, 846.0, 568.0)
        .clipping();
        let tree = group(&["Window"], vec![page]).at(306.0, 191.0, 900.0, 600.0);
        let walk = walk(tree, roomy());
        assert_eq!(
            walk.text,
            "Window\nPage\nin view\nflat in the page\nnowhere\n"
        );
        assert_eq!(walk.skipped, 3);
    }

    #[test]
    fn what_chrome_puts_on_the_edge_of_a_scrolling_element_in_the_page_is_not_in_the_text() {
        // As a probe of Chrome measured it: a chat whose messages scroll in an element of the
        // page, which Chrome reports as a plain group, not a scroll area. The messages scrolled
        // far out are strips a point high on the top edge of that element, in the middle of the
        // page; the newest is in view.
        let messages = group(
            &[],
            vec![
                leaf("oldest").at(9.0, 265.0, 324.0, 1.0),
                leaf("old").at(9.0, 265.0, 41.0, 1.0),
                leaf("newest").at(9.0, 543.0, 334.0, 17.0),
            ],
        )
        .at(8.0, 265.0, 1904.0, 302.0);
        let page = group(&["Chat"], vec![messages])
            .at(0.0, 151.0, 1920.0, 866.0)
            .clipping();
        let tree = group(&["Window"], vec![page]).at(0.0, 30.0, 1920.0, 987.0);
        let walk = walk(tree, roomy());
        assert_eq!(walk.text, "Window\nChat\nnewest\n");
        assert_eq!(walk.skipped, 2);
    }

    #[test]
    fn a_page_whose_body_is_scrolled_out_of_view_is_read_where_it_overflows_the_body() {
        // As a probe of the web app of Zulip in an Electron window measured it: the body of the
        // page is as high as the view and its content overflows it. With the chat scrolled to its
        // newest message the body is far above the view, so it is a strip on the top edge of the
        // page, and all that the page shows is under it.
        let messages = group(
            &[],
            vec![
                leaf("oldest").at(650.0, 223.0, 549.0, 1.0),
                leaf("old").at(650.0, 223.0, 549.0, 1.0),
                leaf("newest").at(650.0, 420.0, 549.0, 60.0),
            ],
        )
        .at(650.0, 223.0, 549.0, 568.0);
        let content = group(
            &[],
            vec![leaf("channels").at(360.0, 223.0, 282.0, 30.0), messages],
        )
        .at(360.0, 223.0, 846.0, 568.0);
        let body = group(&["body"], vec![content]).at(360.0, 223.0, 846.0, 1.0);
        let page = group(&["#issues"], vec![body])
            .at(360.0, 223.0, 846.0, 568.0)
            .clipping();
        let tree = group(&["Window"], vec![page]).at(306.0, 191.0, 900.0, 600.0);
        let walk = walk(tree, roomy());
        assert_eq!(walk.text, "Window\n#issues\nchannels\nnewest\n");
        assert_eq!(walk.stop, Stop::Done);
        // The body and the two messages: the strings of the body are not read.
        assert_eq!(walk.skipped, 3);
    }

    #[test]
    fn content_is_found_under_wrappers_in_wrappers_that_are_all_out_of_view() {
        // Next to the inner wrapper is the line a page keeps for screen readers, a point in size.
        let root = group(&["root"], vec![leaf("in view").at(0.0, 300.0, 500.0, 20.0)])
            .at(0.0, 0.0, 1000.0, 1.0);
        let live = leaf("for screen readers").at(0.0, 0.0, 1.0, 1.0);
        let body = group(&["body"], vec![live, root]).at(0.0, 0.0, 1000.0, 1.0);
        let page = group(&["Page"], vec![body])
            .at(0.0, 0.0, 1000.0, 800.0)
            .clipping();
        let tree = group(&["Window"], vec![page]).at(0.0, 0.0, 1000.0, 800.0);
        assert_eq!(walk(tree, roomy()).text, "Window\nPage\nin view\n");
    }

    #[test]
    fn what_does_not_say_where_it_is_under_a_wrapper_out_of_view_is_not_in_the_text() {
        let silent = group(
            &["silent"],
            vec![
                leaf("silent too"),
                leaf("in view").at(0.0, 300.0, 500.0, 20.0),
            ],
        );
        let body = group(&["body"], vec![silent]).at(0.0, 0.0, 1000.0, 1.0);
        let tree = group(&["Window"], vec![body]).at(0.0, 0.0, 1000.0, 800.0);
        assert_eq!(walk(tree, roomy()).text, "Window\nin view\n");
    }

    /// Elements out of view, one in the other with no end.
    struct OutOfView {
        window: bool,
    }

    impl Node for OutOfView {
        fn lines(&self) -> Vec<String> {
            Vec::new()
        }

        fn below(&self) -> Vec<Self> {
            vec![Self { window: false }]
        }

        fn frame(&self) -> Option<Frame> {
            Frame::new(0.0, if self.window { 0.0 } else { 900.0 }, 100.0, 100.0)
        }
    }

    #[test]
    fn the_deadline_ends_a_look_under_elements_out_of_view_that_has_no_end() {
        let bounds = Bounds {
            deadline: Instant::now() + Duration::from_millis(50),
            ..roomy()
        };
        let walk = walk(OutOfView { window: true }, bounds);
        assert_eq!(walk.stop, Stop::Time);
        assert_eq!(walk.visited, 1);
    }

    #[test]
    fn a_tree_that_reports_no_frames_is_read_whole() {
        // The scroll area is marked, but nothing in the tree says where it is.
        let rows = (0..3).map(|n| leaf(&format!("row {n}"))).collect();
        let tree = group(&["Window"], vec![group(&["Messages"], rows).clipping()]);
        let walk = walk(tree, roomy());
        assert_eq!(walk.text, "Window\nMessages\nrow 0\nrow 1\nrow 2\n");
        assert_eq!(walk.skipped, 0);
    }

    #[test]
    fn a_window_that_says_where_it_is_and_elements_that_do_not_are_read_whole() {
        let tree = group(
            &["Window"],
            vec![group(&["Messages"], vec![leaf("a"), leaf("b")]).clipping()],
        )
        .at(0.0, 0.0, 100.0, 100.0);
        assert_eq!(walk(tree, roomy()).text, "Window\nMessages\na\nb\n");
    }

    #[test]
    fn a_scroll_area_with_no_frame_but_a_window_with_one_cuts_by_the_window() {
        let tree = group(
            &["Window"],
            vec![
                group(
                    &["Messages"],
                    vec![
                        leaf("in").at(0.0, 0.0, 10.0, 10.0),
                        leaf("out").at(0.0, 500.0, 10.0, 10.0),
                    ],
                )
                .clipping(),
            ],
        )
        .at(0.0, 0.0, 100.0, 100.0);
        assert_eq!(walk(tree, roomy()).text, "Window\nMessages\nin\n");
    }

    #[test]
    fn a_window_with_no_frame_is_cut_by_its_scroll_area() {
        let tree = group(
            &["Window"],
            vec![
                group(
                    &["Messages"],
                    vec![
                        leaf("in").at(0.0, 0.0, 10.0, 10.0),
                        leaf("out").at(0.0, 500.0, 10.0, 10.0),
                    ],
                )
                .at(0.0, 0.0, 100.0, 100.0)
                .clipping(),
            ],
        );
        assert_eq!(walk(tree, roomy()).text, "Window\nMessages\nin\n");
    }

    #[test]
    fn an_element_that_is_not_a_scroll_area_does_not_cut_what_is_under_it() {
        // The group is ten points wide; its content, which a group may overflow, is in the window.
        let tree = group(
            &["Window"],
            vec![
                group(&["small"], vec![leaf("wide").at(50.0, 50.0, 40.0, 40.0)])
                    .at(0.0, 0.0, 10.0, 10.0),
            ],
        )
        .at(0.0, 0.0, 100.0, 100.0);
        assert_eq!(walk(tree, roomy()).text, "Window\nsmall\nwide\n");
    }

    #[test]
    fn what_is_under_scroll_areas_is_seen_in_every_one_of_them() {
        // The outer area shows y 0 to 300, the inner one y 200 to 500, so what is seen of the
        // inner one is y 200 to 300.
        let inner = group(
            &["inner"],
            vec![
                leaf("only outer").at(0.0, 100.0, 10.0, 10.0),
                leaf("both").at(0.0, 250.0, 10.0, 10.0),
                leaf("only inner").at(0.0, 350.0, 10.0, 10.0),
            ],
        )
        .at(0.0, 200.0, 100.0, 300.0)
        .clipping();
        let outer = group(
            &["outer"],
            vec![leaf("top").at(0.0, 50.0, 10.0, 10.0), inner],
        )
        .at(0.0, 0.0, 100.0, 300.0)
        .clipping();
        let tree = group(&["Window"], vec![outer]).at(0.0, 0.0, 100.0, 800.0);
        assert_eq!(
            walk(tree, roomy()).text,
            "Window\nouter\ntop\ninner\nboth\n"
        );
    }

    #[test]
    fn a_scroll_area_outside_the_window_is_left_out_whole() {
        let area = group(&["Messages"], vec![leaf("row").at(0.0, 0.0, 10.0, 10.0)])
            .at(0.0, 900.0, 100.0, 100.0)
            .clipping();
        let tree = group(&["Window"], vec![area]).at(0.0, 0.0, 100.0, 800.0);
        let walk = walk(tree, roomy());
        assert_eq!(walk.text, "Window\n");
        assert_eq!(walk.skipped, 1);
    }

    #[test]
    fn an_element_with_a_frame_of_no_area_is_read_wherever_it_is() {
        let tree = group(
            &["Window"],
            vec![
                leaf("flat").at(500.0, 500.0, 0.0, 10.0),
                leaf("empty").at(500.0, 500.0, 0.0, 0.0),
                leaf("moved").at(f64::NAN, 0.0, 10.0, 10.0),
            ],
        )
        .at(0.0, 0.0, 100.0, 100.0);
        assert_eq!(walk(tree, roomy()).text, "Window\nflat\nempty\nmoved\n");
    }

    #[test]
    fn a_frame_needs_numbers_and_sides_that_are_not_below_zero() {
        assert!(Frame::new(0.0, 0.0, 10.0, 10.0).is_some());
        assert!(Frame::new(-300.0, -5.0, 10.0, 10.0).is_some());
        assert!(Frame::new(0.0, 0.0, 10.0, 10.0).is_some_and(|frame| frame.has_area()));
        assert!(Frame::new(0.0, 0.0, 0.0, 10.0).is_some_and(|frame| !frame.has_area()));
        assert!(Frame::new(0.0, 0.0, 10.0, -1.0).is_none());
        assert!(Frame::new(f64::NAN, 0.0, 10.0, 10.0).is_none());
        assert!(Frame::new(0.0, f64::INFINITY, 10.0, 10.0).is_none());
        assert!(Frame::new(0.0, 0.0, f64::INFINITY, 10.0).is_none());
    }

    #[test]
    fn frames_share_the_area_they_overlap_and_those_that_only_touch_are_apart() {
        let frame = |x, y, width, height| Frame::new(x, y, width, height).expect("a frame");
        let a = frame(0.0, 0.0, 100.0, 100.0);
        let overlapping = frame(50.0, 80.0, 100.0, 100.0);
        let touching = frame(0.0, 100.0, 100.0, 10.0);
        let inside = frame(10.0, 10.0, 5.0, 5.0);
        assert_eq!(a.cut(overlapping), Frame::new(50.0, 80.0, 50.0, 20.0));
        assert_eq!(overlapping.cut(a), a.cut(overlapping));
        assert_eq!(a.cut(touching), None);
        assert_eq!(a.cut(inside), Some(inside));
    }

    /// A Telegram window 1000 by 700 at 100, 50: the list of chats on the left, its title and a
    /// chat row in the band; the header of the open chat on the right, and its messages under it.
    fn telegram_window() -> Fake {
        let sidebar = group(
            &[],
            vec![
                leaf("Chats").at(160.0, 60.0, 60.0, 20.0),
                leaf("Bob").at(110.0, 100.0, 200.0, 20.0),
            ],
        )
        .at(100.0, 50.0, 320.0, 700.0);
        // As Telegram 13.5 lays out its header: the chat is a button 40 points tall, 44 below the
        // top of the window.
        let header = group(
            &[],
            vec![
                leaf("Ann").at(620.0, 94.0, 218.0, 40.0),
                leaf("Search").at(1000.0, 94.0, 43.0, 40.0),
            ],
        )
        .at(420.0, 82.0, 680.0, 62.0);
        let messages = group(&[], vec![leaf("Hi Ann").at(460.0, 300.0, 100.0, 20.0)])
            .at(420.0, 110.0, 680.0, 640.0)
            .clipping();
        group(&["Telegram"], vec![sidebar, header, messages]).at(100.0, 50.0, 1000.0, 700.0)
    }

    #[test]
    fn the_header_of_a_window_is_what_lies_at_its_top_right_of_the_list() {
        let deadline = Instant::now() + Duration::from_secs(5);
        assert_eq!(header_text(&telegram_window(), deadline), "Ann Search");
    }

    #[test]
    fn the_list_of_chats_stays_out_of_the_header_in_a_window_of_any_width() {
        let deadline = Instant::now() + Duration::from_secs(5);
        for width in [520.0, 800.0, 1400.0] {
            let sidebar = group(
                &[],
                vec![
                    leaf("Chats").at(130.0, 13.0, 39.0, 20.0),
                    leaf("Compose").at(256.0, 10.0, 30.0, 30.0),
                ],
            )
            .at(0.0, 0.0, 300.0, 645.0);
            let pane = group(&[], vec![leaf("Ann").at(312.0, 12.0, 218.0, 40.0)]).at(
                300.0,
                0.0,
                width - 300.0,
                645.0,
            );
            let window = group(&[], vec![sidebar, pane]).at(0.0, 0.0, width, 645.0);
            assert_eq!(header_text(&window, deadline), "Ann", "{width}");
        }
    }

    #[test]
    fn a_chat_over_the_whole_window_has_its_own_band_as_its_header() {
        let deadline = Instant::now() + Duration::from_secs(5);
        let pane = group(
            &[],
            vec![
                leaf("Back").at(12.0, 44.0, 40.0, 40.0),
                leaf("Ann").at(62.0, 44.0, 218.0, 40.0),
            ],
        )
        .at(0.0, 32.0, 480.0, 552.0);
        let window = group(&[], vec![pane]).at(0.0, 0.0, 480.0, 584.0);
        assert_eq!(header_text(&window, deadline), "Back Ann");
    }

    #[test]
    fn a_header_that_cannot_be_told_from_the_list_is_empty() {
        let live = Instant::now() + Duration::from_secs(5);
        // The walk ran out of time before it reached anything.
        let spent = Instant::now();
        assert_eq!(header_text(&telegram_window(), spent), "");
        // No element is tall and wide enough to be the pane of a chat: a window that holds only
        // the list of chats, at 480 wide with the list 300 wide and the chat narrower than 40%.
        let list =
            group(&[], vec![leaf("Bob").at(10.0, 12.0, 200.0, 40.0)]).at(0.0, 0.0, 190.0, 645.0);
        let chat =
            group(&[], vec![leaf("Ann").at(312.0, 12.0, 100.0, 40.0)]).at(190.0, 0.0, 190.0, 645.0);
        let window = group(&[], vec![list, chat]).at(0.0, 0.0, 480.0, 645.0);
        assert_eq!(header_text(&window, live), "");
    }

    #[test]
    fn a_window_that_says_nothing_of_where_it_is_has_no_header() {
        let deadline = Instant::now() + Duration::from_secs(5);
        let window = group(&["Telegram"], vec![leaf("Ann")]);
        assert_eq!(header_text(&window, deadline), "");
    }

    #[test]
    fn only_the_telegram_of_the_app_store_is_titled_by_its_header() {
        assert!(titled_by_header("ru.keepcoder.Telegram"));
        assert!(!titled_by_header("org.telegram.desktop"));
        assert!(!titled_by_header("com.tinyspeck.slackmacgap"));
        assert_eq!(with_header("Telegram", "Ann"), "Ann \u{2014} Telegram");
        assert_eq!(with_header("Telegram", ""), "Telegram");
    }
}
