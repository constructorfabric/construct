//! A store that puts turns into the conversations from outside the chat (a paired phone) works
//! under the chat's intake: while it holds it, no message is checked and stored.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chat_core::{Chat, Deadlines};
use connectors::Record;

mod common;

use common::{Fake, Fixed, Memory, Reply, model_at};

#[test]
fn a_message_is_stored_only_after_the_work_under_the_intake_is_done() {
    let provider = Fake::start(vec![Reply::Events(vec![
        r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#.to_owned(),
    ])]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let memory = Memory::default();
    let records: Arc<Mutex<Vec<Record>>> = Arc::clone(&memory.0);
    let chat = Chat::new(
        Arc::new(Fixed(model_at(provider.addr))),
        Box::new(memory),
        rt.handle().clone(),
        Deadlines::default(),
    )
    .unwrap();

    let released = Arc::new(AtomicBool::new(false));
    let (held, holding) = mpsc::channel();
    let holder = {
        let (chat, released) = (chat.clone(), Arc::clone(&released));
        std::thread::spawn(move || {
            chat.with_intake(|| {
                held.send(()).unwrap();
                while !released.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                "done"
            })
        })
    };
    holding.recv().unwrap();

    let sender = {
        let chat = chat.clone();
        std::thread::spawn(move || {
            chat.send(r#"{"message":"hello"}"#, &mut |_| true);
        })
    };
    // The message waits for the intake: nothing of it is stored while the work holds it.
    std::thread::sleep(Duration::from_millis(500));
    assert!(records.lock().unwrap().is_empty());
    assert!(!sender.is_finished());

    released.store(true, Ordering::SeqCst);
    assert_eq!(holder.join().unwrap(), "done");
    sender.join().unwrap();
    let stored = records.lock().unwrap().clone();
    assert!(
        stored
            .iter()
            .any(|r| matches!(r, Record::Turn(t) if t.text == "hello")),
        "{stored:?}"
    );
}
