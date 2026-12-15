//! Starts the real service against Postgres and asks the gateway. It needs a Postgres at
//! `FEEDBACK_TEST_DATABASE_URL` (the one of `docker-compose.yml` by default), so it is ignored by
//! default: `cargo test -p feedback-server -- --ignored`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_DATABASE_URL: &str = "postgres://feedback:feedback@127.0.0.1:5432/feedback";
const TOKEN: &str = "test-token";

/// The service process and its scratch directory; both go when the test ends, however it ends.
struct Service {
    child: Child,
    home: PathBuf,
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn get(agent: &ureq::Agent, url: &str, token: Option<&str>) -> Option<u16> {
    let mut request = agent.get(url);
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    request
        .call()
        .ok()
        .map(|response| response.status().as_u16())
}

#[test]
#[ignore = "needs Postgres"]
fn the_service_starts_against_postgres_and_the_gateway_answers() {
    let database_url = std::env::var("FEEDBACK_TEST_DATABASE_URL")
        .unwrap_or_else(|_| DEFAULT_DATABASE_URL.to_owned());
    let port = free_port();
    let home = std::env::temp_dir().join(format!("feedback-server-{}", std::process::id()));

    // The default configuration, as it is shipped; the port, the database and the home directory
    // of this run come from the environment, the way a deployment sets them.
    let mut service = Service {
        child: Command::new(env!("CARGO_BIN_EXE_feedback-server"))
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/config.yaml"))
            .env("FEEDBACK_SERVER_TOKEN", TOKEN)
            .env(
                "APP__GEARS__API_GATEWAY__CONFIG__BIND_ADDR",
                format!("127.0.0.1:{port}"),
            )
            .env("APP__DATABASE__SERVERS__PG__DSN", &database_url)
            .env("APP__SERVER__HOME_DIR", &home)
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
        home,
    };

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build()
        .into();
    // The gateway answers `/healthz` before the gears are initialised, so that says nothing. A
    // route that does not exist answers 401 without the token only once the authentication plugin
    // is in place, and 404 with the configured token only once the plugin has read it.
    let url = format!("http://127.0.0.1:{port}/feedback/v1/none");
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if get(&agent, &url, None) == Some(401) && get(&agent, &url, Some(TOKEN)) == Some(404) {
            break;
        }
        assert!(
            service.child.try_wait().unwrap().is_none(),
            "the service stopped before it was ready"
        );
        assert!(
            Instant::now() < deadline,
            "the service was not ready within 120 seconds"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
    assert_eq!(
        get(&agent, &format!("http://127.0.0.1:{port}/healthz"), None),
        Some(200)
    );
}
