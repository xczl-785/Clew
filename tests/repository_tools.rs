use std::fs;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use clew::{RepositoryBinding, ToolExecutor, ToolRegistry};
use serde_json::Value;

static NEXT_TEMP_DIRECTORY: AtomicU64 = AtomicU64::new(1);

fn fixture_registry() -> ToolRegistry {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");
    ToolRegistry::new(RepositoryBinding::new(root).unwrap())
}

fn execute(registry: &mut ToolRegistry, name: &str, arguments: &str) -> (bool, Value) {
    let result = registry.execute(name, arguments);
    let value = serde_json::from_str(result.content()).expect("tool output must be valid JSON");
    (result.is_error(), value)
}

#[test]
fn searches_literal_text_recursively_with_stable_evidence() {
    let mut registry = fixture_registry();
    let (is_error, value) = execute(
        &mut registry,
        "search_text",
        r#"{"query":"fn main","path":".","extensions":["rs"]}"#,
    );

    assert!(!is_error);
    assert_eq!(value["returned"], 1);
    assert_eq!(value["truncated"], false);
    assert_eq!(value["matches"][0]["path"], "src/main.rs");
    assert_eq!(value["matches"][0]["line"], 5);
    assert_eq!(value["matches"][0]["text"], "fn main() {");
}

#[test]
fn search_is_case_sensitive_and_rejects_empty_queries() {
    let mut registry = fixture_registry();
    let (is_error, value) = execute(&mut registry, "search_text", r#"{"query":"FN MAIN"}"#);
    assert!(!is_error);
    assert_eq!(value["returned"], 0);

    let (is_error, value) = execute(&mut registry, "search_text", r#"{"query":""}"#);
    assert!(is_error);
    assert_eq!(value["error"]["code"], "InvalidArguments");
}

#[test]
fn search_requires_a_directory_and_read_file_handles_the_single_file() {
    let mut registry = fixture_registry();
    let (is_error, output) = execute(
        &mut registry,
        "search_text",
        r#"{"query":"fn main","path":"src/main.rs"}"#,
    );
    assert!(is_error);
    assert_eq!(output["error"]["code"], "NotADirectory");
    let (is_error, output) = execute(
        &mut registry,
        "search_text",
        r#"{"query":"fn main","path":"src","extensions":["rs"]}"#,
    );
    assert!(!is_error);
    assert_eq!(output["matches"][0]["path"], "src/main.rs");
    let (is_error, output) = execute(
        &mut registry,
        "read_file",
        r#"{"path":"src/main.rs","start_line":5,"end_line":5}"#,
    );
    assert!(!is_error, "{output}");
}

#[test]
fn search_output_limit_includes_ascii_utf8_and_json_escaped_queries() {
    let queries = ["Z".repeat(40_000), "界".repeat(20_000), "\\".repeat(40_000)];

    for query in queries {
        let mut registry = fixture_registry();
        let arguments = serde_json::json!({ "query": query }).to_string();
        let result = registry.execute("search_text", &arguments);
        let value: Value =
            serde_json::from_str(result.content()).expect("tool output must be valid JSON");

        assert!(!result.is_error());
        assert!(result.content().len() <= 32 * 1024);
        assert_eq!(value["returned"], 0);
        assert_eq!(value["truncated"], true);
    }
}

#[test]
fn lists_only_one_directory_level_in_stable_order() {
    let mut registry = fixture_registry();
    let (is_error, value) = execute(&mut registry, "list_files", r#"{}"#);

    assert!(!is_error);
    assert_eq!(value["path"], ".");
    assert_eq!(value["limit"], 200);
    assert_eq!(value["returned"], 2);
    assert_eq!(value["truncated"], false);
    assert_eq!(value["entries"][0]["path"], "Cargo.toml");
    assert_eq!(value["entries"][0]["kind"], "file");
    assert_eq!(value["entries"][1]["path"], "src");
    assert_eq!(value["entries"][1]["kind"], "directory");
}

#[test]
fn list_limit_is_agent_controlled_but_strictly_bounded() {
    let mut registry = fixture_registry();
    let (is_error, value) = execute(&mut registry, "list_files", r#"{"path":"src","limit":2}"#);
    assert!(!is_error);
    assert_eq!(value["returned"], 2);
    assert_eq!(value["limit"], 2);
    assert_eq!(value["truncated"], true);

    for limit in [0, 501] {
        let arguments = format!(r#"{{"limit":{limit}}}"#);
        let (is_error, value) = execute(&mut registry, "list_files", &arguments);
        assert!(is_error);
        assert_eq!(value["error"]["code"], "InvalidArguments");
    }
}

#[test]
fn finds_files_recursively_with_path_and_extension_filters() {
    let repository = TempRepository::new();
    fs::create_dir_all(repository.root.join("src/nested")).unwrap();
    for path in [
        "src/main.rs",
        "src/nested/main.rs",
        "src/nested/main.txt",
        "other.rs",
    ] {
        fs::write(repository.root.join(path), "").unwrap();
    }
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    let (error, result) = execute(
        &mut registry,
        "find_files",
        r#"{"path":"src","query":"main","extensions":["rs"]}"#,
    );
    assert!(!error, "{result}");
    assert_eq!(
        result["files"],
        serde_json::json!(["src/main.rs", "src/nested/main.rs"])
    );
    assert_eq!(result["truncated"], false);
    assert!(result["next_offset"].is_null());
    let (error, result) = execute(&mut registry, "find_files", r#"{"query":"MAIN"}"#);
    assert!(!error);
    assert_eq!(result["returned"], 0);
}

#[test]
fn file_discovery_pages_past_the_old_list_ceiling() {
    let repository = TempRepository::new();
    for index in 0..505 {
        fs::write(repository.root.join(format!("file-{index:03}.rs")), "").unwrap();
    }
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    for tool in ["list_files", "find_files"] {
        let (error, first) = execute(&mut registry, tool, r#"{"limit":500}"#);
        assert!(!error, "{first}");
        assert_eq!(first["returned"], 500);
        assert_eq!(first["next_offset"], 500);
        assert_eq!(first["truncated"], true);
        let (error, last) = execute(&mut registry, tool, r#"{"limit":500,"offset":500}"#);
        assert!(!error);
        assert_eq!(last["returned"], 5);
        assert_eq!(last["truncated"], false);
        assert!(last["next_offset"].is_null());
    }
}

#[test]
fn find_files_preserves_repository_safety_and_skips_links() {
    let repository = TempRepository::new();
    fs::create_dir(repository.root.join("src")).unwrap();
    fs::write(repository.root.join("src/visible.rs"), "").unwrap();
    fs::write(repository.root.join(".env"), "secret").unwrap();
    create_directory_link(&repository.root.join("src"), &repository.root.join("alias"));
    let permissions = clew::permissions::PermissionSettings {
        denied: vec![repository.root.join(".env")],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&repository.root, &[])
    .unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap())
        .with_permissions(permissions)
        .unwrap();
    let (error, result) = execute(&mut registry, "find_files", "{}");
    assert!(!error);
    assert_eq!(result["files"], serde_json::json!(["src/visible.rs"]));
    assert_eq!(result["skipped_entries"], 2);
    for (arguments, code) in [
        (r#"{"path":".."}"#, "PathEscapesRepository"),
        (r#"{"path":".env"}"#, "AccessDenied"),
        (r#"{"path":"missing"}"#, "NotFound"),
        (r#"{"limit":501}"#, "InvalidArguments"),
        (r#"{"offset":-1}"#, "InvalidArguments"),
    ] {
        let (error, result) = execute(&mut registry, "find_files", arguments);
        assert!(error);
        assert_eq!(result["error"]["code"], code);
    }
}

#[test]
fn discovery_byte_truncation_can_resume_without_losing_paths() {
    let repository = TempRepository::new();
    for index in 0..200 {
        fs::write(
            repository
                .root
                .join(format!("{index:03}-{}.rs", "x".repeat(180))),
            "",
        )
        .unwrap();
    }
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    for tool in ["list_files", "find_files"] {
        let mut offset = 0;
        let mut paths = std::collections::BTreeSet::new();
        loop {
            let result = registry.execute(
                tool,
                &serde_json::json!({"offset":offset,"limit":500}).to_string(),
            );
            assert!(!result.is_error());
            assert!(result.content().len() <= 32 * 1024);
            let result: Value = serde_json::from_str(result.content()).unwrap();
            let entries = result[if tool == "list_files" {
                "entries"
            } else {
                "files"
            }]
            .as_array()
            .unwrap();
            for entry in entries {
                let path = if tool == "list_files" {
                    &entry["path"]
                } else {
                    entry
                };
                assert!(paths.insert(path.as_str().unwrap().to_owned()));
            }
            let Some(next) = result["next_offset"].as_u64() else {
                break;
            };
            assert!(next > offset);
            offset = next;
        }
        assert_eq!(paths.len(), 200);
    }
}

struct TempRepository {
    root: PathBuf,
}

impl TempRepository {
    fn new() -> Self {
        let unique = NEXT_TEMP_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("clew-tools-test-{}-{unique}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }
}

impl Drop for TempRepository {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn bulk_tools_skip_denied_files_and_bound_search_matches() {
    let repository = TempRepository::new();
    fs::write(repository.root.join(".env"), "needle=secret\n").unwrap();
    fs::write(repository.root.join("CERT.PEM"), "needle=secret\n").unwrap();
    for index in 0..60 {
        fs::write(
            repository.root.join(format!("file-{index:02}.txt")),
            "needle\n",
        )
        .unwrap();
    }
    let permissions = clew::permissions::PermissionSettings {
        denied: vec![
            repository.root.join(".env"),
            repository.root.join("CERT.PEM"),
        ],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&repository.root, &[])
    .unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap())
        .with_permissions(permissions)
        .unwrap();

    let (is_error, list) = execute(&mut registry, "list_files", r#"{}"#);
    assert!(!is_error);
    assert_eq!(list["returned"], 60);
    assert_eq!(list["skipped_entries"], 2);

    let (is_error, search) = execute(&mut registry, "search_text", r#"{"query":"needle"}"#);
    assert!(!is_error);
    assert_eq!(search["returned"], 50);
    assert_eq!(search["truncated"], true);
    assert_eq!(search["skipped_files"], 2);
    assert_eq!(search["matches"][0]["path"], "file-00.txt");
    assert_eq!(search["matches"][49]["path"], "file-49.txt");
}

#[test]
fn tools_reject_aliases_to_denied_targets_after_canonicalization() {
    let repository = TempRepository::new();
    let metadata = repository.root.join(".GiT");
    fs::create_dir(&metadata).unwrap();
    fs::write(metadata.join("config"), "credential=secret\n").unwrap();
    let metadata_alias = repository.root.join("safe-metadata");
    create_directory_link(&metadata, &metadata_alias);

    let config_directory = repository.root.join("config");
    fs::create_dir(&config_directory).unwrap();
    fs::write(config_directory.join(".ENV.local"), "TOKEN=secret\n").unwrap();
    let config_alias = repository.root.join("safe-config");
    create_directory_link(&config_directory, &config_alias);

    let permissions = clew::permissions::PermissionSettings {
        denied: vec![metadata.clone(), config_directory.join(".ENV.local")],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&repository.root, &[])
    .unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap())
        .with_permissions(permissions)
        .unwrap();
    let cases = [
        ("list_files", r#"{"path":"safe-metadata"}"#),
        (
            "search_text",
            r#"{"path":"safe-metadata","query":"credential"}"#,
        ),
        (
            "read_file",
            r#"{"path":"safe-config/.ENV.local","start_line":1,"end_line":1}"#,
        ),
    ];

    for (tool_name, arguments) in cases {
        let (is_error, value) = execute(&mut registry, tool_name, arguments);
        assert!(is_error);
        assert_eq!(value["error"]["code"], "AccessDenied");
    }
}

#[test]
fn default_repository_tools_read_previously_named_sensitive_files() {
    let repository = TempRepository::new();
    fs::create_dir(repository.root.join(".git")).unwrap();
    for name in [".env", "cert.pem", ".git/config"] {
        fs::write(repository.root.join(name), "fixture-only\n").unwrap();
    }
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    for name in [".env", "cert.pem", ".git/config"] {
        let (error, output) = execute(
            &mut registry,
            "read_file",
            &serde_json::json!({
                "path": name, "start_line": 1, "end_line": 1
            })
            .to_string(),
        );
        assert!(!error, "{name}: {output}");
    }
    let (error, output) = execute(&mut registry, "find_files", "{}");
    assert!(!error);
    assert_eq!(output["returned"], 3);
}

#[test]
fn read_permissions_apply_without_commands_and_filter_before_pagination() {
    let repository = TempRepository::new();
    fs::create_dir(repository.root.join("private")).unwrap();
    fs::write(
        repository.root.join("private/hidden.txt"),
        "needle-secret\n",
    )
    .unwrap();
    fs::write(repository.root.join("a-denied.txt"), "needle-secret\n").unwrap();
    for name in ["b-visible.txt", "c-visible.txt"] {
        fs::write(repository.root.join(name), "needle-public\n").unwrap();
    }
    create_directory_link(
        &repository.root.join("private"),
        &repository.root.join("alias"),
    );
    let permissions = clew::permissions::PermissionSettings {
        denied: vec![
            repository.root.join("private"),
            repository.root.join("a-denied.txt"),
        ],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&repository.root, &[])
    .unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap())
        .with_permissions(permissions.clone())
        .unwrap();
    assert_eq!(registry.effective_permissions(), Some(&permissions));
    assert!(
        !registry
            .specifications()
            .iter()
            .any(|spec| spec.name() == "run_command")
    );
    for tool in ["list_files", "find_files"] {
        let (error, first) = execute(&mut registry, tool, r#"{"limit":1}"#);
        assert!(!error, "{first}");
        assert_eq!(first["next_offset"], 1);
        assert!(!first.to_string().contains("a-denied"));
        assert!(!first.to_string().contains("private"));
        assert!(!first.to_string().contains("alias"));
        let (error, last) = execute(&mut registry, tool, r#"{"limit":1,"offset":1}"#);
        assert!(!error);
        assert!(last.to_string().contains("c-visible.txt"));
        assert_eq!(last["truncated"], false);
    }
    let (error, search) = execute(&mut registry, "search_text", r#"{"query":"needle"}"#);
    assert!(!error);
    assert_eq!(search["returned"], 2);
    assert!(!search.to_string().contains("secret"));
    for (tool, arguments) in [
        (
            "read_file",
            r#"{"path":"alias/hidden.txt","start_line":1,"end_line":1}"#,
        ),
        ("list_files", r#"{"path":"private"}"#),
        ("find_files", r#"{"path":"alias"}"#),
        ("search_text", r#"{"path":"alias","query":"needle"}"#),
    ] {
        let (error, result) = execute(&mut registry, tool, arguments);
        assert!(error);
        assert_eq!(result["error"]["code"], "AccessDenied");
    }
}

#[test]
fn external_read_grants_do_not_expand_repository_tools() {
    let repository = TempRepository::new();
    let outside = TempRepository::new();
    fs::write(outside.root.join("outside.txt"), "outside\n").unwrap();
    create_directory_link(&outside.root, &repository.root.join("outside-link"));
    let permissions = clew::permissions::PermissionSettings {
        readonly: vec![outside.root.clone()],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&repository.root, &[])
    .unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap())
        .with_permissions(permissions)
        .unwrap();
    let (error, listing) = execute(&mut registry, "list_files", "{}");
    assert!(!error);
    assert_eq!(listing["entries"][0]["path"], "outside-link");
    let (error, found) = execute(&mut registry, "find_files", "{}");
    assert!(!error);
    assert_eq!(found["returned"], 0);
    for path in [
        "outside-link/outside.txt".to_owned(),
        outside
            .root
            .join("outside.txt")
            .to_string_lossy()
            .into_owned(),
        "../outside.txt".to_owned(),
    ] {
        let (error, result) = execute(
            &mut registry,
            "read_file",
            &serde_json::json!({
                "path": path, "start_line": 1, "end_line": 1
            })
            .to_string(),
        );
        assert!(error);
        assert_eq!(result["error"]["code"], "PathEscapesRepository");
    }
}

#[test]
fn default_read_view_has_a_snapshot_and_rejects_another_workspace() {
    let repository = TempRepository::new();
    let outside = TempRepository::new();
    let registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    let permissions = registry.effective_permissions().unwrap();
    assert!(permissions.readwrite().is_empty());
    assert_eq!(
        permissions.readonly(),
        &[fs::canonicalize(&repository.root).unwrap()]
    );
    let other = clew::permissions::PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(&outside.root, &[])
    .unwrap();
    assert!(registry.with_permissions(other).is_err());
}

#[cfg(windows)]
#[test]
fn installed_commands_cannot_drift_from_repository_permissions() {
    let repository = TempRepository::new();
    let settings = clew::permissions::PermissionSettings {
        include_temp: false,
        ..Default::default()
    };
    let permissions = settings.resolve(&repository.root, &[]).unwrap();
    let registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap())
        .with_command_execution(
            permissions.clone(),
            clew::restricted_execution::MxcExecutionAdapter::from_helper(
                fs::canonicalize(&repository.root)
                    .unwrap()
                    .join("missing-helper.exe"),
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(registry.effective_permissions(), Some(&permissions));
    let changed = clew::permissions::PermissionSettings {
        denied: vec![repository.root.join("future-secret")],
        ..settings
    }
    .resolve(&repository.root, &[])
    .unwrap();
    assert!(registry.clone().with_permissions(changed).is_err());
    assert!(registry.with_permissions(permissions).is_ok());
}

#[test]
fn registry_rejects_unknown_tools_without_repository_access() {
    let mut registry = fixture_registry();
    let (is_error, value) = execute(&mut registry, "write_file", r#"{}"#);

    assert!(is_error);
    assert_eq!(value["error"]["code"], "UnknownTool");
}

#[cfg(unix)]
fn create_directory_link(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).expect("symlink test requires symlink support");
}

#[cfg(windows)]
fn create_directory_link(target: &Path, link: &Path) {
    let output = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("junction command should run");
    assert!(
        output.status.success(),
        "junction test requires NTFS junction support"
    );
}

#[cfg(unix)]
#[test]
fn scans_skip_unreadable_children_but_report_invalid_root() {
    use std::os::unix::fs::PermissionsExt;
    let repository = TempRepository::new();
    let locked_dir = repository.root.join("locked-dir");
    let locked_file = repository.root.join("locked.txt");
    fs::create_dir(&locked_dir).unwrap();
    fs::write(locked_dir.join("hidden.txt"), "needle").unwrap();
    fs::write(&locked_file, "needle").unwrap();
    fs::write(repository.root.join("good.txt"), "needle").unwrap();
    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0)).unwrap();
    fs::set_permissions(&locked_file, fs::Permissions::from_mode(0)).unwrap();
    let restricted = fs::read_dir(&locked_dir).is_err() && fs::read(&locked_file).is_err();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    let search = execute(&mut registry, "search_text", r#"{"query":"needle"}"#);
    let find = execute(&mut registry, "find_files", "{}");
    let root = execute(&mut registry, "find_files", r#"{"path":"locked-dir"}"#);
    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&locked_file, fs::Permissions::from_mode(0o600)).unwrap();
    // Elevated accounts can bypass mode bits; never pretend that exercised EACCES.
    assert!(
        restricted,
        "this fixture requires an unprivileged test account"
    );
    assert!(!search.0, "{}", search.1);
    assert_eq!(search.1["returned"], 1);
    assert_eq!(search.1["skipped_files"], 2);
    assert!(!find.0, "{}", find.1);
    assert_eq!(find.1["skipped_entries"], 1);
    assert!(root.0);
}

#[cfg(windows)]
#[test]
fn search_skips_a_sharing_locked_file_and_keeps_other_hits() {
    use std::os::windows::fs::OpenOptionsExt;
    let repository = TempRepository::new();
    fs::write(repository.root.join("busy.txt"), "needle").unwrap();
    fs::write(repository.root.join("good.txt"), "needle").unwrap();
    let _lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(repository.root.join("busy.txt"))
        .unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    let (error, result) = execute(&mut registry, "search_text", r#"{"query":"needle"}"#);
    assert!(!error, "{result}");
    assert_eq!(result["returned"], 1);
    assert_eq!(result["skipped_files"], 1);
}
