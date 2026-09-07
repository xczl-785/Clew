use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use codebase_agent::{RepositoryBinding, ToolExecutor, ToolRegistry};
use serde_json::Value;

static NEXT_TEMP_DIRECTORY: AtomicU64 = AtomicU64::new(1);

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample")
}

fn execute(arguments: &str) -> (bool, Value) {
    let binding = RepositoryBinding::new(fixture_root()).unwrap();
    let mut registry = ToolRegistry::new(binding);
    let result = registry.execute("read_file", arguments);
    let value = serde_json::from_str(result.content()).expect("tool output must be valid JSON");
    (result.is_error(), value)
}

#[test]
fn reads_an_explicit_inclusive_line_range_with_original_line_numbers() {
    let (is_error, value) = execute(r#"{"path":"src/main.rs","start_line":5,"end_line":7}"#);

    assert!(!is_error);
    assert_eq!(value["path"], "src/main.rs");
    assert_eq!(value["start_line"], 5);
    assert_eq!(value["end_line"], 7);
    assert_eq!(value["truncated"], false);
    assert_eq!(value["lines"][0]["line"], 5);
    assert_eq!(value["lines"][0]["text"], "fn main() {");
    assert_eq!(value["lines"][2]["line"], 7);
    assert_eq!(value["lines"][2]["text"], "    app::run();");
}

#[test]
fn rejects_invalid_arguments_and_a_range_starting_after_eof() {
    let (is_error, invalid) = execute(r#"{"path":"src/main.rs","start_line":8,"end_line":5}"#);
    assert!(is_error);
    assert_eq!(invalid["error"]["code"], "InvalidArguments");

    let (is_error, beyond_eof) =
        execute(r#"{"path":"src/main.rs","start_line":99,"end_line":100}"#);
    assert!(is_error);
    assert_eq!(beyond_eof["error"]["code"], "LineRangeOutOfBounds");
}

#[test]
fn rejects_sensitive_and_parent_traversal_paths_with_stable_errors() {
    let (is_error, sensitive) = execute(r#"{"path":".env","start_line":1,"end_line":1}"#);
    assert!(is_error);
    assert_eq!(sensitive["error"]["code"], "AccessDenied");

    let (is_error, traversal) = execute(r#"{"path":"../secret.txt","start_line":1,"end_line":1}"#);
    assert!(is_error);
    assert_eq!(traversal["error"]["code"], "PathEscapesRepository");
}

struct TempRepository {
    root: PathBuf,
}

impl TempRepository {
    fn new() -> Self {
        let unique = NEXT_TEMP_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-read-file-test-{}-{unique}",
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
fn bounds_large_line_ranges_and_rejects_binary_files() {
    let repository = TempRepository::new();
    let text = (1..=250)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    fs::write(repository.root.join("large.txt"), text).unwrap();
    fs::write(repository.root.join("binary.bin"), b"text\0binary").unwrap();
    let binding = RepositoryBinding::new(&repository.root).unwrap();
    let mut registry = ToolRegistry::new(binding);

    let result = registry.execute(
        "read_file",
        r#"{"path":"large.txt","start_line":1,"end_line":250}"#,
    );
    let value: Value = serde_json::from_str(result.content()).unwrap();
    assert!(!result.is_error());
    assert_eq!(value["lines"].as_array().unwrap().len(), 200);
    assert_eq!(value["end_line"], 200);
    assert_eq!(value["truncated"], true);

    let result = registry.execute(
        "read_file",
        r#"{"path":"binary.bin","start_line":1,"end_line":1}"#,
    );
    let value: Value = serde_json::from_str(result.content()).unwrap();
    assert!(result.is_error());
    assert_eq!(value["error"]["code"], "BinaryFile");
}

#[test]
fn escaped_json_content_still_obeys_the_total_output_limit() {
    let repository = TempRepository::new();
    fs::write(repository.root.join("escaped.txt"), "\\".repeat(40_000)).unwrap();
    let binding = RepositoryBinding::new(&repository.root).unwrap();
    let mut registry = ToolRegistry::new(binding);

    let result = registry.execute(
        "read_file",
        r#"{"path":"escaped.txt","start_line":1,"end_line":1}"#,
    );
    let value: Value = serde_json::from_str(result.content()).unwrap();

    assert!(!result.is_error());
    assert!(result.content().len() <= 32 * 1024);
    assert_eq!(value["truncated"], true);
}
