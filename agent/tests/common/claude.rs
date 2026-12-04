//! The stream-json lines a fake `claude` prints, and the shell that prints them. Written by hand
//! from the documented shapes of Claude Code's output, not captured from a real run.
#![allow(dead_code)]

use std::fmt::Write as _;

use serde_json::{Value, json};

/// A piece of answer text.
pub fn delta(text: &str) -> String {
    json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,
        "delta":{"type":"text_delta","text":text}}})
    .to_string()
}

/// A piece of the arguments of a call being written.
pub fn arguments(piece: &str) -> String {
    json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,
        "delta":{"type":"input_json_delta","partial_json":piece}}})
    .to_string()
}

/// The shell lines that print `lines`, one per line.
pub fn echo(lines: &[String]) -> String {
    let mut script = String::new();
    for l in lines {
        let _ = writeln!(script, "printf '%s\\n' '{}'", l.replace('\'', "'\\''"));
    }
    script
}

/// The result of a turn that ended well.
pub fn success() -> String {
    json!({"type":"result","subtype":"success","is_error":false,"result":"ok"}).to_string()
}

/// The value after `flag` in the arguments `claude` got.
pub fn after<'a>(args: &'a [String], flag: &str) -> &'a str {
    let at = args.iter().position(|a| a == flag).unwrap();
    &args[at + 1]
}

/// A tool call.
pub fn call(id: &str, name: &str, input: &Value) -> String {
    json!({"type":"assistant","message":{"content":[
        {"type":"tool_use","id":id,"name":name,"input":input}]}})
    .to_string()
}
