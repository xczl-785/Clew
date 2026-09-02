use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

const QUESTION: &str = "这个程序的可执行入口在哪里，它直接调用哪个函数？";
const ANSWER: &str = "可执行入口是 src/main.rs:5 的 main；它在 src/main.rs:7 直接调用 app::run()。";

fn run(command: &str) -> std::process::Output {
    let repository =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");
    Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args([command, "--repo"])
        .arg(repository)
        .arg(QUESTION)
        .output()
        .expect("CLI should run")
}

#[test]
fn ask_contains_only_the_user_answer() {
    let output = run("ask");
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), ANSWER);
    assert!(output.stderr.is_empty());
}

#[test]
fn trace_contains_events_and_status_but_no_user_or_tool_content() {
    let output = run("trace");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(stdout.contains(r#""event":"tool_started""#));
    assert!(stdout.contains(r#""event":"output_recorded""#));
    assert!(stdout.contains(r#""status":"completed""#));
    assert!(!stdout.contains(QUESTION));
    assert!(!stdout.contains(ANSWER));
    assert!(!stdout.contains("fn main() {"));
    assert!(output.stderr.is_empty());

    let records = stdout
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(records[0]["event_sequence"], 1);
    assert_eq!(records[0]["thread_id"], "m1-r1-thread");
    assert_eq!(records[0]["session_id"], "m1-r1-session");
    assert_eq!(records[0]["turn_id"], 1);
    assert_eq!(records[0]["step_id"], Value::Null);
    assert_eq!(records[1]["step_id"], 1);
}
