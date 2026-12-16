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
            .env("USERPROFILE", &data)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("selected workspace contains Clew's data directory"),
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
fn resume_without_a_default_model_still_validates_the_selected_thread() {
    let root = temporary_directory("cli-resume-no-default");
    let workspace = root.join("workspace");
    let data = root.join("application data");
    let state = create_managed_thread(&data, &workspace, "no-default");
    fs::remove_file(state.with_extension("permissions.json")).unwrap();
    let config = root.join("config.json");
    let text =
        include_str!("../config.example.json").replace("\"default_profile\": \"deepseek\",", "");
    fs::write(&config, &text).unwrap();
    let before = fs::read(&state).unwrap();
    let output = with_application_data(application_command(), &data)
        .args(["--config"])
        .arg(&config)
        .args(["--resume", "no-default"])
        .env("DEEPSEEK_API_KEY", " ")
        .output()
        .unwrap();
    assert_missing_thread_permissions(&output);
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(fs::read_to_string(config).unwrap(), text);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn resume_keeps_the_explicit_broken_config_and_validates_the_selected_thread() {
    let root = temporary_directory("cli-resume-config");
    let workspace = root.join("workspace");
    let data = root.join("application data");
    let state = create_managed_thread(&data, &workspace, "broken-config");
    fs::remove_file(state.with_extension("permissions.json")).unwrap();
    fs::write(root.join("config.json"), "broken cwd config").unwrap();
    let selected = root.join("selected.json");
    fs::write(&selected, "broken selected config").unwrap();
    let before = fs::read(&state).unwrap();
    let output = with_application_data(application_command(), &data)
        .current_dir(&root)
        .args(["tui", "--config"])
        .arg(&selected)
        .args(["--resume", "broken-config"])
        .output()
        .unwrap();
    assert_missing_thread_permissions(&output);
    assert_eq!(
        fs::read_to_string(&selected).unwrap(),
        "broken selected config"
    );
    assert_eq!(
        fs::read_to_string(root.join("config.json")).unwrap(),
        "broken cwd config"
    );
    assert_eq!(fs::read(&state).unwrap(), before);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unknown_profile_is_rejected_after_resolving_a_valid_target() {
    let root = temporary_directory("cli-profile");
    let workspace = root.join("workspace");
    let data = root.join("application data");
    let state = create_managed_thread(&data, &workspace, "profile");
    let config = root.join("config.json");
    fs::write(&config, include_str!("../config.example.json")).unwrap();
    let before = fs::read(&state).unwrap();
    for (option, target) in [
        ("--repo", workspace.to_str().unwrap()),
        ("--resume", "profile"),
    ] {
        let output = with_application_data(application_command(), &data)
            .args(["--config"])
            .arg(&config)
            .args(["--profile", "missing", option, target])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        // A contended diagnostic sink can report its health before the CLI error.
        let errors: Vec<_> = stderr
            .trim()
            .lines()
            .filter(|line| !line.starts_with("Diagnostic logging: dropped="))
            .collect();
        assert_eq!(errors, ["Unknown model profile: missing"], "{stderr}");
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
        .args(["--resume", "missing"])
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(
        error.contains("Conversation ID not found: missing"),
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
    let data = root.join("application data");
    let output = with_application_data(application_command(), &data)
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
    let log = create_managed_thread(&data, &repository, "fixture-thread");
    let before = fs::read(&log).unwrap();
    // An implicit invalid global default is ignored on resume so the saved
    // thread can restore its own model. Explicitly request this account model
    // to exercise the restriction using the repository bound to the thread.
    let resumed = with_application_data(application_command(), &data)
        .args(["tui", "--config"])
        .arg(&config)
        .args(["--profile", "account-model", "--resume", "fixture-thread"])
        .output()
        .unwrap();
    assert!(!resumed.status.success());
    let error = String::from_utf8(resumed.stderr).unwrap();
    assert!(
        error.contains("Configuration path is restricted"),
        "{error}"
    );
    assert!(!repository.join("fixture-config.json.siwc").exists());
    assert_eq!(fs::read_to_string(&config).unwrap(), document.to_string());
    assert_eq!(fs::read(&log).unwrap(), before);
    assert!(
        fs::canonicalize(&root)
            .unwrap()
            .starts_with(fs::canonicalize(std::env::temp_dir()).unwrap())
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn resume_with_empty_configuration_still_validates_the_selected_thread() {
    let root = temporary_directory("cli-resume-empty");
    let workspace = root.join("workspace");
    let data = root.join("application data");
    let state = create_managed_thread(&data, &workspace, "empty-config");
    fs::remove_file(state.with_extension("permissions.json")).unwrap();
    let config = root.join("missing-config.json");
    let output = with_application_data(application_command(), &data)
        .args(["tui", "--config"])
        .arg(&config)
        .args(["--resume", "empty-config"])
        .output()
        .unwrap();
    assert_missing_thread_permissions(&output);
    assert!(!config.exists());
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
fn thread_create_and_show_keep_explicit_path_maintenance() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let state_root =
        std::env::temp_dir().join(format!("clew-cli-thread-{}-{unique}", std::process::id()));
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

    fs::remove_dir_all(state_root).unwrap();
}

#[test]
fn thread_compact_writes_an_explicit_checkpoint_and_show_projects_the_summary() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let state_root =
        std::env::temp_dir().join(format!("clew-cli-compact-{}-{unique}", std::process::id()));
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
fn resume_complete_id_from_another_directory_uses_the_managed_thread() {
    let root = temporary_directory("cli-id-resume");
    let workspace = root.join("saved workspace");
    let data = root.join("application data");
    let id = "thread-Exact_01";
    let state = create_managed_thread(&data, &workspace, id);
    fs::remove_file(state.with_extension("permissions.json")).unwrap();
    let cwd = root.join("launch directory");
    fs::create_dir(&cwd).unwrap();
    // A local file with the same name must never take part in ID lookup.
    fs::write(cwd.join(format!("{id}.jsonl")), "invalid cwd decoy").unwrap();
    let config = root.join("broken.json");
    fs::write(&config, "broken configuration").unwrap();
    let before = fs::read(&state).unwrap();
    for spelling in [vec![], vec!["tui"]] {
        let output = with_application_data(application_command(), &data)
            .current_dir(&cwd)
            .args(spelling)
            .arg("--config")
            .arg(&config)
            .args(["--resume", id])
            .output()
            .unwrap();
        assert_missing_thread_permissions(&output);
        assert!(!cwd.join(".clew").exists());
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
        vec!["--repo", "missing", "--resume", "missing"],
        vec!["--resume", "missing", "--repo", "missing"],
        vec!["--repo", "missing", "--repo", "other"],
        vec!["--resume", "missing", "--resume", "other"],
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
    let data = root.join("application data");
    let state = create_managed_thread(&data, &workspace, "failures");
    let config = root.join("config.json");
    fs::write(&config, "{}").unwrap();
    let damaged = create_managed_thread(&data, &workspace, "damaged");
    fs::write(&damaged, "not a thread\n").unwrap();
    let before = fs::read(&state).unwrap();
    for (id, expected) in [
        ("missing", "Conversation ID not found: missing"),
        ("damaged", "Thread recovery failed"),
    ] {
        let output = with_application_data(application_command(), &data)
            .arg("--config")
            .arg(&config)
            .args(["--resume", id])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let held = clew::JsonlThreadStore::open(&state).unwrap();
    let output = with_application_data(application_command(), &data)
        .arg("--config")
        .arg(&config)
        .args(["--resume", "failures"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("ThreadAlreadyActive"), "{error}");
    drop(held);
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(
        managed_jsonl_names(&data, &workspace),
        vec!["damaged.jsonl", "failures.jsonl"]
    );
    fs::remove_dir(&workspace).unwrap();
    let output = with_application_data(application_command(), &data)
        .arg("--config")
        .arg(&config)
        .args(["--resume", "failures"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("Thread recovery failed") && error.contains("RepositoryUnavailable"),
        "{error}"
    );
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(fs::read_to_string(config).unwrap(), "{}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn resume_rejects_paths_before_accessing_configuration_or_conversations() {
    let root = temporary_directory("cli-resume-id-only");
    let data = root.join("unused application data");
    let config = root.join("broken.json");
    fs::write(&config, "broken configuration").unwrap();
    let absolute = root.join("saved.jsonl");
    for value in [
        "saved.jsonl",
        "../saved",
        "./saved",
        "folder/saved",
        r"folder\saved",
        absolute.to_str().unwrap(),
    ] {
        for spelling in [vec![], vec!["tui"]] {
            let output = with_application_data(application_command(), &data)
                .current_dir(&root)
                .args(spelling)
                .arg("--config")
                .arg(&config)
                .args(["--resume", value])
                .output()
                .unwrap();
            let error = String::from_utf8(output.stderr).unwrap();
            assert!(!output.status.success());
            assert!(
                error.contains(
                    "--resume requires a complete conversation ID; file paths are not supported"
                ),
                "{error}"
            );
            assert!(!error.contains("Thread recovery failed"));
            assert!(!data.exists());
        }
    }
    assert_eq!(fs::read_to_string(config).unwrap(), "broken configuration");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn resume_requires_an_exact_id_and_does_not_search_subdirectories_or_cwd() {
    let root = temporary_directory("cli-resume-exact-id");
    let workspace = root.join("workspace");
    let data = root.join("application data");
    let state = create_managed_thread(&data, &workspace, "complete-id");
    let nested = state.parent().unwrap().join("subagents");
    fs::create_dir(&nested).unwrap();
    fs::copy(&state, nested.join("nested-id.jsonl")).unwrap();
    let config = root.join("config.json");
    fs::write(&config, "{}").unwrap();
    fs::copy(&state, root.join("cwd-only.jsonl")).unwrap();
    let before = fs::read(&state).unwrap();
    for id in ["complete", "nested-id", "cwd-only", "absent"] {
        let output = with_application_data(application_command(), &data)
            .current_dir(&root)
            .arg("--config")
            .arg(&config)
            .args(["--resume", id])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(&format!("Conversation ID not found: {id}")),
            "{error}"
        );
    }
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(
        managed_jsonl_names(&data, &workspace),
        vec!["complete-id.jsonl"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn resume_rejects_an_id_present_in_multiple_workspaces() {
    let root = temporary_directory("cli-resume-ambiguous");
    let data = root.join("application data");
    let first = create_managed_thread(&data, &root.join("first"), "duplicate-id");
    let second = create_managed_thread(&data, &root.join("second"), "duplicate-id");
    let before = [fs::read(&first).unwrap(), fs::read(&second).unwrap()];
    let output = with_application_data(application_command(), &data)
        .arg("--config")
        .arg(root.join("missing-config.json"))
        .args(["--resume", "duplicate-id"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("Conversation ID is ambiguous: duplicate-id"),
        "{error}"
    );
    assert_eq!(fs::read(&first).unwrap(), before[0]);
    assert_eq!(fs::read(&second).unwrap(), before[1]);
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

fn create_managed_thread(data: &std::path::Path, workspace: &std::path::Path, id: &str) -> PathBuf {
    fs::create_dir_all(workspace).unwrap();
    let binding = clew::RepositoryBinding::new(workspace).unwrap();
    let catalog = clew::ConversationCatalog::at(application_data_root(data), binding).unwrap();
    let store = catalog.create(id).unwrap();
    clew::ThreadPermissionStore::create(&store, clew::approvals::ApprovalMode::Ask).unwrap();
    store.path().to_owned()
}

fn managed_jsonl_names(data: &std::path::Path, workspace: &std::path::Path) -> Vec<String> {
    let binding = clew::RepositoryBinding::new(workspace).unwrap();
    let catalog = clew::ConversationCatalog::at(application_data_root(data), binding).unwrap();
    let mut names = fs::read_dir(catalog.workspace_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn application_data_root(data: &std::path::Path) -> PathBuf {
    data.join(".clew")
}

fn with_application_data(mut command: Command, data: &std::path::Path) -> Command {
    command
        .env("LOCALAPPDATA", data)
        .env("XDG_DATA_HOME", data)
        .env("USERPROFILE", data)
        .env("HOME", data);
    command
}

fn assert_missing_thread_permissions(output: &std::process::Output) {
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("thread permission settings unavailable") && error.contains("NotFound"),
        "{error}"
    );
}

// Pin product language so host preferences cannot change CLI contract assertions.
fn application_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clew"));
    command.args(["--lang", "en"]);
    command
}
