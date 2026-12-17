//! Starts the real service against Postgres. It needs a Postgres at `FEEDBACK_TEST_DATABASE_URL`
//! (the one of `docker-compose.yml` by default).

#![allow(clippy::unwrap_used, dead_code)]

use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const DEFAULT_DATABASE_URL: &str = "postgres://feedback:feedback@127.0.0.1:5432/feedback";
pub const TOKEN: &str = "test-token";

pub fn database_url() -> String {
    std::env::var("FEEDBACK_TEST_DATABASE_URL").unwrap_or_else(|_| DEFAULT_DATABASE_URL.to_owned())
}

/// One service at a time: two starting together would migrate the same database at once, and
/// both would take the same gRPC port.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The service process; it is killed when the value is dropped, however the test ends.
pub struct Service {
    child: Child,
    port: u16,
    _turn: MutexGuard<'static, ()>,
}

impl Service {
    /// Starts the service with `home` as its home directory, and waits until it is ready.
    pub fn start(home: &TempDir) -> Self {
        Self::start_with(home, &[])
    }

    /// Like `start`, with more environment overrides of the configuration.
    pub fn start_with(home: &TempDir, overrides: &[(&str, &str)]) -> Self {
        let turn = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();

        // The default configuration, as it is shipped; the port, the database and the home
        // directory of this run come from the environment, the way a deployment sets them.
        let child = Command::new(env!("CARGO_BIN_EXE_feedback-server"))
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/config.yaml"))
            .env("FEEDBACK_SERVER_TOKEN", TOKEN)
            .env(
                "APP__GEARS__API_GATEWAY__CONFIG__BIND_ADDR",
                format!("127.0.0.1:{port}"),
            )
            .env("APP__DATABASE__SERVERS__PG__DSN", database_url())
            .env("APP__SERVER__HOME_DIR", &home.0)
            .envs(overrides.iter().copied())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut service = Self {
            child,
            port,
            _turn: turn,
        };

        // The gateway answers `/healthz` before the gears are initialised, so that says nothing. A
        // route that does not exist answers 401 without the token only once the authentication
        // plugin is in place, and 404 with the configured token only once the plugin has read it.
        // The feedback route answers 503 until the application is prepared; asking it something it
        // refuses stores nothing.
        let none = format!("{}/feedback/v1/none", service.url());
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            if status(&none, None) == Some(401)
                && status(&none, Some(TOKEN)) == Some(404)
                && service
                    .send(&serde_json::json!({}))
                    .is_some_and(|s| s != 503)
            {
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
        service
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Posts `body` to the feedback route without credentials; the status, if it answered.
    fn send(&self, body: &serde_json::Value) -> Option<u16> {
        agent()
            .post(&format!("{}/feedback/v1/feedback", self.url()))
            .send_json(body)
            .ok()
            .map(|response| response.status().as_u16())
    }

    /// Stops the service, as a restart does.
    pub fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn status(url: &str, token: Option<&str>) -> Option<u16> {
    let mut request = agent().get(url);
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    request
        .call()
        .ok()
        .map(|response| response.status().as_u16())
}

/// A scratch directory of one test, removed when it ends.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("feedback-server-{name}-{}", std::process::id())))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
