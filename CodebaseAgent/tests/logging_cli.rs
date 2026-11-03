//! Separate processes exercise the real global subscriber and shutdown lifetime.
#![cfg(windows)]
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

fn fixture() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "logging-cli-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    path
}
fn command(root: &Path) -> Command {
    let mut command = application_command();
    command
        .env("LOCALAPPDATA", root)
        .env_remove("CODEBASE_AGENT_LOG");
    command
}
fn logs(root: &Path) -> String {
    fs::read_dir(root.join("CodebaseAgent/logs"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
        .map(|entry| fs::read_to_string(entry.path()).unwrap())
        .collect()
}

#[test]
fn config_command_is_logged_and_stdout_keeps_its_path_contract() {
    let root = fixture();
    let output = command(&root).args(["config", "path"]).output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        PathBuf::from(String::from_utf8(output.stdout).unwrap().trim()),
        fs::canonicalize(root.join("CodebaseAgent"))
            .unwrap()
            .join("config.json")
    );
    let text = logs(&root);
    assert!(text.contains("application_started"));
    assert!(text.contains("application_finished"));
    assert!(!text.contains("config.json"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn startup_config_failure_is_logged_without_config_body() {
    let root = fixture();
    let repo = root.join("repo");
    fs::create_dir(&repo).unwrap();
    let binding = codebase_agent::RepositoryBinding::new(&repo).unwrap();
    drop(
        codebase_agent::JsonlThreadStore::create(root.join("thread.jsonl"), "logging", &binding)
            .unwrap(),
    );
    let config = root.join("bad.json");
    fs::write(&config, "SECRET_CONFIG_BODY").unwrap();
    let output = command(&root)
        .arg("tui")
        .arg("--resume")
        .arg(root.join("thread.jsonl"))
        .arg("--config")
        .arg(&config)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let text = logs(&root);
    assert!(text.contains("failed"));
    assert!(!text.contains("SECRET"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repository_boundary_disables_logs_without_changing_config_command() {
    let root = fixture();
    let output = command(&root)
        .args(["config", "path", "--repo"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(!root.join("CodebaseAgent").exists());
    assert!(
        String::from_utf8(output.stderr).unwrap().contains(
            &codebase_agent::i18n::LocaleSnapshot::new("en")
                .unwrap()
                .format(&codebase_agent::i18n::messages::cli_logging_inside_workspace(),)
        )
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn diagnostics_reports_effective_prefix_filter_and_run_path() {
    let root = fixture();
    let output = command(&root)
        .env("CODEBASE_AGENT_LOG", "invalid[=")
        .args(["--log-filter", "codebase_agent=debug", "logs"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let health: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(health["filter"], "codebase_agent=debug");
    assert!(health["completed_runs"].is_array());
    assert!(health["directory"].as_str().unwrap().ends_with("logs"));
    assert!(!root.join("CodebaseAgent").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn diagnostics_reads_completed_health_even_when_business_logging_is_off() {
    let root = fixture();
    let output = command(&root)
        .args(["--log-filter", "off", "config", "path"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let recorded = logs(&root);
    assert!(recorded.contains("logging_health"));
    assert!(!recorded.contains("application_started"));
    let count_before = fs::read_dir(root.join("CodebaseAgent/logs"))
        .unwrap()
        .count();
    let output = command(&root).arg("logs").output().unwrap();
    let health: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(health["completed_runs"].as_array().unwrap().len(), 1);
    assert_eq!(health["completed_runs"][0]["write_failures"], 0);
    assert_eq!(
        fs::read_dir(root.join("CodebaseAgent/logs"))
            .unwrap()
            .count(),
        count_before
    );
    fs::remove_dir_all(root).unwrap();
}

// Pin product language so host preferences cannot change CLI contract assertions.
fn application_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_codebase-agent"));
    command.args(["--lang", "en"]);
    command
}
