//! Carry unfinished suggestion inputs through a worker shutdown. Only a live
//! call owns its batch. Locking can copy it without waiting for the model,
//! and a finished call leaves no text in the list of active batches.
use super::{MAX_QUEUED, Record, Suggester, is_today};
use crate::sync::lock;
use crate::vault::checkpoint::Slot;
use connectors::SCREEN_TEXT;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Queue {
    pub(super) waiting: VecDeque<Record>,
    active: Vec<Weak<Vec<Record>>>,
}

impl Queue {
    pub(super) fn track(&mut self, records: Vec<Record>) -> Arc<Vec<Record>> {
        let batch = Arc::new(records);
        self.active.retain(|call| call.strong_count() != 0);
        self.active.push(Arc::downgrade(&batch));
        batch
    }

    /// Claim a result or retry once. If a lock already took the batch or an
    /// erasure cleared it, a late answer cannot update this worker's store.
    pub(super) fn finish(&mut self, batch: Arc<Vec<Record>>) -> Option<Vec<Record>> {
        let call = Arc::downgrade(&batch);
        let at = self.active.iter().position(|other| other.ptr_eq(&call))?;
        self.active.remove(at);
        Some(Arc::unwrap_or_clone(batch))
    }

    fn take(&mut self) -> VecDeque<Record> {
        let mut records = VecDeque::new();
        for call in self.active.iter().filter_map(Weak::upgrade) {
            records.extend(call.iter().cloned());
        }
        self.active.clear();
        records.append(&mut self.waiting);
        records
    }
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    records: VecDeque<Record>,
    recovering: bool,
}

pub(super) fn newest_reads(records: &VecDeque<Record>) -> HashMap<String, u64> {
    let mut newest = HashMap::new();
    for record in records.iter().filter(|r| r.turn.tool == SCREEN_TEXT) {
        let at = newest.entry(record.turn.session.clone()).or_insert(0);
        *at = (*at).max(record.read);
    }
    newest
}

impl Suggester {
    pub(super) fn resume_pending(&self, slot: Slot) {
        if let Some(mut saved) = slot.take::<Snapshot>() {
            self.retain_allowed(&mut saved.records);
            // A new window read must supersede even a restored, split read.
            let next = saved
                .records
                .iter()
                .map(|r| r.read)
                .max()
                .map_or(0, |n| n.saturating_add(1));
            self.inner.next_read.store(next, Ordering::SeqCst);
            self.inner
                .recovering
                .store(saved.recovering, Ordering::SeqCst);
            lock(&self.inner.queue).waiting = saved.records;
        }
        let erased = Arc::downgrade(&self.inner);
        slot.on_erase(move || {
            if let Some(inner) = erased.upgrade() {
                *lock(&inner.queue) = Queue::default();
            }
        });
        let weak = Arc::downgrade(&self.inner);
        slot.on_lock(move || {
            let me = Self {
                inner: weak.upgrade()?,
            };
            let mut records = lock(&me.inner.queue).take();
            me.retain_allowed(&mut records);
            (!records.is_empty()).then(|| Snapshot {
                records,
                recovering: me.inner.recovering.load(Ordering::SeqCst),
            })
        });
    }

    fn retain_allowed(&self, records: &mut VecDeque<Record>) {
        let now = self.now();
        records.retain(|r| {
            self.allowed(&r.turn)
                && is_today(&r.turn.time, &now)
                && (r.turn.tool != SCREEN_TEXT
                    || self.inner.settings.permits_place(&r.turn.session))
        });
        // An older read may still be in a call when its replacement arrives.
        // Keep every part of the newest read, as on a normal retry.
        let newest = newest_reads(records);
        records
            .retain(|r| r.turn.tool != SCREEN_TEXT || newest.get(&r.turn.session) == Some(&r.read));
        records.drain(..records.len().saturating_sub(MAX_QUEUED));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::activity::label::{Answer, Ask};
    use crate::erase::OwnStore;
    use crate::settings::{Settings, Update};
    use crate::suggest::{CALL_BYTES, Config, Outcome, Suggestions};
    use crate::vault::checkpoint::{erase_for_test, flush_for_test};
    use connectors::{Author, Role, Turn};
    use std::path::{Path, PathBuf};

    const NOW: &str = "2026-12-23T15:00:00+04:00";

    struct Silent;

    #[async_trait::async_trait]
    impl Ask for Silent {
        async fn ask(&self, _: &str, _: &str) -> Answer {
            Answer::Text("{}".into())
        }
    }

    fn setup() -> (PathBuf, Settings) {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(
                Update::parse(
                    r#"{"answered":true,"collection":{"enabled":true,"codex":true,"screen":true}}"#,
                )
                .unwrap(),
            )
            .unwrap();
        (root, settings)
    }

    fn open(root: &Path, settings: &Settings, now: &'static str) -> Suggester {
        let me = Suggester::new(
            Suggestions::default(),
            settings.clone(),
            Arc::new(Silent),
            Config::default(),
        );
        me.set_clock(Arc::new(move || {
            chrono::DateTime::parse_from_rfc3339(now).unwrap()
        }));
        me.set_user(Vec::new());
        me.resume_pending(Slot::test(root, "suggestions"));
        me
    }

    fn turn(tool: &str, text: &str) -> Turn {
        Turn {
            tool: tool.into(),
            session: "Zulip".into(),
            time: NOW.into(),
            folder: String::new(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: text.into(),
            tools: Vec::new(),
        }
    }

    #[tokio::test]
    async fn unfinished_inputs_resume_in_order_without_completed_or_superseded_reads() {
        let (root, settings) = setup();
        let before = open(&root, &settings, NOW);
        before.offer(&turn("codex", "completed"));
        assert_eq!(before.pass().await.asked, 1);
        before.offer(&turn("codex", "in flight"));
        before.offer(&turn(SCREEN_TEXT, "stale"));
        let active = before.next_batch(&before.now());
        before.offer(&turn("codex", "waiting"));
        before.offer(&turn(SCREEN_TEXT, "newer"));
        flush_for_test(&root);
        before.put_back(
            before.store().epoch(),
            active,
            false,
            &mut Outcome::default(),
        );
        assert!(lock(&before.inner.queue).waiting.is_empty());
        drop(before);

        let after = open(&root, &settings, NOW);
        let batch = after.next_batch(&after.now());
        assert_eq!(
            batch
                .iter()
                .map(|r| r.turn.text.as_str())
                .collect::<Vec<_>>(),
            ["in flight", "waiting", "newer"]
        );
        after.offer(&turn(SCREEN_TEXT, "latest"));
        let mut outcome = Outcome::default();
        after.put_back(after.store().epoch(), batch, false, &mut outcome);
        assert_eq!(outcome.superseded, 1);
        assert_eq!(after.pass().await.asked, 3);
        flush_for_test(&root);
        assert!(
            Slot::test(&root, "suggestions")
                .take::<Snapshot>()
                .is_none()
        );
        flush_for_test(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_respects_collection_switches_place_permissions_and_local_day() {
        let (root, settings) = setup();
        let before = open(&root, &settings, NOW);
        before.offer(&turn("codex", "switched off"));
        before.offer(&turn(SCREEN_TEXT, "blocked place"));
        before.offer(&turn(crate::chat::SOURCE, "today"));
        flush_for_test(&root);
        let disabled = r#"{"collection":{"codex":false},"reads":{"apps":[
            {"bundle_id":"test.Zulip","name":"Zulip","on":false}
        ]}}"#;
        settings.apply(Update::parse(disabled).unwrap()).unwrap();
        let after = open(&root, &settings, NOW);
        {
            let queue = lock(&after.inner.queue);
            assert_eq!(queue.waiting.len(), 1);
            assert_eq!(queue.waiting[0].turn.text, "today");
        }
        flush_for_test(&root);
        let tomorrow = open(&root, &settings, "2026-12-24T00:01:00+04:00");
        assert!(lock(&tomorrow.inner.queue).waiting.is_empty());
        flush_for_test(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn split_reads_keep_their_retry_limit_and_order_across_lock() {
        let (root, settings) = setup();
        let before = open(&root, &settings, NOW);
        before.offer(&turn(SCREEN_TEXT, &"x".repeat(CALL_BYTES)));
        let first = before.next_batch(&before.now());
        before.put_back(before.store().epoch(), first, true, &mut Outcome::default());
        before.inner.recovering.store(true, Ordering::SeqCst);
        flush_for_test(&root);
        let after = open(&root, &settings, NOW);
        assert!(after.inner.recovering.load(Ordering::SeqCst));
        let first = after.next_batch(&after.now());
        assert_eq!(first[0].part, Some((1, 2)));
        let mut outcome = Outcome::default();
        after.put_back(after.store().epoch(), first, true, &mut outcome);
        assert_eq!(outcome.given_up, 1);
        let second = after.next_batch(&after.now());
        assert_eq!(second[0].part, Some((2, 2)));
        assert!(!second[0].unread_before);
        drop(second);
        flush_for_test(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_erasure_clears_active_and_waiting_inputs_before_lock() {
        let (root, settings) = setup();
        let before = open(&root, &settings, NOW);
        before.offer(&turn("codex", "active"));
        let active = before.next_batch(&before.now());
        before.offer(&turn("codex", "waiting"));
        erase_for_test(&root);
        assert!(lock(&before.inner.queue).take().is_empty());
        before.offer(&turn("codex", "another record"));
        before.erase().unwrap();
        flush_for_test(&root);
        drop(active);
        assert!(
            Slot::test(&root, "suggestions")
                .take::<Snapshot>()
                .is_none()
        );
        flush_for_test(&root);
        std::fs::remove_dir_all(root).unwrap();
    }
}
