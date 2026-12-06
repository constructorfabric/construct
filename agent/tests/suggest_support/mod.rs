//! The person of the suggestion tests: what the finder is told they are called, and what a
//! request that asks them says. A finder's request is kept only when it asks the person, so the
//! scripted ones name them.
// Used by some of the test files and not by others.
#![allow(dead_code)]

use construct_agent::suggest::Suggester;

/// What the person's profile and computer call them.
pub const NAME: &str = "Yehor Komarov";

/// Tells `suggest` that the computer's user is [`NAME`], in place of whoever runs the tests.
pub fn name_the_person(suggest: &Suggester) {
    suggest.set_user(vec![NAME.to_owned()]);
}
