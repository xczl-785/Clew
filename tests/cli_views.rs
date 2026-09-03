use std::path::PathBuf;
use std::process::Command;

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
