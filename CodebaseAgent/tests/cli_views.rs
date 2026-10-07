use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

const QUESTION: &str = "这个程序的可执行入口在哪里？";

#[test]
fn unknown_profile_is_rejected_before_repository_or_thread_access() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("cli-profile-{}-{unique}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("config.json"),
        include_str!("../config.example.json"),
    )
    .unwrap();
    for arguments in [
        vec![
            "ask",
            "--profile",
            "missing",
            "--repo",
            "nonexistent",
            "question",
        ],
        vec![
            "trace",
            "--profile",
            "missing",
            "--resume",
            "nonexistent",
            "question",
        ],
        vec!["tui", "--profile", "missing", "--repo", "nonexistent"],
        vec!["--profile", "missing"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
            .current_dir(&root)
            .args(arguments)
            .env("DEEPSEEK_API_KEY", " ")
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim(),
            "unknown model profile: missing"
        );
    }
    assert!(!root.join(".codebase-agent").exists());
    fs::remove_file(root.join("config.json")).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn application_config_is_loaded_before_repository_provider_or_tui_startup() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("cli-config-{}-{unique}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("config.json"),
        r#"{"tools":{"parallel_limit":0}}"#,
    )
    .unwrap();
    for arguments in [
        vec!["ask", "--repo", "missing", "question"],
        vec!["trace", "--resume", "missing", "question"],
        vec!["tui", "--repo", "missing"],
        vec![],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
            .current_dir(&root)
            .args(arguments)
            .env("DEEPSEEK_API_KEY", " ")
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("invalid application config config.json")
        );
    }
    fs::remove_file(root.join("config.json")).unwrap();
    fs::remove_dir(root).unwrap();
}

fn run(arguments: &[&str]) -> std::process::Output {
    let repository =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");
    let mut command = Command::new(env!("CARGO_BIN_EXE_codebase-agent"));
    command
        .args(arguments)
        .args(["--repo"])
        .arg(repository)
        .arg(QUESTION)
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .expect("CLI should run")
}

#[test]
fn ask_defaults_to_the_real_provider_and_reports_missing_credentials() {
    let output = run(&["ask"]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "DEEPSEEK_API_KEY is required for the DeepSeek provider"
    );
}

#[test]
fn scripted_is_not_an_available_cli_provider() {
    let output = run(&["ask", "--provider", "scripted"]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "provider must be deepseek"
    );
}

#[test]
fn thread_create_show_and_resume_use_the_persisted_binding() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let state_root = std::env::temp_dir().join(format!(
        "codebase-agent-cli-thread-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&state_root).unwrap();
    let state = state_root.join("thread.jsonl");
    let repository =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");

    let create = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["thread", "create", "--state"])
        .arg(&state)
        .arg("--repo")
        .arg(&repository)
        .output()
        .unwrap();
    assert!(create.status.success());
    assert!(create.stderr.is_empty());
    let created: Value = serde_json::from_slice(&create.stdout).unwrap();

    let show = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["thread", "show", "--state"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(show.status.success());
    assert!(show.stderr.is_empty());
    let shown: Value = serde_json::from_slice(&show.stdout).unwrap();
    assert_eq!(shown["thread_id"], created["thread_id"]);
    assert_eq!(shown["history_entries"], 0);
    assert_eq!(shown["recovery_required"], false);
    assert_eq!(
        PathBuf::from(shown["repository_root"].as_str().unwrap()),
        fs::canonicalize(&repository).unwrap()
    );

    let resume = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["ask", "--resume"])
        .arg(&state)
        .arg(QUESTION)
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .unwrap();
    assert!(!resume.status.success());
    assert!(resume.stdout.is_empty());
    assert_eq!(
        String::from_utf8(resume.stderr).unwrap().trim(),
        "DEEPSEEK_API_KEY is required for the DeepSeek provider"
    );

    fs::remove_dir_all(state_root).unwrap();
}

#[test]
fn thread_compact_writes_an_explicit_checkpoint_and_show_projects_the_summary() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let state_root = std::env::temp_dir().join(format!(
        "codebase-agent-cli-compact-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&state_root).unwrap();
    let state = state_root.join("thread.jsonl");
    let summary_file = state_root.join("summary.md");
    fs::write(&summary_file, "accepted complete summary\n").unwrap();
    let repository =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");

    let create = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["thread", "create", "--state"])
        .arg(&state)
        .arg("--repo")
        .arg(&repository)
        .output()
        .unwrap();
    assert!(create.status.success());

    let compact = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["thread", "compact", "--state"])
        .arg(&state)
        .arg("--summary-file")
        .arg(&summary_file)
        .output()
        .unwrap();
    assert!(compact.status.success());
    assert!(compact.stderr.is_empty());
    let receipt: Value = serde_json::from_slice(&compact.stdout).unwrap();
    assert_eq!(receipt["checkpoint_sequence"], 2);
    assert_eq!(receipt["compacted_through_sequence"], 1);
    assert_eq!(receipt["summary_bytes"], 26);

    let show = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["thread", "show", "--state"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(show.status.success());
    let shown: Value = serde_json::from_slice(&show.stdout).unwrap();
    assert_eq!(shown["history_entries"], 1);
    assert_eq!(shown["recovery_required"], false);

    let log = fs::read_to_string(&state).unwrap();
    assert!(log.contains(r#""event":"compaction_checkpoint""#));
    assert!(log.contains("accepted complete summary"));

    fs::remove_dir_all(state_root).unwrap();
}
