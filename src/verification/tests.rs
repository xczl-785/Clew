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
