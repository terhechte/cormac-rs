use cormac_core::Filter;
use cormac_history::Index;
use std::{fs, path::PathBuf, process::Command, time::Instant};

#[test]
fn discovery_from_an_isolated_home() {
    // Each reader sees the fixture home. Do not change the test runner's environment.
    if std::env::var_os("CORMAC_FIXTURE").is_none() {
        let home = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("HOME", home.path())
            .env("CORMAC_FIXTURE", "1")
            .arg("--nocapture")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let store = home.join(".codex/sessions/2026");
    fs::create_dir_all(&store).unwrap();
    let file = store.join("outside.jsonl");
    let event = r#"{"type":"event_msg","payload":{"type":"user_message","message":"Überprüfung of live scrollback"}}"#;
    let meta = r#"{"type":"session_meta","payload":{"id":"fixture","cwd":"/never-opened","timestamp":"2026-01-03T00:00:00Z"}}"#;
    fs::write(&file, format!("{meta}\n{event}\n{{\"partial")).unwrap();
    let unknown = home.join(".codex/archived_sessions");
    fs::create_dir_all(&unknown).unwrap();
    fs::write(
        unknown.join("old.jsonl"),
        format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"old\"}}}}\n{event}"),
    )
    .unwrap();
    let path = home.join("sessions.db");
    let filter = Filter {
        query: "über".into(),
        provider: "codex".into(),
        ..Default::default()
    };
    for pass in ["cold", "warm"] {
        let now = Instant::now();
        let db = Index::open(&path).unwrap();
        db.refresh(&home, &[], || false, |_| {}).unwrap();
        let elapsed = now.elapsed();
        let now = Instant::now();
        let hits = db.search(&filter).unwrap();
        eprintln!(
            "{pass} refresh {elapsed:?}, search {:?}, main db {} bytes",
            now.elapsed(),
            fs::metadata(&path).unwrap().len()
        );
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|h| h.folder.is_empty()));
        assert!(hits.iter().any(|h| h.folder == "/never-opened"));
    }
    fs::remove_file(file).unwrap();
    let db = Index::open(&path).unwrap();
    db.refresh(&home, &[], || false, |_| {}).unwrap();
    assert_eq!(db.search(&filter).unwrap().len(), 1);
}
