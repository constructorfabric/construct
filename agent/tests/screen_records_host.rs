//! A gathered window text sent to the real Construct host, in this process: the connector's token
//! is accepted, the gear takes the record and answers `202`. The test starts PostgreSQL and the
//! host, so it is ignored by default: `cargo test -- --ignored`.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::sync::{Arc, Mutex};

use connectors::ScreenText;
use construct_agent::chat::Link;
use construct_agent::host::{GRAPH_DBNAME, Host, Paths};
use construct_agent::screen::SystemClock;
use construct_agent::screen_records::{Answer, HostIntake, Intake, ScreenRecords};
use construct_agent::screen_text::ScreenTexts;
use construct_agent::settings::{Settings, Update};
use tokio_util::sync::CancellationToken;

mod common;

use common::pg_stand::PgStand;

/// The real intake, which keeps the status of every answer.
struct Spy {
    statuses: Mutex<Vec<u16>>,
}

impl Intake for Spy {
    fn post(&self, connection: &construct_agent::host::Connection, body: &str) -> Answer {
        let answer = HostIntake.post(connection, body);
        if let Answer::Status { code, .. } = &answer {
            self.statuses.lock().unwrap().push(*code);
        }
        answer
    }
}

fn window(title: &str, text: &str) -> ScreenText {
    ScreenText {
        time: "2026-12-05T10:00:00Z".into(),
        application: "Safari".into(),
        bundle_id: "com.apple.Safari".into(),
        title: title.into(),
        address: Some("https://example.org/issues/7?tab=1".into()),
        private: false,
        text: text.into(),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts PostgreSQL and the Construct host; run with --ignored"]
async fn a_gathered_window_text_is_taken_by_the_gear() {
    let stand = PgStand::new("records-host").await;
    stand.database.ensure_database(GRAPH_DBNAME).await.unwrap();
    let paths = Paths {
        home_dir: stand.root.join("host"),
        runtime_dir: stand.root.join("run-host"),
    };
    let host = Host::start(
        &paths,
        stand.database.paths(),
        None,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let link = Link::default();
    link.set(host.connection().clone());

    let settings = Settings::open(&stand.root.join("config")).unwrap();
    settings
        .apply(Update::parse(r#"{"answered":true}"#).unwrap())
        .unwrap();
    settings
        .apply(Update::parse(r#"{"collection":{"screen":true}}"#).unwrap())
        .unwrap();
    let spy = Arc::new(Spy {
        statuses: Mutex::new(Vec::new()),
    });
    let records = ScreenRecords::with_parts(
        settings,
        ScreenTexts::new(&stand.root.join("data")),
        link,
        spy.clone(),
        Arc::new(SystemClock),
    );

    // The person reads a page, then goes to another window: the page's lines are sent. The call
    // blocks, so it leaves the runtime the host runs on.
    let sent = tokio::task::spawn_blocking(move || {
        records.accept(&window("Issue 7", "the parser drops a comma\nit is a bug"));
        records.accept(&window("Inbox", ""));
        records.deliver();
    });
    sent.await.unwrap();

    assert_eq!(*spy.statuses.lock().unwrap(), [202]);
    host.stop().await.unwrap();
    stand.finish().await;
}
