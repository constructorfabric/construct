//! A store that puts turns into the conversations from outside the chat (a paired phone) works
//! under the chat's intake: while it holds it, no message is checked and stored and no marker of a
//! Claude Code session is written, and a turn that comes in during an answer withholds the marker.
//!
//! A thread that waits for a lock cannot be seen from outside. Where a test needs to show that one
//! waits, it gives the thread `WAIT` to do the thing the lock forbids and looks at what it did: a
//! chat without the lock fails the test at once, and one with it passes after `WAIT`.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chat_core::chat::{External, ExternalRun, ExternalTurn, Outcome, SOURCE, Step, StepFn};
use chat_core::records::{Records, SessionInfo};
use chat_core::{Chat, Deadlines};
use connectors::{Author, Record, Role, Turn};

mod common;

use common::{Fake, Fixed, Memory, Reply, model_at};

const WAIT: Duration = Duration::from_secs(1);
/// The id of the session of the harness below, as the chat makes them.
const SESSION: &str = "6f1d3a52-2a0c-4f5e-9d51-0c7a9b1e2d34";
/// The name of the hidden call that marks a session as having seen the conversation.
const MARKER: &str = "claude_session";

/// The records in memory, with a look at every read and every append, as the test needs it.
struct Looking {
    inner: Memory,
    on_read: Box<dyn Fn(&str) + Send>,
    on_append: Box<dyn Fn() + Send>,
}

impl Looking {
    fn new(inner: Memory) -> Self {
        Self {
            inner,
            on_read: Box::new(|_| {}),
            on_append: Box::new(|| {}),
        }
    }
}

impl Records for Looking {
    /// The records as they are when the call starts: what is stored while `on_read` runs is not in
    /// the answer.
    fn read_session(&self, source: &str, session: &str) -> io::Result<Vec<Record>> {
        let records = self.inner.read_session(source, session)?;
        (self.on_read)(session);
        Ok(records)
    }

    fn list_sessions(&self, source: &str) -> io::Result<Vec<SessionInfo>> {
        self.inner.list_sessions(source)
    }

    fn append(&mut self, record: &Record) -> io::Result<bool> {
        (self.on_append)();
        self.inner.append(record)
    }

    fn flush_session(&mut self, source: &str, session: &str) -> io::Result<()> {
        self.inner.flush_session(source, session)
    }

    fn replace_session(
        &mut self,
        source: &str,
        session: &str,
        records: &[Record],
    ) -> io::Result<()> {
        self.inner.replace_session(source, session, records)
    }

    fn delete_source(&mut self, source: &str) -> io::Result<()> {
        self.inner.delete_source(source)
    }
}

/// A turn as a phone stores it: at a time of its own, from outside the chat.
fn phone_turn(session: &str, role: Role, text: &str) -> Record {
    Record::Turn(Turn {
        tool: SOURCE.into(),
        session: session.into(),
        time: "2026-01-01T00:00:00Z".into(),
        folder: String::new(),
        branch: String::new(),
        role,
        author: Author::Unknown,
        text: text.into(),
        tools: Vec::new(),
    })
}

fn is_marker(record: &Record) -> bool {
    matches!(record, Record::ToolCall(call) if call.name == MARKER)
}

fn is_turn(record: &Record, text: &str) -> bool {
    matches!(record, Record::Turn(turn) if turn.text == text)
}

#[test]
fn a_message_is_checked_and_stored_only_after_the_work_under_the_intake_is_done() {
    let provider = Fake::start(vec![Reply::Events(vec![
        r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#.to_owned(),
    ])]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let memory = Memory::default();
    let records = Arc::clone(&memory.0);
    // The first record the message stores shows that its sender is past the intake.
    let (past, past_intake) = mpsc::channel();
    let past = Mutex::new(past);
    let mut store = Looking::new(memory);
    store.on_append = Box::new(move || {
        let _ = past.lock().unwrap().send(());
    });
    let chat = Chat::new(
        Arc::new(Fixed(model_at(provider.addr))),
        Box::new(store),
        rt.handle().clone(),
        Deadlines::default(),
    )
    .unwrap();

    let (held, holding) = mpsc::channel();
    let (go, going) = mpsc::channel::<()>();
    let holder = {
        let (chat, records) = (chat.clone(), Arc::clone(&records));
        std::thread::spawn(move || {
            chat.with_intake(|| {
                held.send(()).unwrap();
                going.recv().unwrap();
                records
                    .lock()
                    .unwrap()
                    .push(phone_turn("c0", Role::User, "from the phone"));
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
    // The message waits for the intake: it stores nothing until the work is done.
    let early = past_intake.recv_timeout(WAIT).is_ok();
    go.send(()).unwrap();
    assert_eq!(holder.join().unwrap(), "done");
    sender.join().unwrap();
    let stored = records.lock().unwrap().clone();
    assert!(
        !early,
        "the message was stored under the intake: {stored:?}"
    );
    assert!(is_turn(&stored[0], "from the phone"), "{stored:?}");
    assert!(stored.iter().any(|r| is_turn(r, "hello")), "{stored:?}");
}

/// A harness that answers "ok" in the session `SESSION` and ends by itself. `during` runs once the
/// text is told and before the answer ends, with the conversation.
struct Harness {
    during: Box<dyn Fn(&str) + Send + Sync>,
}

impl External for Harness {
    fn takes(&self) -> bool {
        true
    }

    fn run<'a>(&'a self, turn: ExternalTurn<'a>, step: StepFn<'a>) -> ExternalRun<'a> {
        Box::pin(async move {
            step(Step::Session(SESSION));
            step(Step::Text("ok"));
            (self.during)(turn.conversation);
            Outcome::Done
        })
    }

    fn forget(&self, _: &[String]) -> io::Result<()> {
        Ok(())
    }
}

/// A harness that says something, calls a tool, gets its result and says more, then ends.
struct Working;

impl External for Working {
    fn takes(&self) -> bool {
        true
    }

    fn run<'a>(&'a self, _turn: ExternalTurn<'a>, step: StepFn<'a>) -> ExternalRun<'a> {
        Box::pin(async move {
            step(Step::Session(SESSION));
            step(Step::Text("let me look"));
            step(Step::Call {
                id: "call-1",
                name: "read",
                arguments: "{}",
            });
            step(Step::Result {
                id: "call-1",
                text: "the file",
            });
            step(Step::Text("it says so"));
            Outcome::Done
        })
    }

    fn forget(&self, _: &[String]) -> io::Result<()> {
        Ok(())
    }
}

/// A chat on `store` whose answers are the harness's, and the runtime it works on.
fn chat_of(
    store: Looking,
    during: impl Fn(&str) + Send + Sync + 'static,
) -> (Chat, tokio::runtime::Runtime) {
    chat_with(
        store,
        Arc::new(Harness {
            during: Box::new(during),
        }),
    )
}

fn chat_with(store: Looking, external: Arc<dyn External>) -> (Chat, tokio::runtime::Runtime) {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let nowhere: SocketAddr = "127.0.0.1:9".parse().unwrap();
    let chat = Chat::new(
        Arc::new(Fixed(model_at(nowhere))),
        Box::new(store),
        rt.handle().clone(),
        Deadlines::default(),
    )
    .unwrap()
    .with_external(external);
    (chat, rt)
}

/// Send "hello" and answer the lines of the answer; it must have ended by itself.
fn send_hello(chat: &Chat) {
    let mut told = Vec::new();
    chat.send(r#"{"message":"hello"}"#, &mut |line| {
        told.push(line.to_owned());
        true
    });
    assert!(
        told.last().is_some_and(|line| line.contains("done")),
        "{told:?}"
    );
}

#[test]
fn an_answer_that_ends_by_itself_is_marked() {
    let memory = Memory::default();
    let (chat, _rt) = chat_of(Looking::new(memory.clone()), |_| {});
    send_hello(&chat);
    let stored = memory.0.lock().unwrap().clone();
    assert_eq!(
        stored.iter().filter(|r| is_marker(r)).count(),
        1,
        "{stored:?}"
    );
}

#[test]
fn an_answer_that_says_something_before_and_after_a_tool_call_is_marked_once() {
    let memory = Memory::default();
    let (chat, _rt) = chat_with(Looking::new(memory.clone()), Arc::new(Working));
    send_hello(&chat);
    let stored = memory.0.lock().unwrap().clone();
    // The text before the call is a turn of its own, and so is the text after the result: both
    // are the answer's, and nothing came from outside.
    for text in ["let me look", "it says so"] {
        assert!(
            stored.iter().any(|r| is_turn(r, text)),
            "{text}: {stored:?}"
        );
    }
    assert_eq!(
        stored.iter().filter(|r| is_marker(r)).count(),
        1,
        "{stored:?}"
    );
}

#[test]
fn a_turn_stored_from_outside_during_the_answer_gets_no_marker() {
    for role in [Role::User, Role::Assistant] {
        let memory = Memory::default();
        let outside = Arc::clone(&memory.0);
        let (chat, _rt) = chat_of(Looking::new(memory.clone()), move |conversation| {
            outside
                .lock()
                .unwrap()
                .push(phone_turn(conversation, role, "from the phone"));
        });
        send_hello(&chat);
        let stored = memory.0.lock().unwrap().clone();
        assert!(
            stored.iter().any(|r| is_turn(r, "from the phone")),
            "{role:?}: {stored:?}"
        );
        assert!(
            !stored.iter().any(is_marker),
            "{role:?}: a marker says the session has seen the phone's turn: {stored:?}"
        );
    }
}

#[test]
fn a_turn_stored_between_the_look_and_the_marker_never_comes_before_the_marker() {
    let memory = Memory::default();
    // The look the marker goes by is the first read after the harness is done. The phone is given
    // the moment right after that read: it stores its turn there, unless the marker holds the
    // intake the phone works under, and then it can only store it after the marker.
    let looking = Arc::new(AtomicBool::new(false));
    let (go, going) = mpsc::channel::<String>();
    let (wrote, written) = mpsc::channel::<()>();
    let (go, written) = (Mutex::new(go), Mutex::new(written));
    let mut store = Looking::new(memory.clone());
    store.on_read = {
        let looking = Arc::clone(&looking);
        Box::new(move |conversation| {
            if looking.swap(false, Ordering::SeqCst) {
                go.lock().unwrap().send(conversation.to_owned()).unwrap();
                let _ = written.lock().unwrap().recv_timeout(WAIT);
            }
        })
    };
    let (chat, _rt) = chat_of(store, move |_| looking.store(true, Ordering::SeqCst));
    let phone = {
        let (chat, outside) = (chat.clone(), Arc::clone(&memory.0));
        std::thread::spawn(move || {
            // Never asked when the answer does not reach the look: the test fails below then.
            let Ok(conversation) = going.recv_timeout(Duration::from_secs(30)) else {
                return;
            };
            chat.with_intake(|| {
                outside.lock().unwrap().push(phone_turn(
                    &conversation,
                    Role::User,
                    "from the phone",
                ));
            });
            let _ = wrote.send(());
        })
    };
    send_hello(&chat);
    phone.join().unwrap();
    let stored = memory.0.lock().unwrap().clone();
    let at = stored
        .iter()
        .position(|r| is_turn(r, "from the phone"))
        .unwrap();
    assert!(
        !stored[at..].iter().any(is_marker),
        "the marker came after the phone's turn it never saw: {stored:?}"
    );
}
