//! Exercises the shipped offline CLI, not a stand-in command checker.
use std::process::Command;
#[test]
fn offline_policy_check_reports_rules_and_never_starts_checked_program() {
    let root = tempfile::tempdir().unwrap();
    let rules = root.path().join("default.rules");
    let marker = root.path().join("executed");
    let program = root.path().join("do-not-run");
    std::fs::write(
        &program,
        format!("#!/bin/sh\necho bad > '{}'\n", marker.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(
        &rules,
        format!(
            "prefix_rule(pattern=[{}],decision='allow',justification='offline fixture')",
            serde_json::to_string(&program.to_string_lossy()).unwrap()
        ),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_clew"))
        .args(["policy", "check", "--rules"])
        .arg(&rules)
        .arg("--")
        .arg(&program)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(json["decision"], "allow");
    assert_eq!(json["executed"], false);
    assert!(!marker.exists());
    assert!(
        json["matched_rules"]
            .to_string()
            .contains("offline fixture")
    );
}
