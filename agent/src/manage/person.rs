//! The calls to the host's routes for the person's own settings and erasure.
//!
//! Every failure is a fixed plain reason: the answer of the host is never copied into one, so no
//! fact or prompt can reach a log line or a reply.

use std::io::ErrorKind;
use std::time::Duration;

use serde_json::{Value, json};

use crate::host::{Connection, loopback_agent};

/// How long one of these calls may take; the host answers the erasure at once.
const TIMEOUT: Duration = Duration::from_secs(15);

/// What the host's settings route says about the person.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Gear {
    pub personalization_enabled: bool,
    pub erasure_in_progress: bool,
}

/// Read the settings of the person in the host.
pub(super) fn read(connection: &Connection) -> Result<Gear, String> {
    let sent = loopback_agent(TIMEOUT)
        .get(&connection.subject_url("settings"))
        .header("Authorization", format!("Bearer {}", connection.token))
        .call();
    answer(sent, 200)
}

/// Whether the host says that it holds nothing of the person: no profile, which also holds what it
/// waits to hear again, and a schema that was never changed. An answer that does not say so for
/// sure, or none, is `false`.
pub(super) fn has_nothing(connection: &Connection) -> bool {
    let Ok(facts) = get(connection, "facts?limit=1") else {
        return false;
    };
    let no_profile = facts["items"].as_array().is_some_and(Vec::is_empty)
        && facts.get("version").is_some_and(Value::is_null);
    no_profile && get(connection, "schema").is_ok_and(|schema| schema["version"] == 0)
}

/// The JSON of a route of the person.
fn get(connection: &Connection, route: &str) -> Result<Value, String> {
    let sent = loopback_agent(TIMEOUT)
        .get(&connection.subject_url(route))
        .header("Authorization", format!("Bearer {}", connection.token))
        .call();
    let text = checked(sent, 200)?
        .body_mut()
        .read_to_string()
        .map_err(|_| "the Construct host sent an unreadable answer".to_string())?;
    serde_json::from_str(&text)
        .map_err(|_| "the Construct host sent an unreadable answer".to_string())
}

/// Turn personalization on in the host.
pub(super) fn turn_personalization_on(connection: &Connection) -> Result<(), String> {
    set_personalization(connection, true)
}

/// Turn personalization off in the host: where the person's erasure leaves it.
pub(super) fn turn_personalization_off(connection: &Connection) -> Result<(), String> {
    set_personalization(connection, false)
}

fn set_personalization(connection: &Connection, on: bool) -> Result<(), String> {
    let sent = loopback_agent(TIMEOUT)
        .put(&connection.subject_url("settings"))
        .header("Authorization", format!("Bearer {}", connection.token))
        .header("Content-Type", "application/json")
        .send(json!({ "personalization_enabled": on }).to_string());
    status_only(sent, 200)
}

/// Ask the host to erase the person. It answers `202` and erases in the background.
pub(super) fn request_erasure(connection: &Connection) -> Result<(), String> {
    let sent = loopback_agent(TIMEOUT)
        .post(&connection.subject_url("erasure"))
        .header("Authorization", format!("Bearer {}", connection.token))
        .send_empty();
    status_only(sent, 202)
}

/// The names of the node kinds the person's schema holds now.
pub(super) fn read_kinds(connection: &Connection) -> Result<Vec<String>, String> {
    let value = get(connection, "schema")?;
    value["schema"]["nodes"]
        .as_array()
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|node| node["name"].as_str().map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| "the Construct host sent an unreadable answer".to_string())
}

/// Apply `changes` to the person's schema: all hold or none is made.
pub(super) fn patch_schema(connection: &Connection, changes: &[Value]) -> Result<(), String> {
    let sent = loopback_agent(TIMEOUT)
        .patch(&connection.subject_url("schema"))
        .header("Authorization", format!("Bearer {}", connection.token))
        .header("Content-Type", "application/json")
        .send(json!({ "changes": changes }).to_string());
    status_only(sent, 200)
}

/// Only the status counts: the erasure cannot be undone, so a body of another shape must not make
/// a request that went through look like one that did not.
fn status_only(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    expected: u16,
) -> Result<(), String> {
    checked(sent, expected).map(|_| ())
}

fn answer(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    expected: u16,
) -> Result<Gear, String> {
    let mut response = checked(sent, expected)?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|_| "the Construct host sent an unreadable answer".to_string())?;
    read_gear(&text).ok_or_else(|| "the Construct host sent an unreadable answer".to_string())
}

fn checked(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    expected: u16,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    let response = match sent {
        Ok(response) => response,
        Err(ureq::Error::ConnectionFailed | ureq::Error::HostNotFound) => {
            return Err(unreachable_reason());
        }
        Err(ureq::Error::Io(e))
            if matches!(
                e.kind(),
                ErrorKind::ConnectionRefused | ErrorKind::AddrNotAvailable
            ) =>
        {
            return Err(unreachable_reason());
        }
        Err(_) => return Err("the Construct host did not answer in time".into()),
    };
    let status = response.status().as_u16();
    if status != expected {
        return Err(format!("the Construct host answered {status}"));
    }
    Ok(response)
}

pub(super) fn unreachable_reason() -> String {
    "the Construct host cannot be reached".into()
}

fn read_gear(body: &str) -> Option<Gear> {
    let value: Value = serde_json::from_str(body).ok()?;
    Some(Gear {
        personalization_enabled: value["personalization_enabled"].as_bool()?,
        erasure_in_progress: value["erasure_in_progress"].as_bool()?,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_answer_is_read_and_a_partial_one_is_not() {
        let gear = read_gear(
            r#"{"subject_id":"s","personalization_enabled":false,"erasure_in_progress":true}"#,
        )
        .unwrap();
        assert_eq!(
            gear,
            Gear {
                personalization_enabled: false,
                erasure_in_progress: true
            }
        );
        assert_eq!(read_gear(r#"{"personalization_enabled":true}"#), None);
        assert_eq!(read_gear("nope"), None);
    }
}
