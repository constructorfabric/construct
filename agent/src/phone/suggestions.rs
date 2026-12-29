//! The suggestions of the computer as the `suggestion` items of `sync-suggestions`.
//!
//! A phone shows the same cards as the computer's Suggestions page: the ones that are open and the
//! ones Construct did (see [`Suggestions::listed`]), in the groups the page makes from their
//! `state` and `run`. Dismissed and irrelevant suggestions, and the ones the finder holds back, are
//! in no list, so a phone never sees them.
//!
//! An item has the fields the page reads and nothing of the computer's own bookkeeping: not the
//! folder or the session of a run, not the other places a request was seen in, and not the earlier
//! runs. `ask` is what the suggestion is about (`request` or `idea`; the item's `kind` is the
//! item's own), and `state` is `open` or `closed`. A run is `{status, option, message, skills,
//! began}`, with `reply_failed` (one line of why) when the last reply to a finished run failed: its
//! `message` is still the one before that reply. A suggestion that logs time has `logged` (the outcome of the last report: `all`,
//! `partly`, `nothing` or `unknown`), `pending` (the rows a press would add, each `{ticket, day,
//! minutes}`) and `unsure` when some of what a run added may be in the tracker.
//!
//! The text of a suggestion is the person's own, so it is in no log and no error. An item is cut
//! to fit [`ITEM_MAX`] the way the other items are: the longest text is halved, then the lists
//! lose their last rows, and the item carries `"cut": true`.

use serde_json::{Map, Value, json};

use super::sync::{ITEM_MAX, TEXT_LIMIT};
use crate::suggest::store::{Run, Suggestion, TimeLog};

/// The most characters of a name, a label or a place: they are short words, and a longer one is
/// not one.
const WORD_LIMIT: usize = 200;

/// The room an item keeps for its `"cut": true`.
const CUT_MARK: usize = 16;

/// The texts of an item that may be cut; `message` is the run's. The longest is halved first.
const TEXTS: [&str; 4] = ["quote", "what", "line", "message"];

/// The lists of an item that lose their last rows when the texts are as short as they go. The
/// options are not one of them: a card with no option cannot be acted on.
const LISTS: [&str; 3] = ["facts", "links", "pending"];

fn chars(text: &str, keep: usize) -> (String, bool) {
    let cut = text.chars().count() > keep;
    (text.chars().take(keep).collect(), cut)
}

/// The item of a suggestion.
#[must_use]
pub fn item(suggestion: &Suggestion) -> Value {
    let mut cut = false;
    let mut text = |text: &str, keep: usize| {
        let (kept, was_cut) = chars(text, keep);
        cut |= was_cut;
        kept
    };
    let mut object = Map::new();
    object.insert("kind".into(), json!("suggestion"));
    object.insert("id".into(), json!(suggestion.id));
    object.insert("ask".into(), json!(suggestion.kind));
    object.insert("from".into(), json!(text(&suggestion.from, WORD_LIMIT)));
    object.insert("what".into(), json!(text(&suggestion.what, TEXT_LIMIT)));
    object.insert("line".into(), json!(text(&suggestion.line, TEXT_LIMIT)));
    object.insert("source".into(), json!(text(&suggestion.source, WORD_LIMIT)));
    object.insert("time".into(), json!(suggestion.time));
    object.insert("quote".into(), json!(text(&suggestion.quote, TEXT_LIMIT)));
    object.insert("state".into(), json!(suggestion.state));
    object.insert(
        "choices".into(),
        suggestion
            .choices
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "label": text(&c.label, WORD_LIMIT),
                    "does": text(&c.does, WORD_LIMIT * 2),
                })
            })
            .collect(),
    );
    object.insert(
        "links".into(),
        suggestion
            .links
            .iter()
            .map(|l| json!({ "id": l.id, "name": text(&l.name, WORD_LIMIT) }))
            .collect(),
    );
    object.insert(
        "facts".into(),
        suggestion
            .facts
            .iter()
            .map(|f| {
                json!({
                    "kind": text(&f.kind, WORD_LIMIT),
                    "name": text(&f.name, WORD_LIMIT),
                    "link": f.link,
                })
            })
            .collect(),
    );
    if let Some(task) = &suggestion.task {
        object.insert("task".into(), json!({ "id": task.id, "link": task.link }));
    }
    if let Some(run) = &suggestion.run {
        object.insert("run".into(), run_item(run, &mut text));
    }
    if let Some(log) = &suggestion.time_log {
        time_log_items(log, &mut object);
    }
    if cut {
        object.insert("cut".into(), Value::Bool(true));
    }
    fit(object)
}

fn run_item(run: &Run, text: &mut impl FnMut(&str, usize) -> String) -> Value {
    let mut item = json!({
        "status": run.status,
        "option": run.option,
        "message": text(&run.message, TEXT_LIMIT),
        "skills": run.skills.iter().map(|s| text(s, WORD_LIMIT)).collect::<Vec<_>>(),
        "began": run.began,
    });
    if !run.reply_failed.is_empty() {
        item["reply_failed"] = text(&run.reply_failed, WORD_LIMIT).into();
    }
    item
}

fn time_log_items(log: &TimeLog, object: &mut Map<String, Value>) {
    if matches!(
        log.outcome.as_str(),
        "all" | "partly" | "nothing" | "unknown"
    ) {
        object.insert("logged".into(), json!(log.outcome));
    }
    let pending: Vec<Value> = log
        .pending
        .iter()
        .filter(|p| p.minutes > 0)
        .map(|p| json!({ "ticket": p.ticket, "day": p.day, "minutes": p.minutes }))
        .collect();
    if !pending.is_empty() {
        object.insert("pending".into(), Value::Array(pending));
    }
    if log.unsure {
        object.insert("unsure".into(), Value::Bool(true));
    }
}

/// The item cut until it fits [`ITEM_MAX`], with room for its `"cut": true`.
fn fit(mut object: Map<String, Value>) -> Value {
    let room = ITEM_MAX - CUT_MARK;
    let mut cut = false;
    while Value::Object(object.clone()).to_string().len() > room {
        cut = true;
        if !shorten(&mut object) {
            // Only words of the card's own are left: it is its id and its state, and nothing else.
            object = ["kind", "id", "state"]
                .into_iter()
                .filter_map(|key| Some((key.to_owned(), object.remove(key)?)))
                .collect();
            break;
        }
    }
    if cut {
        object.insert("cut".into(), Value::Bool(true));
    }
    Value::Object(object)
}

fn text_at<'a>(object: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Value> {
    if key == "message" {
        object.get_mut("run")?.get_mut("message")
    } else {
        object.get_mut(key)
    }
}

/// Halves the longest text, or else drops the last row of a list. `false` when there is nothing
/// left to take away.
fn shorten(object: &mut Map<String, Value>) -> bool {
    let longest = TEXTS
        .iter()
        .filter_map(|key| match text_at(object, key) {
            Some(Value::String(text)) if text.len() > CUT_MARK => Some((text.len(), *key)),
            _ => None,
        })
        .max();
    if let Some((_, key)) = longest {
        if let Some(Value::String(text)) = text_at(object, key) {
            *text = text.chars().take(text.chars().count() / 2).collect();
        }
        return true;
    }
    LISTS.iter().any(|key| {
        object
            .get_mut(*key)
            .and_then(Value::as_array_mut)
            .is_some_and(|rows| rows.pop().is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suggest::store::{
        Choice, Fact, Kind, Link, Logged, RunStatus, State, Suggestion, Task,
    };

    fn suggestion() -> Suggestion {
        Suggestion {
            id: "s1".into(),
            kind: Kind::Request,
            from: "Anna".into(),
            what: "Fix the export".into(),
            line: "I would fix the export.".into(),
            source: "claude-code".into(),
            session: "private-session".into(),
            time: "2026-12-05T09:00:00Z".into(),
            quote: "please fix the export".into(),
            also: Vec::new(),
            choices: vec![Choice {
                id: "do_it".into(),
                label: "Do it".into(),
                does: "Fixes it.".into(),
            }],
            links: vec![Link {
                id: "n1".into(),
                kind: "project".into(),
                name: "Export".into(),
            }],
            facts: vec![Fact {
                kind: "repository".into(),
                name: "exporter".into(),
                link: "https://example.com/exporter".into(),
            }],
            task: Some(Task {
                id: "EXP-1".into(),
                link: "https://example.com/EXP-1".into(),
            }),
            time_log: None,
            state: State::Open,
            run: None,
            earlier: Vec::new(),
            presses: Vec::new(),
        }
    }

    fn run(status: RunStatus, message: &str) -> Run {
        Run {
            option: "do_it".into(),
            tool: "claude-code".into(),
            session: "private-run-session".into(),
            folder: "/private/folder".into(),
            status,
            message: message.into(),
            skills: vec!["review".into()],
            began: true,
            reply_failed: String::new(),
        }
    }

    #[test]
    fn an_item_has_what_the_page_reads() {
        let item = item(&suggestion());
        assert_eq!(
            item,
            json!({
                "kind": "suggestion",
                "id": "s1",
                "ask": "request",
                "from": "Anna",
                "what": "Fix the export",
                "line": "I would fix the export.",
                "source": "claude-code",
                "time": "2026-12-05T09:00:00Z",
                "quote": "please fix the export",
                "state": "open",
                "choices": [{"id": "do_it", "label": "Do it", "does": "Fixes it."}],
                "links": [{"id": "n1", "name": "Export"}],
                "facts": [{"kind": "repository", "name": "exporter",
                    "link": "https://example.com/exporter"}],
                "task": {"id": "EXP-1", "link": "https://example.com/EXP-1"},
            })
        );
    }

    #[test]
    fn an_idea_is_asked_as_an_idea_and_the_item_kind_stays_its_own() {
        let mut idea = suggestion();
        idea.kind = Kind::Idea;
        let item = item(&idea);
        assert_eq!(item["kind"], "suggestion");
        assert_eq!(item["ask"], "idea");
    }

    #[test]
    fn a_run_goes_without_its_folder_and_session() {
        let mut done = suggestion();
        done.state = State::Closed;
        done.run = Some(run(RunStatus::Done, "All done."));
        let item = item(&done);
        assert_eq!(
            item["run"],
            json!({"status": "done", "option": "do_it", "message": "All done.",
                "skills": ["review"], "began": true})
        );
        assert_eq!(item["state"], "closed");
        let text = item.to_string();
        for private in ["private-session", "private-run-session", "/private/folder"] {
            assert!(!text.contains(private), "{private}");
        }
    }

    #[test]
    fn the_time_to_log_is_in_the_item() {
        let mut logging = suggestion();
        logging.time_log = Some(TimeLog {
            outcome: "partly".into(),
            pending: vec![
                Logged {
                    ticket: "EXP-1".into(),
                    day: "2026-12-05".into(),
                    minutes: 90,
                },
                Logged {
                    ticket: "EXP-2".into(),
                    day: "2026-12-05".into(),
                    minutes: 0,
                },
            ],
            unsure: true,
            ..TimeLog::default()
        });
        let item = item(&logging);
        assert_eq!(item["logged"], "partly");
        assert_eq!(
            item["pending"],
            json!([{"ticket": "EXP-1", "day": "2026-12-05", "minutes": 90}])
        );
        assert_eq!(item["unsure"], true);
        // The times the computer keeps for itself are not sent.
        assert!(item.get("time_log").is_none());
    }

    #[test]
    fn a_time_log_with_nothing_to_say_adds_nothing() {
        let mut logging = suggestion();
        logging.time_log = Some(TimeLog {
            outcome: "something else".into(),
            ..TimeLog::default()
        });
        let item = item(&logging);
        for key in ["logged", "pending", "unsure"] {
            assert!(item.get(key).is_none(), "{key}");
        }
    }

    #[test]
    fn a_long_text_is_cut_and_the_item_says_so() {
        let mut long = suggestion();
        long.quote = "q".repeat(TEXT_LIMIT + 10);
        let item = item(&long);
        assert_eq!(item["quote"].as_str().unwrap().chars().count(), TEXT_LIMIT);
        assert_eq!(item["cut"], true);
        assert!(item.to_string().len() <= ITEM_MAX);
    }

    #[test]
    fn a_big_item_fits_the_limit_and_keeps_its_options() {
        let wide = "\u{1F600}"; // four bytes a character
        let mut big = suggestion();
        big.what = wide.repeat(TEXT_LIMIT);
        big.line = wide.repeat(TEXT_LIMIT);
        big.quote = wide.repeat(TEXT_LIMIT);
        big.state = State::Closed;
        big.run = Some(run(RunStatus::Done, &wide.repeat(TEXT_LIMIT)));
        big.facts = (0..60)
            .map(|n| Fact {
                kind: "thing".into(),
                name: format!("{wide}{n}").repeat(40),
                link: String::new(),
            })
            .collect();
        let item = item(&big);
        assert!(
            item.to_string().len() <= ITEM_MAX,
            "{}",
            item.to_string().len()
        );
        assert_eq!(item["cut"], true);
        assert_eq!(item["choices"].as_array().unwrap().len(), 1);
        assert_eq!(item["id"], "s1");
        assert_eq!(item["run"]["status"], "done");
    }

    #[test]
    fn what_cannot_be_cut_to_fit_leaves_the_id_and_the_state() {
        let mut huge = suggestion();
        huge.choices = (0..2000)
            .map(|n| Choice {
                id: format!("option-{n}"),
                label: "l".into(),
                does: "d".into(),
            })
            .collect();
        let item = item(&huge);
        assert_eq!(
            item,
            json!({"kind": "suggestion", "id": "s1", "state": "open", "cut": true})
        );
    }

    #[test]
    fn skills_that_are_too_many_bytes_leave_the_id_and_the_state_as_options_do() {
        // An item keeps each skill name to 200 characters, of four bytes each. Just enough of them
        // to pass the limit on their own are more than the item can hold, and no text or list of
        // the item can be cut to make room for them. One skill fewer fits.
        let fits = ITEM_MAX / (4 * WORD_LIMIT);
        let with_skills = |count: usize| {
            let mut used = suggestion();
            let mut run = run(RunStatus::Done, "Done");
            run.skills = (0..count).map(|_| "\u{1F600}".repeat(WORD_LIMIT)).collect();
            used.run = Some(run);
            item(&used)
        };
        assert_eq!(
            with_skills(fits + 1),
            json!({"kind": "suggestion", "id": "s1", "state": "open", "cut": true})
        );
        let fitting = with_skills(fits - 1);
        assert_ne!(fitting["cut"], true, "{fitting}");
        assert_eq!(fitting["run"]["skills"].as_array().unwrap().len(), fits - 1);
    }
}
