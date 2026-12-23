//! The memory check, on the model the person connected.
//!
//! Each case in `tests/eval/memory.json` is a person's messages in a session of a folder, and the
//! entities the memory must hold and must not hold at the end. The file is part of the binary, so
//! the check needs no folder. A run takes each case through a session of its own (see [`real`]: a
//! second agent on a scratch home, so nothing of the person's own data is read or written), reads
//! the memory back, and lets the judge in [`judge`] pair it with what the case says. The model that
//! plans is the model that judges.
//!
//! [`run`] drives sessions, judge and output through traits, so a test can script all three. It
//! answers with lines, as `settings-test` does with `progress`: `{"checks":[types]}` first, then
//! `{"case":{"name","done","of"}}` as each case ends, then `{"check":{...}}` for each type of
//! entity, and last `{"result":"good enough"|"not good enough",...}` with the tokens used. A run
//! that cannot go on ends with `{"error":"..."}`. No text of a case or of the memory is in a line.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

pub mod judge;
pub mod log;
pub mod real;

use judge::{Count, Held, Wanted};

/// The committed cases, as they were when the binary was built.
const CASES: &str = include_str!("../../tests/eval/memory.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
    #[serde(default)]
    pub details: Vec<String>,
}

/// A fact the memory holds before the first message of a case: one property of the person types
/// and its value, as an administrator adds it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub property: String,
    pub value: Value,
    /// Links from this fact to facts added before it.
    #[serde(default)]
    pub links: Vec<FactLink>,
    /// The name of an earlier fact of the same profile that owns this one, for a node another
    /// node owns, such as a commitment under its activity or project.
    #[serde(default)]
    pub owner: Option<String>,
}

/// A link from a fact of the starting profile to an earlier fact of it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactLink {
    /// The kind of the link in the profile schema, such as `belongs_to`.
    pub kind: String,
    /// The place of the fact it points to in the starting profile; it comes before this fact.
    pub to: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub messages: Vec<String>,
    /// The turns of the step as a real log has them, in order: the prompts of `messages` with the
    /// replies of the model and the calls of tools around them. A step without `turns` is its
    /// prompts alone.
    #[serde(default)]
    pub turns: Vec<log::Turn>,
    /// What the memory must not hold yet once the step is over.
    #[serde(default)]
    pub absent: Vec<Entity>,
}

/// A session already in the form the host stores (`records/<tool>/<session>.jsonl`: `mark` and
/// `turn` lines). The file is past the connector, so no log is written for it; the host's own
/// backfill reads it.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Records {
    /// The file; a relative path is read from the folder of the case files.
    pub file: String,
    /// Keeps only what a person typed, the shape of an extract of prompts: no marks, no replies.
    #[serde(default)]
    pub user_only: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub name: String,
    pub folder: String,
    /// The case is a stored session instead of `steps`.
    #[serde(default)]
    pub records: Option<Records>,
    /// What the memory holds before the first message. A case that needs the planner to know
    /// something it cannot learn from the messages (the product a tracker project belongs to)
    /// states it here. Most cases have none.
    #[serde(default)]
    pub profile: Vec<Fact>,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// The format of the log the case is written in; Claude Code when it says nothing.
    #[serde(default)]
    pub format: log::Format,
    /// What the memory must hold at the end.
    pub expect: Vec<Entity>,
    /// What it must not hold at the end.
    #[serde(default)]
    pub forbid: Vec<Entity>,
    /// Types the case speaks of without naming an entity: a case that expects no project at all
    /// still scores the type `project`, so a project the memory holds counts against it.
    #[serde(default)]
    pub kinds: Vec<String>,
}

impl Step {
    /// Whether the prompts among `turns` are `messages`, as they are said, in the same order.
    #[must_use]
    pub fn turns_match(&self) -> bool {
        self.turns.is_empty()
            || log::prompts(&self.turns)
                .into_iter()
                .eq(self.messages.iter().map(String::as_str))
    }
}

impl Case {
    /// The types the case covers: the ones it names, with an entity or in `kinds`. It lists every
    /// entity of these types the text states, and the memory is scored on these types only.
    #[must_use]
    pub fn covers(&self) -> BTreeSet<String> {
        let steps = self.steps.iter().flat_map(|s| &s.absent);
        self.expect
            .iter()
            .chain(&self.forbid)
            .chain(steps)
            .map(|e| e.kind.clone())
            .chain(self.kinds.iter().cloned())
            .collect()
    }

    /// What the case says about the memory at its end.
    #[must_use]
    pub fn wanted(&self) -> Vec<Wanted> {
        let of = |entities: &[Entity], forbidden| -> Vec<Wanted> {
            entities
                .iter()
                .map(|e| Wanted {
                    kind: e.kind.clone(),
                    value: e.value.clone(),
                    forbidden,
                    details: e.details.clone(),
                })
                .collect()
        };
        let mut wanted = of(&self.expect, false);
        wanted.extend(of(&self.forbid, true));
        wanted
    }
}

/// The lines of a stored session, with the lines that are no record left out; with `user_only` only
/// the turns a person typed stay. Returns the lines and the session id of the first one.
///
/// # Errors
/// The text of a line that is not a record of a session, without its content.
pub fn records_lines(text: &str, user_only: bool) -> Result<(Vec<String>, String), String> {
    let mut kept = Vec::new();
    let mut session = String::new();
    for (n, line) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let value: Value = serde_json::from_str(line)
            .map_err(|_| format!("line {} is not a record of a session", n + 1))?;
        let kind = value["kind"].as_str().unwrap_or_default();
        if !matches!(kind, "mark" | "turn") {
            return Err(format!("line {} is no mark and no turn", n + 1));
        }
        if session.is_empty() {
            value["session"]
                .as_str()
                .unwrap_or_default()
                .clone_into(&mut session);
        }
        if user_only && !(kind == "turn" && value["author"] == "person" && value["role"] == "user")
        {
            continue;
        }
        kept.push(line.to_owned());
    }
    if session.is_empty() {
        return Err("the file has no session".into());
    }
    Ok((kept, session))
}

/// The committed cases.
///
/// # Errors
/// Fails when the file in the binary is not a list of cases.
pub fn cases() -> Result<Vec<Case>, serde_json::Error> {
    serde_json::from_str(CASES)
}

/// What a model was asked and answered, in tokens: the calls, the tokens in and the tokens out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub calls: u64,
    pub prompt: u64,
    pub answer: u64,
}

impl Tokens {
    /// Adds a chat completion's own `usage`; a call whose answer has none still counts as a call.
    pub fn add_reply(&mut self, reply: &str) {
        self.calls += 1;
        if let Ok(reply) = serde_json::from_str::<Value>(reply) {
            self.prompt += reply["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
            self.answer += reply["usage"]["completion_tokens"].as_u64().unwrap_or(0);
        }
    }

    /// Adds the usage lines of the host's log: `model: usage` for each Claude Code attempt and
    /// `model: tokens` for each answer of an API. The lines carry numbers only.
    pub fn add_host_log(&mut self, log: &str) {
        for line in log
            .lines()
            .filter(|l| l.starts_with("model: usage ") || l.starts_with("model: tokens "))
        {
            let field = |name: &str| {
                line.split(' ')
                    .find_map(|w| w.strip_prefix(name))
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
            };
            self.calls += 1;
            self.prompt += field("in=") + field("cache_write=") + field("cache_read=");
            self.answer += field("out=");
        }
    }

    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            calls: self.calls + other.calls,
            prompt: self.prompt + other.prompt,
            answer: self.answer + other.answer,
        }
    }

    fn to_json(self) -> Value {
        json!({ "calls": self.calls, "in": self.prompt, "out": self.answer })
    }
}

/// One case's session: the messages go in, the memory comes out.
pub trait Session {
    /// Types `messages` as prompts in `folder` and waits until the host has taken them.
    ///
    /// # Errors
    /// A fixed text for a run that cannot go on.
    fn say(&mut self, folder: &str, messages: &[String]) -> Result<(), String>;

    /// Plays a step of `case`: its turns in the log format of the case, and waits until the host
    /// has taken the prompts among them. A session that only knows prompts types the messages.
    ///
    /// # Errors
    /// A fixed text for a run that cannot go on.
    fn say_step(&mut self, case: &Case, step: &Step) -> Result<(), String> {
        self.say(&case.folder, &step.messages)
    }

    /// Puts the stored session of a case into the host and waits until it has planned every prompt.
    ///
    /// # Errors
    /// A fixed text for a run that cannot go on; by default, that the session cannot do this.
    fn say_records(
        &mut self,
        _case: &Case,
        _lines: &[String],
        _session: &str,
    ) -> Result<(), String> {
        Err("this check cannot play stored sessions".into())
    }

    /// Puts `facts` into the memory before the first message.
    ///
    /// # Errors
    /// A fixed text for a run that cannot go on.
    fn seed(&mut self, _facts: &[Fact]) -> Result<(), String> {
        Ok(())
    }

    /// The memory the person sees.
    ///
    /// # Errors
    /// A fixed text for a run that cannot go on.
    fn memory(&mut self) -> Result<Vec<Held>, String>;

    /// What the planner spent in this session so far.
    fn planner_tokens(&mut self) -> Tokens;
}

/// Where the sessions come from: one for each case, clean.
pub trait Sessions {
    /// # Errors
    /// A fixed text for a run that cannot go on.
    fn open(&mut self, case: &Case) -> Result<Box<dyn Session>, String>;
}

/// The judge's model, which counts what it spends.
pub trait Judging: judge::Model {
    fn used(&self) -> Tokens;
}

/// The words of the verdict.
pub const GOOD: &str = "good enough";
pub const NOT_GOOD: &str = "not good enough";

/// Runs `cases` and gives each line to `emit`, which answers `false` when nobody reads any more
/// (the run stops then). Returns the verdict, or `None` when the run ended early.
pub fn run(
    sessions: &mut dyn Sessions,
    judging: &mut dyn Judging,
    cases: &[Case],
    emit: &mut dyn FnMut(Value) -> bool,
) -> Option<bool> {
    // The types the cases speak of are the ones the run scores.
    let scored: BTreeSet<String> = cases.iter().flat_map(Case::covers).collect();
    if !emit(json!({ "checks": scored })) {
        return None;
    }
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    let mut no_verdict = 0;
    let mut planner = Tokens::default();
    for (done, case) in cases.iter().enumerate() {
        let session = sessions.open(case);
        let ran = session.and_then(|mut session| {
            let n = run_case(case, session.as_mut(), judging, &mut counts)?;
            Ok((n, session.planner_tokens()))
        });
        match ran {
            Ok((n, tokens)) => {
                no_verdict += n;
                planner = planner.plus(tokens);
            }
            Err(message) => {
                emit(json!({ "error": message }));
                return None;
            }
        }
        let line = json!({ "case": { "name": case.name, "done": done + 1, "of": cases.len() } });
        if !emit(line) {
            return None;
        }
    }
    let mut total = Count::default();
    let mut good = true;
    for (kind, count) in &counts {
        total.right += count.right;
        total.said += count.said;
        total.wanted += count.wanted;
        let meets = count.meets(judge::LEVEL);
        good &= meets;
        let line = json!({ "check": {
            "name": kind,
            "result": if meets { "works" } else { "under the level" },
            "precision": round(count.precision()),
            "recall": round(count.recall()),
            "right": count.right, "said": count.said, "wanted": count.wanted,
        } });
        if !emit(line) {
            return None;
        }
    }
    let judge_tokens = judging.used();
    let all = planner.plus(judge_tokens);
    // A judge call that gave no verdict is never a pass.
    good &= no_verdict == 0;
    let verdict = if good { GOOD } else { NOT_GOOD };
    emit(json!({
        "result": verdict,
        "level": judge::LEVEL,
        "precision": round(total.precision()),
        "recall": round(total.recall()),
        "no_verdict": no_verdict,
        "tokens": {
            "planner": planner.to_json(),
            "judge": judge_tokens.to_json(),
            "in": all.prompt,
            "out": all.answer,
        },
        "text": format!(
            "{verdict}: {} tokens in, {} out in {} model calls{}",
            all.prompt,
            all.answer,
            all.calls,
            if no_verdict > 0 {
                format!("; {no_verdict} answers of the judge could not be read")
            } else {
                String::new()
            }
        ),
    }));
    Some(good)
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Runs one case in `session` and scores it into `counts`; the number of judge calls that gave no
/// verdict.
fn run_case(
    case: &Case,
    session: &mut dyn Session,
    judging: &mut dyn Judging,
    counts: &mut BTreeMap<String, Count>,
) -> Result<usize, String> {
    let mut no_verdict = 0;
    let scored = case.covers();
    let held_now = |session: &mut dyn Session| -> Result<Vec<Held>, String> {
        Ok(session
            .memory()?
            .into_iter()
            .filter(|h| scored.contains(&h.kind))
            .collect())
    };
    if !case.profile.is_empty() {
        session.seed(&case.profile)?;
    }
    if let Some(records) = &case.records {
        let text = std::fs::read_to_string(&records.file)
            .map_err(|e| format!("{}: {}", records.file, e.kind()))?;
        let (lines, id) = records_lines(&text, records.user_only)?;
        session.say_records(case, &lines, &id)?;
    }
    for step in &case.steps {
        session.say_step(case, step)?;
        if !step.absent.is_empty() {
            // What the memory must not hold yet: a held one counts against the precision.
            let held = held_now(session)?;
            let wanted: Vec<Wanted> = step
                .absent
                .iter()
                .map(|e| Wanted {
                    kind: e.kind.clone(),
                    value: e.value.clone(),
                    forbidden: true,
                    details: Vec::new(),
                })
                .collect();
            let outcome = judge::judge(judging, &held, &wanted);
            no_verdict += outcome.no_verdict;
            for note in outcome
                .extra
                .iter()
                .filter(|n| n.reason.starts_with("the case forbids"))
            {
                let kind = note.what.split(' ').next().unwrap_or_default();
                counts.entry(kind.to_owned()).or_default().said += 1;
            }
        }
    }
    let held = held_now(session)?;
    let wanted = case.wanted();
    let outcome = judge::judge(judging, &held, &wanted);
    no_verdict += outcome.no_verdict;
    judge::score(counts, &outcome, &held, &wanted);
    Ok(no_verdict)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = concat!(
        r#"{"kind":"mark","tool":"claude-code","session":"s-1","time":"2026-01-01T10:00:00Z","folder":"/w/p"}"#,
        "\n",
        r#"{"kind":"turn","tool":"claude-code","session":"s-1","time":"2026-01-01T10:00:01Z","folder":"/w/p","role":"user","author":"person","text":"open the Portal"}"#,
        "\n",
        r#"{"kind":"turn","tool":"claude-code","session":"s-1","time":"2026-01-01T10:00:02Z","folder":"/w/p","role":"assistant","author":"unknown","text":"ok"}"#,
        "\n",
        r#"{"kind":"mark","tool":"claude-code","session":"s-1","time":"2026-01-01T10:00:03Z","folder":"/w/p","tools":["Bash"]}"#,
        "\n",
    );

    #[test]
    fn a_stored_session_is_kept_whole_or_as_what_the_person_typed() {
        let (all, id) = records_lines(SESSION, false).unwrap();
        assert_eq!((all.len(), id.as_str()), (4, "s-1"));
        let (typed, _) = records_lines(SESSION, true).unwrap();
        assert_eq!(typed.len(), 1);
        assert!(typed[0].contains("open the Portal"));
    }

    #[test]
    fn a_line_that_is_no_record_is_refused_without_its_text() {
        let err = records_lines("{\"kind\":\"x\",\"text\":\"secret\"}", false).unwrap_err();
        assert!(!err.contains("secret"), "{err}");
        assert!(records_lines("not json", false).is_err());
        assert!(records_lines("", false).is_err());
    }

    #[test]
    fn a_case_of_records_has_no_steps_and_keeps_deny_unknown_fields() {
        let case: Case = serde_json::from_str(
            r#"{"name":"n","folder":"/f","records":{"file":"a.jsonl","user_only":true},"expect":[]}"#,
        )
        .unwrap();
        assert!(case.steps.is_empty() && case.records.is_some_and(|r| r.user_only));
        assert!(
            serde_json::from_str::<Case>(
                r#"{"name":"n","folder":"/f","records":{"file":"a","other":1},"expect":[]}"#
            )
            .is_err()
        );
    }
}
