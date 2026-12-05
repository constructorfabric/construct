//! The texts read from the windows, kept in the record store as the source
//! [`SCREEN_TEXT`](connectors::SCREEN_TEXT): the records of a UTC day are one file,
//! `records/screen-text/<day>.jsonl`. A text is not logged and not put in an error.

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use connectors::{Record, SCREEN_TEXT, ScreenText};

use crate::erase::OwnStore;
use crate::records::{FileSink, Sink};
use crate::sync::lock;

/// The store of the window texts. Clones are the same store.
#[derive(Clone)]
pub struct ScreenTexts(Arc<Mutex<FileSink>>);

impl ScreenTexts {
    /// A store under `data_dir`. Nothing is created until the first text is kept.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self(Arc::new(Mutex::new(FileSink::new(data_dir))))
    }

    /// Keeps one text, on the disk when this returns, in the file of its day.
    ///
    /// # Errors
    /// Fails when the record could not be written. The error holds no text.
    pub fn keep(&self, read: ScreenText) -> io::Result<()> {
        let day = read.day().to_owned();
        let mut sink = lock(&self.0);
        Sink::append(&mut *sink, &Record::ScreenText(read))?;
        sink.flush_session(SCREEN_TEXT, &day)
    }
}

impl OwnStore for ScreenTexts {
    fn name(&self) -> &'static str {
        "the texts read from the windows"
    }

    fn erase(&self) -> Result<(), String> {
        // The sink is locked while the folder goes, so a text that is being kept is either in the
        // folder before it is removed or kept after, never half of each.
        lock(&self.0)
            .delete_source(SCREEN_TEXT)
            .map_err(|_| "the window text files could not be removed".to_owned())
    }
}
