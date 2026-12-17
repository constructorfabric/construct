//! Starts the real service against Postgres and asks the gateway. It needs a Postgres at
//! `FEEDBACK_TEST_DATABASE_URL` (the one of `docker-compose.yml` by default), so it is ignored by
//! default: `cargo test -p feedback-server -- --ignored`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use common::{Service, TempDir, agent};

#[test]
#[ignore = "needs Postgres"]
fn the_service_starts_against_postgres_and_the_gateway_answers() {
    let home = TempDir::new("start");
    let service = Service::start(&home);
    let status = agent()
        .get(&format!("{}/healthz", service.url()))
        .call()
        .unwrap()
        .status()
        .as_u16();
    assert_eq!(status, 200);
}
