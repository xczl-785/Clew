use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use clew::{RepositoryBinding, ToolExecutor, ToolRegistry};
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
fn missing_files_and_parent_traversal_have_stable_errors() {
    let (is_error, sensitive) = execute(r#"{"path":".env","start_line":1,"end_line":1}"#);
    assert!(is_error);
    assert_eq!(sensitive["error"]["code"], "NotFound");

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
            "clew-read-file-test-{}-{unique}",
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
    assert_eq!(value["lines"].as_array().unwrap().len(), 250);
    assert_eq!(value["end_line"], 250);
    assert_eq!(value["truncated"], false);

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

#[test]
fn empty_file_is_an_empty_success_and_null_cwd_is_the_default() {
    let repository = TempRepository::new();
    fs::write(repository.root.join("empty.txt"), "").unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    let result = registry.execute(
        "read_file",
        r#"{"cwd":null,"path":"empty.txt","start_line":1,"end_line":2000}"#,
    );
    assert!(!result.is_error(), "{}", result.content());
    let value: Value = serde_json::from_str(result.content()).unwrap();
    assert_eq!(value["lines"], serde_json::json!([]));
    assert_eq!(value["end_line"], 0);
    assert_eq!(value["truncated"], false);
    let result = registry.execute(
        "read_file",
        r#"{"path":"empty.txt","start_line":2,"end_line":3}"#,
    );
    assert!(result.is_error());
}

#[test]
fn expanded_line_budget_remains_within_serialized_byte_limit() {
    let repository = TempRepository::new();
    fs::write(repository.root.join("lines.txt"), "x\n".repeat(2200)).unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&repository.root).unwrap());
    let result = registry.execute(
        "read_file",
        r#"{"path":"lines.txt","start_line":1,"end_line":2200}"#,
    );
    assert!(!result.is_error());
    assert!(result.content().len() <= 32 * 1024);
    let value: Value = serde_json::from_str(result.content()).unwrap();
    let returned = value["lines"].as_array().unwrap().len();
    assert!(returned > 200 && returned <= 2000);
    assert_eq!(value["truncated"], true);
}
