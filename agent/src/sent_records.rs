//! The ledger of the screen text records sent to the host, kept to forget them there: one line
//! for each record in `records/screen-records-sent/<day>.jsonl`, the UTC day it was sent on. A line
//! names the record as the gear knows it and the window header the allowed reads judge by, and
//! never the text.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use connectors::ScreenText;
use serde::{Deserialize, Serialize};

use crate::activity::screen_time::site_of;
use crate::erase::OwnStore;
use crate::records::{
    FileSink, SENT_SOURCE, append_line, jsonl_files, private_options, read_lines, sync_dir,
};
use crate::sync::lock;

/// Where a record is on its way to being forgotten in the gear.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Forgetting {
    #[default]
    Untouched,
    /// The window is no longer allowed: the host has not yet been told to forget the record.
    Due,
    /// The host forgot the record at this time (RFC 3339, UTC) and is told once more later, for a
    /// record that was still waiting there.
    Once { at: String },
}

impl Forgetting {
    fn untouched(&self) -> bool {
        *self == Self::Untouched
    }
}

/// One record sent to the host.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentRecord {
    pub provenance: String,
    pub version: String,
    /// RFC 3339, UTC.
    pub sent_at: String,
    pub application: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bundle_id: String,
    pub title: String,
    /// The host of the window's address, as the allowed reads name a website.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub site: String,
    #[serde(default, skip_serializing_if = "Forgetting::untouched")]
    pub forgetting: Forgetting,
}

// Never prints the window header or the provenance, so that a log line or a failed assertion
// cannot leak what the person had open.
impl fmt::Debug for SentRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentRecord")
            .field("sent_at", &self.sent_at)
            .field("forgetting", &self.forgetting)
            .finish_non_exhaustive()
    }
}

impl SentRecord {
    /// The line for the record `provenance` and `version` name, sent at `sent_at`, of the window
    /// `place` describes.
    #[must_use]
    pub fn new(provenance: String, version: String, sent_at: String, place: &ScreenText) -> Self {
        Self {
            provenance,
            version,
            sent_at,
            application: place.application.clone(),
            bundle_id: place.bundle_id.clone(),
            title: place.title.clone(),
            site: place.address.as_deref().map(site_of).unwrap_or_default(),
            forgetting: Forgetting::Untouched,
        }
    }

    /// The window the record was read from, with no text: what the allowed reads judge.
    #[must_use]
    pub fn place(&self) -> ScreenText {
        ScreenText {
            time: String::new(),
            application: self.application.clone(),
            bundle_id: self.bundle_id.clone(),
            title: self.title.clone(),
            address: (!self.site.is_empty()).then(|| format!("https://{}/", self.site)),
            private: false,
            text: String::new(),
        }
    }

    fn day(&self) -> &str {
        self.sent_at.get(..10).unwrap_or(&self.sent_at)
    }

    /// What names this very line: records of one window with the same lines have one provenance,
    /// and are told apart by the time they were sent.
    #[must_use]
    pub fn key(&self) -> LineKey {
        LineKey {
            provenance: self.provenance.clone(),
            sent_at: self.sent_at.clone(),
        }
    }
}

/// Names one line of the ledger.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct LineKey {
    pub provenance: String,
    pub sent_at: String,
}

struct Inner {
    data_dir: PathBuf,
    dir: PathBuf,
    writing: Mutex<()>,
}

/// The ledger. Clones are the same ledger.
#[derive(Clone)]
pub struct SentRecords(Arc<Inner>);

impl SentRecords {
    /// A ledger under `data_dir`. Nothing is created until the first line is noted.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self(Arc::new(Inner {
            data_dir: data_dir.to_owned(),
            dir: data_dir.join("records").join(SENT_SOURCE),
            writing: Mutex::new(()),
        }))
    }

    /// Adds `record`, on the disk when this returns.
    ///
    /// # Errors
    /// Fails when the line cannot be written.
    pub fn note(&self, record: &SentRecord) -> io::Result<()> {
        let mut line = serde_json::to_vec(record).map_err(io::Error::other)?;
        line.push(b'\n');
        let path = self.0.dir.join(format!("{}.jsonl", record.day()));
        let _writing = lock(&self.0.writing);
        append_line(&self.0.data_dir, &self.0.dir, &path, &line).map(drop)
    }

    /// Every line, oldest day first.
    ///
    /// # Errors
    /// Fails when a file cannot be read.
    pub fn all(&self) -> io::Result<Vec<SentRecord>> {
        let _writing = lock(&self.0.writing);
        let mut files = jsonl_files(&self.0.dir)?;
        files.sort();
        let mut lines = Vec::new();
        for file in files {
            lines.extend(read_lines::<SentRecord>(&file)?);
        }
        Ok(lines)
    }

    /// The lines that are being forgotten.
    ///
    /// # Errors
    /// Fails when a file cannot be read.
    pub fn forgetting(&self) -> io::Result<Vec<SentRecord>> {
        let mut lines = self.all()?;
        lines.retain(|line| !line.forgetting.untouched());
        Ok(lines)
    }

    /// Takes `record` out: the record was not sent after all.
    ///
    /// # Errors
    /// Fails when a file cannot be read or replaced.
    pub fn remove(&self, record: &SentRecord) -> io::Result<()> {
        let key = record.key();
        self.rewrite(|line| (line.key() != key).then_some(line))
    }

    /// The records that have a line which is not being forgotten.
    ///
    /// # Errors
    /// Fails when a file cannot be read.
    pub fn live(&self) -> io::Result<HashSet<String>> {
        Ok(self
            .all()?
            .into_iter()
            .filter(|line| line.forgetting.untouched())
            .map(|line| line.provenance)
            .collect())
    }

    /// Marks the lines whose window `allowed` refuses as [`Forgetting::Due`], and returns them as
    /// marked. A line that is being forgotten already is not marked again.
    ///
    /// # Errors
    /// Fails when a file cannot be read or replaced.
    pub fn mark_forgetting(
        &self,
        allowed: impl Fn(&ScreenText) -> bool,
    ) -> io::Result<Vec<SentRecord>> {
        let mut marked = Vec::new();
        self.rewrite(|mut line| {
            if line.forgetting.untouched() && !allowed(&line.place()) {
                line.forgetting = Forgetting::Due;
                marked.push(line.clone());
            }
            Some(line)
        })?;
        Ok(marked)
    }

    /// Notes what a pass of forgetting did, in one write: the [`Forgetting::Due`] lines in
    /// `forgotten` were forgotten at `at` (RFC 3339, UTC), and the lines in `finished` are done
    /// with. A line that is not being forgotten is never finished.
    ///
    /// # Errors
    /// Fails when a file cannot be read or replaced.
    pub fn settle(
        &self,
        forgotten: &HashSet<LineKey>,
        finished: &HashSet<LineKey>,
        at: &str,
    ) -> io::Result<()> {
        self.rewrite(|mut line| {
            if line.forgetting.untouched() {
                return Some(line);
            }
            let key = line.key();
            if finished.contains(&key) {
                return None;
            }
            if line.forgetting == Forgetting::Due && forgotten.contains(&key) {
                line.forgetting = Forgetting::Once { at: at.to_owned() };
            }
            Some(line)
        })
    }

    /// Rewrites each day's file with the form `change` gives its lines, none for a line that goes.
    /// A file that does not change is not touched, and one left with no line is removed.
    fn rewrite(&self, mut change: impl FnMut(SentRecord) -> Option<SentRecord>) -> io::Result<()> {
        let _writing = lock(&self.0.writing);
        for path in jsonl_files(&self.0.dir)? {
            let mut changed = false;
            let mut kept = Vec::new();
            for line in read_lines::<SentRecord>(&path)? {
                let new = change(line.clone());
                changed |= new.as_ref() != Some(&line);
                kept.extend(new);
            }
            if changed {
                self.replace(&path, &kept)?;
            }
        }
        Ok(())
    }

    /// Replaces the file at `path` with `lines` in one step (a new file, then a rename), or removes
    /// it when there are none.
    fn replace(&self, path: &Path, lines: &[SentRecord]) -> io::Result<()> {
        if lines.is_empty() {
            fs::remove_file(path)?;
            return sync_dir(&self.0.dir);
        }
        let mut bytes = Vec::new();
        for line in lines {
            serde_json::to_writer(&mut bytes, line).map_err(io::Error::other)?;
            bytes.push(b'\n');
        }
        let temp = path.with_extension("tmp");
        let written = private_options()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temp)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&temp, path));
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written?;
        sync_dir(&self.0.dir)
    }
}

impl OwnStore for SentRecords {
    fn name(&self) -> &'static str {
        "the ledger of the records sent to the host"
    }

    fn erase(&self) -> Result<(), String> {
        let _writing = lock(&self.0.writing);
        FileSink::new(&self.0.data_dir)
            .delete_source(SENT_SOURCE)
            .map_err(|_| "the ledger files could not be removed".to_owned())
    }
}
