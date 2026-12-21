//! The judge of the memory check: it pairs the entities a case expects with the entities the
//! memory holds, checks each pair, and scores the result.
//!
//! The pairing goes by type and then by value, in any order. A plain comparison goes first: two
//! values that differ only in case, spacing or punctuation are the same entity. What it cannot
//! settle goes to the model, one call for each type; what a model answer does not settle in a
//! readable way stays unpaired. A reply that cannot be read is no verdict, and no verdict is never
//! a pass.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Value, json};

/// The share of the entities of a type that must be right, for the precision and for the recall.
pub const LEVEL: f64 = 0.90;

/// Asks the model that is checked. `None` is a call that failed or an answer that is not one.
pub trait Model {
    fn ask(&mut self, system: &str, user: &str) -> Option<String>;
}

/// An entity the memory holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub kind: String,
    pub value: String,
    /// The whole value of the fact as text: the details and the links the memory keeps.
    pub text: String,
}

/// What a case says about one entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub kind: String,
    pub value: String,
    /// True when the memory must not hold it.
    pub forbidden: bool,
    /// What the memory must say about it, each a short phrase the text of the fact must carry.
    pub details: Vec<String>,
}

/// What became of one entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub what: String,
    pub reason: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Expected entities the memory holds, with their details checked.
    pub right: Vec<Note>,
    /// Expected entities the memory does not hold.
    pub missing: Vec<Note>,
    /// Held entities that no expected entity explains, or that the case forbids.
    pub extra: Vec<Note>,
    /// How many held entities were paired with a forbidden one.
    pub forbidden_hits: usize,
    /// Model calls that gave no verdict: the call failed or the reply could not be read. Their
    /// entities are not paired and not passed; the table shows the count.
    pub no_verdict: usize,
}

/// The counts of one type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub right: usize,
    pub said: usize,
    pub wanted: usize,
}

impl Count {
    #[must_use]
    pub fn precision(self) -> f64 {
        ratio(self.right, self.said)
    }

    #[must_use]
    pub fn recall(self) -> f64 {
        ratio(self.right, self.wanted)
    }

    #[must_use]
    pub fn meets(self, level: f64) -> bool {
        self.precision() >= level && self.recall() >= level
    }
}

fn ratio(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        #[allow(clippy::cast_precision_loss)]
        let ratio = part as f64 / whole as f64;
        ratio
    }
}

/// The value without case, punctuation and the spacing between words.
#[must_use]
pub fn plain(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Pairs `held` with `wanted` of one case's memory. `held` is the memory at the end of the case
/// (or at a checkpoint), `wanted` what the case says, both of the types the run scores.
pub fn judge(model: &mut dyn Model, held: &[Held], wanted: &[Wanted]) -> Outcome {
    let mut out = Outcome::default();
    let mut kinds: Vec<&str> = held.iter().map(|h| h.kind.as_str()).collect();
    kinds.extend(wanted.iter().map(|w| w.kind.as_str()));
    kinds.sort_unstable();
    kinds.dedup();
    for kind in kinds {
        let mut held_of: Vec<&Held> = held.iter().filter(|h| h.kind == kind).collect();
        let mut wanted_of: Vec<&Wanted> = wanted.iter().filter(|w| w.kind == kind).collect();
        let mut pairs: Vec<(&Held, &Wanted, String)> = Vec::new();
        // Plain comparison first.
        let mut i = 0;
        while i < held_of.len() {
            let key = plain(&held_of[i].value);
            if let Some(j) = wanted_of.iter().position(|w| plain(&w.value) == key) {
                pairs.push((held_of.remove(i), wanted_of.remove(j), "same value".into()));
            } else {
                i += 1;
            }
        }
        // What is left goes to the model, once for the type.
        if !held_of.is_empty() && !wanted_of.is_empty() {
            match ask_pairs(model, kind, &held_of, &wanted_of) {
                Some(found) => pairs.extend(found),
                None => out.no_verdict += 1,
            }
            let paired: Vec<&Held> = pairs.iter().map(|p| p.0).collect();
            held_of.retain(|h| !paired.contains(h));
            let paired: Vec<&Wanted> = pairs.iter().map(|p| p.1).collect();
            wanted_of.retain(|w| !paired.contains(w));
        }
        for (h, w, reason) in pairs {
            let what = format!("{kind} {:?} ~ {:?}", h.value, w.value);
            if w.forbidden {
                out.forbidden_hits += 1;
                out.extra.push(Note {
                    what,
                    reason: format!("the case forbids it ({reason})"),
                });
            } else {
                match check_details(model, h, w) {
                    Ok(note) => out.right.push(Note {
                        what,
                        reason: format!("{reason}; {note}"),
                    }),
                    Err(note) => {
                        if note.contains("no readable verdict") {
                            out.no_verdict += 1;
                        }
                        out.missing.push(Note {
                            what: what.clone(),
                            reason: note.clone(),
                        });
                        out.extra.push(Note { what, reason: note });
                    }
                }
            }
        }
        for h in held_of {
            out.extra.push(Note {
                what: format!("{kind} {:?}", h.value),
                reason: "no expected entity explains it".into(),
            });
        }
        for w in wanted_of.into_iter().filter(|w| !w.forbidden) {
            out.missing.push(Note {
                what: format!("{kind} {:?}", w.value),
                reason: "the memory does not hold it".into(),
            });
        }
    }
    out
}

const PAIR_SYSTEM: &str = "You check the memory of an assistant against a list of entities it \
should hold. Two entities are the same when they name the same thing, whatever the spelling, \
the case, or a longer or shorter name. A different thing of the same kind is not the same. \
Answer with one JSON object and nothing else: {\"pairs\": [{\"expected\": <number>, \"memory\": \
<number>, \"same\": true or false, \"reason\": \"<one sentence>\"}]}. Use each number once.";

fn ask_pairs<'a>(
    model: &mut dyn Model,
    kind: &str,
    held: &[&'a Held],
    wanted: &[&'a Wanted],
) -> Option<Vec<(&'a Held, &'a Wanted, String)>> {
    let mut user = format!("Type: {kind}\n\nExpected entities:\n");
    for (i, w) in wanted.iter().enumerate() {
        let _ = writeln!(user, "{}. {}", i + 1, w.value);
    }
    user.push_str("\nEntities in the memory:\n");
    for (i, h) in held.iter().enumerate() {
        let _ = writeln!(user, "{}. {}", i + 1, h.value);
    }
    let reply = model.ask(PAIR_SYSTEM, &user)?;
    let answer = read_object(&reply)?;
    let mut seen_wanted = vec![false; wanted.len()];
    let mut seen_held = vec![false; held.len()];
    let mut pairs = Vec::new();
    for item in answer["pairs"].as_array().into_iter().flatten() {
        let index = |name: &str, len: usize| {
            item[name]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| (1..=len).contains(n))
                .map(|n| n - 1)
        };
        let (Some(w), Some(h)) = (index("expected", wanted.len()), index("memory", held.len()))
        else {
            continue;
        };
        let reason = item["reason"].as_str().unwrap_or("").trim();
        // A pair needs a plain yes and a reason; anything else is no verdict.
        if item["same"] != json!(true) || reason.is_empty() || seen_wanted[w] || seen_held[h] {
            continue;
        }
        seen_wanted[w] = true;
        seen_held[h] = true;
        pairs.push((held[h], wanted[w], reason.to_owned()));
    }
    Some(pairs)
}

const DETAIL_SYSTEM: &str = "You check one entity of an assistant's memory. Say whether the \
memory text carries what is asked, in any wording. Answer with one JSON object and nothing else: \
{\"ok\": true or false, \"reason\": \"<one sentence>\"}.";

/// Checks a pair: what the case wants the memory to say about the entity. Plain comparison first;
/// the model only when a phrase is not found as it stands.
fn check_details(model: &mut dyn Model, held: &Held, wanted: &Wanted) -> Result<String, String> {
    let text = plain(&held.text);
    let unsettled: Vec<&String> = wanted
        .details
        .iter()
        .filter(|d| !text.contains(&plain(d)))
        .collect();
    if unsettled.is_empty() {
        return Ok("details held".into());
    }
    let user = format!(
        "Memory text: {}\n\nIt must say: {}",
        held.text,
        unsettled
            .iter()
            .map(|d| d.as_str())
            .collect::<Vec<_>>()
            .join("; ")
    );
    let verdict = model
        .ask(DETAIL_SYSTEM, &user)
        .and_then(|reply| read_object(&reply));
    match verdict {
        Some(v)
            if v["ok"] == json!(true)
                && v["reason"].as_str().is_some_and(|r| !r.trim().is_empty()) =>
        {
            Ok(v["reason"].as_str().unwrap_or_default().trim().to_owned())
        }
        Some(v) if v["ok"] == json!(false) => Err(format!(
            "details wrong: {}",
            v["reason"].as_str().unwrap_or("no reason")
        )),
        _ => Err("details: no readable verdict".into()),
    }
}

/// The JSON object in a model's text, which may carry a fence or a word before and after it.
#[must_use]
pub fn read_object(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str::<Value>(text.get(start..=end)?)
        .ok()
        .filter(Value::is_object)
}

/// Adds an outcome to the counts of its types. `held` is the memory the outcome judged.
pub fn score(
    counts: &mut BTreeMap<String, Count>,
    outcome: &Outcome,
    held: &[Held],
    wanted: &[Wanted],
) {
    for h in held {
        counts.entry(h.kind.clone()).or_default().said += 1;
    }
    for w in wanted.iter().filter(|w| !w.forbidden) {
        counts.entry(w.kind.clone()).or_default().wanted += 1;
    }
    for note in &outcome.right {
        let kind = note.what.split(' ').next().unwrap_or_default();
        counts.entry(kind.to_owned()).or_default().right += 1;
    }
}

/// For each type, how many expected entities the memory holds only as a candidate: right on the
/// whole memory (`all`) and not right on the shown memory alone (`shown`).
#[must_use]
pub fn held_only(
    all: &BTreeMap<String, Count>,
    shown: &BTreeMap<String, Count>,
) -> BTreeMap<String, usize> {
    all.iter()
        .map(|(kind, count)| {
            let seen = shown.get(kind).map_or(0, |c| c.right);
            (kind.clone(), count.right.saturating_sub(seen))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers from a script, and remembers what it was asked.
    struct Scripted {
        replies: Vec<Option<String>>,
        asked: Vec<String>,
    }

    impl Scripted {
        fn new(replies: &[Option<&str>]) -> Self {
            Self {
                replies: replies.iter().rev().map(|r| r.map(str::to_owned)).collect(),
                asked: Vec::new(),
            }
        }
    }

    impl Model for Scripted {
        fn ask(&mut self, _system: &str, user: &str) -> Option<String> {
            self.asked.push(user.to_owned());
            self.replies.pop().flatten()
        }
    }

    fn held(kind: &str, value: &str) -> Held {
        Held {
            kind: kind.into(),
            value: value.into(),
            text: format!("{{\"name\":\"{value}\"}}"),
        }
    }

    fn wanted(kind: &str, value: &str) -> Wanted {
        Wanted {
            kind: kind.into(),
            value: value.into(),
            forbidden: false,
            details: Vec::new(),
        }
    }

    #[test]
    fn plain_comparison_pairs_in_any_order_and_calls_no_model() {
        let mut model = Scripted::new(&[]);
        let out = judge(
            &mut model,
            &[
                held("project", "harbor-ledger"),
                held("project", "Atlas  Sync"),
            ],
            &[
                wanted("project", "Atlas sync"),
                wanted("project", "Harbor Ledger"),
            ],
        );
        assert_eq!(out.right.len(), 2);
        assert!(out.missing.is_empty() && out.extra.is_empty());
        assert!(model.asked.is_empty());
    }

    #[test]
    fn the_model_settles_only_what_plain_comparison_cannot() {
        let mut model = Scripted::new(&[Some(
            r#"Here: {"pairs":[{"expected":1,"memory":1,"same":true,"reason":"a shorter name"}]}"#,
        )]);
        let out = judge(
            &mut model,
            &[held("project", "Harbor Ledger"), held("project", "Atlas")],
            &[
                wanted("project", "Harbor Ledger migration"),
                wanted("project", "Atlas"),
            ],
        );
        assert_eq!(model.asked.len(), 1);
        assert!(model.asked[0].contains("Harbor Ledger migration"));
        assert!(!model.asked[0].contains("Atlas"), "{}", model.asked[0]);
        assert_eq!(out.right.len(), 2);
    }

    #[test]
    fn a_reply_that_cannot_be_read_is_no_verdict_and_never_a_pass() {
        for reply in [
            None,
            Some("yes, they match"),
            Some(r#"{"pairs":[{"expected":1,"memory":1,"same":true}]}"#),
            Some(r#"{"pairs":[{"expected":1,"memory":1,"same":"yes","reason":"r"}]}"#),
            Some(r#"{"pairs":[{"expected":7,"memory":1,"same":true,"reason":"r"}]}"#),
        ] {
            let mut model = Scripted::new(&[reply]);
            let out = judge(
                &mut model,
                &[held("project", "Harbor")],
                &[wanted("project", "Harbor Ledger")],
            );
            assert!(out.right.is_empty(), "{reply:?}");
            assert_eq!(out.missing.len(), 1);
            assert_eq!(out.extra.len(), 1);
            let unread = matches!(reply, None | Some("yes, they match"));
            assert_eq!(out.no_verdict, usize::from(unread), "{reply:?}");
        }
    }

    #[test]
    fn a_pair_with_a_forbidden_entity_is_extra_and_counted() {
        let mut model = Scripted::new(&[]);
        let forbidden = Wanted {
            forbidden: true,
            ..wanted("project", "Reports module")
        };
        let out = judge(
            &mut model,
            &[held("project", "reports module")],
            &[forbidden],
        );
        assert_eq!(out.forbidden_hits, 1);
        assert_eq!(out.extra.len(), 1);
        assert!(out.missing.is_empty() && out.right.is_empty());
    }

    #[test]
    fn held_and_expected_of_different_types_never_pair() {
        let mut model = Scripted::new(&[]);
        let out = judge(
            &mut model,
            &[held("product", "Atlas")],
            &[wanted("project", "Atlas")],
        );
        assert_eq!(out.missing.len(), 1);
        assert_eq!(out.extra.len(), 1);
        assert!(model.asked.is_empty());
    }

    #[test]
    fn details_are_found_plainly_or_asked_and_an_unreadable_verdict_fails() {
        let with = |details: &[&str]| Wanted {
            details: details.iter().map(|d| (*d).to_owned()).collect(),
            ..wanted("project", "Atlas")
        };
        let memory = Held {
            text: r#"{"name":"Atlas","summary":"Moves invoices by March"}"#.into(),
            ..held("project", "Atlas")
        };
        let mut model = Scripted::new(&[]);
        let out = judge(
            &mut model,
            std::slice::from_ref(&memory),
            &[with(&["moves invoices"])],
        );
        assert_eq!(out.right.len(), 1);
        assert!(model.asked.is_empty());

        let mut model = Scripted::new(&[Some(r#"{"ok":true,"reason":"same meaning"}"#)]);
        let out = judge(
            &mut model,
            std::slice::from_ref(&memory),
            &[with(&["transfers billing"])],
        );
        assert_eq!((out.right.len(), model.asked.len()), (1, 1));

        let mut model = Scripted::new(&[Some(r#"{"ok":false,"reason":"not there"}"#)]);
        let out = judge(
            &mut model,
            std::slice::from_ref(&memory),
            &[with(&["a budget"])],
        );
        assert!(out.right.is_empty());
        assert_eq!((out.missing.len(), out.extra.len()), (1, 1));

        let mut model = Scripted::new(&[Some("fine")]);
        let out = judge(&mut model, &[memory], &[with(&["a budget"])]);
        assert!(out.right.is_empty());
    }

    #[test]
    fn the_score_counts_recall_and_precision_for_each_type() {
        let mut model = Scripted::new(&[]);
        let memory = [
            held("project", "Atlas"),
            held("project", "Noise"),
            held("product", "Orbit"),
        ];
        let case = [wanted("project", "Atlas"), wanted("project", "Harbor")];
        let out = judge(&mut model, &memory, &case);
        let mut counts = BTreeMap::new();
        score(&mut counts, &out, &memory, &case);
        let project = counts["project"];
        assert_eq!((project.right, project.said, project.wanted), (1, 2, 2));
        assert!((project.precision() - 0.5).abs() < 1e-9);
        assert!((project.recall() - 0.5).abs() < 1e-9);
        assert!(!project.meets(LEVEL));
        // A type nothing expects has no recall to lose.
        assert!((counts["product"].recall() - 1.0).abs() < 1e-9);
        let perfect = Count {
            right: 9,
            said: 10,
            wanted: 10,
        };
        assert!(perfect.meets(LEVEL));
        assert!(
            !Count {
                right: 8,
                said: 10,
                wanted: 10
            }
            .meets(LEVEL)
        );
    }

    #[test]
    fn held_only_counts_what_is_right_on_the_whole_memory_and_not_on_the_shown_one() {
        let count = |right, said, wanted| Count {
            right,
            said,
            wanted,
        };
        let all = BTreeMap::from([
            ("project".to_owned(), count(4, 4, 4)),
            ("person".to_owned(), count(2, 3, 2)),
            ("team".to_owned(), count(1, 1, 1)),
        ]);
        let shown = BTreeMap::from([
            ("project".to_owned(), count(1, 1, 4)),
            ("person".to_owned(), count(2, 2, 2)),
        ]);
        let only = held_only(&all, &shown);
        assert_eq!(only["project"], 3);
        assert_eq!(only["person"], 0);
        assert_eq!(only["team"], 1, "a type the shown memory lacks is all held");
    }

    #[test]
    fn a_candidate_is_found_on_the_whole_memory_and_not_on_the_shown_one() {
        let wanted = [wanted("project", "Portal")];
        let candidate = [held("project", "Portal")];
        let mut model = Scripted::new(&[]);
        let mut all = BTreeMap::new();
        let outcome = judge(&mut model, &candidate, &wanted);
        score(&mut all, &outcome, &candidate, &wanted);
        let mut shown = BTreeMap::new();
        let outcome = judge(&mut model, &[], &wanted);
        score(&mut shown, &outcome, &[], &wanted);
        assert!((all["project"].recall() - 1.0).abs() < f64::EPSILON);
        assert!(shown["project"].recall().abs() < f64::EPSILON);
        assert_eq!(held_only(&all, &shown)["project"], 1);
    }
}
