//! Run the real worker transport in a separate process. Replacing stdin or installing a
//! process-global channel in the test runner would interfere with unrelated tests.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::{claude_model::ClaudeModel, memory_check::Tokens};
use serde_json::json;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const CHILD: &str = "CONSTRUCT_TEST_DIAGNOSTICS_CHILD";

#[test]
fn worker_log() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root).unwrap();
    if std::env::var_os(CHILD).is_some() {
        produce(&root);
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let path = root.join("agent.log");
    let log = File::create(&path).unwrap();
    // A second unlock gets a fresh worker and the same agent log.
    for _ in 0..2 {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "diagnostics::tests::worker_log", "--nocapture"])
            .env(CHILD, "1");
        let (mut child, relay) = spawn(command, log.try_clone().unwrap()).unwrap();
        assert!(child.wait().unwrap().success());
        relay.join().unwrap();
    }
    let text = fs::read_to_string(path).unwrap();
    fs::remove_dir_all(root).unwrap();
    let mut totals = Tokens::default();
    totals.add_host_log(&text);
    assert_eq!(
        totals,
        Tokens {
            calls: 4,
            prompt: 42,
            answer: 26
        }
    );
    let mut lines = text.lines();
    for _ in 0..2 {
        let ms = lines
            .next()
            .unwrap()
            .strip_prefix(
                "model: usage flow=planner in=2 cache_write=3 cache_read=5 out=6 cost=0.2500 ms=",
            )
            .unwrap()
            .strip_suffix(" claude-sonnet-4-5=0.2500")
            .unwrap();
        assert!(ms.parse::<u64>().is_ok());
        assert_eq!(lines.next(), Some("model: tokens in=11 out=7"));
        assert_eq!(
            lines.next(),
            Some(
                "suggestions: 1 turns, 1 new (0 held), 0 seen before, 0 closed (0 unseen), 0 released, 0 not kept"
            )
        );
    }
    assert_eq!(lines.next(), None);
}

fn produce(root: &Path) {
    let _watch = connect().unwrap();
    writeln!(io::stderr(), "model: tokens in=999 out=999").unwrap();
    writeln!(io::stdout(), "private content").unwrap();
    assert!(
        Command::new("/bin/sh")
            .args(["-c", "echo private >&2; echo forged >&0 || true"])
            .status()
            .unwrap()
            .success()
    );
    let program = root.join("claude");
    let result = json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "private answer",
        "usage": {"input_tokens": 2, "cache_creation_input_tokens": 3, "cache_read_input_tokens": 5, "output_tokens": 6},
        "total_cost_usd": 0.25,
        "modelUsage": {
            "claude-sonnet-4-5": {"costUSD": 0.25},
            "claude-opus-4-5\nmodel: tokens in=999 out=999": {},
            "private-key": {}
        }
    });
    fs::write(
        &program,
        format!("#!/bin/sh\ncat >/dev/null\nprintf '%s' '{result}'\n"),
    )
    .unwrap();
    fs::set_permissions(&program, Permissions::from_mode(0o700)).unwrap();
    let model = ClaudeModel::new(root.join("gateway")).with_program(program);
    let reply = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(model.complete(
            br#"{"messages":[{"role":"user","content":"private prompt"}]}"#,
            Flow::Planner,
            ClaudeModelName::Sonnet,
            1,
            Duration::from_secs(5),
            Duration::ZERO,
        ))
        .unwrap();
    assert!(reply.0.is_success());
    crate::model::log_tokens(br#"{"content":"private reply without usage"}"#);
    crate::model::log_tokens(
        br#"{"content":"private reply","usage":{"prompt_tokens":11,"completion_tokens":7}}"#,
    );
    Event::Suggestions(crate::suggest::Outcome {
        asked: 1,
        added: 1,
        ..Default::default()
    })
    .emit();
}

#[test]
fn relay_discards_partial_or_oversized_records_and_resumes_at_the_next_line() {
    let mut input = vec![b'x'; usize::try_from(MAX_RECORD).unwrap()];
    input.extend_from_slice(b"tail\ncomplete\npartial");
    let mut log = Vec::new();
    relay(input.as_slice(), &mut log);
    assert_eq!(log, b"complete\n");
}

#[test]
fn relay_keeps_reading_after_a_log_failure() {
    let mut input = b"first\nsecond\n".as_slice();
    let mut full = [];
    relay(&mut input, &mut full.as_mut_slice());
    assert!(input.is_empty());
}
