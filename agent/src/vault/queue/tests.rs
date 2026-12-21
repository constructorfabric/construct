#![allow(clippy::unwrap_used)]
use super::*;
use connectors::{Author, Role, Turn};
use std::io::Write;

fn temp() -> PathBuf {
    let root = std::env::temp_dir().join(crate::host::generate_token().unwrap());
    fs::create_dir_all(root.join("memory/data/construct")).unwrap();
    root
}

fn consent(mount: &Path) -> crate::settings::Settings {
    let settings = crate::settings::Settings::open(&mount.join("config/construct")).unwrap();
    settings.apply(crate::settings::Update::parse(r#"{"answered":true,"collection":{"codex":true,"claude_code":true,"chatgpt":false}}"#).unwrap()).unwrap();
    settings
}

#[test]
fn locked_collection_uses_the_existing_switches_without_source_assignments() {
    let root = temp();
    let mount = root.join("memory");
    prepare(&root, &mount).unwrap();
    assert!(Collector::begin(&mount).unwrap().is_none());
    let settings = consent(&mount);
    let collector = Collector::begin(&mount).unwrap().unwrap();
    assert!(collector.sources.contains(&"claude-code"));
    assert!(collector.sources.contains(&"codex"));
    assert!(!collector.sources.contains(&"chatgpt"));
    settings
        .apply(crate::settings::Update::parse(r#"{"collection":{"enabled":false}}"#).unwrap())
        .unwrap();
    assert!(Collector::begin(&mount).unwrap().is_none());
    fs::remove_dir_all(root).unwrap();
}

fn turn() -> Record {
    Record::Turn(Turn {
        tool: "codex".into(),
        session: "private-session".into(),
        folder: "/private/project".into(),
        time: "2026-12-18T01:02:03Z".into(),
        role: Role::User,
        author: Author::Unknown,
        branch: String::new(),
        text: "secret prompt".into(),
        tools: Vec::new(),
    })
}

#[test]
fn ciphertext_only_then_replay_once_when_the_source_log_is_gone() {
    let root = temp();
    let mount = root.join("memory");
    let data = mount.join("data/construct");
    consent(&mount);
    let log = root.join("test.jsonl");
    let mut file = fs::File::create(&log).unwrap();
    writeln!(file,r#"{{"timestamp":"2026-12-18T01:02:02Z","type":"session_meta","payload":{{"id":"private-session","cwd":"/private/project"}}}}"#).unwrap();
    writeln!(file,r#"{{"timestamp":"2026-12-18T01:02:03Z","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"secret prompt"}}]}}}}"#).unwrap();
    prepare(&root, &mount).unwrap();

    let out = inbox(&root);
    {
        let mut collector = Collector::begin(&mount).unwrap().unwrap();
        for _ in 0..2 {
            collector.scan(&out, &connectors::Codex, &log).unwrap();
        }
    }
    fs::remove_file(log).unwrap();
    let messages = batches(&out).unwrap();
    assert_eq!(messages.len(), 1);
    let ciphertext = fs::read(&messages[0]).unwrap();
    for term in ["secret prompt", "private-session", "/private/project"] {
        assert!(!String::from_utf8_lossy(&ciphertext).contains(term));
    }
    assert!(SecretKey::generate(&mut OsRng).unseal(&ciphertext).is_err());
    prepare(&root, &mount).unwrap();
    let mut sink = FileSink::new(&data);
    replay(&data, &mut sink, |_| true).unwrap();
    // Crash between durable write and removal of the envelope.
    fs::write(&messages[0], ciphertext).unwrap();
    prepare(&root, &mount).unwrap();
    replay(&data, &mut FileSink::new(&data), |_| true).unwrap();
    let records = sink.read_session("codex", "private-session").unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|r| matches!(r, Record::Turn(_)))
            .count(),
        1
    );
    assert!(
        records
            .iter()
            .any(|r| matches!(r, Record::Turn(t) if t.text=="secret prompt"))
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn disabled_data_is_held_for_review_and_corrupt_ciphertext_is_never_imported() {
    let root = temp();
    let mount = root.join("memory");
    let data = mount.join("data/construct");
    let out = inbox(&root);
    prepare(&root, &mount).unwrap();

    {
        let settings = consent(&mount);
        let collector = Collector::begin(&mount).unwrap().unwrap();
        collector.write(&out, &[turn()]).unwrap();
        settings
            .apply(crate::settings::Update::parse(r#"{"collection":{"codex":false}}"#).unwrap())
            .unwrap();
    }
    let original = batches(&out).unwrap().pop().unwrap();
    let mut corrupted = fs::read(&original).unwrap();
    corrupted[35] ^= 1;
    fs::write(out.join("bad.box"), corrupted).unwrap();
    prepare(&root, &mount).unwrap();
    let mut sink = FileSink::new(&data);
    replay(&data, &mut sink, |_| true).unwrap();
    assert!(
        sink.read_session("codex", "private-session")
            .unwrap()
            .is_empty()
    );
    assert_eq!(fs::read_dir(data.join("queue-review")).unwrap().count(), 2);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn erasure_destroys_staged_records_and_rejects_replayed_envelopes() {
    let root = temp();
    let mount = root.join("memory");
    let data = mount.join("data/construct");
    consent(&mount);
    prepare(&root, &mount).unwrap();
    let out = inbox(&root);
    let ciphertext = secret(&mount)
        .unwrap()
        .public_key()
        .seal(&mut OsRng, &serde_json::to_vec(&[turn()]).unwrap())
        .unwrap();
    fs::write(out.join("test.box"), &ciphertext).unwrap();
    prepare(&root, &mount).unwrap();
    assert_eq!(batches(&data.join(PENDING)).unwrap().len(), 1);
    erase(&data).unwrap();
    assert_eq!(batches(&data.join(PENDING)).unwrap().len(), 0);
    assert!(secret(&mount).unwrap().unseal(&ciphertext).is_err());
    fs::remove_dir_all(root).unwrap();
}
