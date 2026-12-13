//! What is no longer allowed to be read is forgotten at once: the texts kept from its windows,
//! the reads of them that wait to be asked about, and the suggestions seen in them.

use crate::allowed::{Allowed, Place};
use crate::screen_text::ScreenTexts;
use crate::settings::Settings;
use crate::suggest::Suggester;

/// Deletes the kept texts that `allowed` does not let stay, drops the queued reads of such
/// windows and dismisses the open and held suggestions seen in them. Either store may be absent.
/// A failure is told on stderr by its kind only: it holds no text.
pub fn forget(allowed: &Allowed, texts: Option<&ScreenTexts>, suggest: Option<&Suggester>) {
    // The queue and the suggestions first: nothing more is asked about what is going.
    if let Some(suggest) = suggest {
        let _dismissed = suggest.forget_unallowed(allowed);
    }
    if let Some(texts) = texts
        && let Err(e) = texts.forget(|read| {
            !allowed.keeps(&Place {
                application: &read.application,
                bundle_id: &read.bundle_id,
                title: &read.title,
                address: read.address.as_deref(),
                private: read.private,
            })
        })
    {
        eprintln!("screen text: not forgotten: {}", e.kind());
    }
}

/// Forgets now what the lists in `settings` do not allow, and again after every change of them.
pub fn keep_forgetting(
    settings: &Settings,
    texts: Option<&ScreenTexts>,
    suggest: Option<&Suggester>,
) {
    let (later_texts, later_suggest) = (texts.cloned(), suggest.cloned());
    settings.set_reads_observer(std::sync::Arc::new(move |allowed| {
        forget(allowed, later_texts.as_ref(), later_suggest.as_ref());
    }));
    forget(&settings.reads(), texts, suggest);
}
