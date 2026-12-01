// The dashboard earlier builds wrote as the default, in the current type: a total, bars per day,
// tables by project and ticket and the summary of the day. It is included by the tests that count
// those widgets; the default document is now the Time tracker's. The title is the tests' own, so
// that the file is not the unchanged default the agent moves to the Time tracker when it opens.
#[allow(dead_code)]
fn classic_activity() -> serde_json::Value {
    let mut document = construct_agent::dashboard::earlier_default_activity();
    document["title"] = serde_json::json!("Classic");
    document
}
