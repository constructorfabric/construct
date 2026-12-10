//! The run of an option: the person's coding agent does the work of a suggestion. The `claude` is a
//! script that records how it was started; a second, in-memory agent stands for any other.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod suggest_support;

use async_trait::async_trait;
use connectors::{Author, Record, Role, Turn};
use construct_agent::activity::label::{Answer, Ask};
use construct_agent::claude_code::Search;
use construct_agent::erase::OwnStore;
use construct_agent::ipc::{Server, request as socket_request};
use construct_agent::records::{FileSink, Sink};
use construct_agent::settings::{Settings, Update};
use construct_agent::suggest::progress::Progress;
use construct_agent::suggest::run::{Agent, ClaudeCode, Context, FolderInfo, Report, Uses};
use construct_agent::suggest::store::{RunStatus, State, Suggestion, Suggestions};
use construct_agent::suggest::{Config, Runner, Suggester};
use serde_json::json;
use suggest_support::{NAME, name_the_person};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio_util::sync::CancellationToken;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The scripted answerer of the finder: one request.
struct Finder;

#[async_trait]
impl Ask for Finder {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
        Answer::Text(
            json!({ "suggestions": [{
                "record": 0, "kind": "request", "from": "Anna", "to": NAME,
                "what": "Fix the export, see https://github.com/acme/atlas/issues/7",
                "quote": "please fix the export https://github.com/acme/atlas/issues/7",
                "line": "I would fix the export and open a pull request.",
                "options": [
                    { "id": "do_it", "does": "Fixes the export and opens a pull request." },
                    { "id": "add_item", "does": "Adds it to your list." },
                ],
            }] })
            .to_string(),
        )
    }
}

/// The scripted answerer of a request that offers nothing to run: only Add as my item.
struct Bare;

#[async_trait]
impl Ask for Bare {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
        Answer::Text(
            json!({ "suggestions": [{
                "record": 0, "kind": "request", "from": "Anna", "to": NAME,
                "what": "Fix the export, see https://github.com/acme/atlas/issues/7",
                "quote": "please fix the export https://github.com/acme/atlas/issues/7",
                "line": "I could not tell what to do about it.",
                "options": [{ "id": "add_item", "does": "Adds it to your list." }],
            }] })
            .to_string(),
        )
    }
}

/// The scripted answerer of a request that names no repository and offers nothing to run: the
/// words of the person are the only place a link can come from.
struct NoLink;

#[async_trait]
impl Ask for NoLink {
    async fn ask(&self, _system: &str, _user: &str) -> Answer {
        Answer::Text(
            json!({ "suggestions": [{
                "record": 0, "kind": "request", "from": "Anna", "to": NAME,
                "what": "Fix the export Anna asked for",
                "quote": "please fix the export",
                "line": "I could not tell what to do about it.",
                "options": [{ "id": "add_item", "does": "Adds it to your list." }],
            }] })
            .to_string(),
        )
    }
}

struct Rig {
    root: PathBuf,
    /// The folder with the git remote of the linked repository.
    atlas: PathBuf,
    /// The folder of a more recent session on something else.
    other: PathBuf,
    suggest: Suggester,
    id: String,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn now() -> String {
    OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .unwrap()
        .format(&Rfc3339)
        .unwrap()
}

impl Rig {
    async fn new() -> Self {
        Self::answered_by(Arc::new(Finder)).await
    }

    async fn answered_by(finder: Arc<dyn Ask>) -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "cb-suggest-run-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let atlas = root.join("work/atlas");
        let other = root.join("work/other");
        std::fs::create_dir_all(atlas.join(".git")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            atlas.join(".git/config"),
            "[remote \"origin\"]\n\turl = git@github.com:acme/atlas.git\n",
        )
        .unwrap();
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let suggest = Suggester::new(
            Suggestions::open(&root.join("data")),
            settings,
            finder,
            Config::default(),
        );
        name_the_person(&suggest);
        suggest.offer(&Turn {
            tool: "claude-code".into(),
            session: "s1".into(),
            time: now(),
            folder: "/w".into(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: "Anna: please fix the export https://github.com/acme/atlas/issues/7".into(),
            tools: Vec::new(),
        });
        suggest.pass().await;
        suggest_support::show_held(&suggest);
        let id = suggest.store().open_ones()[0].id.clone();
        Self {
            root,
            atlas,
            other,
            suggest,
            id,
        }
    }

    fn suggestion(&self) -> Suggestion {
        self.suggest
            .store()
            .open_ones()
            .into_iter()
            .find(|s| s.id == self.id)
            .unwrap()
    }

    fn context(&self) -> Context {
        Context {
            // The most recent session is on something else; the linked repository is older.
            folders: vec![
                FolderInfo {
                    folder: self.other.to_string_lossy().into_owned(),
                    remotes: vec!["https://github.com/acme/other.git".into()],
                    recent: 1,
                },
                FolderInfo {
                    folder: self.atlas.to_string_lossy().into_owned(),
                    remotes: vec!["git@github.com:acme/atlas.git".into()],
                    recent: 1,
                },
            ],
            memory: "Atlas is the export service; Anna owns it.".into(),
            patterns: vec!["Opens a pull request with a short description.".into()],
            claude_dir: None,
            generic: None,
        }
    }

    /// Gives the suggester the runner the socket commands use: the fake `claude`, and records of
    /// two earlier sessions, the older in the linked repository and the newer on something else.
    fn run_on(&self, claude: ClaudeCode) {
        let data = self.root.join("data");
        let mut sink = FileSink::new(&data);
        for (session, time, folder) in [
            ("w1", "2026-11-10T09:00:00Z", &self.atlas),
            ("w2", "2026-11-11T09:00:00Z", &self.other),
        ] {
            sink.append(&Record::Turn(Turn {
                tool: "claude-code".into(),
                session: session.into(),
                time: time.into(),
                folder: folder.to_string_lossy().into_owned(),
                branch: String::new(),
                role: Role::User,
                author: Author::Person,
                text: "an earlier session".into(),
                tools: Vec::new(),
            }))
            .unwrap();
        }
        self.suggest.set_runner(Runner {
            handle: tokio::runtime::Handle::current(),
            agent: Arc::new(claude),
            data_dir: data,
            claude_dir: None,
            generic_folder: None,
        });
    }

    fn claude(&self, mode: &str) -> ClaudeCode {
        let bin = self.root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = bin.join("claude");
        std::fs::write(
            &script,
            r#"#!/bin/sh
d="$FAKE_DIR"
printf '%s|%s|mds=%s|key=%s|chatvar=%s\n' "$*" "$(pwd -P)" "${CLAUDE_CODE_DISABLE_CLAUDE_MDS-unset}" "${ANTHROPIC_API_KEY-unset}" "${CLAUDECODE-unset}" >> "$d/calls"
p="$(pwd -P)"
# "deaf" never reads its input, as a stuck agent would not.
[ "$(cat "$d/mode")" = deaf ] && exec sleep 30
cat > "$d/stdin"
n=$(wc -l < "$d/calls" | tr -d ' ')
case "$(cat "$d/mode")" in
  hang) sleep 30 & echo $! > "$d/child"; wait ;;
  steps|live) echo '{"type":"system","subtype":"init"}'
    echo '{"type":"assistant","message":{"content":[{"type":"text","text":"I will read the readme."},{"type":"tool_use","id":"a","name":"Read","input":{"file_path":"'"$p"'/README.md"}}]}}'
    echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","content":"SECRET-FILE-CONTENT"}]}}'
    echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"b","name":"Bash","input":{"command":"git push"}},{"type":"tool_use","id":"c","name":"Skill","input":{"skill":"create-ticket"}}]}}'
    echo 'not json at all'
    if [ "$(cat "$d/mode")" = live ]; then sleep 30 & echo $! > "$d/child"; wait; fi
    echo '{"type":"result","is_error":false,"result":"Final report with steps"}' ;;
  many) i=0; while [ $i -lt 250 ]; do echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"a","name":"Read","input":{"file_path":"'"$p"'/f'$i'"}}]}}'; i=$((i+1)); done
    echo '{"type":"result","is_error":false,"result":"Read them all"}' ;;
  skills) echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"a","name":"Skill","input":{"skill":"zulip"}},{"type":"tool_use","id":"b","name":"Bash","input":{"command":"ls"}}]}}'; echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"c","name":"Skill","input":{"skill":"commit"}}]}}'; echo '{"type":"result","is_error":false,"result":"Done with skills"}' ;;
  fail) printf '%s\n' '{"type":"result","is_error":true,"result":"Not signed in\nrun claude login"}' ;;
  *) echo '{"type":"system","subtype":"init"}'; echo "{\"type\":\"result\",\"is_error\":false,\"result\":\"Final report $n\"}" ;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(self.root.join("mode"), mode).unwrap();
        let env = |k: &str, v: &str| (k.into(), v.into());
        ClaudeCode::new(Search {
            path: None,
            // Where the sessions of this Claude Code are looked for.
            home: Some(self.root.join("home")),
            system: false,
            env: vec![
                env("PATH", "/usr/bin:/bin"),
                env("FAKE_DIR", &self.root.to_string_lossy()),
                // What must never reach the run:
                env("ANTHROPIC_API_KEY", "sk-secret"),
                env("CLAUDECODE", "1"),
                env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
            ],
        })
        .with_program(script)
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Waits until the fake `claude` has been started once.
    async fn started(&self) {
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(25)).await;
            if self.calls().len() == 1 {
                return;
            }
        }
        panic!("the run never started");
    }

    fn stdin(&self) -> String {
        std::fs::read_to_string(self.root.join("stdin")).unwrap()
    }
}

#[tokio::test]
async fn the_run_gets_the_persons_setup_auto_mode_and_the_folder_of_the_linked_repository() {
    let rig = Rig::new().await;
    let claude = rig.claude("ok");
    let run = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &claude)
        .await
        .unwrap();
    assert_eq!(run.status, RunStatus::Done);
    assert_eq!(run.message, "Final report 1");
    let call = &rig.calls()[0];
    let (args, rest) = call.split_once('|').unwrap();
    assert!(args.contains("--permission-mode auto"), "{args}");
    assert!(
        args.contains(&format!("--session-id {}", run.session)),
        "{args}"
    );
    for kept in [
        "--strict-mcp-config",
        "--setting-sources",
        "--bare",
        "--settings",
    ] {
        assert!(!args.contains(kept), "{args}");
    }
    // The folder of the repository the request links to, not the most recent session's.
    assert!(
        rest.starts_with(&format!("{}|", rig.atlas.display())),
        "{rest}"
    );
    // The person's CLAUDE.md files stay on; no key and no parent variable is passed.
    assert!(
        rest.contains("|mds=unset|key=unset|chatvar=unset"),
        "{rest}"
    );
}

#[tokio::test]
async fn the_prompt_holds_the_instruction_the_quote_the_linked_things_and_the_patterns() {
    let rig = Rig::new().await;
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    let prompt = rig.stdin();
    for part in [
        "Fixes the export and opens a pull request.",
        "please fix the export https://github.com/acme/atlas/issues/7",
        "- https://github.com/acme/atlas/issues/7",
        "Atlas is the export service; Anna owns it.",
        "Opens a pull request with a short description.",
        "end with a short final report",
        "Anna asked",
        // Work in a repository ends in a pull request, on a branch of a worktree of its own.
        "## Work in a git repository",
        "make a new branch from its default branch in a separate git worktree",
        "never push to the default branch",
        "`Pull request: <link>`",
    ] {
        assert!(
            prompt.contains(part) || prompt.to_lowercase().contains(part),
            "{part}\n{prompt}"
        );
    }
}

#[tokio::test]
async fn a_reply_resumes_the_same_session_and_its_message_replaces_the_old_one() {
    let rig = Rig::new().await;
    let claude = rig.claude("ok");
    let first = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &claude)
        .await
        .unwrap();
    let second = rig
        .suggest
        .reply(&rig.id, "Also add a test.", &claude)
        .await
        .unwrap();
    let calls = rig.calls();
    assert!(
        calls[1].contains(&format!("--resume {}", first.session)),
        "{}",
        calls[1]
    );
    assert!(calls[1].contains("--permission-mode auto"));
    // The same folder: Claude Code finds a session by its folder.
    assert!(calls[1].contains(&format!("|{}|", rig.atlas.display())));
    assert!(rig.stdin().contains("Also add a test."));
    assert_eq!(
        (second.session.as_str(), second.message.as_str()),
        (first.session.as_str(), "Final report 2")
    );
    let kept = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert_eq!(
        (kept.status, kept.message.as_str()),
        (RunStatus::Done, "Final report 2")
    );
}

#[tokio::test]
async fn a_failed_run_says_so_in_one_line_and_the_option_can_be_chosen_again() {
    let rig = Rig::new().await;
    let failed = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("fail"))
        .await
        .unwrap();
    assert_eq!(
        (failed.status, failed.message.as_str()),
        (RunStatus::Failed, "Not signed in")
    );
    let kept = rig.suggest.store().open_ones().remove(0);
    assert_eq!(kept.state, State::Open);
    assert_eq!(kept.run.unwrap().status, RunStatus::Failed);
    // Again, with the agent signed in.
    let again = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    assert_eq!(again.status, RunStatus::Done);
    assert_ne!(again.session, failed.session);
}

#[tokio::test]
async fn a_stopped_run_says_so_in_one_line_and_the_option_can_be_chosen_again() {
    let rig = Rig::new().await;
    let claude = rig.claude("hang");
    let context = rig.context();
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let stopping = async {
        rig.started().await;
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (run, ()) = tokio::join!(running, stopping);
    let run = run.unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Failed, "Stopped")
    );
    let again = rig
        .suggest
        .run_option(&rig.id, "do_it", &context, &rig.claude("ok"))
        .await
        .unwrap();
    assert_eq!(again.status, RunStatus::Done);
}

#[tokio::test]
async fn only_agent_options_run() {
    let rig = Rig::new().await;
    let context = rig.context();
    assert_eq!(
        rig.suggest
            .run_option(&rig.id, "add_item", &context, &rig.claude("ok"))
            .await
            .unwrap_err(),
        "this option does not run the agent"
    );
    assert_eq!(
        rig.suggest
            .run_option("nope", "do_it", &context, &rig.claude("ok"))
            .await
            .unwrap_err(),
        "no open suggestion has this id"
    );
    assert!(rig.calls().is_empty());
    let none = Context::default();
    assert_eq!(
        rig.suggest
            .run_option(&rig.id, "do_it", &none, &rig.claude("ok"))
            .await
            .unwrap_err(),
        "no folder to work in"
    );
}

#[tokio::test]
async fn what_the_person_types_runs_for_a_suggestion_that_offers_nothing_to_run() {
    let rig = Rig::answered_by(Arc::new(Bare)).await;
    let ids = |s: &Suggestion| s.choices.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&rig.suggestion()), ["add_item", "dismiss"]);
    // No option of its own to run: the typed words are the only way to have the agent work.
    assert_eq!(
        rig.suggest
            .run_option(&rig.id, "instruct", &rig.context(), &rig.claude("ok"))
            .await
            .unwrap_err(),
        "this option does not run the agent"
    );
    let run = rig
        .suggest
        .run_instruction(
            &rig.id,
            "  Fix it and open a pull request.  ",
            &rig.context(),
            &rig.claude("ok"),
        )
        .await
        .unwrap();
    assert_eq!(run.status, RunStatus::Done);
    assert_eq!(run.message, "Final report 1");
    let kept = rig.suggestion().run.unwrap();
    assert_eq!(
        (kept.option.as_str(), kept.status),
        ("instruct", RunStatus::Done)
    );
    // The words come first, as what to do, and the request follows as the background.
    let prompt = rig.stdin();
    let words = prompt.find("Fix it and open a pull request.").unwrap();
    assert!(words < prompt.find("## The request").unwrap(), "{prompt}");
    assert!(prompt.contains("Anna asked:"), "{prompt}");
    // The same place the options choose: the repository the request links to.
    assert!(
        rig.calls()[0].contains(&format!("|{}|", rig.atlas.display())),
        "{}",
        rig.calls()[0]
    );
}

#[tokio::test]
async fn a_failed_instruction_leaves_the_suggestion_to_be_instructed_again() {
    let rig = Rig::answered_by(Arc::new(Bare)).await;
    let context = rig.context();
    let failed = rig
        .suggest
        .run_instruction(&rig.id, "Fix it.", &context, &rig.claude("fail"))
        .await
        .unwrap();
    assert_eq!(failed.status, RunStatus::Failed);
    let again = rig
        .suggest
        .run_instruction(&rig.id, "Fix it, then.", &context, &rig.claude("ok"))
        .await
        .unwrap();
    assert_eq!(again.status, RunStatus::Done);
    assert_ne!(again.session, failed.session);
}

#[tokio::test]
async fn an_instruction_is_taken_only_whole_and_only_where_nothing_else_runs() {
    // This suggestion offers Do it: the person chooses it, and types nothing.
    let rig = Rig::new().await;
    let refused = rig
        .suggest
        .run_instruction(&rig.id, "Fix it.", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap_err();
    assert_eq!(refused, "this suggestion has an option to run");
    assert!(rig.calls().is_empty());

    let bare = Rig::answered_by(Arc::new(Bare)).await;
    let (context, claude) = (bare.context(), bare.claude("ok"));
    let long = "x".repeat(4001);
    for (id, text, why) in [
        (bare.id.as_str(), "   ", "an instruction is needed"),
        (
            bare.id.as_str(),
            long.as_str(),
            "an instruction is of up to 4000 characters",
        ),
        ("nope", "Fix it.", "no open suggestion has this id"),
    ] {
        let refused = bare
            .suggest
            .run_instruction(id, text, &context, &claude)
            .await
            .unwrap_err();
        assert_eq!(refused, why);
    }
    assert!(bare.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_socket_command_takes_an_instruction_only_with_the_option_instruct() {
    let rig = Rig::answered_by(Arc::new(Bare)).await;
    rig.run_on(rig.claude("ok"));
    let ran = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "instruct", "instruction": "Fix it." }),
    )
    .await;
    assert_eq!(ran["suggestion"]["run"]["status"], "done", "{ran}");
    assert_eq!(ran["suggestion"]["run"]["option"], "instruct", "{ran}");
    assert!(rig.stdin().contains("Fix it."));

    let other = Rig::answered_by(Arc::new(Bare)).await;
    other.run_on(other.claude("ok"));
    for argument in [
        json!({ "id": other.id, "option": "instruct" }),
        json!({ "id": other.id, "option": "do_it", "instruction": "Fix it." }),
    ] {
        let refused = answered(&other.suggest, Suggester::run_line, argument).await;
        assert_eq!(
            refused["error"], "only the option instruct takes an instruction, and needs one",
            "{refused}"
        );
    }
    assert!(other.calls().is_empty());
}

#[tokio::test]
async fn a_repository_the_words_name_is_where_the_run_goes_though_the_request_names_none() {
    let link = "https://github.com/acme/atlas/pull/12";
    let rig = Rig::answered_by(Arc::new(NoLink)).await;
    assert!(rig.suggestion().what.find("https://").is_none());
    assert!(rig.suggestion().quote.find("https://").is_none());
    let run = rig
        .suggest
        .run_instruction(
            &rig.id,
            &format!("Fix the typo in {link}"),
            &rig.context(),
            &rig.claude("ok"),
        )
        .await
        .unwrap();
    assert_eq!(run.folder, rig.atlas.to_string_lossy());
    assert_eq!(started_in(&rig), rig.atlas.to_string_lossy());
    // The prompt lists the link, holds the words under a rule, and does not repeat that
    // Construct could not tell what to do.
    let prompt = rig.stdin();
    assert!(prompt.contains(&format!("Links:\n- {link}")), "{prompt}");
    assert!(
        prompt.contains(&format!("---\n\nFix the typo in {link}")),
        "{prompt}"
    );
    assert!(!prompt.contains("What Construct would do"), "{prompt}");
    assert!(!prompt.contains("I could not tell"), "{prompt}");
    assert!(
        prompt.contains("Anna asked: Fix the export Anna asked for"),
        "{prompt}"
    );

    // The same request with words that name nothing goes where the person works most.
    let plain = Rig::answered_by(Arc::new(NoLink)).await;
    plain
        .suggest
        .run_instruction(
            &plain.id,
            "Fix the typo.",
            &plain.context(),
            &plain.claude("ok"),
        )
        .await
        .unwrap();
    assert_eq!(started_in(&plain), plain.other.to_string_lossy());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_preview_of_the_words_says_where_they_would_run_as_they_are_typed() {
    let rig = Rig::answered_by(Arc::new(NoLink)).await;
    written(&rig, "a1", &rig.atlas, Author::Person, 600);
    written(&rig, "o1", &rig.other, Author::Person, 5);
    runner(&rig, None);
    let preview = |argument: serde_json::Value| -> serde_json::Value {
        serde_json::from_str(&rig.suggest.preview_line(&argument.to_string())).unwrap()
    };
    let id = &rig.id;
    // Nothing typed yet, or words with no link: where the person works most.
    for argument in [
        json!({ "id": id, "option": "instruct" }),
        json!({ "id": id, "option": "instruct", "instruction": "  " }),
        json!({ "id": id, "option": "instruct", "instruction": "Fix the typo." }),
    ] {
        let answer = preview(argument);
        assert_eq!(answer["folder"], rig.other.to_string_lossy().as_ref());
        assert!(answer["uses"]["skills"].is_array(), "{answer}");
    }
    // A link in the words moves it to the repository they name.
    let answer = preview(json!({
        "id": id,
        "option": "instruct",
        "instruction": "Fix the typo in https://github.com/acme/atlas/pull/12",
    }));
    assert_eq!(answer["folder"], rig.atlas.to_string_lossy().as_ref());
    assert_eq!(answer["generic"], false);
    // The skills of that folder are the ones the words bear on.
    skill(&rig.atlas.join(".claude"), "atlas-typo");
    let answer = preview(json!({
        "id": id,
        "option": "instruct",
        "instruction": "Fix the typo in https://github.com/acme/atlas/pull/12",
    }));
    assert_eq!(answer["uses"]["skills"], json!(["atlas-typo"]), "{answer}");
    let answer = preview(json!({
        "id": id,
        "option": "instruct",
        "instruction": "Write the minutes of the call.",
    }));
    assert_eq!(answer["uses"]["skills"], json!([]), "{answer}");
    // Nothing runs, and the words go with the option instruct and with no other.
    assert!(rig.calls().is_empty());
    let too_long = "x".repeat(4001);
    for argument in [
        json!({ "id": id, "option": "do_it", "instruction": "Fix it." }),
        json!({ "id": id, "option": "instruct", "instruction": too_long }),
    ] {
        assert!(preview(argument)["error"].is_string());
    }
    // A suggestion that has an option to run is run by the option, not by words.
    let other = Rig::new().await;
    runner(&other, None);
    let answer: serde_json::Value = serde_json::from_str(
        &other
            .suggest
            .preview_line(&json!({ "id": other.id, "option": "instruct" }).to_string()),
    )
    .unwrap();
    assert_eq!(answer["error"], "this suggestion has an option to run");
}

#[tokio::test]
async fn a_second_instruction_is_refused_while_one_runs_and_once_one_has_finished() {
    let rig = Rig::answered_by(Arc::new(Bare)).await;
    let context = rig.context();
    let claude = rig.claude("hang");
    let running = rig
        .suggest
        .run_instruction(&rig.id, "Fix it.", &context, &claude);
    let double = Double::default();
    let second = async {
        rig.started().await;
        let refused = rig
            .suggest
            .run_instruction(&rig.id, "Fix it again.", &context, &double)
            .await;
        assert_eq!(refused.unwrap_err(), "a run is going on this suggestion");
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (run, ()) = tokio::join!(running, second);
    assert_eq!(run.unwrap().message, "Stopped");
    // A stopped run is sent again; a finished one is replied to.
    let done = rig
        .suggest
        .run_instruction(&rig.id, "Fix it.", &context, &rig.claude("ok"))
        .await
        .unwrap();
    assert_eq!(done.status, RunStatus::Done);
    let again = rig
        .suggest
        .run_instruction(&rig.id, "Fix it once more.", &context, &double)
        .await;
    assert_eq!(
        again.unwrap_err(),
        "this suggestion has a finished run; reply to it"
    );
    assert!(double.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn dismissing_a_suggestion_stops_the_run_of_what_the_person_typed() {
    let rig = Rig::answered_by(Arc::new(Bare)).await;
    let claude = rig.claude("hang");
    let context = rig.context();
    let running = rig
        .suggest
        .run_instruction(&rig.id, "Fix it.", &context, &claude);
    let dismissing = async {
        rig.started().await;
        let line = rig.suggest.settle_line(&rig.id, State::Dismissed);
        assert!(line.contains("suggestion"), "{line}");
    };
    let (run, ()) = tokio::join!(running, dismissing);
    let run = run.unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Failed, "Stopped")
    );
}

#[tokio::test]
async fn words_are_counted_in_characters_so_the_limit_holds_for_any_script() {
    // A failed run is sent again, so one rig takes every size; a refused one never starts.
    let rig = Rig::answered_by(Arc::new(Bare)).await;
    let (context, fails) = (rig.context(), rig.claude("fail"));
    let run = |text: String| {
        let (suggest, id, context, fails) = (&rig.suggest, &rig.id, &context, &fails);
        async move { suggest.run_instruction(id, &text, context, fails).await }
    };
    // 4000 characters are taken whatever they weigh in bytes (a Cyrillic letter is two, an emoji
    // four), and 4001 are not; the spaces around them are not counted.
    for unit in ["x", "я", "😀"] {
        let ran = run(format!(" {} ", unit.repeat(4000))).await.unwrap();
        assert_eq!(ran.status, RunStatus::Failed, "{unit}");
        let refused = run(unit.repeat(4001)).await.unwrap_err();
        assert_eq!(
            refused, "an instruction is of up to 4000 characters",
            "{unit}"
        );
    }
    assert_eq!(rig.calls().len(), 3);
    // A reply has the same limit.
    let ok = rig.claude("ok");
    rig.suggest
        .run_instruction(&rig.id, "Fix it.", &context, &ok)
        .await
        .unwrap();
    assert_eq!(
        rig.suggest
            .reply(&rig.id, &"я".repeat(4001), &ok)
            .await
            .unwrap_err(),
        "a reply is of up to 4000 characters"
    );
    assert_eq!(rig.calls().len(), 4);
    rig.suggest
        .reply(&rig.id, &"я".repeat(4000), &ok)
        .await
        .unwrap();
    assert_eq!(rig.calls().len(), 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_run_of_what_the_person_typed_has_steps_a_reply_and_a_session_to_continue_as_any_run() {
    let rig = Rig::answered_by(Arc::new(Bare)).await;
    rig.run_on(rig.claude("steps"));
    let ran = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "instruct", "instruction": "Fix it." }),
    )
    .await;
    let run = &ran["suggestion"]["run"];
    assert_eq!(run["option"], "instruct", "{ran}");
    assert_eq!(run["status"], "done", "{ran}");
    // Its steps are there, in its own session.
    let steps = progress_of(&rig, 0);
    assert_eq!(steps["session"], run["session"], "{steps}");
    assert_eq!(entries_of(&steps), the_steps(), "{steps}");
    // Its session can be continued in the Claude desktop app, with its last message.
    let session = session_of(&rig).await;
    assert_eq!(session["session"], run["session"], "{session}");
    assert_eq!(session["last"], run["message"], "{session}");
    // A reply goes on in the same session and the same folder, and its steps follow those of the run.
    let replied = answered(
        &rig.suggest,
        Suggester::reply_line,
        json!({ "id": rig.id, "reply": "Also add a test." }),
    )
    .await;
    assert_eq!(replied["suggestion"]["run"]["session"], run["session"]);
    let call = rig.calls().pop().unwrap();
    assert!(
        call.contains(&format!("--resume {}", run["session"].as_str().unwrap())),
        "{call}"
    );
    assert!(
        call.contains(&format!("|{}|", rig.atlas.display())),
        "{call}"
    );
    let kinds: Vec<String> = entries_of(&progress_of(&rig, 0))
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(
        kinds,
        [
            "text", "tool", "tool", "tool", "reply", "text", "tool", "tool", "tool"
        ]
    );
}

#[tokio::test]
async fn the_session_of_a_run_is_never_offered_as_a_suggestion() {
    let rig = Rig::new().await;
    let run = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    // The run's own session is read back by the Claude Code reader like any session.
    rig.suggest.offer(&Turn {
        tool: "claude-code".into(),
        session: run.session,
        time: now(),
        folder: rig.atlas.to_string_lossy().into_owned(),
        branch: String::new(),
        role: Role::User,
        author: Author::Person,
        text: "Anna asked: also fix the import https://github.com/acme/atlas/issues/8".into(),
        tools: Vec::new(),
    });
    assert_eq!(rig.suggest.pass().await.asked, 0);
}

/// Another agent is one more implementation; this one stands for it, in memory.
#[derive(Default)]
struct Double {
    seen: Mutex<Vec<String>>,
}

#[async_trait]
impl Agent for Double {
    fn tool(&self) -> &'static str {
        "codex"
    }
    fn new_session(&self) -> String {
        "sess-1".into()
    }
    async fn start(
        &self,
        session: &str,
        folder: &Path,
        prompt: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        self.seen.lock().unwrap().push(format!(
            "start {session} {} {}",
            folder.display(),
            prompt.contains("Fixes the export")
        ));
        Ok("first".into())
    }
    async fn resume(
        &self,
        session: &str,
        _: &Path,
        reply: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        self.seen
            .lock()
            .unwrap()
            .push(format!("resume {session} {}", reply.contains("again")));
        Ok("second".into())
    }
}

#[tokio::test]
async fn the_interface_is_not_tied_to_claude_code() {
    let rig = Rig::new().await;
    let double = Double::default();
    let run = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &double)
        .await
        .unwrap();
    assert_eq!(
        (run.tool.as_str(), run.message.as_str()),
        ("codex", "first")
    );
    let run = rig
        .suggest
        .reply(&rig.id, "again please", &double)
        .await
        .unwrap();
    assert_eq!(run.message, "second");
    assert_eq!(
        *double.seen.lock().unwrap(),
        [
            format!("start sess-1 {} true", rig.atlas.display()),
            "resume sess-1 true".to_owned()
        ]
    );
}

/// An agent that fails a reply, or never ends.
struct Flaky {
    hang: bool,
}

#[async_trait]
impl Agent for Flaky {
    fn tool(&self) -> &'static str {
        "codex"
    }
    fn new_session(&self) -> String {
        "sess-2".into()
    }
    async fn start(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        if self.hang {
            std::future::pending::<()>().await;
        }
        Ok("first".into())
    }
    async fn resume(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        if self.hang {
            std::future::pending::<()>().await;
        }
        Err("Agent stopped unexpectedly".into())
    }
}

#[tokio::test]
async fn a_failed_reply_keeps_the_earlier_message_and_can_be_tried_again() {
    let rig = Rig::new().await;
    let flaky = Flaky { hang: false };
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &flaky)
        .await
        .unwrap();
    let failed = rig.suggest.reply(&rig.id, "more", &flaky).await;
    assert_eq!(failed.unwrap_err(), "Agent stopped unexpectedly");
    let kept = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert_eq!(
        (kept.status, kept.message.as_str()),
        (RunStatus::Done, "first")
    );
    // The run is Done again, so the person can reply once more.
    let ok = rig.suggest.reply(&rig.id, "more", &Double::default()).await;
    assert_eq!(ok.unwrap().message, "second");
}

#[tokio::test]
async fn a_run_dropped_midway_does_not_block_the_suggestion() {
    let rig = Rig::new().await;
    let hang = Flaky { hang: true };
    let context = rig.context();
    let cancelled = tokio::time::timeout(
        Duration::from_millis(200),
        rig.suggest.run_option(&rig.id, "do_it", &context, &hang),
    )
    .await;
    assert!(cancelled.is_err());
    let run = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert_eq!(run.status, RunStatus::Failed);
    let again = rig
        .suggest
        .run_option(&rig.id, "do_it", &context, &Flaky { hang: false })
        .await
        .unwrap();
    assert_eq!(again.status, RunStatus::Done);
}

#[tokio::test]
async fn a_run_left_going_by_a_restart_is_failed_when_the_file_is_read() {
    let rig = Rig::new().await;
    let hang = Flaky { hang: true };
    let context = rig.context();
    let _ = tokio::time::timeout(
        Duration::from_millis(100),
        rig.suggest.run_option(&rig.id, "do_it", &context, &hang),
    )
    .await;
    // As if the process died with the run going: the file says Running.
    let file = rig.root.join("data/suggestions.json");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("\"failed\"", "\"running\"")).unwrap();
    let reopened = Suggestions::open(&rig.root.join("data"));
    let run = reopened.open_ones().remove(0).run.unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Failed, "Interrupted")
    );
}

/// An agent whose run breaks the suggestions file, so the end of the run cannot be written.
struct Breaker {
    file: std::path::PathBuf,
}

#[async_trait]
impl Agent for Breaker {
    fn tool(&self) -> &'static str {
        "codex"
    }
    fn new_session(&self) -> String {
        "sess-3".into()
    }
    async fn start(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        std::fs::remove_file(&self.file).unwrap();
        std::fs::create_dir(&self.file).unwrap();
        Ok("first".into())
    }
    async fn resume(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        Ok("second".into())
    }
}

#[tokio::test]
async fn a_run_whose_end_cannot_be_written_is_not_left_running() {
    let rig = Rig::new().await;
    let breaker = Breaker {
        file: rig.root.join("data/suggestions.json"),
    };
    let result = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &breaker)
        .await;
    assert_eq!(
        result.unwrap_err(),
        "the suggestions file could not be written"
    );
    let run = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Done, "first")
    );
    assert!(!rig.suggest.stop_run(&rig.id));
}

#[tokio::test]
async fn a_stop_kills_the_whole_process_group_of_the_agent() {
    let rig = Rig::new().await;
    let claude = rig.claude("hang");
    let context = rig.context();
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let stopping = async {
        rig.started().await;
        // The script's child (`sleep 30`) writes its pid once it runs.
        let file = rig.root.join("child");
        let mut pid = String::new();
        for _ in 0..200 {
            pid = std::fs::read_to_string(&file).unwrap_or_default();
            if pid.ends_with('\n') {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let pid = pid.trim().to_owned();
        assert!(!pid.is_empty(), "the child never started");
        let alive = || {
            std::process::Command::new("kill")
                .args(["-0", &pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        assert!(alive());
        assert!(rig.suggest.stop_run(&rig.id));
        for _ in 0..200 {
            if !alive() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the child of the agent outlived the stop");
    };
    let (run, ()) = tokio::join!(running, stopping);
    assert_eq!(run.unwrap().message, "Stopped");
}

#[tokio::test]
async fn a_stop_ends_a_run_whose_agent_does_not_read_its_input() {
    let rig = Rig::new().await;
    let claude = rig.claude("deaf");
    let stop = CancellationToken::new();
    // Larger than a pipe holds (64 KB on Linux), so the write cannot finish unread.
    let prompt = "x".repeat(512 * 1024);
    let folder = rig.root.clone();
    let progress = Progress::new("session");
    let running = claude.start("session", &folder, &prompt, &stop, &progress);
    let stopping = async {
        rig.started().await;
        stop.cancel();
    };
    let both = async { tokio::join!(running, stopping) };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), both)
        .await
        .expect("the stop was not seen while the text was written");
    assert_eq!(result.unwrap_err(), "Stopped");
}

#[tokio::test]
async fn dismissing_a_suggestion_stops_its_run() {
    let rig = Rig::new().await;
    let claude = rig.claude("hang");
    let context = rig.context();
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let dismissing = async {
        rig.started().await;
        let line = rig.suggest.settle_line(&rig.id, State::Dismissed);
        assert!(line.contains("suggestion"), "{line}");
    };
    let (run, ()) = tokio::join!(running, dismissing);
    let run = run.unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Failed, "Stopped")
    );
}

/// An agent that, while it runs, has its own session read back by the finder.
struct Probe {
    suggest: Suggester,
    asked: Mutex<Option<usize>>,
    folder: String,
}

#[async_trait]
impl Agent for Probe {
    fn tool(&self) -> &'static str {
        "claude-code"
    }
    fn new_session(&self) -> String {
        "probe-session".into()
    }
    async fn start(
        &self,
        session: &str,
        _: &Path,
        _: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        self.suggest.offer(&Turn {
            tool: "claude-code".into(),
            session: session.to_owned(),
            time: now(),
            folder: self.folder.clone(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: "Anna asked: also fix the import https://github.com/acme/atlas/issues/8".into(),
            tools: Vec::new(),
        });
        *self.asked.lock().unwrap() = Some(self.suggest.pass().await.asked);
        Ok("first".into())
    }
    async fn resume(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: &CancellationToken,
        _: &Progress,
    ) -> Result<Report, String> {
        Ok("second".into())
    }
}

#[tokio::test]
async fn the_session_is_skipped_from_the_moment_the_agent_starts() {
    let rig = Rig::new().await;
    let probe = Probe {
        suggest: rig.suggest.clone(),
        asked: Mutex::new(None),
        folder: rig.atlas.to_string_lossy().into_owned(),
    };
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &probe)
        .await
        .unwrap();
    assert_eq!(*probe.asked.lock().unwrap(), Some(0));
}

#[tokio::test]
async fn a_second_run_on_a_running_or_finished_suggestion_is_refused() {
    let rig = Rig::new().await;
    let claude = rig.claude("hang");
    let context = rig.context();
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    // A refused call never reaches the agent, so it gets one that records calls.
    let double = Double::default();
    let second = async {
        rig.started().await;
        let refused = rig
            .suggest
            .run_option(&rig.id, "do_it", &context, &double)
            .await;
        assert_eq!(refused.unwrap_err(), "a run is going on this suggestion");
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (run, ()) = tokio::join!(running, second);
    assert_eq!(run.unwrap().message, "Stopped");
    // Finished: replied to, not started again.
    let done = rig
        .suggest
        .run_option(&rig.id, "do_it", &context, &rig.claude("ok"))
        .await
        .unwrap();
    assert_eq!(done.status, RunStatus::Done);
    let again = rig
        .suggest
        .run_option(&rig.id, "do_it", &context, &double)
        .await;
    assert_eq!(
        again.unwrap_err(),
        "this suggestion has a finished run; reply to it"
    );
    assert!(double.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_reply_goes_only_to_a_finished_run_of_an_open_suggestion() {
    let rig = Rig::new().await;
    let context = rig.context();
    let claude = rig.claude("hang");
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let replying = async {
        rig.started().await;
        // Same mode as the running script, so the file it reads is unchanged.
        let refused = rig
            .suggest
            .reply(&rig.id, "more", &rig.claude("hang"))
            .await;
        assert_eq!(refused.unwrap_err(), "no finished run to reply to");
        assert_eq!(rig.calls().len(), 1);
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (run, ()) = tokio::join!(running, replying);
    // A run stopped before the agent said anything has no session to go on with.
    assert_eq!(run.unwrap().status, RunStatus::Failed);
    let ok = rig.claude("ok");
    let refused = rig.suggest.reply(&rig.id, "more", &ok).await;
    assert_eq!(refused.unwrap_err(), "no finished run to reply to");
    assert_eq!(rig.calls().len(), 1);
    // A dismissed suggestion's finished run is not resumed either.
    rig.suggest
        .run_option(&rig.id, "do_it", &context, &ok)
        .await
        .unwrap();
    assert_eq!(rig.calls().len(), 2);
    let _ = rig.suggest.settle_line(&rig.id, State::Dismissed);
    let refused = rig.suggest.reply(&rig.id, "more", &ok).await;
    assert!(refused.is_err());
    assert_eq!(rig.calls().len(), 2);
}

#[tokio::test]
async fn a_reply_needs_text_a_finished_run_and_the_same_tool() {
    let rig = Rig::new().await;
    let double = Double::default();
    assert_eq!(
        rig.suggest.reply(&rig.id, "  ", &double).await.unwrap_err(),
        "a reply is needed"
    );
    assert_eq!(
        rig.suggest.reply(&rig.id, "hi", &double).await.unwrap_err(),
        "no finished run to reply to"
    );
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    // The run is Claude Code's; another tool does not resume it.
    assert_eq!(
        rig.suggest.reply(&rig.id, "hi", &double).await.unwrap_err(),
        "no finished run to reply to"
    );
    assert!(double.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_reply_dropped_midway_leaves_the_run_done_with_its_message() {
    let rig = Rig::new().await;
    let flaky = Flaky { hang: false };
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &flaky)
        .await
        .unwrap();
    let hang = Flaky { hang: true };
    let cancelled = tokio::time::timeout(
        Duration::from_millis(200),
        rig.suggest.reply(&rig.id, "more", &hang),
    )
    .await;
    assert!(cancelled.is_err());
    let run = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Done, "first")
    );
    assert!(!rig.suggest.stop_run(&rig.id));
}

/// The suggestion of the rig as the store keeps it, in any state.
fn kept(rig: &Rig) -> Suggestion {
    rig.suggest.store().get(&rig.id).unwrap()
}

/// What the page is given for the suggestion of the rig: the state and the run's status and message.
fn listed(rig: &Rig) -> (String, String, String) {
    let all: serde_json::Value = serde_json::from_str(&rig.suggest.all_line()).unwrap();
    let one = all["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == json!(rig.id))
        .unwrap_or_else(|| panic!("not listed: {all}"));
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    (
        text(&one["state"]),
        text(&one["run"]["status"]),
        text(&one["run"]["message"]),
    )
}

#[tokio::test]
async fn a_reply_goes_on_in_the_session_of_a_closed_suggestion_whose_run_is_done() {
    let rig = Rig::new().await;
    let first = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    let _ = rig.suggest.settle_line(&rig.id, State::Closed);
    assert_eq!(listed(&rig).0, "closed");
    let went_on = rig
        .suggest
        .reply(&rig.id, "Also add a test.", &rig.claude("steps"))
        .await
        .unwrap();
    assert_eq!(
        (went_on.status, went_on.message.as_str()),
        (RunStatus::Done, "Final report with steps")
    );
    // Closed and done as before, with the new message in place of the old one.
    assert_eq!(
        listed(&rig),
        (
            "closed".into(),
            "done".into(),
            "Final report with steps".into()
        )
    );
    assert_eq!(kept(&rig).run.unwrap().session, first.session);
    // The same session, in the same folder, with the reply as its prompt.
    let call = rig.calls().pop().unwrap();
    assert!(
        call.starts_with(&format!(
            "-p --output-format stream-json --verbose --permission-mode auto --resume {}|{}|",
            first.session,
            rig.atlas.display()
        )),
        "{call}"
    );
    assert!(rig.stdin().contains("Also add a test."), "{}", rig.stdin());
    // The steps of the reply follow those of the run, and the card can be replied to again.
    let kinds: Vec<String> = entries_of(&progress_of(&rig, 0))
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(kinds[0], "reply");
    let again = rig
        .suggest
        .reply(&rig.id, "And a changelog line.", &rig.claude("ok"))
        .await
        .unwrap();
    assert_eq!(again.status, RunStatus::Done);
    assert_eq!(listed(&rig).0, "closed");
}

#[tokio::test]
async fn a_closed_suggestion_is_going_while_its_reply_runs_and_a_stopped_reply_leaves_it_done() {
    let rig = Rig::new().await;
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    let _ = rig.suggest.settle_line(&rig.id, State::Closed);
    let live = rig.claude("live");
    let replying = rig.suggest.reply(&rig.id, "More.", &live);
    let watching = async {
        for _ in 0..200 {
            if rig.calls().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(rig.calls().len(), 2, "the reply never started");
        // The suggestion is closed, and its run is going: the page shows it in progress.
        let going = kept(&rig);
        assert!(
            going.state == State::Closed && going.is_running(),
            "{going:?}"
        );
        assert_eq!(listed(&rig).0, "closed");
        assert_eq!(listed(&rig).1, "running");
        // Nothing else is taken while it goes, and Close has nothing to settle.
        let refused = rig
            .suggest
            .reply(&rig.id, "again", &rig.claude("live"))
            .await;
        assert_eq!(refused.unwrap_err(), "no finished run to reply to");
        assert_eq!(rig.calls().len(), 2);
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (stopped, ()) = tokio::join!(replying, watching);
    assert!(stopped.is_err(), "{stopped:?}");
    // The reply failed: the card is as it was, closed and done with the earlier message.
    assert_eq!(
        listed(&rig),
        ("closed".into(), "done".into(), "Final report 1".into())
    );
    // And it can be replied to once more.
    let ok = rig
        .suggest
        .reply(&rig.id, "Once more.", &rig.claude("ok"))
        .await;
    assert_eq!(ok.unwrap().message, "Final report 3");
    assert_eq!(listed(&rig).0, "closed");
}

#[tokio::test]
async fn a_failed_reply_leaves_a_closed_suggestion_closed_and_done_with_its_message() {
    let rig = Rig::new().await;
    let flaky = Flaky { hang: false };
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &flaky)
        .await
        .unwrap();
    let _ = rig.suggest.settle_line(&rig.id, State::Closed);
    let failed = rig.suggest.reply(&rig.id, "more", &flaky).await;
    assert_eq!(failed.unwrap_err(), "Agent stopped unexpectedly");
    let held = || ("closed".into(), "done".into(), "first".into());
    assert_eq!(listed(&rig), held());
    // A reply that is dropped midway leaves it so too.
    let cancelled = tokio::time::timeout(
        Duration::from_millis(200),
        rig.suggest.reply(&rig.id, "more", &Flaky { hang: true }),
    )
    .await;
    assert!(cancelled.is_err());
    assert_eq!(listed(&rig), held());
    assert!(!rig.suggest.stop_run(&rig.id));
    // Then a reply that works ends it done again, with the new message, still closed.
    let ok = rig.suggest.reply(&rig.id, "more", &Double::default()).await;
    assert_eq!(ok.unwrap().message, "second");
    assert_eq!(
        listed(&rig),
        ("closed".into(), "done".into(), "second".into())
    );
}

#[tokio::test]
async fn a_dismissed_or_irrelevant_suggestion_and_one_with_no_run_take_no_reply() {
    let double = Double::default();
    // The person said no after a run: it stays dismissed, and the run is not resumed.
    let dismissed = Rig::new().await;
    dismissed
        .suggest
        .run_option(&dismissed.id, "do_it", &dismissed.context(), &double)
        .await
        .unwrap();
    let _ = dismissed
        .suggest
        .settle_line(&dismissed.id, State::Dismissed);
    // Out of sight for another reason, with a finished run: no reply either.
    let hidden = Rig::new().await;
    hidden
        .suggest
        .run_option(&hidden.id, "do_it", &hidden.context(), &double)
        .await
        .unwrap();
    assert!(
        hidden
            .suggest
            .store()
            .settle(&hidden.id, State::Irrelevant)
            .unwrap()
            .is_some()
    );
    // The person did it themselves, with no run of Construct: it is out of sight.
    let none = Rig::new().await;
    let _ = none.suggest.settle_line(&none.id, State::Closed);
    assert_eq!(kept(&none).state, State::Irrelevant);
    for (rig, state) in [
        (&dismissed, State::Dismissed),
        (&hidden, State::Irrelevant),
        (&none, State::Irrelevant),
    ] {
        let refused = rig.suggest.reply(&rig.id, "more", &double).await;
        assert_eq!(refused.unwrap_err(), "no finished run to reply to");
        assert_eq!(kept(rig).state, state);
    }
    // Only the two starts of the first two runs reached the agent.
    assert_eq!(double.seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn erasing_the_data_stops_a_run() {
    let rig = Rig::new().await;
    let claude = rig.claude("hang");
    let context = rig.context();
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let erasing = async {
        rig.started().await;
        rig.suggest.erase().unwrap();
    };
    let (run, ()) = tokio::join!(running, erasing);
    assert_eq!(run.unwrap().message, "Stopped");
    assert!(rig.suggest.store().all().is_empty());
}

/// What a socket command answers. The commands block, so they run off the runtime, as the
/// threads of the socket server do.
async fn answered(
    suggest: &Suggester,
    command: fn(&Suggester, &str) -> String,
    argument: serde_json::Value,
) -> serde_json::Value {
    let suggest = suggest.clone();
    let argument = argument.to_string();
    let answer = tokio::task::spawn_blocking(move || command(&suggest, &argument))
        .await
        .unwrap();
    serde_json::from_str(&answer).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_socket_commands_run_an_option_in_the_linked_repository_and_a_reply_goes_on_in_its_session()
 {
    let rig = Rig::new().await;
    rig.run_on(rig.claude("ok"));
    let ran = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "do_it" }),
    )
    .await;
    let run = &ran["suggestion"]["run"];
    assert_eq!(ran["suggestion"]["id"], rig.id.as_str(), "{ran}");
    assert_eq!(run["status"], "done", "{ran}");
    assert_eq!(run["message"], "Final report 1", "{ran}");
    // The folders come from the records: the newer session is on something else, the older one in
    // the repository the request links to.
    let calls = rig.calls();
    assert!(
        calls[0].contains(&format!("|{}|", rig.atlas.display())),
        "{}",
        calls[0]
    );

    let replied = answered(
        &rig.suggest,
        Suggester::reply_line,
        json!({ "id": rig.id, "reply": "Also add a test." }),
    )
    .await;
    let again = &replied["suggestion"]["run"];
    assert_eq!(again["message"], "Final report 2", "{replied}");
    assert_eq!(again["session"], run["session"], "{replied}");
    let session = run["session"].as_str().unwrap();
    assert!(
        rig.calls()[1].contains(&format!("--resume {session}")),
        "{}",
        rig.calls()[1]
    );
    assert!(rig.stdin().contains("Also add a test."));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_socket_commands_answer_one_line_of_why_nothing_ran_and_never_repeat_the_argument() {
    let rig = Rig::new().await;
    // No runner yet.
    assert_eq!(
        rig.suggest.run_line(r#"{"id":"x","option":"do_it"}"#),
        json!({ "error": "runs are not available" }).to_string()
    );
    assert_eq!(
        rig.suggest.reply_line(r#"{"id":"x","reply":"hi"}"#),
        json!({ "error": "runs are not available" }).to_string()
    );
    rig.run_on(rig.claude("ok"));
    let run: fn(&Suggester, &str) -> String = Suggester::run_line;
    let reply: fn(&Suggester, &str) -> String = Suggester::reply_line;
    let cases = [
        (
            run,
            json!("secret-token-1 is not an object"),
            "a run needs an id and an option",
        ),
        (
            run,
            json!({ "id": rig.id, "option": "do_it", "folder": "/etc" }),
            "a run needs an id and an option",
        ),
        (
            run,
            json!({ "id": "nothing", "option": "do_it" }),
            "no open suggestion has this id",
        ),
        (
            run,
            json!({ "id": rig.id, "option": "add_item" }),
            "this option does not run the agent",
        ),
        (
            reply,
            json!({ "id": rig.id }),
            "a reply needs an id and a text",
        ),
        (
            reply,
            json!({ "id": rig.id, "reply": "secret-token-2" }),
            "no finished run to reply to",
        ),
        (
            reply,
            json!({ "id": rig.id, "reply": "  " }),
            "a reply is needed",
        ),
    ];
    for (command, argument, why) in cases {
        let answer = answered(&rig.suggest, command, argument).await;
        assert_eq!(answer, json!({ "error": why }));
    }
    assert!(rig.calls().is_empty(), "nothing ran: {:?}", rig.calls());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_with_no_earlier_session_has_no_folder_to_work_in() {
    let rig = Rig::new().await;
    rig.suggest.set_runner(Runner {
        handle: tokio::runtime::Handle::current(),
        agent: Arc::new(rig.claude("ok")),
        data_dir: rig.root.join("data"),
        claude_dir: None,
        generic_folder: None,
    });
    let answer = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "do_it" }),
    )
    .await;
    assert_eq!(answer, json!({ "error": "no folder to work in" }));
    assert!(rig.calls().is_empty());
    // The suggestion is still open and has no run.
    assert!(rig.suggest.store().open_ones()[0].run.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_run_and_reply_commands_are_served_over_the_socket() {
    let rig = Rig::new().await;
    rig.run_on(rig.claude("ok"));
    let path = rig.root.join("agent.sock");
    let server = Server::bind(&path)
        .unwrap()
        .with_suggest(rig.suggest.clone());
    std::thread::spawn(move || server.serve());
    let bare_path = rig.root.join("bare.sock");
    let bare = Server::bind(&bare_path).unwrap();
    std::thread::spawn(move || bare.serve());
    let ask = |path: PathBuf, line: String| async move {
        let answer = tokio::task::spawn_blocking(move || {
            socket_request(&path, &line, Duration::from_secs(30)).unwrap()
        })
        .await
        .unwrap();
        serde_json::from_str::<serde_json::Value>(&answer).unwrap()
    };

    let run_line = format!(
        "suggestion-run {}",
        json!({ "id": rig.id, "option": "do_it" })
    );
    let ran = ask(path.clone(), run_line.clone()).await;
    assert_eq!(ran["suggestion"]["run"]["status"], "done", "{ran}");
    assert_eq!(
        ran["suggestion"]["run"]["message"], "Final report 1",
        "{ran}"
    );

    let reply_line = format!(
        "suggestion-reply {}",
        json!({ "id": rig.id, "reply": "Also add a test." })
    );
    let replied = ask(path.clone(), reply_line.clone()).await;
    assert_eq!(
        replied["suggestion"]["run"]["message"], "Final report 2",
        "{replied}"
    );
    // What is not a JSON object with its two fields is an error line, not a hang.
    assert!(ask(path.clone(), "suggestion-run".into()).await["error"].is_string());

    // A server with no suggester says so.
    for line in [run_line, reply_line] {
        assert_eq!(
            ask(bare_path.clone(), line).await,
            json!({ "error": "suggestions are not available" })
        );
    }
}

fn skill(root: &std::path::Path, name: &str) {
    let dir = root.join("skills").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), "# skill\n").unwrap();
}

#[tokio::test]
async fn the_prompt_carries_the_list_the_preview_shows() {
    let rig = Rig::new().await;
    let claude_dir = rig.root.join("claude");
    skill(&claude_dir, "review");
    skill(&claude_dir, "deploy");
    skill(&rig.atlas.join(".claude"), "atlas-export");
    // A folder without a SKILL.md is no skill; the same name twice is one.
    std::fs::create_dir_all(claude_dir.join("skills/notes")).unwrap();
    skill(&rig.atlas.join(".claude"), "review");
    let mut context = rig.context();
    context.claude_dir = Some(claude_dir);
    let uses = context.uses(&rig.suggestion(), Some(&rig.atlas));
    // Only the skill the request bears on: it is about the export.
    assert_eq!(uses.skills, ["atlas-export"]);
    // Its line says it opens a pull request, so that preference bears on it.
    assert_eq!(
        uses.preferences,
        ["Opens a pull request with a short description."]
    );
    rig.suggest
        .run_option(&rig.id, "do_it", &context, &rig.claude("ok"))
        .await
        .unwrap();
    let prompt = rig.stdin();
    for item in uses.skills.iter().chain(&uses.preferences) {
        assert!(prompt.contains(&format!("- {item}\n")), "{item}\n{prompt}");
    }
    assert!(!prompt.contains("- notes\n"), "{prompt}");
    // The skills come with the rule to do a step they cover with them.
    assert!(
        prompt.contains(
            "\n## The person's skills for this request\n\n\
             These skills of the person bear on the request. When one of them covers a step of \
             the work, use it for that step instead of doing the step another way.\n\n\
             - atlas-export\n"
        ),
        "{prompt}"
    );
}

#[tokio::test]
async fn a_run_without_skills_or_preferences_has_neither_section() {
    let rig = Rig::new().await;
    let mut context = rig.context();
    context.patterns.clear();
    assert_eq!(
        context.uses(&rig.suggestion(), Some(&rig.atlas)),
        Uses::default()
    );
    rig.suggest
        .run_option(&rig.id, "do_it", &context, &rig.claude("ok"))
        .await
        .unwrap();
    let prompt = rig.stdin();
    assert!(!prompt.contains("skills for this request"), "{prompt}");
    assert!(!prompt.contains("How the person usually works"), "{prompt}");
}

#[tokio::test]
async fn the_preview_lists_what_the_run_would_use_and_runs_nothing() {
    let rig = Rig::new().await;
    rig.run_on(rig.claude("ok"));
    let data = rig.root.join("data");
    let workspace = construct_agent::workspace::Workspace::open(&data).unwrap();
    let state = r#"{"read":[],"guesses":[],"patterns":[
        {"id":"p1","text":"I keep pull requests small.","quotes":[]}]}"#;
    workspace.write("patterns.json", state).unwrap();
    // The runner of the rig has no Claude folder: only the repository's skills count.
    skill(&rig.atlas.join(".claude"), "atlas-export");
    let line = rig
        .suggest
        .preview_line(&format!(r#"{{"id":"{}","option":"do_it"}}"#, rig.id));
    let answer: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        answer["uses"],
        serde_json::json!({
            "skills": ["atlas-export"],
            "preferences": ["I keep pull requests small."],
        })
    );
    assert!(rig.calls().is_empty());
    for argument in [
        format!(r#"{{"id":"{}","option":"dismiss"}}"#, rig.id),
        r#"{"id":"nope","option":"do_it"}"#.to_owned(),
        "{}".to_owned(),
    ] {
        let answer: serde_json::Value =
            serde_json::from_str(&rig.suggest.preview_line(&argument)).unwrap();
        assert!(answer["error"].is_string(), "{argument}");
    }
}

/// Writes one turn of a session of `author` in `folder`, `minutes` ago.
fn written(rig: &Rig, session: &str, folder: &std::path::Path, author: Author, minutes: i64) {
    let time = (OffsetDateTime::now_utc() - time::Duration::minutes(minutes))
        .replace_nanosecond(0)
        .unwrap()
        .format(&Rfc3339)
        .unwrap();
    FileSink::new(&rig.root.join("data"))
        .append(&Record::Turn(Turn {
            tool: "claude-code".into(),
            session: session.into(),
            time,
            folder: folder.to_string_lossy().into_owned(),
            branch: String::new(),
            role: Role::User,
            author,
            text: "something".into(),
            tools: Vec::new(),
        }))
        .unwrap();
}

fn runner(rig: &Rig, generic: Option<PathBuf>) {
    rig.suggest.set_runner(Runner {
        handle: tokio::runtime::Handle::current(),
        agent: Arc::new(rig.claude("ok")),
        data_dir: rig.root.join("data"),
        claude_dir: None,
        generic_folder: generic,
    });
}

/// The folder the fake `claude` was started in.
fn started_in(rig: &Rig) -> String {
    let calls = rig.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    calls[0].split('|').nth(1).unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_link_the_run_goes_where_the_persons_own_recent_sessions_are_most() {
    let rig = Rig::new().await;
    // The folder of the linked repository is not among the sessions: no link to follow.
    let busy = rig.root.join("work/busy");
    let robot = rig.root.join("work/robot");
    let agent = rig.root.join("work/agent");
    let old = rig.root.join("work/old");
    for folder in [&busy, &robot, &agent, &old] {
        std::fs::create_dir_all(folder).unwrap();
    }
    // Two own sessions here, the second one the older.
    written(&rig, "b1", &busy, Author::Person, 300);
    written(&rig, "b2", &busy, Author::Person, 400);
    // Three unattended sessions, newer than all: the autopilot of the person.
    for (minutes, session) in [(1, "r1"), (2, "r2"), (3, "r3")] {
        written(&rig, session, &robot, Author::Unattended, minutes);
    }
    // Three sessions of the agent's own runs.
    for (minutes, session) in [(10, "a1"), (11, "a2"), (12, "a3")] {
        written(&rig, session, &agent, Author::Person, minutes);
        rig.suggest.ignore("claude-code", session);
    }
    // Four own sessions, all older than the last days.
    for session in ["o1", "o2", "o3", "o4"] {
        let time = "2026-01-01T09:00:00Z";
        FileSink::new(&rig.root.join("data"))
            .append(&Record::Turn(Turn {
                tool: "claude-code".into(),
                session: session.into(),
                time: time.into(),
                folder: old.to_string_lossy().into_owned(),
                branch: String::new(),
                role: Role::User,
                author: Author::Person,
                text: "long ago".into(),
                tools: Vec::new(),
            }))
            .unwrap();
    }
    runner(&rig, None);
    let answer = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "do_it" }),
    )
    .await;
    assert_eq!(answer["suggestion"]["run"]["status"], "done", "{answer}");
    assert_eq!(started_in(&rig), busy.to_string_lossy());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_remote_the_request_links_to_wins_over_the_busiest_folder() {
    let rig = Rig::new().await;
    let busy = rig.root.join("work/busy");
    std::fs::create_dir_all(&busy).unwrap();
    for (minutes, session) in [(10, "b1"), (11, "b2"), (12, "b3")] {
        written(&rig, session, &busy, Author::Person, minutes);
    }
    written(&rig, "w1", &rig.atlas, Author::Person, 500);
    runner(&rig, None);
    let answer = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "do_it" }),
    )
    .await;
    assert_eq!(answer["suggestion"]["run"]["status"], "done", "{answer}");
    assert_eq!(started_in(&rig), rig.atlas.to_string_lossy());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_session_of_the_person_the_run_goes_to_the_generic_folder() {
    let rig = Rig::new().await;
    let home = rig.root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    // Only the autopilot has sessions.
    let robot = rig.root.join("work/robot");
    std::fs::create_dir_all(&robot).unwrap();
    written(&rig, "r1", &robot, Author::Unattended, 1);
    runner(&rig, Some(home.clone()));
    let answer = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "do_it" }),
    )
    .await;
    assert_eq!(answer["suggestion"]["run"]["status"], "done", "{answer}");
    assert_eq!(started_in(&rig), home.to_string_lossy());
    assert_eq!(
        answer["suggestion"]["run"]["folder"],
        home.to_string_lossy().as_ref()
    );
}

#[tokio::test]
async fn the_prompt_names_the_create_and_refine_skills_of_the_folder() {
    let rig = Rig::new().await;
    skill(&rig.atlas.join(".claude"), "cf-youtrack-create-ticket");
    skill(&rig.atlas.join(".claude"), "cf-youtrack-refine-task");
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    let prompt = rig.stdin();
    for part in [
        "use the skill `cf-youtrack-create-ticket`",
        "use the skill `cf-youtrack-refine-task`",
        "Answer each one yourself with the reasonable choice",
        "list every question and your answer in your final report",
        "Opens a pull request with a short description.",
    ] {
        assert!(prompt.contains(part), "{part}\n{prompt}");
    }
    assert!(!prompt.contains("has no skill"), "{prompt}");
}

#[tokio::test]
async fn a_folder_without_such_skills_is_told_to_say_so_and_not_to_work_around_it() {
    let rig = Rig::new().await;
    skill(&rig.atlas.join(".claude"), "deploy");
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    let prompt = rig.stdin();
    for part in [
        "This folder has no skill to create a ticket",
        "do not guess a way around it",
        "say in your report that the skill is missing",
        "This folder has no skill to refine a task",
    ] {
        assert!(prompt.contains(part), "{part}\n{prompt}");
    }
    assert!(!prompt.contains("use the skill `"), "{prompt}");
}

#[tokio::test]
async fn the_ticket_skills_are_found_even_when_the_list_is_cut() {
    let rig = Rig::new().await;
    let folder = rig.atlas.join(".claude");
    // More skills than the list keeps, all sorting before the two that matter.
    for n in 0..60 {
        skill(&folder, &format!("a-skill-{n:02}"));
    }
    skill(&folder, "z-create-ticket");
    skill(&folder, "z-refine-task");
    let uses = rig.context().uses(&rig.suggestion(), Some(&rig.atlas));
    assert!(!uses.skills.iter().any(|s| s.starts_with("z-")));
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    let prompt = rig.stdin();
    assert!(
        prompt.contains("use the skill `z-create-ticket`"),
        "{prompt}"
    );
    assert!(prompt.contains("use the skill `z-refine-task`"), "{prompt}");
    assert!(!prompt.contains("has no skill"), "{prompt}");
}

#[tokio::test]
async fn a_skill_and_a_preference_that_do_not_bear_on_the_request_are_not_listed() {
    let rig = Rig::new().await;
    let claude_dir = rig.root.join("claude");
    for name in ["adoption-tracking", "agent-teams", "ct-fabric-deck"] {
        skill(&claude_dir, name);
    }
    let mut context = rig.context();
    context.claude_dir = Some(claude_dir);
    context.patterns = vec![
        "Exports go to a shared folder first.".into(),
        "Opens a pull request with a short description.".into(),
    ];
    let mut suggestion = rig.suggestion();
    suggestion.what = "Re-add the discovery statistics to the deck".into();
    suggestion.line = String::new();
    suggestion.quote = "the deck lost its statistics".into();
    let uses = context.uses(&suggestion, Some(&rig.atlas));
    assert_eq!(uses.skills, ["ct-fabric-deck"]);
    assert!(uses.preferences.is_empty(), "{:?}", uses.preferences);
    suggestion.what = "Fix the export".into();
    suggestion.quote = String::new();
    let uses = context.uses(&suggestion, Some(&rig.atlas));
    assert!(uses.skills.is_empty());
    assert_eq!(uses.preferences, ["Exports go to a shared folder first."]);
}

#[tokio::test]
async fn a_run_keeps_the_two_skills_its_stream_called_and_the_lists_give_them() {
    let rig = Rig::new().await;
    let run = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("skills"))
        .await
        .unwrap();
    assert_eq!(run.skills, ["zulip", "commit"]);
    let stored = rig.suggest.store().open_ones().remove(0);
    assert_eq!(stored.run.unwrap().skills, ["zulip", "commit"]);
    let listed: serde_json::Value = serde_json::from_str(&rig.suggest.list_line()).unwrap();
    assert_eq!(
        listed["suggestions"][0]["run"]["skills"],
        json!(["zulip", "commit"])
    );
    // A run that used none says so with an empty list.
    let other = Rig::new().await;
    other
        .suggest
        .run_option(&other.id, "do_it", &other.context(), &other.claude("ok"))
        .await
        .unwrap();
    let listed: serde_json::Value = serde_json::from_str(&other.suggest.list_line()).unwrap();
    assert_eq!(listed["suggestions"][0]["run"]["skills"], json!([]));
}

#[tokio::test]
async fn a_done_suggestion_is_listed_with_its_message_and_skills_and_one_done_by_the_person_is_not()
{
    let rig = Rig::new().await;
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("skills"))
        .await
        .unwrap();
    let line = rig.suggest.settle_line(&rig.id, State::Closed);
    let closed: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(closed["suggestion"]["state"], "closed");
    let all: serde_json::Value = serde_json::from_str(&rig.suggest.all_line()).unwrap();
    let done = &all["suggestions"][0];
    assert_eq!(done["state"], "closed");
    assert_eq!(done["run"]["message"], "Done with skills");
    assert_eq!(done["run"]["skills"], json!(["zulip", "commit"]));
    // The person did the other one without Construct: no run, so it is in no list.
    let other = Rig::new().await;
    let _ = other.suggest.settle_line(&other.id, State::Closed);
    let all: serde_json::Value = serde_json::from_str(&other.suggest.all_line()).unwrap();
    assert_eq!(all["suggestions"], json!([]));
    let open: serde_json::Value = serde_json::from_str(&other.suggest.list_line()).unwrap();
    assert_eq!(open["suggestions"], json!([]));
    assert_eq!(
        other.suggest.store().all().len(),
        1,
        "it is kept out of sight"
    );
    // A dismissed one is in no list either.
    let third = Rig::new().await;
    let _ = third.suggest.settle_line(&third.id, State::Dismissed);
    let all: serde_json::Value = serde_json::from_str(&third.suggest.all_line()).unwrap();
    assert_eq!(all["suggestions"], json!([]));
}

#[tokio::test]
async fn a_file_from_before_the_states_loads_closed_with_a_run_as_done_and_without_one_out_of_sight()
 {
    let rig = Rig::new().await;
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("ok"))
        .await
        .unwrap();
    let file = rig.root.join("data/suggestions.json");
    let mut list: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    // The old file: a closed suggestion whose run has no skills, and a closed one with no run.
    let mut bare = list[0].clone();
    bare["id"] = json!("bare");
    bare.as_object_mut().unwrap().remove("run");
    for s in [&mut list[0], &mut bare] {
        s["state"] = json!("closed");
    }
    list[0]["run"].as_object_mut().unwrap().remove("skills");
    list.as_array_mut().unwrap().push(bare);
    std::fs::write(&file, serde_json::to_vec(&list).unwrap()).unwrap();
    let reopened = Suggestions::open(&rig.root.join("data"));
    let states: Vec<_> = reopened
        .all()
        .iter()
        .map(|s| (s.id.clone(), s.state))
        .collect();
    assert_eq!(states[0].1, State::Closed);
    assert_eq!(states[1], ("bare".to_owned(), State::Irrelevant));
    assert!(reopened.all()[0].run.as_ref().unwrap().skills.is_empty());
    assert_eq!(reopened.listed().len(), 1);
}

/// What `suggestion-progress` answers for the suggestion of the rig, after `after`.
fn progress_of(rig: &Rig, after: u64) -> serde_json::Value {
    let line = rig
        .suggest
        .progress_line(&json!({ "id": rig.id, "after": after }).to_string());
    serde_json::from_str(&line).unwrap()
}

/// The `(kind, text)` of the entries of an answer of `suggestion-progress`.
fn entries_of(answer: &serde_json::Value) -> Vec<(String, String)> {
    answer["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["kind"].as_str().unwrap().to_owned(),
                e["text"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// What the stream of the fake `claude` in `steps` and `live` mode comes to.
fn the_steps() -> Vec<(String, String)> {
    [
        ("text", "I will read the readme."),
        ("tool", "Reading README.md"),
        ("tool", "Running git push"),
        ("tool", "Using skill create-ticket"),
    ]
    .map(|(kind, text)| (kind.to_owned(), text.to_owned()))
    .to_vec()
}

#[tokio::test]
async fn the_steps_of_a_run_are_there_in_order_while_it_goes_and_after_it_ends() {
    let rig = Rig::new().await;
    let claude = rig.claude("live");
    let context = rig.context();
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let watching = async {
        rig.started().await;
        let mut seen = progress_of(&rig, 0);
        for _ in 0..200 {
            if seen["entries"].as_array().unwrap().len() >= 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
            seen = progress_of(&rig, 0);
        }
        // The run is still going, and what it did so far is there, in the order it did it.
        assert_eq!(seen["running"], true, "{seen}");
        assert_eq!(entries_of(&seen), the_steps(), "{seen}");
        assert_eq!(seen["last"], 4, "{seen}");
        let seqs: Vec<u64> = seen["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(seqs, [1, 2, 3, 4]);
        // A reader that has seen up to 2 gets the rest only; one that has seen all gets none.
        let newer = progress_of(&rig, 2);
        assert_eq!(entries_of(&newer), the_steps()[2..], "{newer}");
        assert!(
            progress_of(&rig, 4)["entries"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (run, ()) = tokio::join!(running, watching);
    let run = run.unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Failed, "Stopped")
    );
    // After the end the same steps are there, and the run is no longer going.
    let after = progress_of(&rig, 0);
    assert_eq!(after["running"], false, "{after}");
    assert_eq!(entries_of(&after), the_steps(), "{after}");
    assert_eq!(after["session"], run.session);
    // No result of a call, no line that is not JSON, and nothing of it in the suggestion's file.
    assert!(!after.to_string().contains("SECRET-FILE-CONTENT"));
    let file = std::fs::read_to_string(rig.root.join("data/suggestions.json")).unwrap();
    assert!(!file.contains("I will read the readme"), "{file}");
    assert!(!file.contains("git push"), "{file}");
}

#[tokio::test]
async fn a_finished_runs_steps_stay_and_an_id_is_needed_to_ask() {
    let rig = Rig::new().await;
    let context = rig.context();
    let first = rig
        .suggest
        .run_option(&rig.id, "do_it", &context, &rig.claude("steps"))
        .await
        .unwrap();
    assert_eq!(first.message, "Final report with steps");
    let done = progress_of(&rig, 0);
    assert_eq!(done["running"], false);
    assert_eq!(done["session"], first.session);
    assert_eq!(entries_of(&done), the_steps());
    // The id alone is a request for everything.
    let bare = rig.suggest.progress_line(&rig.id);
    assert_eq!(
        entries_of(&serde_json::from_str(&bare).unwrap()),
        the_steps()
    );
    // Nothing is known of a suggestion that does not exist, and an id is needed.
    let missing = rig.suggest.progress_line(r#"{"id":"nope"}"#);
    assert_eq!(
        missing,
        json!({ "error": "no suggestion has this id" }).to_string()
    );
    for bad in [
        "",
        "{}",
        r#"{"id":"a","extra":1}"#,
        r#"{"id":"a","after":-1}"#,
    ] {
        assert!(rig.suggest.progress_line(bad).contains("error"), "{bad}");
    }
}

#[tokio::test]
async fn a_run_started_again_has_the_steps_of_its_own_session_only() {
    let rig = Rig::new().await;
    let context = rig.context();
    // A run that failed, and is chosen again.
    let failed = rig
        .suggest
        .run_option(&rig.id, "do_it", &context, &rig.claude("fail"))
        .await
        .unwrap();
    assert_eq!(failed.status, RunStatus::Failed);
    let again = rig
        .suggest
        .run_option(&rig.id, "do_it", &context, &rig.claude("steps"))
        .await
        .unwrap();
    assert_ne!(again.session, failed.session);
    let all = progress_of(&rig, 0);
    assert_eq!(all["session"], again.session);
    assert_eq!(entries_of(&all), the_steps());
    assert_eq!(all["last"], 4);
}

#[tokio::test]
async fn the_transcript_is_capped_whatever_the_agent_does() {
    let rig = Rig::new().await;
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("many"))
        .await
        .unwrap();
    let all = progress_of(&rig, 0);
    let entries = all["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 200, "{all}");
    assert_eq!(all["last"], 250);
    assert_eq!(entries[0]["seq"], 51);
    assert_eq!(entries[0]["text"], "Reading f50");
    assert_eq!(entries[199]["text"], "Reading f249");
}

#[tokio::test]
async fn a_run_that_was_stopped_goes_on_with_a_reply_in_its_own_session() {
    let rig = Rig::new().await;
    let context = rig.context();
    let claude = rig.claude("live");
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let stopping = async {
        rig.started().await;
        for _ in 0..200 {
            if progress_of(&rig, 0)["entries"].as_array().unwrap().len() >= 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (stopped, ()) = tokio::join!(running, stopping);
    let stopped = stopped.unwrap();
    assert_eq!(stopped.status, RunStatus::Failed);
    // The agent had started, so the run says so and takes a reply.
    let kept = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert!(kept.began && kept.takes_reply(), "{kept:?}");
    let ok = rig.claude("steps");
    let went_on = rig
        .suggest
        .reply(&rig.id, "Carry on, and add a test.", &ok)
        .await
        .unwrap();
    assert_eq!(
        (went_on.status, went_on.message.as_str()),
        (RunStatus::Done, "Final report with steps")
    );
    // It resumed the same session in the same folder, told it that it had not finished.
    let call = rig.calls().pop().unwrap();
    assert!(
        call.starts_with(&format!(
            "-p --output-format stream-json --verbose --permission-mode auto --resume {}|{}|",
            stopped.session,
            rig.atlas.display()
        )),
        "{call}"
    );
    let prompt = rig.stdin();
    assert!(prompt.contains("did not finish"), "{prompt}");
    assert!(prompt.contains("Carry on, and add a test."), "{prompt}");
    // The steps of the reply follow those of the run, after a mark of the reply.
    let all = progress_of(&rig, 0);
    let kinds: Vec<String> = entries_of(&all).into_iter().map(|(k, _)| k).collect();
    assert_eq!(
        kinds,
        [
            "text", "tool", "tool", "tool", "reply", "text", "tool", "tool", "tool"
        ]
    );
    assert_eq!(all["session"], stopped.session);
    assert_eq!(all["running"], false);
}

#[tokio::test]
async fn a_reply_that_fails_leaves_a_failed_run_with_the_reason() {
    let rig = Rig::new().await;
    let context = rig.context();
    let claude = rig.claude("live");
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let stopping = async {
        rig.started().await;
        for _ in 0..200 {
            if progress_of(&rig, 0)["entries"].as_array().unwrap().len() >= 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(rig.suggest.stop_run(&rig.id));
    };
    let (_, ()) = tokio::join!(running, stopping);
    let refused = rig
        .suggest
        .reply(&rig.id, "again", &rig.claude("fail"))
        .await;
    assert_eq!(refused.unwrap_err(), "Not signed in");
    let kept = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert_eq!(
        (kept.status, kept.message.as_str(), kept.began),
        (RunStatus::Failed, "Not signed in", true)
    );
    // It can still be tried again.
    let ok = rig.suggest.reply(&rig.id, "again", &rig.claude("ok")).await;
    assert_eq!(ok.unwrap().status, RunStatus::Done);
}

#[tokio::test]
async fn a_run_whose_agent_never_started_has_no_session_to_reply_to() {
    let rig = Rig::new().await;
    let missing = rig
        .claude("ok")
        .with_program(rig.root.join("bin/no-such-claude"));
    let run = rig
        .suggest
        .run_option(&rig.id, "do_it", &rig.context(), &missing)
        .await
        .unwrap();
    assert_eq!(
        (run.status, run.message.as_str()),
        (RunStatus::Failed, "Claude Code does not start")
    );
    let kept = rig.suggest.store().open_ones().remove(0).run.unwrap();
    assert!(!kept.began && !kept.takes_reply(), "{kept:?}");
    let refused = rig.suggest.reply(&rig.id, "again", &rig.claude("ok")).await;
    assert_eq!(refused.unwrap_err(), "no finished run to reply to");
    assert!(rig.calls().is_empty());
    // And it is told in the suggestion that the app reads.
    let listed = rig.suggest.list_line();
    assert!(listed.contains("\"began\":false"), "{listed}");
    // The steps of a run that never started are none.
    assert!(
        progress_of(&rig, 0)["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn dismissing_drops_the_steps_and_closing_a_finished_run_keeps_them() {
    let rig = Rig::new().await;
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &rig.claude("steps"))
        .await
        .unwrap();
    assert_eq!(entries_of(&progress_of(&rig, 0)), the_steps());
    // Closed: Construct did it, the suggestion stays in the list with its steps.
    let _ = rig.suggest.settle_line(&rig.id, State::Closed);
    assert_eq!(entries_of(&progress_of(&rig, 0)), the_steps());

    let other = Rig::new().await;
    other
        .suggest
        .run_option(&other.id, "do_it", &other.context(), &other.claude("steps"))
        .await
        .unwrap();
    let _ = other.suggest.settle_line(&other.id, State::Dismissed);
    let gone = progress_of(&other, 0);
    assert!(gone["entries"].as_array().unwrap().is_empty(), "{gone}");
    assert_eq!(gone["last"], 0);
}

#[tokio::test]
async fn erasing_the_data_drops_the_steps_of_a_run_that_is_still_read() {
    let rig = Rig::new().await;
    let claude = rig.claude("live");
    let context = rig.context();
    let running = rig.suggest.run_option(&rig.id, "do_it", &context, &claude);
    let erasing = async {
        rig.started().await;
        for _ in 0..200 {
            if progress_of(&rig, 0)["entries"].as_array().unwrap().len() >= 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let id = rig.id.clone();
        rig.suggest.erase().unwrap();
        // Nothing of the suggestion, and so of what its run did, is left to ask for.
        let line = rig.suggest.progress_line(&id);
        assert!(line.contains("no suggestion has this id"), "{line}");
        assert!(rig.suggest.store().all().is_empty());
    };
    let (run, ()) = tokio::join!(running, erasing);
    // The erase stopped the run; there is no suggestion left, and no step of it.
    assert_eq!(run.unwrap().status, RunStatus::Failed);
    let line = rig.suggest.progress_line(&rig.id);
    assert!(line.contains("no suggestion has this id"), "{line}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_progress_command_is_served_over_the_socket() {
    let rig = Rig::new().await;
    rig.run_on(rig.claude("steps"));
    let path = rig.root.join("agent.sock");
    let server = Server::bind(&path)
        .unwrap()
        .with_suggest(rig.suggest.clone());
    std::thread::spawn(move || server.serve());
    let bare_path = rig.root.join("bare.sock");
    let bare = Server::bind(&bare_path).unwrap();
    std::thread::spawn(move || bare.serve());
    let ask = |path: PathBuf, line: String| async move {
        let answer = tokio::task::spawn_blocking(move || {
            socket_request(&path, &line, Duration::from_secs(30)).unwrap()
        })
        .await
        .unwrap();
        serde_json::from_str::<serde_json::Value>(&answer).unwrap()
    };
    let ran = ask(
        path.clone(),
        format!(
            "suggestion-run {}",
            json!({ "id": rig.id, "option": "do_it" })
        ),
    )
    .await;
    assert_eq!(ran["suggestion"]["run"]["status"], "done", "{ran}");
    // The run the app reads says its session began.
    assert_eq!(ran["suggestion"]["run"]["began"], true, "{ran}");

    let all = ask(path.clone(), format!("suggestion-progress {}", rig.id)).await;
    assert_eq!(entries_of(&all), the_steps(), "{all}");
    assert_eq!(all["running"], false);
    let newer = ask(
        path.clone(),
        format!(
            "suggestion-progress {}",
            json!({ "id": rig.id, "after": 3 })
        ),
    )
    .await;
    assert_eq!(entries_of(&newer), the_steps()[3..], "{newer}");
    assert!(ask(path.clone(), "suggestion-progress".into()).await["error"].is_string());
    assert_eq!(
        ask(bare_path, format!("suggestion-progress {}", rig.id)).await,
        json!({ "error": "suggestions are not available" })
    );
}

/// Makes the session of `session` as a Claude Code that keeps it would: its file in `projects`.
fn keep_session(rig: &Rig, session: &str) {
    let projects = rig.root.join("home/.claude/projects/-w");
    std::fs::create_dir_all(&projects).unwrap();
    std::fs::write(projects.join(format!("{session}.jsonl")), "{}\n").unwrap();
}

/// What `suggestion-session` answers for the suggestion of the rig.
async fn session_of(rig: &Rig) -> serde_json::Value {
    answered(
        &rig.suggest,
        Suggester::session_line,
        json!({ "id": rig.id }),
    )
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_session_of_a_finished_run_is_told_with_whether_claude_code_keeps_it() {
    let rig = Rig::new().await;
    rig.run_on(rig.claude("ok"));
    // No run yet.
    assert_eq!(
        session_of(&rig).await,
        json!({ "error": "this run has no session to continue" })
    );
    let ran = answered(
        &rig.suggest,
        Suggester::run_line,
        json!({ "id": rig.id, "option": "do_it" }),
    )
    .await;
    let run = &ran["suggestion"]["run"];
    let session = run["session"].as_str().unwrap().to_owned();
    // Its session, folder and last message, and that Claude Code does not keep the session yet.
    assert_eq!(
        session_of(&rig).await,
        json!({
            "session": session,
            "kept": false,
            "folder": run["folder"],
            "last": run["message"],
        })
    );
    keep_session(&rig, &session);
    assert_eq!(session_of(&rig).await["kept"], true);
    // Nothing ran for the lookups.
    assert_eq!(rig.calls().len(), 1);
    // The caller names the suggestion and nothing else: more is refused.
    for bad in [
        json!({ "id": rig.id, "session": "x" }),
        json!({ "id": rig.id, "folder": "/" }),
        json!({}),
    ] {
        let line = rig.suggest.session_line(&bad.to_string());
        assert!(line.contains("error"), "{line}");
    }
}

#[tokio::test]
async fn a_session_id_that_is_not_the_shape_of_one_is_never_looked_up() {
    let rig = Rig::new().await;
    let claude = rig.claude("ok");
    keep_session(&rig, "good-id-1");
    assert!(claude.keeps("good-id-1"));
    assert!(!claude.keeps("other-id-2"));
    for bad in [
        "",
        "../x",
        "a/b",
        "a b",
        "a;b",
        "x\n--other",
        &"a".repeat(65),
    ] {
        assert!(!claude.keeps(bad), "{bad:?}");
    }
    assert!(rig.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_never_began_has_no_session_to_continue() {
    let rig = Rig::new().await;
    let missing = rig
        .claude("ok")
        .with_program(rig.root.join("bin/no-such-claude"));
    rig.run_on(rig.claude("ok"));
    rig.suggest
        .run_option(&rig.id, "do_it", &rig.context(), &missing)
        .await
        .unwrap();
    keep_session(&rig, "whatever");
    assert_eq!(
        session_of(&rig).await,
        json!({ "error": "this run has no session to continue" })
    );
}
