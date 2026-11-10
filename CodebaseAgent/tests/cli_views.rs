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
        let output = application_command()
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
            error.contains("selected workspace contains CodebaseAgent's data directory"),
            "{error}"
        );
        assert!(!data.exists(), "startup must not write into the workspace");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_workspace_is_reported_without_rewriting_broken_configuration() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("cli-repair-shell-{}-{stamp}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let config = root.join("broken.json");
    fs::write(&config, b"broken configuration").unwrap();
    // Startup resolves the target before reading configuration or initializing a terminal.
    let output = application_command()
        .args(["tui", "--config"])
        .arg(&config)
        .args(["--repo", "a-repository-that-does-not-exist"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("Repository binding failed")
    );
    assert_eq!(fs::read(config).unwrap(), b"broken configuration");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_workspace_is_reported_before_unreadable_configuration() {
    let path = std::env::temp_dir(); // A directory is an actual, portable read error.
    let output = application_command()
        .arg("--config")
        .arg(path)
        .args(["--repo", "a-repository-that-does-not-exist"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("Repository binding failed")
    );
}

#[test]
fn resume_without_a_default_model_reaches_the_managed_workspace_boundary() {
    let root = temporary_directory("cli-resume-no-default");
    let workspace = root.join("workspace");
    let state = create_bound_thread(&root, &workspace, "no-default");
    let config = root.join("config.json");
    let text =
        include_str!("../config.example.json").replace("\"default_profile\": \"deepseek\",", "");
    fs::write(&config, &text).unwrap();
    let data = workspace.join("application data");
    let output = with_application_data(application_command(), &data)
        .args(["--config"])
        .arg(&config)
        .arg("--resume")
        .arg(&state)
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .unwrap();
    assert_managed_workspace_boundary(&output);
    assert!(!data.exists());
    assert_eq!(fs::read_to_string(config).unwrap(), text);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn resume_keeps_the_explicit_broken_config_for_managed_repair() {
    let root = temporary_directory("cli-resume-config");
    let workspace = root.join("workspace");
    let state = create_bound_thread(&root, &workspace, "broken-config");
    fs::write(root.join("config.json"), "broken cwd config").unwrap();
    let selected = root.join("selected.json");
    fs::write(&selected, "broken selected config").unwrap();
    let data = workspace.join("application data");
    let before = fs::read(&state).unwrap();
    let output = with_application_data(application_command(), &data)
        .current_dir(&root)
        .args(["tui", "--config"])
        .arg(&selected)
        .arg("--resume")
        .arg(&state)
        .output()
        .unwrap();
    assert_managed_workspace_boundary(&output);
    assert_eq!(
        fs::read_to_string(&selected).unwrap(),
        "broken selected config"
    );
    assert_eq!(
        fs::read_to_string(root.join("config.json")).unwrap(),
        "broken cwd config"
    );
    assert_eq!(fs::read(&state).unwrap(), before);
    assert!(!data.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unknown_profile_is_rejected_after_resolving_a_valid_target() {
    let root = temporary_directory("cli-profile");
    let workspace = root.join("workspace");
    let state = create_bound_thread(&root, &workspace, "profile");
    let config = root.join("config.json");
    fs::write(&config, include_str!("../config.example.json")).unwrap();
    let before = fs::read(&state).unwrap();
    for (option, target) in [("--repo", &workspace), ("--resume", &state)] {
        let output = with_application_data(application_command(), &root.join("application data"))
            .args(["--config"])
            .arg(&config)
            .args(["--profile", "missing", option])
            .arg(target)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim(),
            "Unknown model profile: missing"
        );
    }
    assert_eq!(fs::read(state).unwrap(), before);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_resume_target_fails_before_configuration_or_tui_startup() {
    let root = temporary_directory("cli-target-first");
    let config = root.join("config.json");
    fs::write(&config, r#"{"tools":{"parallel_limit":0}}"#).unwrap();
    let data = root.join("unused application data");
    let output = with_application_data(application_command(), &data)
        .current_dir(&root)
        .args(["--config"])
        .arg(&config)
        .args(["--resume", "missing.jsonl"])
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(
        error.contains("Thread recovery failed: NotFound"),
        "{error}"
    );
    assert!(!error.contains("Invalid application config"));
    assert!(!data.exists());
    assert_eq!(
        fs::read_to_string(config).unwrap(),
        r#"{"tools":{"parallel_limit":0}}"#
    );
    fs::remove_dir_all(root).unwrap();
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
    let output = application_command()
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
            .contains("Configuration path is restricted")
    );
    assert!(!repository.join("fixture-config.json.siwc").exists());
    assert_eq!(fs::read_to_string(&config).unwrap(), document.to_string());
    let log = root.join("fixture-thread.jsonl");
    let binding = codebase_agent::RepositoryBinding::new(&repository).unwrap();
    drop(codebase_agent::JsonlThreadStore::create(&log, "fixture-thread", &binding).unwrap());
    let before = fs::read(&log).unwrap();
    let resumed = application_command()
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
            .contains("Configuration path is restricted")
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

#[test]
fn resume_with_empty_configuration_reaches_the_managed_workspace_boundary() {
    let root = temporary_directory("cli-resume-empty");
    let workspace = root.join("workspace");
    let state = create_bound_thread(&root, &workspace, "empty-config");
    let config = root.join("missing-config.json");
    let data = workspace.join("application data");
    let output = with_application_data(application_command(), &data)
        .args(["tui", "--config"])
        .arg(&config)
        .arg("--resume")
        .arg(&state)
        .output()
        .unwrap();
    assert_managed_workspace_boundary(&output);
    assert!(!config.exists());
    assert!(!data.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn removed_vendor_switch_is_not_a_cli_entry() {
    let output = application_command()
        .args(["tui", "--provider", "scripted"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "Unknown option: --provider"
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

    let create = with_application_data(application_command(), &state_root.join("application data"))
        .args(["thread", "create", "--state"])
        .arg(&state)
        .arg("--repo")
        .arg(&repository)
        .output()
        .unwrap();
    assert!(create.status.success());
    assert!(create.stderr.is_empty());
    let created: Value = serde_json::from_slice(&create.stdout).unwrap();

    let show = with_application_data(application_command(), &state_root.join("application data"))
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

    // A data root inside the persisted repository stops the managed path before TTY use.
    let data = repository.join("application-data-that-must-not-be-created");
    let before = fs::read(&state).unwrap();
    let resume = with_application_data(application_command(), &data)
        .args(["--config"])
        .arg(state_root.join("missing-config.json"))
        .arg("--resume")
        .arg(&state)
        .output()
        .unwrap();
    assert_managed_workspace_boundary(&resume);
    assert_eq!(fs::read(&state).unwrap(), before);
    assert!(!data.exists());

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

    let create = with_application_data(application_command(), &state_root.join("application data"))
        .args(["thread", "create", "--state"])
        .arg(&state)
        .arg("--repo")
        .arg(&repository)
        .output()
        .unwrap();
    assert!(create.status.success());

    let compact =
        with_application_data(application_command(), &state_root.join("application data"))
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

    let show = with_application_data(application_command(), &state_root.join("application data"))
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
        let output = application_command()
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

#[test]
fn resume_relative_file_from_another_directory_uses_the_saved_workspace() {
    let root = temporary_directory("cli-relative-resume");
    let workspace = root.join("saved workspace");
    let state = create_bound_thread(&root, &workspace, "relative");
    let cwd = root.join("launch directory");
    fs::create_dir(&cwd).unwrap();
    let config = root.join("broken.json");
    fs::write(&config, "broken configuration").unwrap();
    let before = fs::read(&state).unwrap();
    for spelling in [vec![], vec!["tui"]] {
        let data = workspace.join("application data");
        let output = with_application_data(application_command(), &data)
            .current_dir(&cwd)
            .args(spelling)
            .arg("--config")
            .arg(&config)
            .args(["--resume", "../relative.jsonl"])
            .output()
            .unwrap();
        assert_managed_workspace_boundary(&output);
        assert!(!data.exists());
        assert!(!cwd.join(".codebase-agent").exists());
        assert_eq!(fs::read(&state).unwrap(), before);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn conflicting_duplicate_and_missing_targets_fail_before_path_access() {
    let root = temporary_directory("cli-target-arguments");
    let config = root.join("broken.json");
    fs::write(&config, "broken configuration").unwrap();
    let data = root.join("unused application data");
    for arguments in [
        vec!["--repo", "missing", "--resume", "missing.jsonl"],
        vec!["--resume", "missing.jsonl", "--repo", "missing"],
        vec!["--repo", "missing", "--repo", "other"],
        vec!["--resume", "missing.jsonl", "--resume", "other.jsonl"],
        vec!["--resume"],
        vec!["--repo"],
    ] {
        let output = with_application_data(application_command(), &data)
            .current_dir(&root)
            .arg("--config")
            .arg(&config)
            .args(arguments)
            .output()
            .unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(!output.status.success());
        assert!(
            error.contains("mutually exclusive")
                || error.contains("only be specified once")
                || error.contains("requires"),
            "{error}"
        );
        assert!(!error.contains("Thread recovery failed"), "{error}");
        assert!(!error.contains("Invalid application config"), "{error}");
        assert!(!data.exists());
    }
    assert_eq!(fs::read_to_string(config).unwrap(), "broken configuration");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn missing_damaged_locked_or_unavailable_workspace_never_creates_a_new_conversation() {
    let root = temporary_directory("cli-resume-failures");
    let workspace = root.join("workspace");
    let state = create_bound_thread(&root, &workspace, "failures");
    let config = root.join("config.json");
    fs::write(&config, "{}").unwrap();
    let damaged = root.join("damaged.jsonl");
    fs::write(&damaged, "not a thread\n").unwrap();
    let before = fs::read(&state).unwrap();
    for target in [root.join("missing.jsonl"), damaged.clone()] {
        let data = root.join("uncreated data");
        let output = with_application_data(application_command(), &data)
            .arg("--config")
            .arg(&config)
            .arg("--resume")
            .arg(&target)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("Thread recovery failed"), "{error}");
        assert!(!data.exists());
    }
    let held = codebase_agent::JsonlThreadStore::open(&state).unwrap();
    let data = root.join("locked data");
    let output = with_application_data(application_command(), &data)
        .arg("--config")
        .arg(&config)
        .arg("--resume")
        .arg(&state)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("ThreadAlreadyActive"), "{error}");
    let binding = codebase_agent::RepositoryBinding::new(&workspace).unwrap();
    assert!(
        codebase_agent::ConversationCatalog::at(application_data_root(&data), binding)
            .unwrap()
            .list()
            .unwrap()
            .is_empty()
    );
    drop(held);
    assert_eq!(fs::read(&state).unwrap(), before);
    fs::remove_dir(&workspace).unwrap();
    let unavailable_data = root.join("unavailable data");
    let output = with_application_data(application_command(), &unavailable_data)
        .arg("--config")
        .arg(&config)
        .arg("--resume")
        .arg(&state)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("Thread recovery failed") && error.contains("RepositoryUnavailable"),
        "{error}"
    );
    assert!(!unavailable_data.exists());
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(fs::read_to_string(config).unwrap(), "{}");
    fs::remove_dir_all(root).unwrap();
}

fn temporary_directory(label: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("{label}-{}-{stamp}", std::process::id()));
    fs::create_dir(&path).unwrap();
    path
}

fn create_bound_thread(root: &std::path::Path, workspace: &std::path::Path, name: &str) -> PathBuf {
    fs::create_dir_all(workspace).unwrap();
    let binding = codebase_agent::RepositoryBinding::new(workspace).unwrap();
    let path = root.join(format!("{name}.jsonl"));
    drop(codebase_agent::JsonlThreadStore::create(&path, name, &binding).unwrap());
    path
}

fn application_data_root(data: &std::path::Path) -> PathBuf {
    if cfg!(windows) {
        data.join("CodebaseAgent")
    } else if cfg!(target_os = "macos") {
        data.join("Library/Application Support/CodebaseAgent")
    } else {
        data.join("codebase-agent")
    }
}

fn with_application_data(mut command: Command, data: &std::path::Path) -> Command {
    command
        .env("LOCALAPPDATA", data)
        .env("XDG_DATA_HOME", data)
        .env("HOME", data);
    command
}

fn assert_managed_workspace_boundary(output: &std::process::Output) {
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("selected workspace contains CodebaseAgent's data directory"),
        "{error}"
    );
}

// Pin product language so host preferences cannot change CLI contract assertions.
fn application_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_codebase-agent"));
    command.args(["--lang", "en"]);
    command
}
