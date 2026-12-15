//! Switches collection back on when the time a pause was set for has come.

use crate::settings::{Settings, Update};
use std::time::Duration;
use time::OffsetDateTime;

/// How often the resume time is looked at.
const CHECK_EVERY: Duration = Duration::from_secs(10);

/// Switches collection on through `apply` when the pause has run out at `now`. A refusal keeps the
/// resume time, is told by the settings answer, and is tried again at the next call. The switch
/// carries the resume time it ends, so a pause changed after it was found due (switched off again,
/// given a new time, or switched off by an erasure) stays as it is.
pub fn resume_once(
    settings: &Settings,
    apply: &dyn Fn(Update) -> Result<(), String>,
    now: OffsetDateTime,
) {
    let Some(expected) = settings.resume_due(now) else {
        return;
    };
    match apply(Update::resume(expected, now)) {
        Ok(()) => {
            settings.note_resume_refused(None);
            if settings.collection().enabled {
                eprintln!("resume: collection is on again");
            } else {
                eprintln!("resume: the pause changed meanwhile; it stays as it is now");
            }
        }
        Err(reason) => {
            // Logged once per distinct reason: the retry runs every few seconds.
            if settings.resume_refused().as_deref() != Some(reason.as_str()) {
                eprintln!("resume: not yet: {reason}");
            }
            settings.note_resume_refused(Some(reason));
        }
    }
}

/// Checks at once and then every 10 seconds, on a thread of its own, whether a timed pause has
/// run out. `apply` must be the path that guards switching collection on.
pub fn spawn(settings: Settings, apply: impl Fn(Update) -> Result<(), String> + Send + 'static) {
    let started = std::thread::Builder::new()
        .name("resume".into())
        .spawn(move || {
            loop {
                resume_once(&settings, &apply, OffsetDateTime::now_utc());
                std::thread::sleep(CHECK_EVERY);
            }
        });
    if let Err(e) = started {
        eprintln!("resume: could not start: {}", e.kind());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::settings::Update;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb-resume-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Settings answered and paused for an hour; the time it will resume at.
    fn paused(dir: &std::path::Path) -> (Settings, OffsetDateTime) {
        let s = Settings::open(dir).unwrap();
        s.apply(Update::parse(r#"{"answered":true}"#).unwrap())
            .unwrap();
        let at = (OffsetDateTime::now_utc() + time::Duration::hours(1))
            .replace_nanosecond(0)
            .unwrap();
        let line = format!(
            r#"{{"collection":{{"enabled":false,"resume_at":"{}"}}}}"#,
            at.format(&Rfc3339).unwrap()
        );
        s.apply(Update::parse(&line).unwrap()).unwrap();
        (s, at)
    }

    const REASON: &str = "collection stays off: the Construct host is not ready yet";

    #[test]
    fn nothing_happens_before_the_time() {
        let dir = scratch("early");
        let (s, at) = paused(&dir);
        let calls = RefCell::new(0);
        let apply = |_: Update| {
            *calls.borrow_mut() += 1;
            Ok(())
        };
        resume_once(&s, &apply, at - time::Duration::seconds(1));
        assert_eq!(*calls.borrow(), 0);
        assert!(s.collection().resume_at.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_due_time_switches_collection_on_through_apply() {
        let dir = scratch("due");
        let (s, at) = paused(&dir);
        let got = RefCell::new(Vec::new());
        let apply = |u: Update| {
            got.borrow_mut().push(u.turns_collection_on());
            s.apply(u).map_err(|e| e.as_str().to_owned())
        };
        resume_once(&s, &apply, at);
        assert_eq!(*got.borrow(), vec![true]);
        assert!(s.collection().enabled);
        assert_eq!(s.collection().resume_at, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_plain_pause_that_lands_before_the_resume_is_kept() {
        let dir = scratch("plain-first");
        let (s, at) = paused(&dir);
        let apply = |u: Update| {
            s.apply(Update::parse(r#"{"collection":{"enabled":false}}"#).unwrap())
                .unwrap();
            s.apply(u).map_err(|e| e.as_str().to_owned())
        };
        resume_once(&s, &apply, at);
        assert!(!s.collection().enabled);
        assert_eq!(s.collection().resume_at, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_timed_pause_that_lands_before_the_resume_is_kept() {
        let dir = scratch("timed-first");
        let (s, at) = paused(&dir);
        let newer = at + time::Duration::hours(1);
        let line = format!(
            r#"{{"collection":{{"enabled":false,"resume_at":"{}"}}}}"#,
            newer.format(&Rfc3339).unwrap()
        );
        let apply = |u: Update| {
            s.apply(Update::parse(&line).unwrap()).unwrap();
            s.apply(u).map_err(|e| e.as_str().to_owned())
        };
        resume_once(&s, &apply, at);
        assert!(!s.collection().enabled);
        assert_eq!(s.collection().resume_at, Some(newer));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_refused_resume_keeps_the_time_and_tells_why() {
        let dir = scratch("refused");
        let (s, at) = paused(&dir);
        let apply = |_: Update| Err(REASON.to_owned());
        resume_once(&s, &apply, at);
        assert!(!s.collection().enabled);
        assert!(s.collection().resume_at.is_some());
        assert_eq!(s.resume_refused().as_deref(), Some(REASON));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resumes_after_refusals_once_allowed() {
        let dir = scratch("retry");
        let (s, at) = paused(&dir);
        let calls = RefCell::new(0);
        let apply = |u: Update| {
            *calls.borrow_mut() += 1;
            if *calls.borrow() <= 2 {
                Err(REASON.to_owned())
            } else {
                s.apply(u).map_err(|e| e.as_str().to_owned())
            }
        };
        for _ in 0..3 {
            resume_once(&s, &apply, at);
        }
        assert!(s.collection().enabled);
        assert_eq!(s.resume_refused(), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
