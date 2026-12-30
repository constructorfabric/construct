//! The dashboard setup as a background job, through the agent's socket: the commands start it,
//! show its steps and end it; it is refused while another run goes and with collection off; a
//! run that fails or is cancelled leaves the dashboard as it was; a second run keeps what the
//! person changed; the findings are kept as facts; no answer holds the text of a session.
//!
//! The model is a scripted fake provider, the host of Construct a fake that notes its calls, and
//! the sessions are made up.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use connectors::{ClaudeCode, Registry};
use construct_agent::chat::setup::{
    CLAUDE_FIX_INSTRUCTION, CLAUDE_INSTRUCTION, CLAUDE_NOTES_INSTRUCTION,
};
use construct_agent::chat::tool::ChatTool;
use construct_agent::claude_code::Search;
use construct_agent::claude_setup::{ClaudeSetup, FIXES};
use construct_agent::dashboard::{ACTIVITY_FILE, default_activity, default_activity_with_screen};
use construct_agent::dashboard_document::Dashboard;
use construct_agent::dashboard_projects::Edit;
use construct_agent::dashboard_setup::{STATE_FILE, SetupJob, Step};
use construct_agent::erase::OwnStore;
use construct_agent::follow::{Follower, Gate, Stats};
use construct_agent::host::Connection;
use construct_agent::ipc::{Server, request};
use construct_agent::model::ModelState;
use construct_agent::records::FileSink;
use construct_agent::settings::Update;
use construct_agent::spend::Used;
use construct_agent::workspace::Workspace;
use serde_json::{Value, json};

mod common;

use common::claude::{after, arguments, call, delta, echo, success};
use common::fake_host::{STORED, TOKEN};
use common::scripted::Turn;
use common::setup_rig::{REPORT, Rig, SECRET, dashboard, findings, run_of, write};
use common::stand::{set_collection, wait_for};
use common::tools::{Under, recent_claude};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Stand {
    base: PathBuf,
    socket: PathBuf,
    rig: Rig,
    runtime: tokio::runtime::Runtime,
}

impl Stand {
    fn new(turns: Vec<Turn>) -> Self {
        Self::with(turns, |_| {})
    }

    /// A stand whose data directory `before` may change before the job is opened.
    fn with(turns: Vec<Turn>, before: impl FnOnce(&Path)) -> Self {
        Self::build(turns, before, |_| None, None)
    }

    /// A stand with one more tool for the session, over the workspace.
    fn build(
        turns: Vec<Turn>,
        before: impl FnOnce(&Path),
        extra: impl FnOnce(&Arc<Workspace>) -> Option<Arc<dyn ChatTool>>,
        tool_wait: Option<Duration>,
    ) -> Self {
        Self::build_on(turns, before, extra, tool_wait, None)
    }

    /// A stand whose session may also run on a fake `claude` (see [`FakeClaude`]).
    fn build_on(
        turns: Vec<Turn>,
        before: impl FnOnce(&Path),
        extra: impl FnOnce(&Arc<Workspace>) -> Option<Arc<dyn ChatTool>>,
        tool_wait: Option<Duration>,
        claude: Option<&FakeClaude>,
    ) -> Self {
        let base = std::env::temp_dir().join(format!(
            "cb-setup-job-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let rig = Rig::build(
            &base,
            rt.handle().clone(),
            turns,
            None,
            before,
            extra,
            tool_wait,
            claude.map(|claude| claude.install(&base.join("bin"), &base.join("data/workspace"))),
        );
        let server = Server::bind(&base.join("agent.sock"))
            .unwrap()
            .with_setup(rig.job.clone())
            .with_dashboard(Dashboard::open(Arc::clone(&rig.workspace)));
        let socket = server.path().to_path_buf();
        std::thread::spawn(move || {
            let _ = server.serve();
        });
        Self {
            base,
            socket,
            rig,
            runtime: rt,
        }
    }

    fn ask(&self, line: &str) -> Value {
        let reply = request(&self.socket, line, Duration::from_secs(10)).unwrap();
        serde_json::from_str(&reply).unwrap()
    }

    fn status(&self) -> Value {
        self.ask("dashboard-setup-status")
    }

    fn wait_for_state(&self, state: &str) -> Value {
        let mut last = Value::Null;
        wait_for(state, || {
            last = self.status();
            last["state"] == state
        });
        last
    }

    fn hold(&self) -> &common::hold::Hold {
        &self.rig.hold
    }

    fn read(&self, path: &str) -> Option<String> {
        self.rig.read(path)
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// A fake `claude` for the setup on Claude Code: a shell script that keeps, for its run `n`, its
/// process id, its arguments (`args<n>.txt`) and the message it read (`message<n>.txt`), then runs
/// `run<n>.sh` in the workspace folder, or the last of `runs` when there are fewer. `files` are put
/// next to it for the runs to copy. One that is not `found` is not installed.
struct FakeClaude {
    runs: Vec<String>,
    files: Vec<(&'static str, String)>,
    found: bool,
}

impl FakeClaude {
    fn running(runs: Vec<String>) -> Self {
        Self {
            runs,
            files: Vec::new(),
            found: true,
        }
    }

    fn missing() -> Self {
        Self {
            found: false,
            ..Self::running(Vec::new())
        }
    }

    /// The script in `bin`, and the setup that runs it in the folder `workspace`.
    fn install(&self, bin: &Path, workspace: &Path) -> ClaudeSetup {
        let setup = ClaudeSetup::new(workspace.to_path_buf()).with_idle(Duration::from_secs(10));
        std::fs::create_dir_all(bin).unwrap();
        if !self.found {
            return setup.with_search(Search {
                path: Some(bin.into()),
                home: None,
                system: false,
                env: Vec::new(),
            });
        }
        for (name, content) in &self.files {
            std::fs::write(bin.join(name), content).unwrap();
        }
        for (n, run) in self.runs.iter().enumerate() {
            std::fs::write(bin.join(format!("run{}.sh", n + 1)), run).unwrap();
        }
        let last = self.runs.len();
        let program = bin.join("claude");
        let body = format!(
            "#!/bin/sh\nd=\"$(dirname \"$0\")\"\necho $$ >> \"$d/pids.txt\"\n\
             n=$(wc -l < \"$d/pids.txt\" | tr -d ' ')\nprintf '%s\\n' \"$@\" > \"$d/args$n.txt\"\n\
             read -r message\nprintf '%s\\n' \"$message\" > \"$d/message$n.txt\"\n\
             f=\"$d/run$n.sh\"\n[ -f \"$f\" ] || f=\"$d/run{last}.sh\"\n. \"$f\"\n"
        );
        std::fs::write(&program, body).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        setup.with_program(program)
    }
}

/// A run of the fake `claude` that copies the files `names` of its folder into the workspace and
/// ends its turn well.
fn writes(names: &[(&str, &str)]) -> String {
    let mut run = copies(names);
    run.push_str(&echo(&[delta("The dashboard is set up."), success()]));
    run
}

/// The part of a run of the fake `claude` that copies the files `names` of its folder into the
/// workspace, with a call for each.
fn copies(names: &[(&str, &str)]) -> String {
    let mut run = String::new();
    for (from, to) in names {
        if let Some((folder, _)) = to.rsplit_once('/') {
            let _ = writeln!(run, "mkdir -p '{folder}'");
        }
        let _ = writeln!(run, "cp \"$d/{from}\" '{to}'");
    }
    // One call for each file, as Claude Code makes them.
    let lines: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(n, (_, to))| {
            call(
                &format!("toolu_{n}"),
                "Write",
                &json!({ "file_path": to, "content": "…" }),
            )
        })
        .collect();
    run.push_str(&echo(&lines));
    run
}

impl Stand {
    /// A stand whose session runs on `claude`, with Claude Code chosen and no model set; the
    /// model of the settings would answer `turns`.
    fn on_claude(claude: &FakeClaude, turns: Vec<Turn>) -> Self {
        let stand = Self::on_claude_with_model(claude, turns);
        stand.apply(r#"{"model":{"remove_key":true}}"#);
        stand
    }

    /// As [`Stand::on_claude`], with the model of the settings still set.
    fn on_claude_with_model(claude: &FakeClaude, turns: Vec<Turn>) -> Self {
        let stand = Self::build_on(turns, |_| {}, |_| None, None, Some(claude));
        stand.apply(r#"{"chat":{"harness":"claude-code"}}"#);
        stand
    }

    fn apply(&self, update: &str) {
        self.rig
            .settings
            .apply(Update::parse(update).unwrap())
            .unwrap();
    }

    fn bin(&self, name: &str) -> String {
        std::fs::read_to_string(self.base.join("bin").join(name)).unwrap_or_default()
    }

    /// The process ids of the fake `claude`'s runs.
    fn claude_runs(&self) -> Vec<String> {
        self.bin("pids.txt").lines().map(str::to_owned).collect()
    }

    fn claude_args(&self, run: usize) -> Vec<String> {
        self.bin(&format!("args{run}.txt"))
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// The files of a whole run: the findings, the report and `document` as the dashboard.
fn run_files(document: &Value) -> Vec<(&'static str, String)> {
    vec![
        ("findings.json", findings().to_string()),
        ("report.md", REPORT.to_string()),
        ("dashboard.json", document.to_string()),
    ]
}

const ALL_FILES: [(&str, &str); 3] = [
    ("dashboard.json", ACTIVITY_FILE),
    ("findings.json", "findings.json"),
    ("report.md", "setup-report.md"),
];

#[test]
fn with_claude_code_chosen_the_run_is_done_on_claude_code_with_or_without_a_model() {
    for model_kept in [false, true] {
        run_on_claude_code(model_kept);
    }
}

fn run_on_claude_code(model_kept: bool) {
    let document = dashboard(&["lab"], &json!({ "shop": "PLAT" }));
    let claude = FakeClaude {
        files: run_files(&document),
        ..FakeClaude::running(vec![writes(&ALL_FILES)])
    };
    // The model of the settings would answer too: it must not be asked.
    let stand = if model_kept {
        Stand::on_claude_with_model(&claude, run_of(&document))
    } else {
        Stand::on_claude(&claude, run_of(&document))
    };

    let started = stand.ask("dashboard-setup-start");
    assert_eq!(started["state"], "writing_files", "{started}");
    let done = stand.wait_for_state("done");
    assert_eq!(done["report"], REPORT);
    assert!(done["sent"].as_u64().unwrap() > 0, "{done}");
    assert!(done["received"].as_u64().unwrap() > 0, "{done}");
    assert_no_session_text(&done);
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    assert_eq!(page["payload"]["hidden_projects"], json!(["lab"]));
    // One turn of Claude Code, and no request to a model address.
    assert_eq!(stand.claude_runs().len(), 1);
    assert!(stand.rig.bodies().is_empty());
    // It was told the setup and its start, in its first message.
    let message: Value = serde_json::from_str(&stand.bin("message1.txt")).unwrap();
    let blocks = message["message"]["content"].as_array().unwrap();
    assert_eq!(blocks[0]["text"], CLAUDE_INSTRUCTION);
    assert_eq!(blocks[1]["text"], "Set up my dashboard.");
    // Its rules: the file tools in the workspace folder only, `history` and `setup-notes` closed to writes and its
    // own `.claude` to every tool, no shell, no sub-agents, and no settings file of the person.
    let args = stand.claude_args(1);
    let root = std::fs::canonicalize(stand.base.join("data/workspace")).unwrap();
    let root = root.to_string_lossy();
    let root = root.trim_start_matches('/');
    assert_eq!(
        after(&args, "--allowedTools"),
        ["Read", "Glob", "Grep", "Edit", "Write"]
            .map(|tool| format!("{tool}(//{root}/**)"))
            .join(",")
    );
    let denied: Vec<&str> = after(&args, "--disallowedTools").split(',').collect();
    for rule in [
        "Bash".to_string(),
        "Task".to_string(),
        "Agent".to_string(),
        format!("Write(//{root}/history/**)"),
        format!("Edit(//{root}/history/**)"),
        format!("Write(//{root}/setup-notes/**)"),
        format!("Edit(//{root}/setup-notes/**)"),
        format!("Read(//{root}/.claude/**)"),
        format!("Glob(//{root}/.claude/**)"),
        format!("Grep(//{root}/.claude/**)"),
        format!("Edit(//{root}/.claude/**)"),
        format!("Write(//{root}/.claude/**)"),
    ] {
        assert!(denied.contains(&rule.as_str()), "{rule} in {denied:?}");
    }
    // The built-in tools it has, and no others.
    assert_eq!(after(&args, "--tools"), "Read,Glob,Grep,Edit,Write");
    assert_eq!(after(&args, "--setting-sources"), "");
    assert_eq!(after(&args, "--permission-mode"), "dontAsk");
    assert!(args.iter().any(|a| a == "--session-id"), "{args:?}");
    // The same model for everyone, whatever the default of their account is.
    assert_eq!(after(&args, "--model"), "opus");
}

#[test]
fn an_account_that_cannot_use_the_model_builds_the_dashboard_on_its_default() {
    // What Claude Code says then: a text of its own, and a result that is an error.
    let text = "There's an issue with the selected model (opus). It may not exist or you may not \
                have access to it.";
    let refused = echo(&[
        json!({"type":"assistant","message":{"model":"<synthetic>","role":"assistant",
            "content":[{"type":"text","text":text}]}})
        .to_string(),
        json!({"type":"result","subtype":"success","is_error":true,"api_error_status":404,
            "api_error_type":"not_found_error","result":text,"total_cost_usd":0,
            "usage":{"input_tokens":0,"output_tokens":0}})
        .to_string(),
    ]);
    let mut files = run_files(&dashboard(&["lab"], &json!({})));
    files.push(("bad.json", "{".to_owned()));
    // The default model writes a file wrong, and is told so.
    let mut wrong = ALL_FILES;
    wrong[0].0 = "bad.json";
    let claude = FakeClaude {
        files,
        ..FakeClaude::running(vec![refused, writes(&wrong), writes(&ALL_FILES)])
    };
    let stand = Stand::on_claude(&claude, Vec::new());
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");

    assert_eq!(stand.claude_runs().len(), 3);
    let [asked, default, fixed] = [1, 2, 3].map(|run| stand.claude_args(run));
    assert_eq!(after(&asked, "--model"), "opus");
    for args in [&default, &fixed] {
        assert!(!args.iter().any(|a| a == "--model"), "{args:?}");
    }
    // The setup is told again, to a session of its own, and so is the fix.
    assert_eq!(stand.bin("message2.txt"), stand.bin("message1.txt"));
    let ids = [&asked, &default, &fixed].map(|args| after(args, "--session-id"));
    assert_ne!(ids[0], ids[1]);
    assert_ne!(ids[1], ids[2]);
}

#[test]
fn a_run_the_default_model_fails_too_says_so_and_does_not_start_again() {
    let refused = echo(
        &[json!({"type":"result","subtype":"success","is_error":true,
        "api_error_type":"not_found_error","result":"no such model"})
        .to_string()],
    );
    let stand = Stand::on_claude(&FakeClaude::running(vec![refused]), Vec::new());
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"].as_str().unwrap().contains("Claude Code"),
        "{failed}"
    );
    assert_eq!(stand.claude_runs().len(), 2);
}

#[test]
fn what_the_check_finds_is_told_to_a_short_session_and_the_files_are_kept_once_they_pass() {
    let good = dashboard(&["lab"], &json!({}));
    let not_a_dashboard = json!({ "type": "not a dashboard" }).to_string();
    // The first turn writes files wrong, or leaves the findings out (`None`); the session is told
    // every problem, in the order of the files.
    for (wrong, told) in [
        (
            vec![("dashboard.json", Some(not_a_dashboard))],
            vec!["`dashboards/activity.json` does not pass its type"],
        ),
        (
            vec![("dashboard.json", Some("{]".to_owned()))],
            vec!["`dashboards/activity.json` is not JSON."],
        ),
        // A file that ends too early holds only a part of what was found.
        (
            vec![("dashboard.json", Some("{".to_owned()))],
            vec!["`dashboards/activity.json` is missing or cannot be read."],
        ),
        (
            vec![("findings.json", Some("{\"trackers\": [".to_owned()))],
            vec!["`findings.json` is missing or cannot be read."],
        ),
        (
            vec![("findings.json", Some(String::new()))],
            vec!["`findings.json` is missing or cannot be read."],
        ),
        (
            vec![("findings.json", Some("[]".to_owned()))],
            vec!["`findings.json` is not a JSON object."],
        ),
        (
            vec![("report.md", Some("x".repeat(70_000)))],
            vec!["`setup-report.md` is longer than 64 KB, or not text."],
        ),
        (
            vec![("findings.json", None)],
            vec!["`findings.json` is missing or cannot be read."],
        ),
        (
            vec![
                ("dashboard.json", Some("{]".to_owned())),
                ("findings.json", Some("[]".to_owned())),
            ],
            vec![
                "`findings.json` is not a JSON object.",
                "`dashboards/activity.json` is not JSON.",
            ],
        ),
    ] {
        let mut files = run_files(&good);
        let mut first = ALL_FILES.to_vec();
        for (name, text) in &wrong {
            match text {
                Some(text) => {
                    for file in &mut files {
                        if file.0 == *name {
                            file.1.clone_from(text);
                        }
                    }
                }
                None => first.retain(|(from, _)| from != name),
            }
        }
        let told = told.join(" ");
        for (name, text) in run_files(&good) {
            files.push((fixed(name), text));
        }
        let second: Vec<(&str, &str)> = ALL_FILES
            .iter()
            .map(|(name, to)| (fixed(name), *to))
            .collect();
        let claude = FakeClaude {
            files,
            ..FakeClaude::running(vec![writes(&first), writes(&second)])
        };
        let stand = Stand::on_claude(&claude, Vec::new());
        stand.ask("dashboard-setup-start");
        let done = stand.wait_for_state("done");
        assert_eq!(done["report"], REPORT, "{told}");

        assert_eq!(stand.claude_runs().len(), 2, "{told}");
        // The second session is not the first one again, which would send all it read once more.
        let [first, second] = [1, 2].map(|run| stand.claude_args(run));
        assert!(!second.iter().any(|a| a == "--resume"), "{second:?}");
        assert_ne!(
            after(&first, "--session-id"),
            after(&second, "--session-id")
        );
        let blocks = told_in(&stand.bin("message2.txt"));
        assert!(
            blocks.last().unwrap().contains(&told),
            "{told} in {blocks:?}"
        );
        // Files that are there are only put right; what was not written needs the whole setup.
        if told.contains("is missing") {
            assert_eq!(blocks[0], CLAUDE_INSTRUCTION, "{told}");
        } else {
            assert_eq!(blocks[0], CLAUDE_FIX_INSTRUCTION, "{told}");
            assert_eq!(blocks.len(), 2, "{told}");
        }
        let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
        assert_eq!(page["payload"]["hidden_projects"], json!(["lab"]));
    }
}

/// The texts of the `message` that a run of the fake `claude` was given.
fn told_in(message: &str) -> Vec<String> {
    let message: Value = serde_json::from_str(message).unwrap();
    let blocks = message["message"]["content"].as_array().unwrap();
    blocks
        .iter()
        .map(|block| block["text"].as_str().unwrap().to_owned())
        .collect()
}

/// The name under which a run of the fake `claude` finds the fixed copy of the file `name`.
fn fixed(name: &str) -> &'static str {
    match name {
        "dashboard.json" => "fixed-dashboard.json",
        "findings.json" => "fixed-findings.json",
        _ => "fixed-report.md",
    }
}

#[test]
fn a_rerun_on_claude_code_is_told_to_start_from_the_files_there() {
    let document = dashboard(&[], &json!({}));
    let claude = FakeClaude {
        files: run_files(&document),
        ..FakeClaude::running(vec![writes(&ALL_FILES)])
    };
    let stand = Stand::on_claude(&claude, Vec::new());
    for _ in 0..2 {
        stand.ask("dashboard-setup-start");
        stand.wait_for_state("done");
    }
    let start = |run: usize| {
        let message: Value =
            serde_json::from_str(&stand.bin(&format!("message{run}.txt"))).unwrap();
        message["message"]["content"][1]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(start(1), "Set up my dashboard.");
    assert!(
        start(2).starts_with("Set up my dashboard again."),
        "{}",
        start(2)
    );
}

#[test]
fn a_dashboard_still_refused_after_the_fixes_fails_the_run_and_the_old_one_stays() {
    let claude = FakeClaude {
        files: run_files(&json!({ "type": "not a dashboard" })),
        ..FakeClaude::running(vec![writes(&ALL_FILES)])
    };
    let stand = Stand::on_claude(&claude, Vec::new());
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("does not pass its type"),
        "{failed}"
    );
    // The first turn and one for each fix.
    assert_eq!(stand.claude_runs().len(), 1 + FIXES);
    assert_untouched(&stand, &before);
}

#[test]
fn with_my_model_chosen_the_session_stays_on_it_though_claude_code_is_there() {
    let document = dashboard(&[], &json!({}));
    let claude = FakeClaude::running(vec![writes(&ALL_FILES)]);
    let stand = Stand::build_on(run_of(&document), |_| {}, |_| None, None, Some(&claude));
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    assert!(stand.claude_runs().is_empty());
    assert_eq!(stand.rig.bodies().len(), 2);
}

#[test]
fn a_claude_code_that_cannot_run_the_session_fails_the_run_in_plain_words() {
    let limit = json!({ "type": "result", "subtype": "success", "is_error": true,
        "result": "Claude AI usage limit reached|1900000000" });
    for (claude, reason) in [
        (FakeClaude::missing(), "Claude Code is not installed"),
        (
            FakeClaude::running(vec![
                "echo 'Not logged in · Please run /login' >&2\nexit 1".into(),
            ]),
            construct_agent::claude_code::SIGN_IN_HINT,
        ),
        (
            FakeClaude::running(vec![echo(&[limit.to_string()])]),
            "usage limit",
        ),
        (
            FakeClaude::running(vec!["exit 3".into()]),
            "Claude Code stopped unexpectedly",
        ),
        // It wrote every file before it hit the limit: they are put back.
        (
            FakeClaude {
                files: run_files(&dashboard(&["lab"], &json!({}))),
                ..FakeClaude::running(vec![format!(
                    "{}{}",
                    copies(&ALL_FILES),
                    echo(&[limit.to_string()])
                )])
            },
            "usage limit",
        ),
    ] {
        let stand = Stand::on_claude(&claude, Vec::new());
        let before = stand.read(ACTIVITY_FILE).unwrap();
        stand.ask("dashboard-setup-start");
        let failed = stand.wait_for_state("failed");
        let error = failed["error"].as_str().unwrap();
        assert!(error.contains(reason), "{reason}: {error}");
        assert_untouched(&stand, &before);
    }
}

#[test]
fn a_call_claude_code_is_still_writing_counts_as_received_and_once_whole_counts_once() {
    let document = dashboard(&[], &json!({}));
    // The first call of `writes`, written in two pieces before it is whole; then the turn waits
    // for `go`.
    let input = json!({ "file_path": ACTIVITY_FILE, "content": "…" }).to_string();
    let (first, second) = input.split_at(10);
    let mut run = echo(&[arguments(first), arguments(second)]);
    run.push_str("while [ ! -f \"$d/go\" ]; do sleep 0.05; done\n");
    run.push_str(&writes(&ALL_FILES));
    let claude = FakeClaude {
        files: run_files(&document),
        ..FakeClaude::running(vec![run])
    };
    let stand = Stand::on_claude(&claude, Vec::new());
    stand.ask("dashboard-setup-start");

    wait_for("the pieces to be counted", || {
        stand.status()["received"].as_u64().unwrap() > 0
    });
    assert_eq!(stand.status()["received"], input.len());
    std::fs::write(stand.base.join("bin").join("go"), "").unwrap();
    let done = stand.wait_for_state("done");
    let calls: usize = ALL_FILES
        .iter()
        .map(|(_, to)| "Write".len() + json!({ "file_path": to, "content": "…" }).to_string().len())
        .sum();
    assert_eq!(
        done["received"],
        calls + "The dashboard is set up.".len(),
        "{done}"
    );
}

#[test]
fn a_cancel_ends_a_session_on_claude_code_within_two_seconds_and_leaves_no_claude() {
    let claude = FakeClaude::running(vec!["sleep 30".into()]);
    let stand = Stand::on_claude(&claude, Vec::new());
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    wait_for("claude to start", || !stand.claude_runs().is_empty());

    let asked = Instant::now();
    stand.ask("dashboard-setup-cancel");
    stand.wait_for_state("cancelled");
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "{:?}",
        asked.elapsed()
    );
    assert_untouched(&stand, &before);
    let pid = stand.claude_runs().remove(0);
    wait_for("claude to end", || {
        !std::process::Command::new("kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    });
}

/// The baseline the last finished run left, as text.
fn baseline(stand: &Stand) -> Option<String> {
    std::fs::read_to_string(stand.rig.data.join("setup-baseline.json")).ok()
}

/// A tool that does not return until it is let go, and then writes the dashboard: what a tool
/// call that a stop did not wait for does.
struct Late {
    workspace: Arc<Workspace>,
    started: Arc<AtomicBool>,
    release: Arc<AtomicBool>,
}

impl ChatTool for Late {
    fn name(&self) -> &'static str {
        "late"
    }

    fn description(&self) -> &'static str {
        "Writes late."
    }

    fn schema(&self) -> &'static str {
        r#"{"type":"object","properties":{}}"#
    }

    fn run(&self, _: &str) -> Result<String, String> {
        self.started.store(true, Ordering::SeqCst);
        while !self.release.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.workspace.write(ACTIVITY_FILE, "late").unwrap();
        // As the file tools of the session do, once they have written.
        self.workspace.note_left(ACTIVITY_FILE);
        Ok("late".into())
    }
}

/// Lets a held tool go when the test ends, however it ends: a failed assertion must not leave the
/// tool blocked, or the runtime would wait for it at shutdown and the failure would be a hang.
struct Release(Arc<AtomicBool>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// An answer must not hold any text of a session.
fn assert_no_session_text(answer: &Value) {
    let text = answer.to_string();
    assert!(!text.contains(SECRET), "{text}");
    assert!(!text.contains("work on the"), "{text}");
}

#[test]
fn the_commands_start_the_run_show_its_steps_and_end_it() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({ "shop": "PLAT" }))));
    assert_eq!(stand.status()["state"], "idle");

    stand.hold().at(Step::ReadingAndBuilding);
    let started = stand.ask(r#"dashboard-setup-start {"days":3}"#);
    assert_eq!(started["state"], "writing_files", "{started}");
    let reading = stand.wait_for_state("reading_and_building");
    // The files are written: three sessions, and the size of their text.
    assert_eq!(reading["sessions"], 3, "{reading}");
    assert!(reading["text_bytes"].as_u64().unwrap() > 3 * SECRET.len() as u64);
    assert!(reading.get("report").is_none());
    assert_no_session_text(&reading);
    let history = stand.rig.workspace.glob("history/*.txt", "").unwrap();
    assert_eq!(history.len(), 3, "{history:?}");

    stand.hold().release();
    let done = stand.wait_for_state("done");
    assert_eq!(done["sessions"], 3);
    assert!(done["sent"].as_u64().unwrap() > 0, "{done}");
    assert!(done["received"].as_u64().unwrap() > 0, "{done}");
    assert_eq!(done["report"], REPORT);
    assert_no_session_text(&done);
    // The session files went with the run.
    assert!(
        stand
            .rig
            .workspace
            .glob("history/*", "")
            .unwrap()
            .is_empty()
    );
    // The dashboard is the one the session wrote.
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    assert_eq!(page["payload"]["hidden_projects"], json!(["lab"]));
    // What was kept aside for the run is gone.
    assert!(!stand.rig.data.join("setup-before.json").exists());
    // A run that is done cannot be cancelled.
    assert_eq!(
        stand.ask("dashboard-setup-cancel")["error"],
        "no setup run is going"
    );
}

#[test]
fn a_second_start_while_a_run_goes_is_refused_with_a_reason() {
    let stand = Stand::new(run_of(&dashboard(&[], &json!({}))));
    stand.hold().at(Step::ReadingAndBuilding);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("reading_and_building");

    let refused = stand.ask("dashboard-setup-start");
    let reason = refused["error"].as_str().unwrap();
    assert!(reason.contains("already going"), "{reason}");
    // The run goes on as it was.
    assert_eq!(stand.status()["state"], "reading_and_building");

    stand.hold().release();
    stand.wait_for_state("done");
}

#[test]
fn a_start_is_refused_with_collection_off_no_model_or_a_bad_period() {
    let stand = Stand::new(Vec::new());
    set_collection(&stand.rig.settings, r#"{"enabled":false}"#);
    let refused = stand.ask("dashboard-setup-start");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("collection is off"),
        "{refused}"
    );
    set_collection(&stand.rig.settings, r#"{"enabled":true}"#);
    assert_eq!(
        stand.ask(r#"dashboard-setup-start {"days":0}"#)["error"],
        "days must be positive"
    );
    assert!(
        stand.ask(r#"dashboard-setup-start {"weeks":1}"#)["error"]
            .as_str()
            .unwrap()
            .contains("not valid")
    );
    stand
        .rig
        .settings
        .apply(
            construct_agent::settings::Update::parse(r#"{"model":{"remove_key":true}}"#).unwrap(),
        )
        .unwrap();
    let refused = stand.ask("dashboard-setup-start");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("no model is set"),
        "{refused}"
    );
    // Nothing started, nothing was sent to the model.
    assert_eq!(stand.status()["state"], "idle");
    assert!(stand.rig.bodies().is_empty());
}

/// What a cancelled or failed run must leave: the dashboard as it was, no findings and no report.
fn assert_untouched(stand: &Stand, dashboard_before: &str) {
    assert_eq!(stand.read(ACTIVITY_FILE).as_deref(), Some(dashboard_before));
    assert_eq!(stand.read("findings.json"), None);
    assert_eq!(stand.read("setup-report.md"), None);
    assert!(
        stand
            .rig
            .workspace
            .glob("history/*", "")
            .unwrap()
            .is_empty()
    );
    assert!(!stand.rig.data.join("setup-before.json").exists());
}

#[test]
fn a_cancel_ends_the_run_at_the_writing_of_the_files() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.hold().at(Step::WritingFiles);
    stand.ask("dashboard-setup-start");
    wait_for("the first step", || {
        stand.hold().reached(Step::WritingFiles)
    });
    stand.ask("dashboard-setup-cancel");
    stand.hold().release();
    let end = stand.wait_for_state("cancelled");
    assert_no_session_text(&end);
    assert_untouched(&stand, &before);
    // The model was never asked.
    assert!(stand.rig.bodies().is_empty());
}

#[test]
fn a_cancel_ends_the_run_between_the_files_and_the_session() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.hold().at(Step::ReadingAndBuilding);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("reading_and_building");
    stand.ask("dashboard-setup-cancel");
    stand.hold().release();
    stand.wait_for_state("cancelled");
    assert_untouched(&stand, &before);
    assert!(stand.rig.bodies().is_empty());
}

#[test]
fn a_cancel_stops_a_session_that_waits_for_the_model() {
    // The model never answers its first request.
    let stand = Stand::new(vec![Turn::Silence]);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    wait_for("the request", || !stand.rig.bodies().is_empty());
    let sent = stand.status()["sent"].as_u64().unwrap();
    assert!(
        sent > 0,
        "the size sent so far is shown while the session runs"
    );
    stand.ask("dashboard-setup-cancel");
    let end = stand.wait_for_state("cancelled");
    assert!(end["sent"].as_u64().unwrap() >= sent);
    assert_untouched(&stand, &before);
}

#[test]
fn a_cancel_after_the_session_wrote_its_files_puts_the_old_ones_back() {
    // The session writes everything, then waits for a model turn that is held back.
    let open = Arc::new(AtomicBool::new(false));
    let mut turns = run_of(&dashboard(&["lab"], &json!({})));
    turns[1] = Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")));
    let stand = Stand::new(turns);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    wait_for("the second request", || stand.rig.bodies().len() >= 2);
    assert!(stand.read("findings.json").is_some());
    stand.ask("dashboard-setup-cancel");
    stand.wait_for_state("cancelled");
    assert_untouched(&stand, &before);
    open.store(true, Ordering::SeqCst);
}

#[test]
fn a_chat_edit_of_the_dashboard_during_a_run_that_ends_undone_is_still_there() {
    // The session writes everything, then waits for a model turn that is held back.
    let open = Arc::new(AtomicBool::new(false));
    let mut turns = run_of(&dashboard(&["lab"], &json!({})));
    turns[1] = Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")));
    let stand = Stand::new(turns);
    stand.ask("dashboard-setup-start");
    wait_for("the second request", || stand.rig.bodies().len() >= 2);
    assert!(stand.read("findings.json").is_some());
    // An edit of the chat, as its `Edit` tool makes it, on the page the run has written.
    stand
        .rig
        .workspace
        .edit(
            ACTIVITY_FILE,
            r#""hidden_projects":["lab"]"#,
            r#""hidden_projects":["lab","chat-edit"]"#,
            false,
        )
        .unwrap();
    stand.ask("dashboard-setup-cancel");
    stand.wait_for_state("cancelled");
    open.store(true, Ordering::SeqCst);
    // The run's own files that nobody changed are put back; the edited page is kept as it is.
    assert!(stand.read(ACTIVITY_FILE).unwrap().contains("chat-edit"));
    assert_eq!(stand.read("findings.json"), None);
    assert_eq!(stand.read("setup-report.md"), None);
}

#[test]
fn a_kept_copy_put_back_later_does_not_overwrite_a_file_the_chat_changed() {
    let open = Arc::new(AtomicBool::new(false));
    let mut turns = run_of(&dashboard(&["lab"], &json!({})));
    turns[1] = Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")));
    let stand = Stand::new(turns);
    stand.ask("dashboard-setup-start");
    wait_for("the second request", || stand.rig.bodies().len() >= 2);
    stand
        .rig
        .workspace
        .edit(
            ACTIVITY_FILE,
            r#""hidden_projects":["lab"]"#,
            r#""hidden_projects":["lab","chat-edit"]"#,
            false,
        )
        .unwrap();
    // The findings cannot be put back, so the old files are kept aside.
    block(&stand, "findings.json");
    stand.ask("dashboard-setup-cancel");
    stand.wait_for_state("failed");
    open.store(true, Ordering::SeqCst);
    assert!(stand.rig.data.join("setup-before.json").exists());

    // The run's end put the report back (it was none) before it failed on the findings; the
    // person writes a report of their own after that.
    assert_eq!(stand.read("setup-report.md"), None);
    stand
        .rig
        .workspace
        .write("setup-report.md", "my own report")
        .unwrap();

    // Put back later from the kept copy: only the findings are still to be put back, and
    // neither the page the chat changed nor the person's report is written over.
    unblock(&stand, "findings.json");
    stand.rig.job.erase().unwrap();
    assert!(stand.read(ACTIVITY_FILE).unwrap().contains("chat-edit"));
    assert_eq!(stand.read("findings.json"), None);
    assert_eq!(
        stand.read("setup-report.md").as_deref(),
        Some("my own report")
    );
}

#[test]
fn a_cancel_while_the_facts_are_sent_ends_the_run_and_puts_the_old_files_back() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    *stand.rig.host.delay.lock().unwrap() = Duration::from_millis(700);
    stand.ask("dashboard-setup-start");
    wait_for("the call to the host", || stand.rig.host.count() == 1);
    stand.ask("dashboard-setup-cancel");
    stand.wait_for_state("cancelled");
    assert_untouched(&stand, &before);
}

#[test]
fn switching_collection_off_while_the_run_goes_ends_it_before_the_session_sends_anything() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.hold().at(Step::ReadingAndBuilding);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("reading_and_building");
    set_collection(&stand.rig.settings, r#"{"enabled":false}"#);
    stand.hold().release();
    stand.wait_for_state("cancelled");
    assert_untouched(&stand, &before);
    assert!(stand.rig.bodies().is_empty());
    assert_eq!(stand.rig.host.count(), 0);
}

#[test]
fn a_run_that_fails_leaves_the_old_dashboard_as_it_was() {
    // The session writes a dashboard that does not pass its type.
    let mut broken = dashboard(&["lab"], &json!({}));
    broken["payload"]["widgets"] = json!("none");
    let stand = Stand::new(run_of(&broken));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("does not pass its type"),
        "{failed}"
    );
    assert_untouched(&stand, &before);
    assert_no_session_text(&failed);
    // Nothing was told to the host.
    assert_eq!(stand.rig.host.count(), 0);
}

#[test]
fn a_session_that_leaves_no_findings_or_findings_that_are_no_object_fails_the_run() {
    let only_dashboard = vec![
        Turn::Calls(vec![write(
            ACTIVITY_FILE,
            &dashboard(&["lab"], &json!({})).to_string(),
        )]),
        Turn::Text("done"),
    ];
    let stand = Stand::new(only_dashboard);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"].as_str().unwrap().contains("no findings"),
        "{failed}"
    );
    assert_untouched(&stand, &before);

    let list = vec![
        Turn::Calls(vec![
            write("findings.json", "[1, 2]"),
            write(ACTIVITY_FILE, &dashboard(&["lab"], &json!({})).to_string()),
        ]),
        Turn::Text("done"),
    ];
    let stand = Stand::new(list);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("not a JSON object"),
        "{failed}"
    );
    assert_untouched(&stand, &before);
}

#[test]
fn a_model_that_refuses_fails_the_run_with_a_plain_reason() {
    let stand = Stand::new(vec![Turn::Error]);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .starts_with("the session failed")
    );
    assert_untouched(&stand, &before);
}

/// An answerer for the notes that keeps what it was asked.
struct Notes {
    asked: std::sync::Mutex<Vec<String>>,
    unavailable: bool,
}

#[async_trait::async_trait]
impl construct_agent::activity::label::Ask for Notes {
    async fn ask(&self, system: &str, user: &str) -> construct_agent::activity::label::Answer {
        if system == construct_agent::profile_build::INSTRUCTION {
            // The call that builds the profile: nothing to say, and not a notes reading.
            return construct_agent::activity::label::Answer::Text(
                r#"{"statements":[],"kinds":[]}"#.into(),
            );
        }
        if system == construct_agent::session_guesses::INSTRUCTION {
            // The call about the guesses: nothing to confirm or add, and not a notes reading.
            return construct_agent::activity::label::Answer::Text("{}".into());
        }
        self.asked.lock().unwrap().push(user.to_owned());
        if self.unavailable {
            construct_agent::activity::label::Answer::Unavailable
        } else {
            // The notes, and below their line nothing to confirm or add about the guesses.
            construct_agent::activity::label::Answer::Text(format!(
                "a note: \"quote\"\n{}\n{{}}",
                construct_agent::session_notes::GUESSES_LINE
            ))
        }
    }
}

fn wait_for_job(job: &construct_agent::dashboard_setup::SetupJob, state: &str) -> Value {
    let mut last = Value::Null;
    wait_for(state, || {
        last = job.status();
        last["state"] == state
    });
    last
}

#[test]
fn a_run_with_notes_reads_every_session_in_time_order_then_builds_the_dashboard_and_removes_all() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let notes = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: false,
    });
    let job = stand.rig.job_with_notes(notes.clone());
    let _ = job.start("");
    wait_for_job(&job, "done");

    let asked = notes.asked.lock().unwrap().concat();
    // The made-up sessions, from the real session files, oldest first by the time in their headers.
    let firsts: Vec<&str> = asked
        .lines()
        .filter_map(|line| line.strip_prefix("first: "))
        .collect();
    assert_eq!(firsts.len(), 3, "{asked}");
    assert!(firsts.iter().all(|first| !first.is_empty()));
    assert!(
        firsts.windows(2).all(|pair| pair[0] <= pair[1]),
        "{firsts:?}"
    );
    // The dashboard is built, and neither the session files nor the notes are left.
    assert!(stand.read(ACTIVITY_FILE).is_some());
    assert!(!stand.base.join("data/workspace/history").exists());
    assert!(!stand.base.join("data/workspace/setup-notes").exists());
}

#[test]
fn a_run_with_notes_on_claude_code_starts_the_dashboard_from_them() {
    let claude = FakeClaude {
        files: run_files(&dashboard(&["lab"], &json!({}))),
        ..FakeClaude::running(vec![writes(&ALL_FILES)])
    };
    let stand = Stand::on_claude(&claude, Vec::new());
    let notes = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: false,
    });
    let job = stand.rig.job_with_notes(notes);
    let _ = job.start("");
    wait_for_job(&job, "done");

    let message: Value = serde_json::from_str(&stand.bin("message1.txt")).unwrap();
    let blocks: Vec<&str> = message["message"]["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["text"].as_str().unwrap())
        .collect();
    let [instruction, material, start] = blocks[..] else {
        panic!("{blocks:?}");
    };
    assert_eq!(instruction, CLAUDE_NOTES_INSTRUCTION);
    assert_eq!(start, "Set up my dashboard.");
    // Each session file is listed with its notes, and the notes are there.
    let listed = material
        .lines()
        .filter(|line| line.starts_with("history/") && line.ends_with("| below"))
        .count();
    assert_eq!(listed, 3, "{material}");
    assert!(material.contains("=== the notes, oldest session first ==="));
}

#[test]
fn a_run_whose_model_gives_no_answer_for_the_notes_fails_and_leaves_no_session_files() {
    let stand = Stand::new(Vec::new());
    let notes = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: true,
    });
    let job = stand.rig.job_with_notes(notes);
    let _ = job.start("");
    let failed = wait_for_job(&job, "failed");
    assert!(failed["error"].as_str().unwrap().contains("no answer"));
    assert!(!stand.base.join("data/workspace/history").exists());
}

#[test]
fn a_failed_run_keeps_its_notes_the_next_run_reads_nothing_again_and_a_done_run_removes_them() {
    // The first run's session fails; the second one's builds the dashboard.
    let mut turns = vec![Turn::Error];
    turns.extend(run_of(&dashboard(&["lab"], &json!({}))));
    let stand = Stand::new(turns);
    // A file of the person's own in a folder with a plain name.
    stand
        .rig
        .workspace
        .write("notes/todo.txt", "buy milk")
        .unwrap();
    let notes_dir = stand
        .base
        .join("data/workspace")
        .join(construct_agent::session_notes::DIR);
    let first = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: false,
    });
    let job = stand.rig.job_with_notes(first.clone());
    let _ = job.start("");
    wait_for_job(&job, "failed");
    assert!(!first.asked.lock().unwrap().is_empty());
    // The session files are gone and the notes are kept.
    assert!(!stand.base.join("data/workspace/history").exists());
    assert!(notes_dir.is_dir() && std::fs::read_dir(&notes_dir).unwrap().count() > 0);

    let second = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: false,
    });
    let job = stand.rig.job_with_notes(second.clone());
    let _ = job.start("");
    wait_for_job(&job, "done");
    assert!(
        second.asked.lock().unwrap().is_empty(),
        "every session had its notes"
    );
    assert!(!notes_dir.exists());
    assert!(!stand.base.join("data/workspace/history").exists());
    assert_eq!(stand.read("notes/todo.txt").as_deref(), Some("buy milk"));
}

#[test]
fn an_erase_removes_the_notes_a_failed_run_kept() {
    let stand = Stand::new(vec![Turn::Error]);
    let notes = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: false,
    });
    let job = stand.rig.job_with_notes(notes);
    let _ = job.start("");
    wait_for_job(&job, "failed");
    let notes_dir = stand
        .base
        .join("data/workspace")
        .join(construct_agent::session_notes::DIR);
    assert!(notes_dir.is_dir());

    job.erase().unwrap();

    assert!(!notes_dir.exists());
}

#[test]
fn a_period_without_sessions_fails_the_run() {
    let stand = Stand::with(Vec::new(), |data| {
        for tool in ["claude-code", "codex"] {
            FileSink::new(data).delete_source(tool).unwrap();
        }
    });
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(failed["error"].as_str().unwrap().contains("no session"));
    assert!(stand.rig.bodies().is_empty());
}

/// The tools whose sessions a run reads.
const COLLECTED: [&str; 4] = ["claude-code", "codex", "chatgpt", "claude-app"];

/// A stand with no session stored yet, as on a new install.
fn without_sessions(turns: Vec<Turn>) -> Stand {
    Stand::with(turns, |data| {
        for tool in ["claude-code", "codex"] {
            FileSink::new(data).delete_source(tool).unwrap();
        }
    })
}

#[test]
fn a_run_that_starts_while_the_sessions_load_waits_for_them_and_reads_them() {
    let stand = without_sessions(run_of(&dashboard(&["lab"], &json!({}))));
    set_collection(
        &stand.rig.settings,
        r#"{"codex":false,"chatgpt":false,"claude_app":false}"#,
    );
    let stats = Stats::default();
    let job = stand.rig.open_job(None).with_scan(stats.clone());
    let started: Value = serde_json::from_str(&job.start("")).unwrap();
    assert_eq!(started["state"], "writing_files", "{started}");
    assert_eq!(started["loading"], true, "{started}");
    // Well past the moment a run with no session would have failed.
    std::thread::sleep(Duration::from_millis(600));
    let waiting = job.status();
    assert_eq!(waiting["state"], "writing_files", "{waiting}");
    assert_eq!(waiting["loading"], true, "{waiting}");

    // The first pass of the reader, over the files of Claude Code.
    let home = stand.base.join("home");
    let log = home.join(".claude/projects/project/sess-1.jsonl");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(
        &log,
        format!("{}\n", recent_claude("sess-1", "fix the page", 2)),
    )
    .unwrap();
    let tools = Registry::new(vec![Box::new(Under(ClaudeCode, ".claude/projects"))]);
    let sink = FileSink::new(&stand.rig.data);
    Follower::new(tools, &home, sink, stats)
        .unwrap()
        .with_gate(Gate::of(&stand.rig.settings))
        .pass()
        .unwrap();

    let done = wait_for_job(&job, "done");
    assert_eq!(done["sessions"], 1, "{done}");
    assert!(done.get("loading").is_none(), "{done}");
}

#[test]
fn a_run_fails_for_no_session_only_when_every_chosen_tool_is_loaded() {
    let stand = without_sessions(Vec::new());
    let stats = Stats::default();
    let job = stand.rig.open_job(None).with_scan(stats.clone());
    let _ = job.start("");
    for tool in COLLECTED {
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(job.status()["loading"], true, "before {tool} is loaded");
        // A tool that cannot be read holds nothing up.
        stats.not_started(tool, "not started: made up");
    }
    let failed = wait_for_job(&job, "failed");
    assert!(failed["error"].as_str().unwrap().contains("no session"));
}

#[test]
fn a_run_that_waits_for_the_sessions_can_be_cancelled_and_goes_on_in_the_next_worker() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    let job = stand.rig.open_job(None).with_scan(Stats::default());
    let _ = job.start("");
    let _ = job.cancel();
    wait_for_job(&job, "cancelled");
    assert_untouched(&stand, &before);

    let _ = job.start("");
    job.interrupt();
    assert!(job.wait_ended(Duration::from_secs(2)));
    assert_eq!(saved(&stand)["interrupted"], true);
    let next = stand.rig.open_job(None);
    assert!(next.resume());
    wait_for_job(&next, "done");
}

#[test]
fn after_a_restart_in_the_middle_of_a_run_the_status_says_so_and_the_old_files_are_back() {
    // The session writes its files, and then waits for a turn that is held back: the agent
    // stops there.
    let open = Arc::new(AtomicBool::new(false));
    let mut turns = run_of(&dashboard(&["lab"], &json!({})));
    turns[1] = Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")));
    turns.extend(run_of(&dashboard(&["lab"], &json!({}))));
    let stand = Stand::new(turns);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    wait_for("the second request", || stand.rig.bodies().len() >= 2);
    assert!(stand.read("findings.json").is_some());
    assert_eq!(stand.status()["state"], "reading_and_building");
    assert!(stand.rig.data.join(STATE_FILE).exists());

    // The next start of the agent opens a job over the same directory.
    let restarted = stand.rig.open_job(None);
    let status = restarted.status();
    assert_eq!(status["state"], "failed", "{status}");
    assert!(status["error"].as_str().unwrap().contains("agent stopped"));
    assert_eq!(status["sessions"], 3);
    assert_untouched(&stand, &before);

    // The run that went on in the old process may end as it likes; the new job starts again.
    open.store(true, Ordering::SeqCst);
    wait_for("the old run to end", || {
        stand.status()["state"] != "reading_and_building"
    });
    let again = restarted.start("");
    assert!(!again.contains("error"), "{again}");
}

#[test]
fn a_run_the_agent_did_not_live_to_end_starts_again_when_the_new_worker_resumes_it() {
    // A lock of the memory replaces the worker in the middle of a run.
    let open = Arc::new(AtomicBool::new(false));
    let mut turns = run_of(&dashboard(&["lab"], &json!({})));
    turns[1] = Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")));
    turns.extend(run_of(&dashboard(&["lab"], &json!({}))));
    let stand = Stand::new(turns);
    stand.ask("dashboard-setup-start");
    wait_for("the second request", || stand.rig.bodies().len() >= 2);

    let restarted = stand.rig.open_job(None);
    assert_eq!(restarted.status()["state"], "failed");
    assert!(restarted.resume(), "the run was not started again");
    assert!(!restarted.resume(), "a run is started again once");
    let done = wait_for_job(&restarted, "done");
    assert_eq!(done["report"], REPORT);
    assert!(done.get("error").is_none(), "{done}");

    open.store(true, Ordering::SeqCst);
}

/// Stops the runtime of the stand as the end of a worker does, with what runs on it.
fn stop_runtime(stand: &mut Stand) {
    let next = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    std::mem::replace(&mut stand.runtime, next).shutdown_background();
}

/// The state of the last run, as its file holds it.
fn saved(stand: &Stand) -> Value {
    serde_json::from_str(&std::fs::read_to_string(stand.rig.data.join(STATE_FILE)).unwrap())
        .unwrap()
}

#[test]
fn a_worker_that_stops_under_a_run_does_not_leave_it_failed() {
    // The session waits for the model when the memory is locked: the worker stops the run, then
    // its runtime goes.
    let open = Arc::new(AtomicBool::new(false));
    let turns = vec![Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")))];
    let mut stand = Stand::new(turns);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    wait_for("the first request", || !stand.rig.bodies().is_empty());

    stand.rig.job.interrupt();
    stop_runtime(&mut stand);
    assert!(stand.rig.job.wait_ended(Duration::from_secs(5)));

    let left = saved(&stand);
    assert_eq!(left["step"], "reading_and_building", "{left}");
    assert_eq!(left["interrupted"], true, "{left}");
    assert_untouched(&stand, &before);
    // The socket still answers for a moment: nothing starts on a worker that is ending.
    assert!(stand.rig.job.start("").contains("closing the memory"));
    open.store(true, Ordering::SeqCst);
}

/// A model that takes the notes of the sessions and never answers.
#[derive(Default)]
struct Silent {
    asked: AtomicBool,
}

#[async_trait::async_trait]
impl construct_agent::activity::label::Ask for Silent {
    async fn ask(&self, _: &str, _: &str) -> construct_agent::activity::label::Answer {
        self.asked.store(true, Ordering::SeqCst);
        std::future::pending().await
    }
}

#[test]
fn a_worker_that_stops_while_the_sessions_are_read_does_not_leave_the_run_failed() {
    let mut stand = Stand::new(Vec::new());
    let before = stand.read(ACTIVITY_FILE).unwrap();
    let model = Arc::new(Silent::default());
    let job = stand.rig.job_with_notes(model.clone());
    let _ = job.start("");
    wait_for("the first call", || model.asked.load(Ordering::SeqCst));

    // The runtime goes at once, so the run panics on it: that is the end of the worker too.
    job.interrupt();
    stop_runtime(&mut stand);
    assert!(job.wait_ended(Duration::from_secs(5)));

    let left = saved(&stand);
    assert_eq!(left["step"], "reading_and_building", "{left}");
    assert_eq!(left["interrupted"], true, "{left}");
    assert_untouched(&stand, &before);
}

#[test]
fn a_run_stopped_with_its_worker_ends_at_once_and_goes_on_however_often_that_happens() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let silent = Arc::new(Silent::default());
    let mut job = stand.rig.job_with_notes(silent.clone());
    let _ = job.start("");
    // More often than a run that dies with its worker is started again.
    for _ in 0..5 {
        wait_for("a call", || silent.asked.swap(false, Ordering::SeqCst));
        job.interrupt();
        assert!(job.wait_ended(Duration::from_secs(2)));
        job = stand.rig.job_with_notes(silent.clone());
        assert!(job.resume(), "{}", job.status());
    }
    wait_for("a call", || silent.asked.load(Ordering::SeqCst));
    job.interrupt();
    assert!(job.wait_ended(Duration::from_secs(2)));

    let notes = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: false,
    });
    let job = stand.rig.job_with_notes(notes);
    assert!(job.resume());
    let done = wait_for_job(&job, "done");
    assert_eq!(done["report"], REPORT);
    assert_eq!(saved(&stand)["interrupted"], false);
}

#[test]
fn a_run_started_again_after_a_pause_keeps_the_counts_of_before_it() {
    // The sessions are read, and the session that builds the dashboard waits for the model when
    // the memory is locked.
    let open = Arc::new(AtomicBool::new(false));
    let mut turns = vec![Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")))];
    turns.extend(run_of(&dashboard(&["lab"], &json!({}))));
    let stand = Stand::new(turns);
    let notes = Arc::new(Notes {
        asked: std::sync::Mutex::new(Vec::new()),
        unavailable: false,
    });
    let job = stand.rig.job_with_notes(notes.clone());
    let _ = job.start("");
    wait_for("the first request", || !stand.rig.bodies().is_empty());
    let before = job.status();
    assert_eq!(before["progress"], json!({ "read": 3, "total": 3 }));
    job.interrupt();
    assert!(job.wait_ended(Duration::from_secs(5)));
    open.store(true, Ordering::SeqCst);

    let next = stand.rig.job_with_notes(notes);
    assert!(next.resume());
    let resumed = next.status();
    for key in ["sessions", "text_bytes", "progress"] {
        assert_eq!(resumed[key], before[key], "{key}: {resumed}");
    }
    assert!(
        resumed["sent"].as_u64() >= before["sent"].as_u64(),
        "{resumed}"
    );
    assert!(
        resumed["received"].as_u64() >= before["received"].as_u64(),
        "{resumed}"
    );
    let done = wait_for_job(&next, "done");
    // The run asked for the dashboard again, so it sent more than the part before the pause.
    assert!(done["sent"].as_u64() > before["sent"].as_u64(), "{done}");

    // A run the person starts counts from nothing.
    let _ = next.start("");
    let fresh = next.status();
    assert!(fresh["sent"].as_u64() < done["sent"].as_u64(), "{fresh}");
    let _ = next.cancel();
    wait_for_job(&next, "cancelled");
}

/// The state of a paused run that had counted far more than a run of the stand can.
fn leave_paused_run(stand: &Stand) {
    let state = json!({
        "step": "reading_and_building",
        "request": { "days": 30, "full": false },
        "interrupted": true,
        "sessions": 100,
        "text_bytes": 1_000_000_000,
        "sent": 1_000_000_000,
        "received": 1_000_000_000,
    });
    std::fs::write(stand.rig.data.join(STATE_FILE), state.to_string()).unwrap();
}

#[test]
fn a_resumed_run_adds_its_traffic_to_what_was_counted_before_the_pause() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    leave_paused_run(&stand);
    let job = stand.rig.open_job(None);
    assert!(job.resume());
    let done = wait_for_job(&job, "done");
    for key in ["sent", "received"] {
        assert!(done[key].as_u64() > Some(1_000_000_000), "{key}: {done}");
    }
}

#[test]
fn a_run_paused_again_while_it_writes_the_session_files_keeps_the_counts() {
    let stand = Stand::new(Vec::new());
    leave_paused_run(&stand);
    let job = Arc::new(std::sync::OnceLock::<
        construct_agent::dashboard_setup::SetupJob,
    >::new());
    let paused = Arc::clone(&job);
    let next = stand.rig.open_job(None).with_step_hook(move |_| {
        if let Some(job) = paused.get() {
            job.interrupt();
        }
    });
    let job = job.get_or_init(|| next);
    assert!(job.resume());
    assert!(job.wait_ended(Duration::from_secs(5)));
    let left = saved(&stand);
    assert_eq!(left["sessions"], 100, "{left}");
    assert_eq!(left["text_bytes"], 1_000_000_000, "{left}");
}

/// A model that holds the thread of the run in its first call until it is let go.
#[derive(Default)]
struct Held {
    asked: AtomicBool,
    released: AtomicBool,
}

#[async_trait::async_trait]
impl construct_agent::activity::label::Ask for Held {
    async fn ask(&self, _: &str, _: &str) -> construct_agent::activity::label::Answer {
        self.asked.store(true, Ordering::SeqCst);
        while !self.released.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::future::pending().await
    }
}

#[test]
fn a_pause_saves_the_counts_before_the_run_has_ended() {
    // The worker may be killed before the run ends.
    let stand = Stand::new(Vec::new());
    let model = Arc::new(Held::default());
    let job = stand.rig.job_with_notes(model.clone());
    let _ = job.start("");
    wait_for("a call", || model.asked.load(Ordering::SeqCst));
    job.interrupt();
    let left = saved(&stand);
    model.released.store(true, Ordering::SeqCst);
    assert!(left["sent"].as_u64() > Some(0), "{left}");
    assert!(job.wait_ended(Duration::from_secs(5)));
}

#[test]
fn a_run_the_person_cancelled_is_not_started_again_by_the_next_worker() {
    let stand = Stand::new(Vec::new());
    let silent = Arc::new(Silent::default());
    let job = stand.rig.job_with_notes(silent.clone());
    let _ = job.start("");
    wait_for("a call", || silent.asked.load(Ordering::SeqCst));
    let _ = job.cancel();
    job.interrupt();
    assert!(job.wait_ended(Duration::from_secs(2)));
    assert_eq!(saved(&stand)["step"], "cancelled");
    assert!(!stand.rig.open_job(None).resume());
}

#[test]
fn the_status_says_how_many_sessions_are_read() {
    let stand = Stand::new(Vec::new());
    let silent = Arc::new(Silent::default());
    let job = stand.rig.job_with_notes(silent.clone());
    let _ = job.start("");
    wait_for("a call", || silent.asked.load(Ordering::SeqCst));
    assert_eq!(job.status()["progress"], json!({ "read": 0, "total": 3 }));
    let _ = job.cancel();
    let ended = wait_for_job(&job, "cancelled");
    assert!(ended.get("progress").is_none(), "{ended}");
}

#[test]
fn a_run_that_keeps_stopping_the_agent_is_started_again_only_a_few_times() {
    let stand = Stand::with(Vec::new(), |data| {
        let state = json!({
            "step": "reading_and_building",
            "request": { "days": 30, "full": false },
            "resumes": 3,
        });
        std::fs::write(data.join(STATE_FILE), state.to_string()).unwrap();
    });
    let job = stand.rig.open_job(None);
    assert!(!job.resume());
    let status = job.status();
    assert_eq!(status["state"], "failed", "{status}");
    assert!(status["error"].as_str().unwrap().contains("agent stopped"));
}

#[test]
fn a_state_an_older_agent_left_is_not_started_again() {
    let stand = Stand::with(Vec::new(), |data| {
        let state = json!({ "step": "writing_files", "sessions": 1 });
        std::fs::write(data.join(STATE_FILE), state.to_string()).unwrap();
    });
    let job = stand.rig.open_job(None);
    assert!(!job.resume());
    assert_eq!(job.status()["state"], "failed");
}

#[test]
fn a_state_file_a_dead_run_left_reads_as_failed_and_a_new_start_runs_to_the_end() {
    let stand = Stand::with(run_of(&dashboard(&[], &json!({}))), |data| {
        let state = json!({ "step": "writing_files", "sessions": 1, "text_bytes": 5 });
        std::fs::write(data.join(STATE_FILE), state.to_string()).unwrap();
    });
    let status = stand.status();
    assert_eq!(status["state"], "failed", "{status}");
    assert!(status["error"].as_str().unwrap().contains("agent stopped"));

    stand.ask("dashboard-setup-start");
    let done = stand.wait_for_state("done");
    assert_eq!(done["report"], REPORT);
    assert!(done.get("error").is_none());
}

#[test]
fn a_second_run_keeps_a_hidden_project_a_renamed_one_and_a_widget_and_starts_from_the_findings() {
    let first = dashboard(&["lab"], &json!({ "shop": "PLAT" }));
    // The second session writes a page that forgets what the person did meanwhile.
    let second = dashboard(&[], &json!({ "shop": "Shop again" }));
    let mut turns = run_of(&first);
    turns.extend(run_of(&second));
    let stand = Stand::new(turns);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");

    // The person hides the blog and names the lab, which the first run hid, and adds a widget,
    // as the chat does with its file tools.
    let page = Dashboard::open(Arc::clone(&stand.rig.workspace));
    page.edit(&Edit::Hide("blog".into())).unwrap();
    page.edit(&Edit::Rename {
        project: "lab".into(),
        name: "Playground".into(),
    })
    .unwrap();
    let mut document: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    document["payload"]["widgets"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "mine", "kind": "table", "group_by": "tool",
            "position": { "column": 0, "row": 14, "width": 12, "height": 3 } }));
    stand
        .rig
        .workspace
        .write(ACTIVITY_FILE, &document.to_string())
        .unwrap();

    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    let hidden: Vec<&str> = page["payload"]["hidden_projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    // The one the person hid is hidden; the lab, which the session hid before and no longer does,
    // is the session's to change.
    assert!(hidden.contains(&"blog"), "{hidden:?}");
    assert!(!hidden.contains(&"lab"), "{hidden:?}");
    let names = &page["payload"]["project_names"];
    assert_eq!(names["lab"], "Playground");
    // A name the person did not give is the session's.
    assert_eq!(names["shop"], "Shop again");
    // The widget the person added is still there.
    let widgets = page["payload"]["widgets"].as_array().unwrap();
    assert!(widgets.iter().any(|w| w["id"] == "mine"), "{widgets:?}");

    // The second session was told to start from what is there.
    let bodies = stand.rig.bodies();
    let first_message = bodies[0]["messages"].to_string();
    let second_message = bodies[2]["messages"].to_string();
    assert!(!first_message.contains("again"), "{first_message}");
    assert!(
        second_message.contains("Set up my dashboard again"),
        "{second_message}"
    );
}

#[test]
fn the_findings_are_kept_as_facts_through_the_route_of_the_prompts() {
    let stand = Stand::new(run_of(&dashboard(&[], &json!({}))));
    stand.ask("dashboard-setup-start");
    let done = stand.wait_for_state("done");
    assert!(done["facts"]["stored"].as_u64().unwrap() >= 1, "{done}");
    assert!(done["facts"].get("error").is_none(), "{done}");

    let calls = stand.rig.host.calls.lock().unwrap();
    assert!(!calls.is_empty());
    for call in calls.iter() {
        // The route of the prompts: its path and its body.
        assert_eq!(call.method, "POST");
        assert!(call.path.ends_with("/facts/manage"), "{}", call.path);
        assert!(
            call.path.starts_with("/construct/v1/subjects/"),
            "{}",
            call.path
        );
        assert_eq!(call.authorization, format!("Bearer {TOKEN}"));
        let mut members: Vec<&String> = call.body.as_object().unwrap().keys().collect();
        members.sort();
        assert_eq!(members, ["conversation", "message"]);
        assert_eq!(call.body["conversation"], "");
    }
    drop(calls);
    let said = stand.rig.host.messages().join("\n");
    assert!(
        said.contains("I work with the task tracker alpha (issue tracker)."),
        "{said}"
    );
    assert!(said.contains("task tracker beta"), "{said}");
    assert!(
        said.contains("project PLAT of the task tracker alpha"),
        "{said}"
    );
    assert!(
        said.contains("I group my projects PLAT together as work."),
        "{said}"
    );
    // What goes to the host is what the session found, not what the sessions said.
    assert!(!said.contains(SECRET));
}

#[test]
fn a_message_the_host_refuses_is_dropped_and_counted_and_the_ones_behind_it_are_sent() {
    // Findings long enough for three messages; the host takes the first, refuses the second for
    // itself, and takes the rest.
    let mut long = findings();
    long["mappings"] = json!(
        (0..40)
            .map(|n| json!({ "tracker": "alpha", "project": format!("P{n}"),
                "repository": format!("git@git.example.test:team/{}.git", "r".repeat(250)),
                "folders": [], "important": false }))
            .collect::<Vec<_>>()
    );
    let turns = vec![
        Turn::Calls(vec![
            write("findings.json", &long.to_string()),
            write(ACTIVITY_FILE, &dashboard(&[], &json!({})).to_string()),
        ]),
        Turn::Text("done"),
    ];
    let stand = Stand::new(turns);
    stand.rig.host.answer(200, STORED);
    stand.rig.host.answer(422, "{}");
    stand.ask("dashboard-setup-start");
    let done = stand.wait_for_state("done");
    let sent = stand.rig.host.count();
    assert!(sent >= 3, "{sent}");
    // Each message after the refused one is sent, and each is stored once.
    assert_eq!(done["facts"]["stored"], (sent - 1) as u64, "{done}");
    assert_eq!(done["facts"]["waiting"], 0, "{done}");
    let error = done["facts"]["error"].as_str().unwrap();
    assert!(error.contains("422"), "{done}");
    assert!(error.contains("dropped"), "{done}");
}

#[test]
fn a_host_that_is_not_running_does_not_undo_the_run() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    // Nothing listens on port 1.
    stand.rig.link.set(Connection {
        port: 1,
        token: "unused".into(),
        connector_token: String::new(),
    });
    stand.ask("dashboard-setup-start");
    let done = stand.wait_for_state("done");
    assert!(done["facts"]["error"].as_str().is_some(), "{done}");
    assert_eq!(done["facts"]["stored"], 0);
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    assert_eq!(page["payload"]["hidden_projects"], json!(["lab"]));
}

#[test]
fn a_tool_call_that_is_still_writing_when_the_run_is_cancelled_is_waited_for() {
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let late = (Arc::clone(&started), Arc::clone(&release));
    let stand = Stand::build(
        vec![Turn::Calls(vec![("late", json!({}))]), Turn::Text("done")],
        |_| {},
        move |workspace| {
            Some(Arc::new(Late {
                workspace: Arc::clone(workspace),
                started: late.0,
                release: late.1,
            }))
        },
        None,
    );
    // Declared after the stand, so that it is dropped, and the tool let go, before the stand is.
    let _release = Release(Arc::clone(&release));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    wait_for("the tool", || started.load(Ordering::SeqCst));
    stand.ask("dashboard-setup-cancel");
    // The tool is let go a moment after the stop; the old files are put back after its write.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(stand.status()["state"], "reading_and_building");
    release.store(true, Ordering::SeqCst);
    stand.wait_for_state("cancelled");
    assert_untouched(&stand, &before);
}

#[test]
fn a_run_that_is_cancelled_while_the_facts_are_sent_leaves_the_baseline_of_the_last_run() {
    let first = dashboard(&["lab"], &json!({ "shop": "PLAT" }));
    let second = dashboard(&[], &json!({ "shop": "Shop again", "blog": "The blog" }));
    let third = dashboard(&[], &json!({ "shop": "Shop three" }));
    let mut turns = run_of(&first);
    turns.extend(run_of(&second));
    turns.extend(run_of(&third));
    let stand = Stand::new(turns);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let kept = baseline(&stand).unwrap();

    // The person hides the blog; the second run is cancelled while its facts are sent.
    let page = Dashboard::open(Arc::clone(&stand.rig.workspace));
    page.edit(&Edit::Hide("blog".into())).unwrap();
    let before = stand.read(ACTIVITY_FILE).unwrap();
    *stand.rig.host.delay.lock().unwrap() = Duration::from_millis(700);
    let calls = stand.rig.host.count();
    stand.ask("dashboard-setup-start");
    wait_for("the call to the host", || stand.rig.host.count() > calls);
    stand.ask("dashboard-setup-cancel");
    stand.wait_for_state("cancelled");
    assert_eq!(stand.read(ACTIVITY_FILE).as_deref(), Some(before.as_str()));
    assert_eq!(baseline(&stand).as_deref(), Some(kept.as_str()));

    // The next run still measures the person's changes from the last run that was done: the
    // blog stays hidden, and the session's own name for the shop is the session's to change.
    *stand.rig.host.delay.lock().unwrap() = Duration::ZERO;
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    assert_eq!(page["payload"]["hidden_projects"], json!(["blog"]));
    assert_eq!(page["payload"]["project_names"]["shop"], "Shop three");
}

/// A page as a setup session wrote it once: the time spent in two cards side by side, a table by
/// epic, and a period of its own.
fn page_of_two_time_cards() -> Value {
    let mut document = dashboard(&["lab"], &json!({ "shop": "PLAT" }));
    document["title"] = json!("My work");
    document["payload"]["period"] = json!("last_7_days");
    document["payload"]["widgets"] = json!([
        { "id": "time-spent", "kind": "time_spent", "group_by": "project",
            "position": { "column": 0, "row": 0, "width": 6, "height": 6 } },
        { "id": "time-by-activity", "kind": "time_spent", "group_by": "activity",
            "position": { "column": 6, "row": 0, "width": 6, "height": 6 } },
        { "id": "by-epic", "kind": "table", "group_by": "epic",
            "position": { "column": 0, "row": 6, "width": 12, "height": 5 } },
        { "id": "tasks", "kind": "task_list",
            "position": { "column": 0, "row": 11, "width": 12, "height": 11 } },
    ]);
    document
}

/// `document` with the hidden projects and the names of [`page_of_two_time_cards`].
fn with_its_marks(mut document: Value) -> Value {
    document["payload"]["hidden_projects"] = json!(["lab"]);
    document["payload"]["project_names"] = json!({ "shop": "PLAT" });
    document
}

#[test]
fn a_setup_hides_and_names_projects_and_leaves_the_layout_as_it_was() {
    let stand = Stand::new(run_of(&page_of_two_time_cards()));
    let before: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    assert_eq!(before, default_activity());
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    assert_eq!(page, with_its_marks(default_activity()));
}

#[test]
fn a_setup_leaves_the_time_on_screen_on_the_page() {
    let stand = Stand::new(run_of(&page_of_two_time_cards()));
    stand
        .rig
        .workspace
        .write(ACTIVITY_FILE, &default_activity_with_screen().to_string())
        .unwrap();
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    assert_eq!(page, with_its_marks(default_activity_with_screen()));
}

#[test]
fn a_setup_with_no_page_to_start_from_leaves_the_default_layout() {
    for before in [None, Some("not a page")] {
        let stand = Stand::new(run_of(&page_of_two_time_cards()));
        match before {
            Some(text) => stand.rig.workspace.write(ACTIVITY_FILE, text).unwrap(),
            None => stand.rig.workspace.remove_all(ACTIVITY_FILE).unwrap(),
        }
        stand.ask("dashboard-setup-start");
        stand.wait_for_state("done");
        let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
        assert_eq!(page, with_its_marks(default_activity()), "{before:?}");
    }
}

#[test]
fn a_widget_the_person_added_before_the_first_setup_is_kept() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let mut document: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    document["payload"]["widgets"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "mine", "kind": "table", "group_by": "tool",
            "position": { "column": 0, "row": 14, "width": 12, "height": 3 } }));
    stand
        .rig
        .workspace
        .write(ACTIVITY_FILE, &document.to_string())
        .unwrap();
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let page: Value = serde_json::from_str(&stand.read(ACTIVITY_FILE).unwrap()).unwrap();
    let widgets = page["payload"]["widgets"].as_array().unwrap();
    assert!(widgets.iter().any(|w| w["id"] == "mine"), "{widgets:?}");
    assert_eq!(page["payload"]["hidden_projects"], json!(["lab"]));
}

#[test]
fn files_kept_aside_by_a_run_that_could_not_put_them_back_are_put_back_at_the_next_start() {
    let stand = Stand::with(Vec::new(), |data| {
        let aside = json!({ "dashboard": null, "findings": "{\"trackers\":[]}", "report": "old" });
        std::fs::write(data.join("setup-before.json"), aside.to_string()).unwrap();
        let state = json!({ "step": "failed", "error": "the old files could not all be put back" });
        std::fs::write(data.join(STATE_FILE), state.to_string()).unwrap();
    });
    assert_eq!(
        stand.read("findings.json").as_deref(),
        Some("{\"trackers\":[]}")
    );
    assert_eq!(stand.read("setup-report.md").as_deref(), Some("old"));
    assert!(!stand.rig.data.join("setup-before.json").exists());
}

#[test]
fn a_file_that_cannot_be_read_stops_the_run_before_it_starts() {
    let stand = Stand::with(Vec::new(), |data| {
        let dir = data.join("workspace/dashboards");
        std::fs::create_dir_all(&dir).unwrap();
        // Longer than the agent reads: it could not be put back as it was.
        std::fs::write(dir.join("activity.json"), "x".repeat(2 * 1024 * 1024)).unwrap();
    });
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("could not be read"),
        "{failed}"
    );
    assert!(stand.rig.bodies().is_empty());
    assert_eq!(
        std::fs::metadata(stand.rig.data.join("workspace/dashboards/activity.json"))
            .unwrap()
            .len(),
        2 * 1024 * 1024
    );
}

/// Makes the file a run puts back unwritable: a folder where the file is. The run has written
/// it first, as its file tools would have, so that it is the run's to put back.
fn block(stand: &Stand, path: &str) {
    stand
        .rig
        .workspace
        .write(path, "written by the run")
        .unwrap();
    stand.rig.workspace.note_left(path);
    let file = stand.rig.data.join("workspace").join(path);
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
}

fn unblock(stand: &Stand, path: &str) {
    std::fs::remove_dir(stand.rig.data.join("workspace").join(path)).unwrap();
}

#[test]
fn a_run_that_cannot_put_the_old_files_back_keeps_them_aside_and_a_later_run_puts_them_back_first()
{
    let mut turns = run_of(&dashboard(&["lab"], &json!({})));
    turns.extend(run_of(&dashboard(&["blog"], &json!({}))));
    let stand = Stand::new(turns);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.hold().at(Step::ReadingAndBuilding);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("reading_and_building");
    // The file cannot be written when the run is cancelled.
    block(&stand, ACTIVITY_FILE);
    stand.ask("dashboard-setup-cancel");
    stand.hold().release();
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("could not all be put back"),
        "{failed}"
    );
    let aside = std::fs::read_to_string(stand.rig.data.join("setup-before.json")).unwrap();
    let aside: Value = serde_json::from_str(&aside).unwrap();
    assert_eq!(aside["dashboard"], before.as_str());

    // The obstacle goes, and the person starts again in the same process: the files kept aside
    // are put back before anything else, not copied over by the files as they are.
    unblock(&stand, ACTIVITY_FILE);
    stand.hold().at(Step::ReadingAndBuilding);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("reading_and_building");
    assert_eq!(stand.read(ACTIVITY_FILE).as_deref(), Some(before.as_str()));
    stand.hold().release();
    stand.wait_for_state("done");
    assert!(!stand.rig.data.join("setup-before.json").exists());
}

#[test]
fn a_run_does_not_start_over_files_kept_aside_that_cannot_be_put_back() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    stand.hold().at(Step::ReadingAndBuilding);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("reading_and_building");
    block(&stand, ACTIVITY_FILE);
    stand.ask("dashboard-setup-cancel");
    stand.hold().release();
    stand.wait_for_state("failed");
    let aside = std::fs::read_to_string(stand.rig.data.join("setup-before.json")).unwrap();

    // Still blocked: the next run refuses to start and leaves the copy as it is.
    stand.ask("dashboard-setup-start");
    // The guard's own words: without it the run would end on the folder with another reason. The
    // state was `failed` already, so the reason is what is waited for.
    wait_for("the refusal", || {
        stand.status()["error"]
            .as_str()
            .is_some_and(|e| e.contains("an earlier run kept aside"))
    });
    assert_eq!(stand.status()["state"], "failed");
    assert_eq!(
        std::fs::read_to_string(stand.rig.data.join("setup-before.json")).unwrap(),
        aside
    );
    unblock(&stand, ACTIVITY_FILE);
}

#[test]
fn a_tool_call_that_outlasts_the_wait_fails_the_run_with_that_reason() {
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let late = (Arc::clone(&started), Arc::clone(&release));
    let stand = Stand::build(
        vec![Turn::Calls(vec![("late", json!({}))]), Turn::Text("done")],
        |_| {},
        move |workspace| {
            Some(Arc::new(Late {
                workspace: Arc::clone(workspace),
                started: late.0,
                release: late.1,
            }))
        },
        Some(Duration::from_millis(200)),
    );
    let _release = Release(Arc::clone(&release));
    stand.ask("dashboard-setup-start");
    wait_for("the tool", || started.load(Ordering::SeqCst));
    stand.ask("dashboard-setup-cancel");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("still running when the session ended"),
        "{failed}"
    );
}

#[test]
fn a_baseline_that_cannot_be_written_is_removed_so_the_next_run_does_not_use_an_old_one() {
    let mut turns = run_of(&dashboard(&["lab"], &json!({})));
    turns.extend(run_of(&dashboard(&["lab"], &json!({}))));
    let stand = Stand::new(turns);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    assert!(baseline(&stand).is_some());
    // The file the baseline is written through is a folder now.
    std::fs::create_dir(stand.rig.data.join("setup-baseline.tmp")).unwrap();
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    assert!(baseline(&stand).is_none());
}

#[test]
fn a_report_too_long_to_be_read_again_fails_the_run_and_the_old_files_come_back() {
    let long = "x".repeat(70 * 1024);
    let turns = vec![
        Turn::Calls(vec![
            write("findings.json", &findings().to_string()),
            write("setup-report.md", &long),
            write(ACTIVITY_FILE, &dashboard(&["lab"], &json!({})).to_string()),
        ]),
        Turn::Text("done"),
    ];
    let stand = Stand::new(turns);
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    let failed = stand.wait_for_state("failed");
    assert!(
        failed["error"].as_str().unwrap().contains("report"),
        "{failed}"
    );
    assert_untouched(&stand, &before);
}

#[test]
fn an_erase_stops_a_session_that_has_written_its_files_and_undoes_it() {
    // The session writes its files, then waits for a model turn that is held back.
    let open = Arc::new(AtomicBool::new(false));
    let mut turns = run_of(&dashboard(&["lab"], &json!({ "shop": "PLAT" })));
    turns[1] = Turn::Gated(Arc::clone(&open), Box::new(Turn::Text("done")));
    let stand = Stand::new(turns);
    let _release = Release(Arc::clone(&open));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.ask("dashboard-setup-start");
    wait_for("the session to have written", || {
        stand.read("findings.json").is_some() && stand.rig.bodies().len() >= 2
    });
    let data = stand.rig.data.clone();
    assert!(data.join("setup-before.json").exists());
    // What the session wrote is on the disk: the report, and a dashboard that is not the old one.
    assert!(stand.read("setup-report.md").is_some());
    assert_ne!(stand.read(ACTIVITY_FILE).as_deref(), Some(before.as_str()));

    // The erase stops the live session and waits for it.
    stand.rig.job.erase().unwrap();

    assert!(!data.join(STATE_FILE).exists());
    assert_eq!(stand.status()["state"], "idle");
    // What the session wrote is undone: the dashboard is the one read before the start, and there
    // are no findings, no report, no session files and no aside copy.
    assert_untouched(&stand, &before);
}

#[test]
fn an_erase_removes_the_baseline_and_the_state_and_leaves_the_persons_workspace() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({ "shop": "PLAT" }))));
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let data = &stand.rig.data;
    assert!(data.join("setup-baseline.json").exists());
    let page = stand.read(ACTIVITY_FILE).unwrap();

    stand.rig.job.erase().unwrap();

    for file in ["setup-baseline.json", STATE_FILE] {
        assert!(!data.join(file).exists(), "{file}");
    }
    assert_eq!(stand.status()["state"], "idle");
    assert_eq!(stand.read(ACTIVITY_FILE).as_deref(), Some(page.as_str()));
    assert!(stand.read("findings.json").is_some());
}

#[test]
fn memory_erase_reaches_the_job_through_the_list_of_the_agents_own_stores() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("done");
    let data = &stand.rig.data;
    assert!(data.join("setup-baseline.json").exists());
    // A copy kept aside by a run that could not put it back, as it would be left.
    let aside = json!({ "dashboard": stand.read(ACTIVITY_FILE), "findings": stand.read("findings.json"),
        "report": stand.read("setup-report.md") });
    std::fs::write(data.join("setup-before.json"), aside.to_string()).unwrap();
    // Facts the host did not take, as a run that ended on a timeout would leave them.
    std::fs::write(
        data.join("setup-facts-waiting.json"),
        json!({ "corrections": [], "lines": ["I run the tests before I push."] }).to_string(),
    )
    .unwrap();

    let manager = construct_agent::manage::Manager::open_with(
        data,
        stand.rig.settings.clone(),
        stand.rig.link.clone(),
        common::stand::timing(),
    )
    .unwrap();
    let sessions = construct_agent::follow::Erase::new(data, &["claude-code", "codex"]);
    let feed = construct_agent::activity::Feed::new();
    let stores = construct_agent::erase::own_stores(
        &sessions,
        None,
        &manager,
        &feed,
        Some(&stand.rig.job),
        None,
        None,
        None,
        None,
        None,
        None,
        stand.runtime.handle(),
    );
    let failed = stores.erase();
    assert!(failed.is_empty(), "{failed:?}");
    for file in [
        "setup-baseline.json",
        "setup-before.json",
        "setup-facts-waiting.json",
        STATE_FILE,
    ] {
        assert!(!data.join(file).exists(), "{file}");
    }
}

#[test]
fn an_erase_keeps_files_kept_aside_that_cannot_be_put_back_and_says_it_could_not_erase() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let before = stand.read(ACTIVITY_FILE).unwrap();
    stand.hold().at(Step::ReadingAndBuilding);
    stand.ask("dashboard-setup-start");
    stand.wait_for_state("reading_and_building");
    block(&stand, ACTIVITY_FILE);
    stand.ask("dashboard-setup-cancel");
    stand.hold().release();
    stand.wait_for_state("failed");
    let aside = stand.rig.data.join("setup-before.json");
    assert!(aside.exists());

    let error = stand.rig.job.erase().unwrap_err();
    assert!(error.contains("are kept"), "{error}");
    assert!(aside.exists());

    // Once they can be put back, the erase puts them back and removes the copy.
    unblock(&stand, ACTIVITY_FILE);
    stand.rig.job.erase().unwrap();
    assert!(!aside.exists());
    assert_eq!(stand.read(ACTIVITY_FILE).as_deref(), Some(before.as_str()));
}

/// A model state whose Claude Code says it is signed in as `auth`, the answer of
/// `claude auth status`.
fn signed_in(stand: &Stand, auth: &str) -> ModelState {
    let bin = stand.base.join("signed-in");
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("claude");
    std::fs::write(
        &program,
        format!("#!/bin/sh\ncase \"$1\" in --version) echo 2.1.0;; auth) echo '{auth}';; esac\n"),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    ModelState::with_claude_search(Search {
        path: Some(bin.into()),
        home: None,
        system: false,
        env: Vec::new(),
    })
}

const TEAM: &str = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"team"}"#;

/// Asks for the estimate until it is no longer being counted.
fn estimate(job: &SetupJob) -> Value {
    let mut last = Value::Null;
    wait_for("the estimate", || {
        last = serde_json::from_str(&job.estimate(r#"{"days":30}"#)).unwrap();
        last["state"] != "counting"
    });
    last
}

/// The two ends of a range, which must be a range.
fn range(value: &Value) -> (f64, f64) {
    let (low, high) = (
        value["low"].as_f64().unwrap(),
        value["high"].as_f64().unwrap(),
    );
    assert!(low < high, "{value}");
    (low, high)
}

/// An answerer whose calls cost what a call of Claude Code would report.
struct Paid {
    state: ModelState,
    notes: Notes,
}

impl Paid {
    fn new(state: &ModelState) -> Arc<Self> {
        Arc::new(Self {
            state: state.clone(),
            notes: Notes {
                asked: std::sync::Mutex::new(Vec::new()),
                unavailable: false,
            },
        })
    }
}

const CALL: Used = Used {
    calls: 1,
    prompt: 1000,
    answer: 100,
    usd: 0.5,
    unpriced: 0,
};

#[async_trait::async_trait]
impl construct_agent::activity::label::Ask for Paid {
    async fn ask(&self, system: &str, user: &str) -> construct_agent::activity::label::Answer {
        self.state.spend().add_setup(CALL);
        self.notes.ask(system, user).await
    }
}

#[test]
fn the_estimate_says_what_a_setup_takes_before_anything_is_asked_or_written() {
    let claude = FakeClaude::running(Vec::new());
    let stand = Stand::on_claude(&claude, Vec::new());
    let state = signed_in(&stand, TEAM);
    let asked = Paid::new(&state);
    let job = stand
        .rig
        .job_with_notes(asked.clone())
        .with_model_state(state);

    let ready = estimate(&job);
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(ready["sessions"], 3, "{ready}");
    assert!(ready["text_bytes"].as_u64().unwrap() > 0, "{ready}");
    // The three small sessions share one reading, which is a call for the notes and one for the
    // guesses.
    assert_eq!(ready["calls"], 2, "{ready}");
    assert!(range(&ready["minutes"]).0 >= 1.0);
    assert!(range(&ready["usd"]).0 > 0.0);
    range(&ready["tokens"]);
    assert_eq!(ready["pays"], "plan", "{ready}");
    assert_eq!(ready["plan"], "Team", "{ready}");
    assert_no_session_text(&ready);

    // It started nothing: no call, no file, no run.
    assert!(asked.notes.asked.lock().unwrap().is_empty());
    assert!(stand.claude_runs().is_empty());
    assert!(!stand.base.join("data/workspace/history").exists());
    assert_eq!(job.status()["state"], "idle");
}

#[test]
fn the_socket_answers_the_estimate_and_refuses_one_that_makes_no_sense() {
    let stand = Stand::new(Vec::new());
    let mut last = Value::Null;
    wait_for("the estimate", || {
        last = stand.ask(r#"dashboard-setup-estimate {"days":30}"#);
        last["state"] == "ready"
    });
    assert_eq!(last["sessions"], 3);
    for bad in [r#"{"days":0}"#, r#"{"weeks":1}"#, "soon"] {
        let refused = stand.ask(&format!("dashboard-setup-estimate {bad}"));
        assert!(refused["error"].is_string(), "{refused}");
    }
}

#[test]
fn the_estimate_says_who_pays() {
    let claude = FakeClaude::running(Vec::new());
    for (auth, pays) in [
        (
            r#"{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty"}"#,
            "key",
        ),
        (
            r#"{"loggedIn":true,"authMethod":"third_party","apiProvider":"bedrock"}"#,
            "key",
        ),
        // Both are named: the key is what is charged, and a price must not be passed over.
        (
            r#"{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty","subscriptionType":"max"}"#,
            "key",
        ),
        // Signed in, and Claude Code does not say with which plan.
        (
            r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty"}"#,
            "account",
        ),
        (r#"{"loggedIn":false}"#, "account"),
    ] {
        let stand = Stand::on_claude(&claude, Vec::new());
        let job = stand
            .rig
            .open_job(None)
            .with_model_state(signed_in(&stand, auth));
        let ready = estimate(&job);
        assert_eq!(ready["pays"], pays, "{auth}: {ready}");
        assert!(ready.get("plan").is_none(), "{ready}");
        range(&ready["usd"]);
    }

    // The person's own model: its address gives tokens and no price, so no dollars are made up.
    let stand = Stand::new(Vec::new());
    let ready = estimate(
        &stand
            .rig
            .open_job(None)
            .with_model_state(signed_in(&stand, TEAM)),
    );
    assert_eq!(ready["pays"], "model", "{ready}");
    assert!(ready["usd"].is_null(), "{ready}");
    range(&ready["tokens"]);
}

#[test]
fn the_estimate_says_at_once_that_someone_else_pays_now() {
    let claude = FakeClaude::running(Vec::new());
    let stand = Stand::on_claude_with_model(&claude, Vec::new());
    let job = stand
        .rig
        .open_job(None)
        .with_model_state(signed_in(&stand, TEAM));
    let plan = estimate(&job);
    assert_eq!(plan["pays"], "plan", "{plan}");

    // The sessions are not counted again for it, and the old payer is not said meanwhile.
    stand.apply(r#"{"chat":{"harness":"model"}}"#);
    let own: Value = serde_json::from_str(&job.estimate(r#"{"days":30}"#)).unwrap();
    assert_eq!(own["state"], "ready", "{own}");
    assert_eq!(own["pays"], "model", "{own}");
    assert!(own.get("plan").is_none(), "{own}");
    assert!(own["usd"].is_null(), "{own}");
    assert_eq!(own["sessions"], plan["sessions"]);
}

#[test]
fn the_estimate_waits_for_the_sessions_and_says_when_there_are_none() {
    let stand = without_sessions(Vec::new());
    let stats = Stats::default();
    let job = stand.rig.open_job(None).with_scan(stats.clone());
    assert_eq!(estimate(&job)["state"], "loading");
    for tool in COLLECTED {
        stats.not_started(tool, "not started: made up");
    }
    assert_eq!(estimate(&job)["state"], "empty");
}

#[test]
fn the_estimate_is_of_what_is_left_to_read() {
    // The first run reads the sessions and its dashboard fails; the second one is done.
    let mut turns = vec![Turn::Error];
    turns.extend(run_of(&dashboard(&["lab"], &json!({}))));
    let stand = Stand::new(turns);
    let state = signed_in(&stand, TEAM);
    let job = stand
        .rig
        .job_with_notes(Paid::new(&state))
        .with_model_state(state);
    let whole = estimate(&job);
    assert_eq!(whole["calls"], 2, "{whole}");

    let _ = job.start("");
    wait_for_job(&job, "failed");
    let rest = estimate(&job);
    // Its notes are kept, so only the dashboard is left to build.
    assert_eq!(rest["calls"], 0, "{rest}");
    assert!(range(&rest["minutes"]).1 < range(&whole["minutes"]).1);

    let _ = job.start("");
    wait_for_job(&job, "done");
    let again = estimate(&job);
    assert_eq!(again["state"], "ready", "{again}");
    assert_eq!(again["sessions"], 0, "no session is new: {again}");
}

#[test]
fn the_status_says_what_the_run_used_while_it_goes_and_once_it_is_done() {
    let document = dashboard(&["lab"], &json!({}));
    // The check finds the first files wrong, so a second session corrects them. Each result holds
    // what its own session cost.
    let costs = |usd: f64, tokens: u64| {
        json!({"type":"result","subtype":"success","is_error":false,"result":"ok",
            "total_cost_usd": usd,
            "usage": {"input_tokens": tokens, "output_tokens": 10}})
        .to_string()
    };
    let mut files = run_files(&document);
    files.push(("bad.json", "{".to_owned()));
    let mut first = copies(&ALL_FILES);
    first.push_str(&copies(&[("bad.json", ACTIVITY_FILE)]));
    first.push_str(&echo(&[costs(2.0, 500)]));
    let mut second = copies(&ALL_FILES);
    second.push_str(&echo(&[costs(0.25, 50)]));
    let claude = FakeClaude {
        files,
        ..FakeClaude::running(vec![first, second])
    };
    let stand = Stand::on_claude(&claude, Vec::new());
    let state = signed_in(&stand, TEAM);
    // What the setup's calls used before this run is not this run's.
    state.spend().add_setup(CALL);
    let job = stand
        .rig
        .job_with_notes(Paid::new(&state))
        .with_model_state(state);
    stand.hold().at(Step::ReadingAndBuilding);
    let _ = job.start("");
    wait_for_job(&job, "reading_and_building");
    let going = job.status();
    assert_eq!(going["used"]["calls"], 0, "{going}");
    assert!(going["used"]["seconds"].is_u64(), "{going}");
    stand.hold().release();

    let done = wait_for_job(&job, "done");
    let used = &done["used"];
    // The reading and the profile; then the two sessions.
    assert_eq!(used["calls"], 2 + 2, "{done}");
    assert_eq!(used["in"], 2 * 1000 + 550, "{done}");
    assert_eq!(used["out"], 2 * 100 + 20, "{done}");
    assert!(
        (used["usd"].as_f64().unwrap() - (2.0 * 0.5 + 2.25)).abs() < 1e-9,
        "{done}"
    );
    assert_eq!(used["pays"], "plan", "{done}");
    assert_eq!(used["plan"], "Team", "{done}");
    // It is kept with the state of the run, whose file is written after the status says it.
    wait_for("the state to be kept", || saved(&stand)["step"] == "done");
    assert_eq!(stand.rig.open_job(None).status()["used"], *used);
}

#[test]
fn what_writing_the_facts_used_is_counted_with_the_run() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let state = signed_in(&stand, TEAM);
    // The planner of the host is called for each message; the first waits to be looked at.
    let (planned, seen) = std::sync::mpsc::channel();
    let (go_on, wait) = std::sync::mpsc::channel::<()>();
    let spend = state.spend().clone();
    *stand.rig.host.on_call.lock().unwrap() = Some(Box::new(move |_| {
        spend.add_planner(CALL);
        let _ = planned.send(());
        let _ = wait.recv_timeout(Duration::from_secs(10));
    }));
    // What the planner used for the person's own prompts is not the run's: before it, or while it
    // reads.
    state.spend().add_planner(CALL);
    let job = stand
        .rig
        .job_with_notes(Paid::new(&state))
        .with_model_state(state.clone());
    stand.hold().at(Step::ReadingAndBuilding);
    let _ = job.start("");
    wait_for_job(&job, "reading_and_building");
    state.spend().add_planner(CALL);
    stand.hold().release();

    seen.recv_timeout(Duration::from_secs(20)).unwrap();
    let writing = job.status();
    assert_eq!(writing["state"], "reading_and_building", "{writing}");
    let before = writing["used"]["calls"].as_u64().unwrap() - 1;
    drop(go_on);
    let done = wait_for_job(&job, "done");
    let messages = stand.rig.host.count() as u64;
    assert!(messages > 0, "{done}");
    assert_eq!(done["used"]["calls"], before + messages, "{done}");
    // The reading and the profile; the session on the own model counts as one call.
    assert_eq!(before, 2 + 1, "{done}");
    // What the planner does for the person after the run is not the run's either.
    state.spend().add_planner(CALL);
    assert_eq!(job.status()["used"], done["used"]);
}

#[test]
fn what_a_run_used_stands_still_from_the_moment_it_has_ended() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let state = signed_in(&stand, TEAM);
    let job = stand
        .rig
        .job_with_notes(Paid::new(&state))
        .with_model_state(state.clone());
    let _ = job.start("");
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Something goes on being counted while the run ends.
        scope.spawn(|| {
            while !over.load(Ordering::SeqCst) {
                state.spend().add_setup(CALL);
                std::thread::sleep(Duration::from_micros(20));
            }
        });
        let mut first = job.status();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while first["state"] != "done" && std::time::Instant::now() < deadline {
            first = job.status();
        }
        let ended = job.wait_ended(Duration::from_secs(5));
        let last = job.status();
        over.store(true, Ordering::SeqCst);
        assert_eq!(first["state"], "done", "{first}");
        assert!(ended);
        assert_eq!(first["used"], last["used"]);
    });
}

#[test]
fn a_run_on_the_persons_own_model_says_its_tokens_and_no_price() {
    let stand = Stand::new(run_of(&dashboard(&["lab"], &json!({}))));
    let state = signed_in(&stand, TEAM);
    let job = stand.rig.open_job(None).with_model_state(state);
    let _ = job.start("");
    let done = wait_for_job(&job, "done");
    let used = &done["used"];
    assert!(used["usd"].is_null(), "{done}");
    assert!(used["in"].as_u64().unwrap() > 0, "{done}");
    assert_eq!(used["pays"], "model", "{done}");
}

#[test]
fn a_run_that_pauses_goes_on_counting_from_what_it_had_used() {
    let stand = Stand::new(Vec::new());
    let state = signed_in(&stand, TEAM);
    let silent = Arc::new(Silent::default());
    let job = stand
        .rig
        .job_with_notes(silent.clone())
        .with_model_state(state.clone());
    let _ = job.start("");
    wait_for("a call", || silent.asked.load(Ordering::SeqCst));
    state.spend().add_setup(CALL);
    assert_eq!(job.status()["used"]["calls"], 1);
    job.interrupt();
    assert!(job.wait_ended(Duration::from_secs(2)));

    // The next worker has a record of its own, which starts from nothing.
    let next = signed_in(&stand, TEAM);
    let job = stand
        .rig
        .job_with_notes(silent)
        .with_model_state(next.clone());
    assert!(job.resume());
    next.spend().add_setup(CALL);
    assert_eq!(job.status()["used"]["calls"], 2);
    let _ = job.cancel();
    let ended = wait_for_job(&job, "cancelled");
    assert_eq!(ended["used"]["calls"], 2, "{ended}");
}
