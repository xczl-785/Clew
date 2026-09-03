use std::fs;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use codebase_agent::{RepositoryBinding, ToolExecutor, ToolRegistry};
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

struct TempRepository {
    root: PathBuf,
}

impl TempRepository {
    fn new() -> Self {
        let unique = NEXT_TEMP_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-tools-test-{}-{unique}",
            std::process::id()
        ));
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
fn bulk_tools_skip_sensitive_files_and_bound_search_matches() {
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
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());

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
fn tools_reject_aliases_to_sensitive_targets_after_canonicalization() {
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

    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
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
