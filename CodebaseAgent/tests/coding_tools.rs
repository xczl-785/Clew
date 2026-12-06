use codebase_agent::permissions::PermissionSettings;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, ModelResponse, ProviderCallId,
    RepositoryBinding, SessionIdentity, ToolCallIntent, ToolExecutor, ToolRegistry,
    TurnCancellation,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
mod support;
use support::ScriptedModel;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "cba-edit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(std::fs::canonicalize(path).unwrap())
    }
    fn registry(&self) -> ToolRegistry {
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&self.0, &[])
        .unwrap();
        ToolRegistry::new(RepositoryBinding::new(&self.0).unwrap())
            .with_permissions(permissions)
            .unwrap()
            .with_file_editing()
    }
    fn apply(&self, registry: &mut ToolRegistry, patch: &str) -> Value {
        let result = registry.execute("apply_patch", &json!({"patch":patch}).to_string());
        serde_json::from_str(result.content()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("jsonl"));
    }
}

fn call(name: &str, arguments: Value) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("coding-call"),
        name,
        arguments.to_string(),
    ))
}

#[test]
fn defaults_remain_readonly_and_editing_requires_explicit_host_opt_in() {
    let f = Fixture::new();
    let readonly = ToolRegistry::new(RepositoryBinding::new(&f.0).unwrap());
    assert!(
        !readonly
            .specifications()
            .iter()
            .any(|spec| spec.name() == "apply_patch")
    );
    let mut readonly = readonly.with_file_editing();
    let output = f.apply(
        &mut readonly,
        "*** Begin Patch\n*** Add File: denied.txt\n+no\n*** End Patch",
    );
    assert_eq!(output["error"]["code"], "AccessDenied");
    assert!(!f.0.join("denied.txt").exists());
    for spec in f
        .registry()
        .specifications()
        .into_iter()
        .filter(|spec| matches!(spec.name(), "apply_patch" | "get_turn_diff"))
    {
        assert_eq!(
            spec.concurrency(),
            codebase_agent::ToolConcurrency::Exclusive
        );
    }
}

#[test]
fn readonly_target_rejects_all_files_before_any_write_and_cancelled_job_does_not_start() {
    let f = Fixture::new();
    std::fs::write(f.0.join("readonly.txt"), "old\n").unwrap();
    let permissions = PermissionSettings {
        readonly: vec![f.0.join("readonly.txt")],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&f.0, &[])
    .unwrap();
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&f.0).unwrap())
        .with_permissions(permissions)
        .unwrap()
        .with_file_editing();
    let output = f.apply(&mut registry, "*** Begin Patch\n*** Add File: first.txt\n+no\n*** Update File: readonly.txt\n@@\n-old\n+new\n*** End Patch");
    assert_eq!(output["error"]["code"], "AccessDenied");
    assert!(!f.0.join("first.txt").exists());
    let token = TurnCancellation::new();
    token.cancel();
    let job = registry.prepare(
        "apply_patch",
        &json!({"patch":"*** Begin Patch\n*** Add File: first.txt\n+no\n*** End Patch"})
            .to_string(),
    );
    assert!(job(token).is_error());
    assert!(!f.0.join("first.txt").exists());
}

#[tokio::test]
async fn actual_agent_outputs_and_durable_history_keep_diff_scoped_to_the_current_turn() {
    let f = Fixture::new();
    let store = JsonlThreadStore::create(
        f.0.with_extension("jsonl"),
        "coding-thread",
        &RepositoryBinding::new(&f.0).unwrap(),
    )
    .unwrap();
    let model = ScriptedModel::from_responses([
        call(
            "apply_patch",
            json!({"patch":"*** Begin Patch\n*** Add File: first.txt\n+one\n*** End Patch"}),
        ),
        call("get_turn_diff", json!({})),
        ModelResponse::final_text("first completed"),
        call("get_turn_diff", json!({})),
        call(
            "apply_patch",
            json!({"patch":"*** Begin Patch\n*** Add File: second.txt\n+two\n*** End Patch"}),
        ),
        ModelResponse::final_text("second completed"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        f.registry(),
        AgentLimits::new(2, 2 * 1024 * 1024).unwrap(),
        SessionIdentity::new("coding-thread", "coding-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("write first").await.unwrap();
    agent.run_turn("write second").await.unwrap();
    let (_, _, history) = agent.into_parts();
    let output = history
        .entries()
        .iter()
        .filter_map(|entry| {
            if let HistoryEntry::FunctionCallOutput(output) = entry {
                Some(serde_json::from_str::<Value>(output.content()).unwrap())
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert!(output[1]["diff"].as_str().unwrap().contains("first.txt"));
    assert_eq!(output[2]["diff"], "");
    assert_eq!(output[2]["scope"]["turn_id"], 2);
    assert!(
        !output[3]["turn_diff"]
            .as_str()
            .unwrap()
            .contains("first.txt")
    );
    let restored = JsonlThreadStore::open(f.0.with_extension("jsonl")).unwrap();
    assert!(restored.recovery_events().is_empty());
    assert_eq!(
        std::fs::read_to_string(f.0.join("first.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.0.join("second.txt")).unwrap(),
        "two\n"
    );
}

#[tokio::test]
async fn interrupted_patch_call_is_unknown_and_never_replayed_on_recovery() {
    use std::io::Write;
    let f = Fixture::new();
    let path = f.0.with_extension("jsonl");
    let binding = RepositoryBinding::new(&f.0).unwrap();
    drop(JsonlThreadStore::create(&path, "coding-thread", &binding).unwrap());
    std::fs::write(f.0.join("already.txt"), "applied then user changed it\n").unwrap();
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    let records = [
        json!({"event":"turn_started"}),
        json!({"event":"user_message","content":"interrupted edit"}),
        json!({"event":"function_call_batch","calls":[{"call_id":1,"provider_call_id":"patch-call","tool_name":"apply_patch","arguments":json!({"patch":"*** Begin Patch\n*** Add File: already.txt\n+would overwrite\n*** End Patch"}).to_string()}]}),
    ];
    for (index, event) in records.into_iter().enumerate() {
        let mut record = json!({"schema_version":1,"sequence":index+2,"thread_id":"coding-thread","session_id":"old-session","turn_id":1});
        record
            .as_object_mut()
            .unwrap()
            .extend(event.as_object().unwrap().clone());
        writeln!(log, "{record}").unwrap();
    }
    drop(log);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.recovery_events().len(), 2);
    let model = ScriptedModel::from_responses([
        call("get_turn_diff", json!({})),
        ModelResponse::final_text("old result unknown"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        f.registry(),
        AgentLimits::new(1, 2 * 1024 * 1024).unwrap(),
        SessionIdentity::new("coding-thread", "new-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("inspect current state").await.unwrap();
    let (_, _, history) = agent.into_parts();
    assert!(history.entries().iter().any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.content().contains("CallOutcomeUnknown"))));
    assert_eq!(
        std::fs::read_to_string(f.0.join("already.txt")).unwrap(),
        "applied then user changed it\n"
    );
}

#[cfg(windows)]
#[test]
fn real_write_failure_preserves_previous_file_and_invalidates_cumulative_diff() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    std::fs::write(f.0.join("locked.txt"), "old\n").unwrap();
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(f.0.join("locked.txt"))
        .unwrap();
    let mut registry = f.registry();
    let output = f.apply(&mut registry, "*** Begin Patch\n*** Add File: completed.txt\n+yes\n*** Update File: locked.txt\n@@\n-old\n+new\n*** End Patch");
    assert_eq!(output["status"], "failed", "{output}");
    assert_eq!(output["exact"], false);
    assert_eq!(output["turn_diff_exact"], false);
    assert!(output["turn_diff"].is_null());
    assert_eq!(
        std::fs::read_to_string(f.0.join("completed.txt")).unwrap(),
        "yes\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.0.join("locked.txt")).unwrap(),
        "old\n"
    );
}

#[test]
fn intervening_external_content_invalidates_turn_diff_without_failing_the_next_patch() {
    let f = Fixture::new();
    std::fs::write(f.0.join("a.txt"), "old\n").unwrap();
    let mut registry = f.registry();
    f.apply(
        &mut registry,
        "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** End Patch",
    );
    std::fs::write(f.0.join("a.txt"), "new\nuser change\n").unwrap();
    let output = f.apply(
        &mut registry,
        "*** Begin Patch\n*** Update File: a.txt\n@@\n-new\n+newer\n*** End Patch",
    );
    assert_eq!(output["status"], "applied");
    assert_eq!(output["exact"], true);
    assert_eq!(output["turn_diff_exact"], false, "{output}");
    assert!(output["turn_diff"].is_null());
    assert_eq!(
        std::fs::read_to_string(f.0.join("a.txt")).unwrap(),
        "newer\nuser change\n"
    );
}

#[test]
fn repeated_large_file_updates_stop_at_the_call_read_budget_with_actual_prefix_results() {
    let f = Fixture::new();
    std::fs::write(
        f.0.join("large.txt"),
        format!("version=0\n{}\n", "x".repeat(1024 * 1024 - 256)),
    )
    .unwrap();
    let mut patch = "*** Begin Patch\n".to_owned();
    for index in 0..12 {
        patch.push_str(&format!(
            "*** Update File: large.txt\n@@\n-version={index}\n+version={}\n",
            index + 1
        ));
    }
    patch.push_str("*** End Patch");
    let mut registry = f.registry();
    let output = f.apply(&mut registry, &patch);
    assert_eq!(output["status"], "failed", "{output}");
    assert_eq!(output["error"]["code"], "PatchReadBudgetExceeded");
    let completed = output["changed_count"].as_u64().unwrap();
    assert!(completed > 0 && completed < 12);
    assert!(
        std::fs::read_to_string(f.0.join("large.txt"))
            .unwrap()
            .starts_with(&format!("version={completed}\n"))
    );
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER on a supported Windows host"]
async fn native_patch_check_and_failure_keep_the_same_actual_changes() {
    use codebase_agent::restricted_execution::MxcExecutionAdapter;
    let f = Fixture::new();
    std::fs::write(f.0.join("value.txt"), "old\n").unwrap();
    let permissions = PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(&f.0, &[])
    .unwrap();
    let registry = ToolRegistry::new(RepositoryBinding::new(&f.0).unwrap())
        .with_command_execution(
            permissions,
            MxcExecutionAdapter::from_helper(PathBuf::from(
                std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"),
            ))
            .unwrap(),
        )
        .unwrap()
        .with_file_editing();
    let model = ScriptedModel::from_responses([
        call(
            "read_file",
            json!({"path":"value.txt","start_line":1,"end_line":1}),
        ),
        call(
            "apply_patch",
            json!({"patch":"*** Begin Patch\n*** Update File: value.txt\n@@\n-old\n+new\n*** Add File: check.txt\n+expected=new\n*** End Patch"}),
        ),
        call(
            "run_command",
            json!({"command":"$p=Join-Path (Get-Location).Path 'value.txt'; if ([IO.File]::ReadAllText($p).Trim() -ne 'new') { exit 4 }; Write-Output 'coding-check-ok'; exit 0","timeout":30}),
        ),
        call(
            "run_command",
            json!({"command":"Write-Output 'deliberate-check-failure'; exit 7","timeout":30}),
        ),
        call("get_turn_diff", json!({})),
        ModelResponse::final_text(
            "patch applied, first check passed, deliberate second check failed",
        ),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        registry,
        AgentLimits::new(1, 2 * 1024 * 1024).unwrap(),
        SessionIdentity::new("native-coding", "native-session").unwrap(),
    );
    agent.run_turn("edit then check").await.unwrap();
    let (_, _, history) = agent.into_parts();
    let outputs = history
        .entries()
        .iter()
        .filter_map(|entry| {
            if let HistoryEntry::FunctionCallOutput(output) = entry {
                Some(serde_json::from_str::<Value>(output.content()).unwrap())
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(outputs[2]["exit_code"], 0, "{}", outputs[2]);
    assert_eq!(outputs[2]["resources_reclaimed"], true);
    assert!(
        outputs[2]["stdout"]
            .as_str()
            .unwrap()
            .contains("coding-check-ok")
    );
    assert_eq!(outputs[3]["exit_code"], 7, "{}", outputs[3]);
    assert_eq!(outputs[4]["exact"], true);
    assert!(outputs[4]["diff"].as_str().unwrap().contains("+new"));
    assert_eq!(
        std::fs::read_to_string(f.0.join("value.txt")).unwrap(),
        "new\n"
    );
}

#[test]
fn multi_file_patch_preserves_user_changes_and_exposes_actual_diff() {
    let f = Fixture::new();
    std::fs::write(
        f.0.join("main.rs"),
        "// user change\nfn value() -> u8 { 1 }\n",
    )
    .unwrap();
    let mut registry = f.registry();
    let output = f.apply(&mut registry, "*** Begin Patch\n*** Update File: main.rs\n@@\n-fn value() -> u8 { 1 }\n+fn value() -> u8 { 2 }\n*** Add File: tests/value.txt\n+expected=2\n*** End Patch");
    assert_eq!(output["status"], "applied", "{output}");
    assert_eq!(
        std::fs::read_to_string(f.0.join("main.rs")).unwrap(),
        "// user change\nfn value() -> u8 { 2 }\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.0.join("tests/value.txt")).unwrap(),
        "expected=2\n"
    );
    assert_eq!(output["exact"], true);
    assert!(
        output["diff"]
            .as_str()
            .unwrap()
            .contains("+fn value() -> u8 { 2 }")
    );
    assert!(
        output["turn_diff"]
            .as_str()
            .unwrap()
            .contains("tests/value.txt")
    );
}

#[test]
fn large_patch_truncates_only_display_while_preserving_files_and_turn_precision() {
    let f = Fixture::new();
    let mut registry = f.registry();
    let body = (0..2500)
        .map(|i| format!("line-{i:04}: 中文 payload for bounded output\n"))
        .collect::<String>();
    let additions = body
        .lines()
        .map(|line| format!("+{line}\n"))
        .collect::<String>();
    let patch = format!(
        "*** Begin Patch\n*** Add File: large.txt\n{additions}*** Add File: tail.txt\n+last-file-complete\n*** End Patch"
    );
    let result = registry.execute("apply_patch", &json!({"patch":patch}).to_string());
    assert!(!result.is_error(), "{}", result.content());
    assert!(result.content().len() <= 32 * 1024);
    let output: Value = serde_json::from_str(result.content()).unwrap();
    assert_eq!(output["truncated"], true);
    assert_eq!(output["status"], "applied");
    assert_eq!(output["changed_count"], 2);
    assert_eq!(output["exact"], true);
    assert_eq!(output["turn_diff_exact"], true);
    assert_eq!(
        std::fs::read_to_string(f.0.join("large.txt")).unwrap(),
        body
    );
    assert_eq!(
        std::fs::read_to_string(f.0.join("tail.txt")).unwrap(),
        "last-file-complete\n"
    );
    let result = registry.execute("get_turn_diff", "{}");
    let output: Value = serde_json::from_str(result.content()).unwrap();
    assert_eq!(output["truncated"], true);
    assert_eq!(output["exact"], true);
    assert!(result.content().len() <= 32 * 1024);
    f.apply(&mut registry, "*** Begin Patch\n*** Update File: large.txt\n@@\n-line-2499: 中文 payload for bounded output\n+changed-final-line\n*** End Patch");
    assert!(
        std::fs::read_to_string(f.0.join("large.txt"))
            .unwrap()
            .ends_with("changed-final-line\n")
    );
}

#[test]
fn outside_source_or_move_target_rejects_the_whole_patch_before_writing() {
    let f = Fixture::new();
    std::fs::write(f.0.join("keep.txt"), "keep\n").unwrap();
    let mut registry = f.registry();
    for tail in [
        "*** Add File: ../escape.txt\n+no",
        "*** Delete File: ../escape.txt",
        "*** Update File: keep.txt\n*** Move to: ../escape.txt\n@@\n-keep\n+new",
    ] {
        let output = f.apply(
            &mut registry,
            &format!(
                "*** Begin Patch\n*** Add File: must-not-exist.txt\n+no\n{tail}\n*** End Patch"
            ),
        );
        assert!(output["error"].is_object(), "{output}");
        assert!(!f.0.join("must-not-exist.txt").exists());
        assert_eq!(
            std::fs::read_to_string(f.0.join("keep.txt")).unwrap(),
            "keep\n"
        );
    }
}

#[test]
fn delete_and_move_report_actual_changes_and_preserve_overwritten_target_in_diff() {
    let f = Fixture::new();
    std::fs::write(f.0.join("delete.txt"), "deleted-content\n").unwrap();
    std::fs::write(f.0.join("source.txt"), "source-content\n").unwrap();
    std::fs::write(f.0.join("target.txt"), "target-content\n").unwrap();
    let mut registry = f.registry();
    let output = f.apply(&mut registry, "*** Begin Patch\n*** Delete File: delete.txt\n*** Update File: source.txt\n*** Move to: target.txt\n@@\n-source-content\n+moved-content\n*** End Patch");
    assert_eq!(output["status"], "applied", "{output}");
    assert_eq!(output["exact"], true);
    assert_eq!(output["turn_diff_exact"], true);
    assert!(!f.0.join("delete.txt").exists());
    assert!(!f.0.join("source.txt").exists());
    assert_eq!(
        std::fs::read_to_string(f.0.join("target.txt")).unwrap(),
        "moved-content\n"
    );
    let diff = output["diff"].as_str().unwrap();
    for content in [
        "-deleted-content",
        "-source-content",
        "-target-content",
        "+moved-content",
    ] {
        assert!(diff.contains(content), "missing {content}: {diff}");
    }
    assert_eq!(output["turn_diff"], output["diff"]);
}

#[test]
fn added_then_moved_then_deleted_file_leaves_no_turn_diff() {
    let f = Fixture::new();
    let mut registry = f.registry();
    let output = f.apply(
        &mut registry,
        "*** Begin Patch\n*** Add File: transient.txt\n+first\n*** End Patch",
    );
    assert_eq!(output["status"], "applied", "{output}");
    let output = f.apply(&mut registry, "*** Begin Patch\n*** Update File: transient.txt\n*** Move to: nested/moved.txt\n@@\n-first\n+second\n*** End Patch");
    assert_eq!(output["status"], "applied", "{output}");
    assert!(!f.0.join("transient.txt").exists());
    assert_eq!(
        std::fs::read_to_string(f.0.join("nested/moved.txt")).unwrap(),
        "second\n"
    );
    let diff = output["turn_diff"].as_str().unwrap();
    assert!(diff.contains("+second"), "{diff}");
    assert!(!diff.contains("+first"), "{diff}");
    let output = f.apply(
        &mut registry,
        "*** Begin Patch\n*** Delete File: nested/moved.txt\n*** End Patch",
    );
    assert_eq!(output["status"], "applied", "{output}");
    assert_eq!(output["turn_diff_exact"], true);
    assert_eq!(output["turn_diff"], "");
    let result = registry.execute("get_turn_diff", "{}");
    let output: Value = serde_json::from_str(result.content()).unwrap();
    assert_eq!(output["exact"], true);
    assert_eq!(output["diff"], "");
    assert!(!f.0.join("nested/moved.txt").exists());
}

#[test]
fn delete_and_move_require_source_and_destination_permissions_before_any_write() {
    for denied in [false, true] {
        for protected in ["source.txt", "target.txt"] {
            let f = Fixture::new();
            std::fs::write(f.0.join("source.txt"), "old\n").unwrap();
            std::fs::write(f.0.join("target.txt"), "target\n").unwrap();
            let settings = PermissionSettings {
                include_temp: false,
                readonly: if denied {
                    vec![]
                } else {
                    vec![f.0.join(protected)]
                },
                denied: if denied {
                    vec![f.0.join(protected)]
                } else {
                    vec![]
                },
                ..Default::default()
            };
            let mut registry = ToolRegistry::new(RepositoryBinding::new(&f.0).unwrap())
                .with_permissions(settings.resolve(&f.0, &[]).unwrap())
                .unwrap()
                .with_file_editing();
            let mut operations =
                vec!["*** Update File: source.txt\n*** Move to: target.txt\n@@\n-old\n+new"];
            if protected == "source.txt" {
                operations.push("*** Delete File: source.txt");
            }
            for operation in operations {
                let output = f.apply(&mut registry, &format!("*** Begin Patch\n*** Add File: prefix.txt\n+must-not-be-written\n{operation}\n*** End Patch"));
                assert_eq!(output["error"]["code"], "AccessDenied", "{output}");
                assert!(!f.0.join("prefix.txt").exists());
                assert_eq!(
                    std::fs::read_to_string(f.0.join("source.txt")).unwrap(),
                    "old\n"
                );
                assert_eq!(
                    std::fs::read_to_string(f.0.join("target.txt")).unwrap(),
                    "target\n"
                );
            }
        }
    }
}

#[test]
fn failed_delete_preserves_completed_prefix_and_never_removes_a_directory_tree() {
    for target in ["missing.txt", "directory"] {
        let f = Fixture::new();
        std::fs::create_dir(f.0.join("directory")).unwrap();
        std::fs::write(f.0.join("directory/keep.txt"), "keep\n").unwrap();
        let mut registry = f.registry();
        let output = f.apply(&mut registry, &format!("*** Begin Patch\n*** Add File: completed.txt\n+completed\n*** Delete File: {target}\n*** End Patch"));
        assert_eq!(output["status"], "failed", "{output}");
        assert!(output["error"].is_object());
        assert_eq!(
            std::fs::read_to_string(f.0.join("completed.txt")).unwrap(),
            "completed\n"
        );
        assert_eq!(
            std::fs::read_to_string(f.0.join("directory/keep.txt")).unwrap(),
            "keep\n"
        );
    }
}

#[cfg(windows)]
#[test]
fn move_with_delete_locked_source_keeps_written_target_and_reports_precise_partial_failure() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    std::fs::write(f.0.join("source.txt"), "old\n").unwrap();
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(f.0.join("source.txt"))
        .unwrap();
    let mut registry = f.registry();
    let output = f.apply(&mut registry, "*** Begin Patch\n*** Update File: source.txt\n*** Move to: target.txt\n@@\n-old\n+new\n*** End Patch");
    assert_eq!(output["status"], "failed", "{output}");
    assert_eq!(output["exact"], true, "{output}");
    assert_eq!(output["turn_diff_exact"], true);
    assert!(output["error"].is_object());
    assert_eq!(
        std::fs::read_to_string(f.0.join("source.txt")).unwrap(),
        "old\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.0.join("target.txt")).unwrap(),
        "new\n"
    );
    let diff = output["diff"].as_str().unwrap();
    assert!(diff.contains("target.txt"), "{diff}");
    assert!(diff.contains("+new"), "{diff}");
    assert!(!diff.contains("source.txt"), "{diff}");
    let result = registry.execute("get_turn_diff", "{}");
    let current: Value = serde_json::from_str(result.content()).unwrap();
    assert_eq!(current["diff"], output["turn_diff"]);
    assert_eq!(current["exact"], true);
}

#[test]
fn move_to_same_path_rejects_the_entire_patch_even_when_source_is_created_in_patch() {
    for existing in [false, true] {
        let f = Fixture::new();
        if existing {
            std::fs::write(f.0.join("source.txt"), "old\n").unwrap();
        }
        let mut registry = f.registry();
        let prefix = if existing {
            "*** Add File: prefix.txt\n+no\n"
        } else {
            "*** Add File: source.txt\n+old\n"
        };
        let output = f.apply(&mut registry, &format!("*** Begin Patch\n{prefix}*** Update File: source.txt\n*** Move to: source.txt\n@@\n-old\n+new\n*** End Patch"));
        assert!(output["error"].is_object(), "{output}");
        assert!(!f.0.join("prefix.txt").exists());
        assert_eq!(f.0.join("source.txt").exists(), existing);
        if existing {
            assert_eq!(
                std::fs::read_to_string(f.0.join("source.txt")).unwrap(),
                "old\n"
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn move_to_case_alias_rejects_before_writing_existing_or_new_source() {
    for existing in [false, true] {
        let f = Fixture::new();
        if existing {
            std::fs::write(f.0.join("source.txt"), "old\n").unwrap();
        }
        let mut registry = f.registry();
        let prefix = if existing {
            "*** Add File: prefix.txt\n+no\n"
        } else {
            "*** Add File: source.txt\n+old\n"
        };
        let output = f.apply(&mut registry, &format!("*** Begin Patch\n{prefix}*** Update File: source.txt\n*** Move to: SOURCE.txt\n@@\n-old\n+new\n*** End Patch"));
        assert!(output["error"].is_object(), "{output}");
        assert!(!f.0.join("prefix.txt").exists());
        assert_eq!(f.0.join("source.txt").exists(), existing);
        if existing {
            assert_eq!(
                std::fs::read_to_string(f.0.join("source.txt")).unwrap(),
                "old\n"
            );
        }
    }
}

#[test]
fn later_conflict_keeps_completed_file_and_turn_diff_cancels_reverted_changes() {
    let f = Fixture::new();
    std::fs::write(f.0.join("a.txt"), "old\n").unwrap();
    std::fs::write(f.0.join("b.txt"), "actual\n").unwrap();
    let mut registry = f.registry();
    let output = f.apply(&mut registry, "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** Update File: b.txt\n@@\n-missing\n+replacement\n*** End Patch");
    assert_eq!(output["status"], "failed", "{output}");
    assert_eq!(output["exact"], true);
    assert_eq!(std::fs::read_to_string(f.0.join("a.txt")).unwrap(), "new\n");
    assert!(output["turn_diff"].as_str().unwrap().contains("+new"));
    let output = f.apply(
        &mut registry,
        "*** Begin Patch\n*** Update File: a.txt\n@@\n-new\n+old\n*** End Patch",
    );
    assert_eq!(output["turn_diff_exact"], true);
    assert_eq!(output["turn_diff"], "");
}

#[test]
fn explicit_tool_directory_selects_b_without_rebinding_the_default_a() {
    let f = Fixture::new();
    let a = f.0.join("a");
    let b = f.0.join("b");
    for (dir, content) in [(&a, "value=A\n"), (&b, "value=B\n")] {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("settings.txt"), content).unwrap();
    }
    let mut tools = ToolRegistry::new(RepositoryBinding::new(&a).unwrap())
        .with_permissions(
            PermissionSettings {
                readwrite: vec![b.clone()],
                include_temp: false,
                ..Default::default()
            }
            .resolve(&a, &[])
            .unwrap(),
        )
        .unwrap()
        .with_file_editing();
    let mut run = |name, args: Value| {
        let result = tools.execute(name, &args.to_string());
        serde_json::from_str::<Value>(result.content()).unwrap()
    };

    let read = run(
        "read_file",
        json!({"cwd":b,"path":"settings.txt","start_line":1,"end_line":1}),
    );
    assert_eq!(read["lines"][0]["text"], "value=B", "{read}");
    let search = run("search_text", json!({"cwd":b,"query":"value="}));
    assert_eq!(search["returned"], 1, "{search}");
    assert_eq!(search["matches"][0]["text"], "value=B", "{search}");
    assert_eq!(
        run("list_files", json!({"cwd":b}))["entries"][0]["path"],
        "settings.txt"
    );
    assert_eq!(
        run("find_files", json!({"cwd":b,"query":"settings"}))["files"][0],
        "settings.txt"
    );

    let update = |old, new| {
        format!("*** Begin Patch\n*** Update File: settings.txt\n@@\n-{old}\n+{new}\n*** End Patch")
    };
    let patch = run(
        "apply_patch",
        json!({"cwd":b,"patch":update("value=B", "value=B updated")}),
    );
    assert_eq!(patch["status"], "applied", "{patch}");
    assert_eq!(
        std::fs::read_to_string(b.join("settings.txt")).unwrap(),
        "value=B updated\n"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("settings.txt")).unwrap(),
        "value=A\n"
    );
    assert_eq!(
        run(
            "read_file",
            json!({"path":"settings.txt","start_line":1,"end_line":1})
        )["lines"][0]["text"],
        "value=A",
    );
    let patch = run(
        "apply_patch",
        json!({"patch":update("value=A", "value=A separate")}),
    );
    assert_eq!(patch["status"], "applied", "{patch}");
    let diff = run("get_turn_diff", json!({}));
    let diff = diff["diff"].as_str().unwrap();
    assert!(
        diff.contains(&format!(
            "{}/settings.txt",
            b.display().to_string().replace('\\', "/")
        )),
        "{diff}"
    );
    assert!(
        diff.contains("+value=A separate") && diff.contains("+value=B updated"),
        "{diff}"
    );
}

#[test]
fn explicit_invalid_missing_or_unauthorized_target_never_falls_back_to_a() {
    let f = Fixture::new();
    let a = f.0.join("a");
    let b = f.0.join("b");
    let blocked = f.0.join("blocked");
    for dir in [&a, &b, &blocked] {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("same.txt"), "before\n").unwrap();
    }
    let mut tools = ToolRegistry::new(RepositoryBinding::new(&a).unwrap())
        .with_permissions(
            PermissionSettings {
                include_temp: false,
                denied: vec![blocked.clone()],
                ..Default::default()
            }
            .resolve(&a, &[])
            .unwrap(),
        )
        .unwrap()
        .with_file_editing();
    let mut run = |name, args: Value| {
        let result = tools.execute(name, &args.to_string());
        assert!(
            result.is_error(),
            "{name} executed unexpectedly: {result:?}"
        );
        serde_json::from_str::<Value>(result.content()).unwrap()
    };
    for (cwd, code) in [
        (json!(null), "InvalidArguments"),
        (json!("bad-relative"), "AccessDenied"),
        (json!(f.0.join("missing")), "NotFound"),
        (json!(a.join("same.txt")), "NotADirectory"),
        (json!(blocked), "AccessDenied"),
    ] {
        for name in ["list_files", "find_files"] {
            let result = run(name, json!({"cwd":cwd}));
            assert_eq!(result["error"]["code"], code, "{name}: {result}");
        }
    }
    for (cwd, code) in [
        (b.clone(), "AccessDenied"),
        (f.0.join("missing"), "NotFound"),
    ] {
        let result = run(
            "apply_patch",
            json!({"cwd":cwd,
            "patch":"*** Begin Patch\n*** Update File: same.txt\n@@\n-before\n+incorrect\n*** End Patch"}),
        );
        assert_eq!(result["error"]["code"], code, "{result}");
    }
    for dir in [a, b, blocked] {
        assert_eq!(
            std::fs::read_to_string(dir.join("same.txt")).unwrap(),
            "before\n"
        );
    }
}

#[test]
fn explicit_directory_does_not_expand_standalone_or_review_read_scope() {
    let f = Fixture::new();
    let a = f.0.join("a");
    let b = f.0.join("b");
    std::fs::create_dir(&a).unwrap();
    std::fs::create_dir(&b).unwrap();
    std::fs::write(b.join("only-b.txt"), "foreign\n").unwrap();
    let mut library = ToolRegistry::new(RepositoryBinding::new(&a).unwrap());
    let mut reviewer = ToolRegistry::new(RepositoryBinding::new(&a).unwrap())
        .with_permissions(
            PermissionSettings::default()
                .resolve(&a, &[])
                .unwrap()
                .read_only_view(),
        )
        .unwrap();
    for tools in [&mut library, &mut reviewer] {
        let result = tools.execute(
            "read_file",
            &json!({"cwd":b,"path":"only-b.txt","start_line":1,"end_line":1}).to_string(),
        );
        assert!(result.is_error());
        assert!(
            result.content().contains("AccessDenied"),
            "{}",
            result.content()
        );
        assert!(!result.content().contains("foreign"));
    }
}
