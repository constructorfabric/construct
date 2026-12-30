//! What a setup run takes: the range that is told before it starts, who pays for it, and what it
//! has used.
//!
//! The range is worked out from what the run is going to read (the calls and the text of
//! [`session_notes::ahead`]), with no call of a model. How long a call takes and what it costs are
//! not known before it is made, so both ends are given, far apart on purpose. They rest on whole
//! setups with Sonnet reading and Opus building the dashboard, which the tests below hold.
//!
//! More text has more patterns and facts, so what comes after the reading grows with the batches:
//! a call for each group of patterns, the dashboard from the notes, and the calls that write each
//! fact to the profile. The log line of a run that ends has its sizes, so that these numbers can be
//! drawn closer.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::ClaudeModelName;
use crate::session_notes::{Ahead, ROUND};
use crate::spend::Used;

/// How long one call that reads sessions takes, in seconds, with its share of what comes after the
/// reading.
const CALL_SECONDS: Range = Range(20.0, 90.0);
/// How many calls run at once on Claude Code (see `claude_model`).
const CLAUDE_AT_ONCE: f64 = 2.0;
/// What a full call costs on Opus, in dollars: its text, the list of the guesses, and an answer with
/// the notes and the guesses.
const TEXT_USD: Range = Range(0.2, 0.6);
/// The bytes of text [`TEXT_USD`] is for.
const TEXT_BYTES: f64 = 100_000.0;
/// What comes after the reading, whatever was read: the profile, the dashboard and the writing of
/// the facts to the profile.
const BUILD_MINUTES: Range = Range(2.0, 10.0);
const BUILD_USD: Range = Range(0.3, 3.0);
const BUILD_TOKENS: Range = Range(100_000.0, 800_000.0);
/// What each batch that is read adds to it: its patterns, its notes in the dashboard's session and
/// its facts. The minutes need no more: [`CALL_SECONDS`] has them.
const BATCH_USD: Range = Range(0.05, 0.2);
const BATCH_TOKENS: Range = Range(35_000.0, 150_000.0);
/// How many bytes of text a token is, the most and the least.
const TOKEN_BYTES: Range = Range(4.5, 3.0);
/// The most tokens the list of the guesses adds to a call.
const GUESSES_TOKENS: f64 = 10_000.0;

/// The low and the high end of what is told.
#[derive(Clone, Copy)]
struct Range(f64, f64);

impl Range {
    fn times(self, n: f64) -> Self {
        Self(self.0 * n, self.1 * n)
    }

    fn plus(self, other: Self) -> Self {
        Self(self.0 + other.0, self.1 + other.1)
    }

    /// Whole numbers, never narrower than the range, and never nothing at the low end.
    fn to_json(self) -> Value {
        json!({ "low": self.0.floor().max(1.0), "high": self.1.ceil() })
    }
}

/// What answers the calls that read the sessions.
#[derive(Clone, Copy, Debug)]
pub(super) enum Runner {
    /// Claude Code, on this model.
    Claude(ClaudeModelName),
    /// The person's own model: an address that says how many tokens a call took and not what they
    /// cost.
    Own,
}

/// The price of a model against Opus, the least and the most: the alias of a model is its latest,
/// or the one the person's Claude Code knows.
fn against_opus(model: ClaudeModelName) -> Range {
    match model {
        ClaudeModelName::Opus => Range(1.0, 1.0),
        ClaudeModelName::Sonnet => Range(0.4, 0.6),
        ClaudeModelName::Haiku => Range(0.025, 0.25),
    }
}

/// The calls, the minutes, the tokens and the dollars of a run that has `left` to read.
#[allow(clippy::cast_precision_loss)] // counts far below 2^52
pub(super) fn estimate(left: Ahead, runner: Runner) -> Value {
    // One call for each batch, which gives the notes and the guesses.
    let calls = left.batches;
    let batches = calls as f64;
    let bytes = left.bytes as f64;
    let Range(quick, slow) = CALL_SECONDS.times(batches / 60.0);
    let (minutes, usd) = match runner {
        Runner::Claude(model) => {
            let Range(least, most) = against_opus(model);
            let Range(low, high) = TEXT_USD.times(bytes / TEXT_BYTES);
            (
                Range(quick, slow).times(1.0 / CLAUDE_AT_ONCE),
                Some(
                    Range(low * least, high * most)
                        .plus(BUILD_USD)
                        .plus(BATCH_USD.times(batches)),
                ),
            )
        }
        // A round of calls runs together, unless the address holds them back.
        Runner::Own => (Range(quick / ROUND as f64, slow / CLAUDE_AT_ONCE), None),
    };
    let tokens = Range(
        bytes / TOKEN_BYTES.0,
        bytes / TOKEN_BYTES.1 + batches * GUESSES_TOKENS,
    );
    json!({
        "calls": calls,
        "minutes": minutes.plus(BUILD_MINUTES).to_json(),
        "usd": usd.map(Range::to_json),
        "tokens": tokens.plus(BUILD_TOKENS).plus(BATCH_TOKENS.times(batches)).to_json(),
    })
}

/// Who pays for what a run uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Payer {
    /// A Claude subscription: the run takes from its limits. The name of the plan.
    Plan(String),
    /// Claude Code with an API key or another provider: each call is paid for.
    Key,
    /// Claude Code, which does not say how the person is signed in.
    Account,
    /// The person's own model, at the prices of its provider.
    Model,
}

impl Payer {
    /// Adds who pays to `reply`.
    pub(super) fn tell(&self, reply: &mut Value) {
        reply["pays"] = match self {
            Self::Plan(name) => {
                reply["plan"] = name.as_str().into();
                "plan"
            }
            Self::Key => "key",
            Self::Account => "account",
            Self::Model => "model",
        }
        .into();
    }
}

/// What a run has used, over all its pauses.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Spent {
    pub(super) used: Used,
    /// How long the run was at work.
    pub(super) seconds: u64,
    pub(super) payer: Option<Payer>,
}

impl Spent {
    /// The `used` part of the status. The dollars are left out when a call had no price: the sum
    /// of the others would be told as the whole.
    pub(super) fn to_json(&self) -> Value {
        let used = &self.used;
        let mut reply = json!({
            "calls": used.calls,
            "in": used.prompt,
            "out": used.answer,
            "usd": (used.unpriced == 0).then_some(used.usd),
            "seconds": self.seconds,
        });
        if let Some(payer) = &self.payer {
            payer.tell(&mut reply);
        }
        reply
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const REAL: Ahead = Ahead {
        batches: 60,
        bytes: 6_000_000,
    };

    fn ends(value: &Value) -> (f64, f64) {
        (
            value["low"].as_f64().unwrap(),
            value["high"].as_f64().unwrap(),
        )
    }

    /// Whole setups of real sessions, with the real host: the batches, the bytes, and the minutes,
    /// the dollars and the tokens they took. The smallest was measured before the text of the
    /// sessions was sent once, which could only make it less.
    #[test]
    fn the_range_holds_the_setups_that_were_measured() {
        for (batches, bytes, minutes, usd, tokens) in [
            (1, 9_928, 2.7, None, 319_308.0),
            (6, 398_902, 6.6, Some(2.58), 949_080.0),
            (6, 398_902, 6.7, Some(2.93), 1_187_392.0),
            (45, 3_496_494, 25.1, Some(10.72), 4_419_643.0),
            (32, 2_762_854, 24.8, Some(9.91), 4_198_206.0),
        ] {
            let left = Ahead { batches, bytes };
            let told = estimate(left, Runner::Claude(ClaudeModelName::Sonnet));
            assert_eq!(told["calls"], batches);
            for (what, took) in [
                ("minutes", Some(minutes)),
                ("usd", usd),
                ("tokens", Some(tokens)),
            ] {
                let Some(took) = took else { continue };
                let (low, high) = ends(&told[what]);
                assert!(low < took && took < high, "{what}: {took} {told}");
            }
        }
    }

    /// A range that holds everything says nothing: the high end is what a person decides on.
    #[test]
    fn the_high_end_is_at_most_six_times_the_low_one_for_a_real_history() {
        for (batches, bytes) in [(6, 398_902), (45, 3_496_494)] {
            let left = Ahead { batches, bytes };
            let told = estimate(left, Runner::Claude(ClaudeModelName::Sonnet));
            let (low, high) = ends(&told["tokens"]);
            assert!(high <= 6.0 * low, "{told}");
        }
    }

    #[test]
    fn less_text_takes_less_and_a_cheaper_model_costs_less() {
        let opus = Runner::Claude(ClaudeModelName::Opus);
        let small = Ahead {
            batches: 1,
            bytes: 20_000,
        };
        let (whole, little, nothing) = (
            estimate(REAL, opus),
            estimate(small, opus),
            estimate(Ahead::default(), opus),
        );
        for what in ["minutes", "usd", "tokens"] {
            assert!(ends(&whole[what]).1 > ends(&little[what]).1, "{what}");
            assert!(ends(&little[what]).1 >= ends(&nothing[what]).1, "{what}");
            // The dashboard is built however little there is to read.
            assert!(ends(&nothing[what]).1 > ends(&nothing[what]).0, "{what}");
        }
        for cheaper in [ClaudeModelName::Sonnet, ClaudeModelName::Haiku] {
            let told = estimate(REAL, Runner::Claude(cheaper));
            assert!(ends(&told["usd"]).1 < ends(&whole["usd"]).1, "{cheaper:?}");
        }
    }

    #[test]
    fn a_model_with_no_known_price_gets_tokens_and_no_dollars() {
        let told = estimate(REAL, Runner::Own);
        assert!(told["usd"].is_null(), "{told}");
        assert!(ends(&told["tokens"]).0 > 1_000_000.0, "{told}");
        // Its calls of a round run together, Claude Code's two at a time.
        let claude = estimate(REAL, Runner::Claude(ClaudeModelName::Opus));
        assert!(ends(&told["minutes"]).0 < ends(&claude["minutes"]).0);
    }

    #[test]
    fn a_call_without_a_price_leaves_the_run_without_one() {
        let mut spent = Spent {
            used: Used {
                calls: 2,
                usd: 1.5,
                ..Used::default()
            },
            ..Spent::default()
        };
        assert_eq!(spent.to_json()["usd"], 1.5);
        spent.used.unpriced = 1;
        assert!(spent.to_json()["usd"].is_null());
    }
}
