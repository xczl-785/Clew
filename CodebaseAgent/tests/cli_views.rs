use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

#[test]
fn startup_workspace_uses_process_directory_or_explicit_relative_override() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("cli workspace {}-{stamp}", std::process::id()));
    let first = root.join("first workspace");
    let second = root.join("second workspace");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    // Put application data inside the expected workspace: its read-only boundary must
    // stop startup before terminal initialization. A wrong binding cannot produce this error.
    for (cwd, workspace, arguments) in [
        (&first, &first, vec![]),
        (&second, &second, vec!["tui"]),
        (&second, &first, vec!["--repo", "../first workspace"]),
        (
            &first,
            &second,
            vec!["tui", "--repo", "../second workspace"],
        ),
    ] {
        let data = workspace.join("application data");
        let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
            .current_dir(cwd)
            .args(arguments)
            .env("LOCALAPPDATA", &data)
            .env("XDG_DATA_HOME", &data)
            .env("HOME", &data)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("conversation catalog failed: StateInsideRepository"),
            "{error}"
        );
        assert!(!data.exists(), "startup must not write into the workspace");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn managed_bad_configuration_reaches_the_repair_shell_instead_of_failing_json_startup() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("cli-repair-shell-{}-{stamp}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let config = root.join("broken.json");
    fs::write(&config, b"broken configuration").unwrap();
    // An invalid binding deliberately stops before terminal initialization, after the repaired
    // configuration lifecycle has handed control to the managed shell.
    let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["tui", "--config"])
        .arg(&config)
        .args(["--repo", "a-repository-that-does-not-exist"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("repository binding failed")
    );
    assert_eq!(fs::read(config).unwrap(), b"broken configuration");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn managed_unreadable_configuration_also_reaches_the_repair_shell() {
    let path = std::env::temp_dir(); // A directory is an actual, portable read error.
    let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .arg("--config")
        .arg(path)
        .args(["--repo", "a-repository-that-does-not-exist"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("repository binding failed")
    );
}

#[test]
fn configured_models_without_default_do_not_fall_back_to_a_cloud_service() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "cli-no-default-{}-{stamp}.json",
        std::process::id()
    ));
    let text =
        include_str!("../config.example.json").replace("\"default_profile\": \"deepseek\",", "");
    fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["tui", "--config"])
        .arg(&path)
        .args(["--resume", "missing"])
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("no default model configured")
    );
    fs::remove_file(path).unwrap();
}

#[test]
fn explicit_config_is_the_only_source_and_broken_file_is_not_rewritten() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("cli-single-config-{}-{unique}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("config.json"), "broken cwd config").unwrap();
    let selected = root.join("selected.json");
    fs::write(&selected, "broken selected config").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .current_dir(&root)
        .args(["tui", "--config"])
        .arg(&selected)
        .args(["--resume", "missing"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("invalid application config")
    );
    assert_eq!(
        fs::read_to_string(&selected).unwrap(),
        "broken selected config"
    );
    fs::write(&selected, "{}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .current_dir(&root)
        .args(["tui", "--config"])
        .arg(&selected)
        .args(["--profile", "missing", "--resume", "missing"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "unknown model profile: missing"
    );
    fs::remove_dir_all(&root).unwrap();
}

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
        vec!["tui", "--profile", "missing", "--repo", "nonexistent"],
        vec!["tui", "--profile", "missing", "--resume", "nonexistent"],
        vec!["--profile", "missing"],
    ] {
        let mut arguments: Vec<String> = arguments.into_iter().map(str::to_owned).collect();
        let index = if arguments
            .first()
            .is_some_and(|value| !value.starts_with("--"))
        {
            1
        } else {
            0
        };
        arguments.splice(
            index..index,
            [
                "--config".to_owned(),
                root.join("config.json").display().to_string(),
            ],
        );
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
    let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .current_dir(&root)
        .args(["tui", "--config"])
        .arg(root.join("config.json"))
        .args(["--resume", "missing"])
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("invalid application config")
    );
    fs::remove_file(root.join("config.json")).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn siwc_cli_refuses_account_storage_inside_bound_repository_before_creating_auxiliary_files() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("siwc-cli-readonly-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let repository = root.join("repository");
    fs::create_dir_all(&repository).unwrap();
    let config = repository.join("fixture-config.json");
    let document = serde_json::json!({"models":{
        "default_profile":"account-model",
        "services":{"account":{"backend":"chatgpt_siwc","auth":{"type":"siwc_account","registration":"fake-registration"}}},
        "profiles":{"account-model":{"service":"account","model":"fixture-model","protocol":"responses","reasoning":{"mode":"service_default"},"context_window_tokens":65536,"max_output_tokens":4096,"output_reserve_tokens":4096,"compact_threshold_tokens":50000}}
    }});
    fs::write(&config, document.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["tui", "--config"])
        .arg(&config)
        .arg("--repo")
        .arg(&repository)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("配置路径受限")
    );
    assert!(!repository.join("fixture-config.json.siwc").exists());
    assert_eq!(fs::read_to_string(&config).unwrap(), document.to_string());
    let log = root.join("fixture-thread.jsonl");
    let binding = codebase_agent::RepositoryBinding::new(&repository).unwrap();
    drop(codebase_agent::JsonlThreadStore::create(&log, "fixture-thread", &binding).unwrap());
    let before = fs::read(&log).unwrap();
    let resumed = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
        .args(["tui", "--config"])
        .arg(&config)
        .arg("--resume")
        .arg(&log)
        .output()
        .unwrap();
    assert!(!resumed.status.success());
    assert!(
        String::from_utf8(resumed.stderr)
            .unwrap()
            .contains("配置路径受限")
    );
    assert!(!repository.join("fixture-config.json.siwc").exists());
    assert_eq!(fs::read(&log).unwrap(), before);
    assert!(
        fs::canonicalize(&root)
            .unwrap()
            .starts_with(fs::canonicalize(std::env::temp_dir()).unwrap())
    );
    fs::remove_dir_all(root).unwrap();
}

fn run(arguments: &[&str]) -> std::process::Output {
    let repository =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");
    let mut command = Command::new(env!("CARGO_BIN_EXE_codebase-agent"));
    command
        .args(arguments)
        .args(["--config", "test-config-that-does-not-exist.json"])
        .args(["--resume"])
        .arg(repository)
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .expect("CLI should run")
}

#[test]
fn empty_configuration_requires_native_model_selection() {
    let output = run(&["tui"]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "no default model configured; select --profile or add/set a default in model management"
    );
}

#[test]
fn removed_vendor_switch_is_not_a_cli_entry() {
    let output = run(&["tui", "--provider", "scripted"]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "unknown option: --provider"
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
        .args(["tui", "--config"])
        .arg(state_root.join("missing-config.json"))
        .arg("--resume")
        .arg(&state)
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .unwrap();
    assert!(!resume.status.success());
    assert!(resume.stdout.is_empty());
    assert_eq!(
        String::from_utf8(resume.stderr).unwrap().trim(),
        "no default model configured; select --profile or add/set a default in model management"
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

#[test]
fn retired_commands_fail_before_configuration_or_provider_access() {
    for command in ["ask", "trace"] {
        let output = Command::new(env!("CARGO_BIN_EXE_codebase-agent"))
            .args([
                command, "--config", "missing", "--repo", "missing", "question",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("command retired")
        );
    }
}
