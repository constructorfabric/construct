//! The walk over the elements of a window: which strings it keeps, in which order, and where it
//! stops.
//!
//! The tree of a window is walked depth first, in the order the window shows its elements: an
//! element's own strings, then everything under its first child, then everything under its second,
//! and so on. A message of a chat, a comment of an issue, a sentence with a piece of code or a link
//! in the middle of it, are one run of lines in the text, next to each other and in reading order.
//!
//! The walk is bounded three ways: by the elements it visits, by the characters it keeps and by a
//! deadline. Each bound is checked between elements, before the next one is visited, so a window
//! that is bigger than the bounds is cut at its end, which is the bottom of the window: in a chat,
//! its newest message. The messages before the one the cut falls in are whole; that one ends with
//! the last element visited, so it can be partial. An element is never cut inside: what it holds
//! is kept whole, so the walk can hold more characters than the bound by the strings of one
//! element (the text area of an editor, say). [`Walk::stop`] says which bound ended the walk. What
//! the walk holds is the text of the window, so it is handed to the caller and kept nowhere here.
//!
//! This module knows nothing of the system: [`Node`] is what the platform's reader implements.

use std::fmt;
use std::time::Instant;

/// The most elements of a window that are visited: a bound on a tree that has no end. A topic of
/// 71 long chat messages is 9,404 elements.
pub const MAX_ELEMENTS: usize = 20_000;

/// One element of the tree of a window.
pub trait Node: Sized {
    /// The strings the element holds itself (its value, its title and its description), in the
    /// order they are to be read.
    fn lines(&self) -> Vec<String>;

    /// The elements under this one, in the order the window shows them.
    fn below(&self) -> Vec<Self>;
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

/// The strings of the tree under `root` and `root` itself, one per line, in reading order, until
/// the tree is done or a bound says stop.
pub fn walk<N: Node>(root: N, bounds: Bounds) -> Walk {
    let mut lines = Lines {
        text: String::new(),
        chars: 0,
        last_start: 0,
    };
    let mut visited = 0;
    let mut stop = Stop::Done;
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if visited >= bounds.elements {
            stop = Stop::Elements;
            break;
        }
        if Instant::now() >= bounds.deadline {
            stop = Stop::Time;
            break;
        }
        if lines.chars >= bounds.chars {
            stop = Stop::Chars;
            break;
        }
        visited += 1;
        for line in node.lines() {
            lines.push(&line);
        }
        // The stack pops the last one pushed: the children go on it from the last to the first.
        stack.extend(node.below().into_iter().rev());
    }
    Walk {
        text: lines.text,
        visited,
        stop,
    }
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
    }

    impl Node for Fake {
        fn lines(&self) -> Vec<String> {
            self.lines.clone()
        }

        fn below(&self) -> Vec<Self> {
            self.below.clone()
        }
    }

    fn leaf(line: &str) -> Fake {
        Fake {
            lines: vec![line.to_owned()],
            below: Vec::new(),
        }
    }

    fn group(lines: &[&str], below: Vec<Fake>) -> Fake {
        Fake {
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
            below,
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
}
