//! The texts read from the windows, kept in the record store as the source
//! [`SCREEN_TEXT`](connectors::SCREEN_TEXT): the records of a UTC day are one file,
//! `records/screen-text/<day>.jsonl`. A text is not logged and not put in an error.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use connectors::{Record, SCREEN_TEXT, ScreenText};

use crate::erase::OwnStore;
use crate::records::{FileSink, Sink};
use crate::sync::lock;

/// Told of every text the store has kept, and of every read that has no new text to keep (a
/// window whose text is the one kept already, or has none), whose `text` is then empty: the
/// place and the time only. It must not block.
pub type Observer = Arc<dyn Fn(&ScreenText) + Send + Sync>;

/// The store of the window texts. Clones are the same store.
#[derive(Clone)]
pub struct ScreenTexts {
    sink: Arc<Mutex<FileSink>>,
    /// How many times the data was erased, so that a reader that remembers texts can forget them.
    erased: Arc<AtomicU64>,
    /// How many times the store was erased as a whole; a forget does not count.
    wiped: Arc<AtomicU64>,
    observer: Arc<OnceLock<Observer>>,
}

impl ScreenTexts {
    /// A store under `data_dir`. Nothing is created until the first text is kept.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self {
            sink: Arc::new(Mutex::new(FileSink::new(data_dir))),
            erased: Arc::new(AtomicU64::new(0)),
            wiped: Arc::new(AtomicU64::new(0)),
            observer: Arc::new(OnceLock::new()),
        }
    }

    /// Tells `observer` of every text this store keeps from now on, once the text is on the disk,
    /// and of every [`Self::present`] mark, whose text is empty. Set once, for all clones; a
    /// second call does nothing.
    pub fn set_observer(&self, observer: Observer) {
        let _ = self.observer.set(observer);
    }

    /// Tells the observer that the person is in the window `read` names at its time, with no
    /// text kept: nothing is written, and `read.text` is dropped. For a window whose text is the
    /// one already kept, which is no new record but still shows where the person is.
    pub fn present(&self, mut read: ScreenText) {
        read.text.clear();
        if let Some(observer) = self.observer.get() {
            observer(&read);
        }
    }

    /// How many times the texts were erased since this store was made.
    #[must_use]
    pub fn erasures(&self) -> u64 {
        self.erased.load(Ordering::SeqCst)
    }

    /// How many times the store was erased as a whole since it was made: unlike
    /// [`Self::erasures`], a [`Self::forget`] does not count.
    #[must_use]
    pub fn wipes(&self) -> u64 {
        self.wiped.load(Ordering::SeqCst)
    }

    /// Keeps one text, on the disk when this returns, in the file of its day.
    ///
    /// # Errors
    /// Fails when the record could not be written. The error holds no text.
    pub fn keep(&self, read: ScreenText) -> io::Result<()> {
        let day = read.day().to_owned();
        let record = Record::ScreenText(read);
        {
            let mut sink = lock(&self.sink);
            Sink::append(&mut *sink, &record)?;
            sink.flush_session(SCREEN_TEXT, &day)?;
        }
        // Told after the file is written and with the store unlocked: a text that was not kept is
        // not told, and an observer cannot hold up the next write.
        if let (Some(observer), Record::ScreenText(read)) = (self.observer.get(), &record) {
            observer(read);
        }
        Ok(())
    }

    /// Deletes the kept texts `allowed` refuses, from every day's file, and returns how many went.
    /// The store is locked meanwhile, so a text that is being kept is either in the file before
    /// it is rewritten or kept after, never lost half way.
    ///
    /// # Errors
    /// Fails when a file cannot be read or replaced.
    pub fn forget(&self, allowed: impl Fn(&ScreenText) -> bool) -> io::Result<usize> {
        let removed = lock(&self.sink).retain_records(SCREEN_TEXT, |record| match record {
            Record::ScreenText(read) => allowed(read),
            _ => true,
        })?;
        // A reader that remembers the last text of a window lets it go, or a window read again
        // after it is allowed again would not be kept while its text stays the same.
        if removed > 0 {
            self.erased.fetch_add(1, Ordering::SeqCst);
        }
        Ok(removed)
    }

    /// The texts of `day` (`YYYY-MM-DD`, UTC) in the order they were kept; none when the day has
    /// none. A torn line is skipped.
    ///
    /// # Errors
    /// Fails when the file cannot be read.
    pub fn day(&self, day: &str) -> io::Result<Vec<ScreenText>> {
        Ok(lock(&self.sink)
            .read_session(SCREEN_TEXT, day)?
            .into_iter()
            .filter_map(|record| match record {
                Record::ScreenText(read) => Some(read),
                _ => None,
            })
            .collect())
    }
}

impl OwnStore for ScreenTexts {
    fn name(&self) -> &'static str {
        "the texts read from the windows"
    }

    fn erase(&self) -> Result<(), String> {
        // The sink is locked while the folder goes, so a text that is being kept is either in the
        // folder before it is removed or kept after, never half of each.
        let removed = lock(&self.sink)
            .delete_source(SCREEN_TEXT)
            .map_err(|_| "the window text files could not be removed".to_owned());
        self.erased.fetch_add(1, Ordering::SeqCst);
        self.wiped.fetch_add(1, Ordering::SeqCst);
        removed
    }
}
