//! How long the feedback is kept: the parts that say who sent it go first.

use std::time::Duration;

use serde::Deserialize;
use time::OffsetDateTime;

use super::repository::FeedbackRepository;

/// A hundred years: far below the overflow of `now - days`.
const MAX_DAYS: u32 = 36_500;

/// A day: a longer pause would keep the data noticeably longer than configured.
const MAX_CLEANUP_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// The configuration of the `feedback` gear. In each period, `0` means no limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FeedbackConfig {
    /// Days until the screenshot is removed; the rest of the feedback stays.
    pub screenshot_days: u32,
    /// Days until the name and the email are removed; the rest of the feedback stays.
    pub contact_days: u32,
    /// Days until the whole feedback is deleted.
    pub feedback_days: u32,
    /// Seconds between two cleanups; the first one runs when the service starts.
    pub cleanup_interval_secs: u64,
}

impl Default for FeedbackConfig {
    fn default() -> Self {
        Self {
            screenshot_days: 90,
            contact_days: 365,
            feedback_days: 0,
            cleanup_interval_secs: 60 * 60,
        }
    }
}

impl FeedbackConfig {
    pub fn validate(&self) -> anyhow::Result<()> {
        for (key, days) in [
            ("screenshot_days", self.screenshot_days),
            ("contact_days", self.contact_days),
            ("feedback_days", self.feedback_days),
        ] {
            anyhow::ensure!(days <= MAX_DAYS, "{key} must be at most {MAX_DAYS}: {days}");
        }
        anyhow::ensure!(
            (1..=MAX_CLEANUP_INTERVAL_SECS).contains(&self.cleanup_interval_secs),
            "cleanup_interval_secs must be from 1 to {MAX_CLEANUP_INTERVAL_SECS}: {}",
            self.cleanup_interval_secs
        );
        Ok(())
    }

    pub const fn cleanup_interval(&self) -> Duration {
        Duration::from_secs(self.cleanup_interval_secs)
    }
}

/// The moment before which data kept for `days` is too old; `None` when it is kept without limit.
fn cutoff(now: OffsetDateTime, days: u32) -> Option<OffsetDateTime> {
    (days > 0).then(|| now - time::Duration::days(i64::from(days)))
}

/// Removes everything past its period. What fails is logged and tried again by the next cleanup;
/// it does not hold back the rest.
pub async fn clean_up(repository: &FeedbackRepository, config: &FeedbackConfig) {
    let now = OffsetDateTime::now_utc();
    if let Some(before) = cutoff(now, config.feedback_days) {
        report("feedback", repository.delete_before(before).await);
    }
    if let Some(before) = cutoff(now, config.screenshot_days) {
        report(
            "screenshots",
            repository.remove_screenshots_before(before).await,
        );
    }
    if let Some(before) = cutoff(now, config.contact_days) {
        report(
            "names and emails",
            repository.remove_contacts_before(before).await,
        );
    }
}

/// Logs how many feedbacks a cleanup changed, never what they held.
fn report(what: &str, result: anyhow::Result<u64>) {
    match result {
        Ok(0) => {}
        Ok(count) => tracing::info!(what, count, "removed what is past its retention period"),
        Err(error) => tracing::error!(what, %error, "the retention cleanup failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_valid_and_keep_the_text() {
        let config = FeedbackConfig::default();
        assert!(config.validate().is_ok());
        assert_eq!(
            (
                config.screenshot_days,
                config.contact_days,
                config.feedback_days
            ),
            (90, 365, 0)
        );
    }

    #[test]
    fn a_value_out_of_range_is_refused() {
        let good = FeedbackConfig::default();
        for bad in [
            FeedbackConfig {
                screenshot_days: MAX_DAYS + 1,
                ..good
            },
            FeedbackConfig {
                contact_days: MAX_DAYS + 1,
                ..good
            },
            FeedbackConfig {
                feedback_days: u32::MAX,
                ..good
            },
            FeedbackConfig {
                cleanup_interval_secs: 0,
                ..good
            },
            FeedbackConfig {
                cleanup_interval_secs: MAX_CLEANUP_INTERVAL_SECS + 1,
                ..good
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn zero_days_is_no_limit() {
        let now = OffsetDateTime::now_utc();
        assert_eq!(cutoff(now, 0), None);
        assert_eq!(cutoff(now, 90), Some(now - time::Duration::days(90)));
        assert!(cutoff(now, MAX_DAYS).is_some());
    }
}
