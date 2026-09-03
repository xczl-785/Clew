use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

const QUESTION: &str = "这个程序的可执行入口在哪里？";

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
