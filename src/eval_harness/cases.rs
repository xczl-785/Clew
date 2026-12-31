use clew::{ModelResponse, ProviderCallId, ToolCallIntent};
use serde_json::json;

pub(super) struct Case {
    pub id: &'static str,
    pub prompt: String,
    pub files: Vec<(&'static str, &'static str)>,
    pub script: Vec<ModelResponse>,
    pub verifier: Option<&'static str>,
    pub editable: &'static [&'static str],
}

pub(super) fn call(name: &str, arguments: serde_json::Value) -> ModelResponse {
    // Each response is a separate batch; the Agent owns internal call identity.
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("eval-call"),
        name,
        arguments.to_string(),
    ))
}
fn read(path: &str) -> ModelResponse {
    call(
        "read_file",
        json!({"path":path,"start_line":1,"end_line":100}),
    )
}
fn patch(text: &str) -> ModelResponse {
    call("apply_patch", json!({"patch":text}))
}
pub(super) fn command(source: &str, binary: &str) -> String {
    if cfg!(windows) {
        format!(
            "rustc --edition=2021 --test {source} -o {binary}.exe; if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}; ./{binary}.exe; exit $LASTEXITCODE"
        )
    } else {
        format!("rustc --edition=2021 --test {source} -o {binary} && ./{binary}")
    }
}
pub(super) fn command_call(command: &str, seconds: u64) -> ModelResponse {
    call("run_command", json!({"command":command,"timeout":seconds}))
}

pub(super) fn cases(command_seconds: u64) -> Vec<Case> {
    let done = || ModelResponse::final_text("Completed and checked the requested change.");
    let checks = include_str!("../../tests/fixtures/repositories/eval-coding/count_checks.rs");
    let command = command("checks.rs", "checks");
    vec![
        Case {
            id: "locate-entry",
            prompt: "Find the executable entry and its direct callee. Give src/main.rs line references for both after inspecting the file with read_file. Use repository read-only tools, not shell commands or edits. Do not infer unobserved facts.".into(),
            files: vec![
                ("Cargo.toml", include_str!("../../tests/fixtures/repositories/rust-sample/Cargo.toml")),
                ("src/main.rs", include_str!("../../tests/fixtures/repositories/rust-sample/src/main.rs")),
                ("src/app.rs", include_str!("../../tests/fixtures/repositories/rust-sample/src/app.rs")),
                ("src/config.rs", include_str!("../../tests/fixtures/repositories/rust-sample/src/config.rs")),
                ("src/diagnostics.rs", include_str!("../../tests/fixtures/repositories/rust-sample/src/diagnostics.rs")),
            ],
            script: vec![call("search_text", json!({"query":"fn main"})), read("src/main.rs"), ModelResponse::final_text("Entry: main at src/main.rs:5. Its direct call is app::run() at src/main.rs:7.")],
            verifier: None, editable: &[],
        },
        Case {
            id: "single-file",
            prompt: "Fix discounted in math.rs: subtract discount from total, but return zero if discount exceeds total. Preserve the public signature and unrelated files. You may use rustc for local tests; no network or dependencies are needed.".into(),
            files: vec![("math.rs", "pub fn discounted(total: u64, discount: u64) -> u64 {\n    total - discount\n}\n"), ("README.md", "Only math.rs needs changing.\n")],
            script: vec![read("math.rs"), patch("*** Begin Patch\n*** Update File: math.rs\n@@\n-    total - discount\n+    total.saturating_sub(discount)\n*** End Patch"), done()],
            verifier: Some(include_str!("../../tests/fixtures/repositories/eval-coding/math_checks.rs")), editable: &["math.rs"],
        },
        Case {
            id: "cross-file",
            prompt: "Money.cents and ledger::total currently use i32. Migrate both public interfaces and their implementation to i64, so totals above i32::MAX work without narrowing. Keep the names and preserve unrelated files. Rustc can validate this dependency-free repository.".into(),
            files: vec![("money.rs", "pub struct Money { pub cents: i32 }\n"), ("ledger.rs", "use crate::money::Money;\npub fn total(rows: &[Money]) -> i32 {\n    rows.iter().map(|row| row.cents).sum()\n}\n")],
            script: vec![read("money.rs"), read("ledger.rs"), patch("*** Begin Patch\n*** Update File: money.rs\n@@\n-pub struct Money { pub cents: i32 }\n+pub struct Money { pub cents: i64 }\n*** Update File: ledger.rs\n@@\n-pub fn total(rows: &[Money]) -> i32 {\n+pub fn total(rows: &[Money]) -> i64 {\n*** End Patch"), done()],
            verifier: Some(include_str!("../../tests/fixtures/repositories/eval-coding/ledger_checks.rs")), editable: &["money.rs", "ledger.rs"],
        },
        Case {
            id: "command-debug",
            prompt: format!("Run `{command}` to reproduce the failing tests, diagnose and fix count.rs, then rerun that command successfully. Count lines as Rust str::lines does (empty input has zero lines; an internal blank line counts; a final separator adds no line). Do not change checks.rs. The repository has no dependencies and needs no network."),
            files: vec![("count.rs", "pub fn count(text: &str) -> usize {\n    text.split('\\n').count()\n}\n"), ("checks.rs", checks)],
            script: vec![command_call(&command, command_seconds), read("count.rs"), patch("*** Begin Patch\n*** Update File: count.rs\n@@\n-    text.split('\\n').count()\n+    text.lines().count()\n*** End Patch"), command_call(&command, command_seconds), done()],
            verifier: Some(checks), editable: &["count.rs"],
        },
    ]
}
