#![cfg(target_os = "macos")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::{fs, path::PathBuf, process::Command};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cba-startup-paths-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join("project")).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn command(&self, language: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebase-agent"));
        command
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("CODEBASE_AGENT_LANG", language);
        command
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn starting_in_home_explains_the_project_choice_without_creating_app_data() {
    for language in ["en", "zh-Hans", "zh-Hant"] {
        let fixture = Fixture::new();
        let output = fixture.command(language).output().unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("--repo"), "{language}: {error}");
        assert!(
            !error.contains("StateInsideRepository"),
            "{language}: {error}"
        );
        assert!(
            !error.contains("log_path_inside_repository"),
            "{language}: {error}"
        );
        assert!(
            !fixture
                .0
                .join("Library/Application Support/CodebaseAgent")
                .exists()
        );
    }
}

#[test]
fn explicit_project_accepts_state_and_logs_under_the_same_home() {
    let fixture = Fixture::new();
    let state = fixture
        .0
        .join("Library/Application Support/CodebaseAgent/test-thread.jsonl");
    let output = fixture
        .command("en")
        .args(["thread", "create", "--repo"])
        .arg(fixture.0.join("project"))
        .arg("--state")
        .arg(&state)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(state.is_file());
    assert!(
        fixture
            .0
            .join("Library/Application Support/CodebaseAgent/logs")
            .is_dir()
    );
}
