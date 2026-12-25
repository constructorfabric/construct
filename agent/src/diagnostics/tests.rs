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
    if let Ok(index) = std::env::var(CHILD) {
        produce(&root, index.parse().unwrap());
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let path = root.join("agent.log");
    let log = File::create(&path).unwrap();
    // A second unlock gets a fresh worker and the same agent log.
    let spend = Spend::default();
    for index in 0..2 {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "diagnostics::tests::worker_log", "--nocapture"])
            .env(CHILD, index.to_string());
        let (mut child, relay, logger) =
            spawn(command, spend.clone(), log.try_clone().unwrap()).unwrap();
        assert!(child.wait().unwrap().success());
        relay.join().unwrap();
        logger.join().unwrap();
        assert_eq!(
            spend.check(0.25).spent.to_bits(),
            (f64::from(index + 1) * 0.25).to_bits()
        );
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
    for index in 0..2 {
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
        if index == 0 {
            assert_eq!(
                lines.next(),
                Some(
                    "model: the hourly spend cap is reached: 0.25 of 0.25 USD in the last hour; background work waits"
                )
            );
        }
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

fn produce(root: &Path, index: u32) {
    let (_watch, spend) = connect().unwrap();
    let before = spend.check(0.25);
    assert_eq!(before.spent.to_bits(), (f64::from(index) * 0.25).to_bits());
    assert_eq!(before.reached(), index > 0);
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
    let model = ClaudeModel::new(root.join("gateway"))
        .with_program(program)
        .with_spend(spend.clone());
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
    assert!(spend.check(0.25).reached());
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
    input.extend_from_slice(b"tail\n\0invalid accounting record\ncomplete\npartial");
    let mut log = Vec::new();
    relay(input.as_slice(), &Spend::default(), |line| {
        log.extend_from_slice(line);
    });
    assert_eq!(log, b"complete\n");
}

#[test]
fn relay_counts_exact_costs_even_after_a_log_failure() {
    let cost = 0.000_012_34_f64;
    let mut input = b"first\n".to_vec();
    input.push(ACCOUNTING);
    serde_json::to_writer(
        &mut input,
        &Change::Charge(std::time::SystemTime::now(), cost.to_bits()),
    )
    .unwrap();
    input.extend_from_slice(b"\nsecond\n");
    let spend = Spend::default();
    let mut attempts = 0;
    relay(input.as_slice(), &spend, |line| {
        attempts += 1;
        assert!([].as_mut_slice().write_all(line).is_err());
    });
    assert_eq!(attempts, 2);
    assert_eq!(spend.check(0.0).spent.to_bits(), cost.to_bits());
}

#[test]
fn a_panic_is_told_by_its_place_alone() {
    for (file, name) in [
        (
            "agent/src/dashboard_setup.rs",
            "agent/src/dashboard_setup.rs",
        ),
        (
            "/Users/someone/.cargo/registry/src/index.crates.io-1949cf8c/tokio-1.54.1/src/time.rs",
            "tokio-1.54.1/src/time.rs",
        ),
        ("/Users/someone/work/other.rs", "other.rs"),
    ] {
        assert_eq!(
            Event::Panicked(file, 7).line(),
            format!("panic at {name}:7")
        );
    }
}

#[test]
fn a_pass_says_why_it_kept_nothing_of_what_was_found() {
    let line = |too_old, not_theirs| {
        Event::Suggestions(crate::suggest::Outcome {
            asked: 1,
            too_old,
            not_theirs,
            ..Default::default()
        })
        .line()
    };
    assert!(line(1, 0).ends_with(", 1 of an earlier day left out"));
    assert!(line(0, 2).ends_with(", 2 not for the person left out"));
    assert!(
        line(1, 2).ends_with(", 1 of an earlier day left out, 2 not for the person left out"),
        "{}",
        line(1, 2)
    );
}
