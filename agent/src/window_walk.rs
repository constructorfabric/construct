//! The walk over the elements of a window: which strings it keeps, in which order, and where it
//! stops.
//!
//! The tree of a window is walked depth first, in the order the window shows its elements: an
//! element's own strings, then everything under its first child, then everything under its second,
//! and so on. A message of a chat, a comment of an issue, a sentence with a piece of code or a link
//! in the middle of it, are one run of lines in the text, next to each other and in reading order.
//! (A walk level by level puts the first line of every message first, then the second line of
//! every message, and tears an inline piece away from its sentence; when its bounds then cut it
//! short, every message loses its end alike.)
//!
//! The walk is bounded three ways: by the elements it visits, by the characters it keeps and by a
//! deadline. A window that is bigger than the bounds is cut at its end, whole messages before it
//! are kept. What the walk holds is the text of the window, so it is handed to the caller and
//! kept nowhere here.
//!
//! This module knows nothing of the system: [`Node`] is what the platform's reader implements.

use std::time::Instant;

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
    /// The walk stops once it holds this many characters.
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
        lines: Vec<&'static str>,
        below: Vec<Fake>,
    }

    impl Node for Fake {
        fn lines(&self) -> Vec<String> {
            self.lines.iter().map(ToString::to_string).collect()
        }

        fn below(&self) -> Vec<Self> {
            self.below.clone()
        }
    }

    fn leaf(line: &'static str) -> Fake {
        Fake {
            lines: vec![line],
            below: Vec::new(),
        }
    }

    fn group(lines: &[&'static str], below: Vec<Fake>) -> Fake {
        Fake {
            lines: lines.to_vec(),
            below,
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
    fn an_element_is_read_before_what_is_under_it() {
        let tree = group(
            &["window"],
            vec![group(&["list", "a list"], vec![leaf("row")])],
        );
        assert_eq!(walk(tree, roomy()).text, "window\nlist\na list\nrow\n");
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
    fn a_deep_window_is_walked_without_recursion() {
        let mut tree = leaf("bottom");
        for _ in 0..300 {
            tree = group(&["level"], vec![tree]);
        }
        let walk = walk(tree, roomy());
        assert_eq!(walk.visited, 301);
        assert!(walk.text.ends_with("bottom\n"));
    }
}
