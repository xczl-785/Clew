use super::*;
#[test]
fn default_off_hash_trust_session_and_configurable_limits() {
    let d = tempfile::tempdir().unwrap();
    let w = d.path().join("repo");
    fs::create_dir_all(w.join(".clew")).unwrap();
    let v = Verification::new(LocalDataRoot::new(d.path().join("home")), &w, "t");
    assert!(!v.config().enabled);
    fs::write(
        w.join(".clew/verify.json"),
        r#"{"enabled":true,"commands":[{"command":"echo ok"}],"maxRetries":5}"#,
    )
    .unwrap();
    assert!(!v.config().enabled);
    let s = v.sources().remove(1);
    v.change(VerifyAction::Trust {
        layer: "project".into(),
        hash: s.hash,
    })
    .unwrap();
    assert!(v.config().enabled);
    assert_eq!(v.config().max_retries, 5);
    assert_eq!(v.config().commands[0].timeout, 300);
    fs::write(
        w.join(".clew/verify.json"),
        r#"{"enabled":true,"commands":[],"maxRetries":0}"#,
    )
    .unwrap();
    assert!(!v.config().enabled);
    v.change(VerifyAction::Session {
        enabled: Some(true),
        review: Some(true),
    })
    .unwrap();
    assert!(v.config().enabled);
    assert!(v.config().review);
    assert!(v.config().commands.is_empty());
    let other = Verification::new(v.root.clone(), w, "other");
    assert!(!other.config().enabled);
}
#[test]
fn same_turn_after_restart_never_overwrites_prior_evidence() {
    let d = tempfile::tempdir().unwrap();
    let v = Verification::new(
        LocalDataRoot::new(d.path().join("home")),
        d.path(),
        "same-thread",
    );
    let first = v
        .save_evidence(1, 1, &serde_json::json!({"failure":"first run"}))
        .unwrap();
    let reopened = Verification::new(v.root.clone(), d.path(), "same-thread");
    let second = reopened
        .save_evidence(1, 1, &serde_json::json!({"failure":"second run"}))
        .unwrap();
    assert_ne!(first, second);
    assert!(fs::read_to_string(first).unwrap().contains("first run"));
    assert_eq!(reopened.view().evidence.len(), 2);
}

#[test]
fn trusted_project_overlays_only_explicit_fields() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path().join("home");
    let w = d.path().join("repo");
    fs::create_dir_all(w.join(".clew")).unwrap();
    fs::create_dir_all(&home).unwrap();
    let v = Verification::new(LocalDataRoot::new(&home), &w, "t");
    fs::write(home.join("verify.json"), r#"{"enabled":true,"commands":[{"command":"global"}],"maxRetries":7,"review":true,"reviewMaxRetries":3}"#).unwrap();
    let project = w.join(".clew/verify.json");
    fs::write(&project, r#"{"commands":[{"command":"project"}]}"#).unwrap();
    assert_eq!(v.config().commands[0].command, "global");
    let trust = || {
        let s = v.sources().remove(1);
        v.change(VerifyAction::Trust {
            layer: "project".into(),
            hash: s.hash,
        })
        .unwrap();
    };
    trust();
    let c = v.config();
    assert!(c.enabled && c.review);
    assert_eq!((c.max_retries, c.review_max_retries), (7, 3));
    assert_eq!(c.commands[0].command, "project");

    fs::write(
        &project,
        r#"{"enabled":false,"review":false,"commands":[],"maxRetries":4,"reviewMaxRetries":2}"#,
    )
    .unwrap();
    assert!(v.config().enabled && v.config().review);
    assert_eq!(v.config().commands[0].command, "global");
    assert_eq!(v.config().max_retries, 7);
    trust();
    let c = v.config();
    assert!(!c.enabled && !c.review && c.commands.is_empty());
    assert_eq!((c.max_retries, c.review_max_retries), (4, 2));
    v.change(VerifyAction::Session {
        enabled: Some(true),
        review: Some(true),
    })
    .unwrap();
    assert!(v.config().enabled && v.config().review);
}

#[test]
fn evidence_names_unique_even_at_same_timestamp_and_clock_regression() {
    use std::collections::HashSet;
    let mut names = HashSet::new();
    for time in [100, 100, 99, 100] {
        assert!(names.insert(evidence_stamp_at(time)));
    }
    let d = tempfile::tempdir().unwrap();
    let v = Verification::new(LocalDataRoot::new(d.path().join("home")), d.path(), "t");
    let mut paths = HashSet::new();
    for i in 0..64 {
        let (stdout, stderr) = v.output_files().unwrap();
        assert!(paths.insert(stdout) && paths.insert(stderr));
        let report = v
            .save_evidence(1, 1, &serde_json::json!({"run":i}))
            .unwrap();
        assert!(paths.insert(report.clone()));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(report).unwrap()).unwrap()["run"],
            i
        );
    }
}
