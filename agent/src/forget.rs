//! Forgetting what was read where the person no longer allows reading: the kept window texts, the
//! queued ones, the suggestions found in them and the lines gathered to be sent to the host.

use std::sync::Arc;

use crate::screen_records::ScreenRecords;
use crate::screen_text::ScreenTexts;
use crate::settings::Settings;
use crate::suggest::Suggester;

/// Deletes the kept window texts, drops the queued ones and the gathered lines, and dismisses the
/// suggestions whose window the allowed reads of `settings` do not cover. A text is never logged.
pub fn forget_unallowed(
    settings: &Settings,
    texts: Option<&ScreenTexts>,
    suggest: Option<&Suggester>,
    records: Option<&ScreenRecords>,
) {
    if let Some(texts) = texts
        && texts.forget(|read| settings.permits_text(read)).is_err()
    {
        eprintln!("could not forget the window texts that are no longer allowed");
    }
    if let Some(suggest) = suggest {
        suggest.forget_unallowed_places();
    }
    if let Some(records) = records {
        records.forget_unallowed_places();
    }
}

/// Forgets once now, and again after every change of the allowed reads in `settings`.
pub fn keep_forgetting(
    settings: &Settings,
    texts: Option<ScreenTexts>,
    suggest: Option<Suggester>,
    records: Option<ScreenRecords>,
) {
    let own = settings.clone();
    let forget = Arc::new(move || {
        forget_unallowed(&own, texts.as_ref(), suggest.as_ref(), records.as_ref());
    });
    settings.set_reads_observer(forget.clone());
    forget();
}
