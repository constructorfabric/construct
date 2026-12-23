//! What a backfill costs: the usage it reports, and the estimate that goes before it.
//!
//! Everything here is a count: calls, tokens and dollars at API rates, never a text. The estimate
//! is the prompts to send times an average per prompt. Until a backfill has run on this machine
//! the average is [`DEFAULT`], measured on one person's history; after it, it is the average of
//! the backfills that ran here, kept in a file of the manager's directory.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::spend::Used;

const FILE: &str = "backfill-cost.json";

/// The planner's use per prompt in a measured run: 126 prompts took 2.6 to 3.2M tokens in, 33 to
/// 83k out and 6.2 to 8.6 dollars on Claude Code (about two planner calls for each prompt).
const DEFAULT: PerPrompt = PerPrompt {
    prompt: 24_000.0,
    answer: 450.0,
    usd: Some(0.06),
    measured: false,
};

/// The totals of the backfills that ran here.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Average {
    /// Prompts the backfills tried, sent or failed.
    prompts: u64,
    prompt: u64,
    answer: u64,
    usd: f64,
    /// Prompts of the backfills whose calls all had a price.
    priced_prompts: u64,
}

struct PerPrompt {
    prompt: f64,
    answer: f64,
    usd: Option<f64>,
    measured: bool,
}

impl Average {
    pub(super) fn load(dir: &Path) -> Self {
        fs::read_to_string(path(dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Adds a backfill that tried `prompts` and used `used`, and keeps the file.
    pub(super) fn record(&mut self, dir: &Path, prompts: u64, used: Used) {
        if prompts == 0 {
            return;
        }
        self.prompts += prompts;
        self.prompt += used.prompt;
        self.answer += used.answer;
        if used.unpriced == 0 {
            self.usd += used.usd;
            self.priced_prompts += prompts;
        }
        if let Ok(text) = serde_json::to_string(self) {
            // Through a temporary file, so a crash leaves the old file whole. A file that cannot be
            // written leaves the average of this run of the agent only.
            let tmp = dir.join(format!("{FILE}.tmp"));
            if fs::write(&tmp, text).is_ok() {
                let _ = fs::rename(&tmp, path(dir));
            }
        }
    }

    #[allow(clippy::cast_precision_loss)] // counts far below 2^52
    fn per_prompt(&self) -> PerPrompt {
        if self.prompts == 0 {
            return DEFAULT;
        }
        let each = |total: u64| total as f64 / self.prompts as f64;
        PerPrompt {
            prompt: each(self.prompt),
            answer: each(self.answer),
            usd: (self.priced_prompts > 0).then(|| self.usd / self.priced_prompts as f64),
            measured: true,
        }
    }

    /// The estimate for `prompts` more prompts: marked as an estimate, with the basis it rests on.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )] // non-negative averages times a count, rounded to whole tokens
    pub(super) fn estimate(&self, prompts: u64) -> Value {
        let each = self.per_prompt();
        let n = prompts as f64;
        json!({
            "estimate": true,
            "basis": if each.measured { "measured" } else { "default" },
            "prompts": prompts,
            "in": (each.prompt * n).round() as u64,
            "out": (each.answer * n).round() as u64,
            "usd": each.usd.map(|usd| round_usd(usd * n)),
        })
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn round_usd(usd: f64) -> f64 {
    (usd * 10_000.0).round() / 10_000.0
}

/// The `used` part of `status`.
pub(super) fn used_json(used: Used) -> Value {
    json!({
        "calls": used.calls,
        "in": used.prompt,
        "out": used.answer,
        "usd": round_usd(used.usd),
        "unpriced_calls": used.unpriced,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_estimate_is_the_prompts_times_the_average_of_the_runs_so_far() {
        let dir = std::env::temp_dir().join(format!("cb-cost-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut average = Average::load(&dir);
        let first = average.estimate(100);
        assert_eq!(first["basis"], "default");
        assert_eq!(first["in"], 2_400_000);
        assert_eq!(first["estimate"], true);
        let used = Used {
            calls: 8,
            prompt: 40_000,
            answer: 400,
            usd: 0.2,
            unpriced: 0,
        };
        average.record(&dir, 4, used);
        let again = Average::load(&dir).estimate(10);
        assert_eq!(again["basis"], "measured");
        assert_eq!(again["in"], 100_000);
        assert_eq!(again["out"], 1_000);
        assert_eq!(again["usd"], 0.5);
        let _ = fs::remove_dir_all(&dir);
    }
}
