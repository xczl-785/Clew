use crate::permissions::PermissionSettings;
use crate::thread_store::fault_injection::IoFault;
use crate::*;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cba-edit-durability-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(root.join("repo")).unwrap();
        Self(root)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct ModelScript(VecDeque<ModelResponse>);
impl Model for ModelScript {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        Ok(self
            .0
            .pop_front()
            .expect("no additional model call after persistence failure"))
    }
}

#[tokio::test]
async fn patch_obeys_call_before_effect_and_stops_the_failed_turn_before_resampling() {
    // TurnStarted, UserMessage, and WorldState are accepted before the Call.
    // Fail the Call append first, then the Output append after the effect.
    for (successful_appends, expected_file) in [(3, false), (4, true)] {
        let f = Fixture::new();
        let binding = RepositoryBinding::new(f.0.join("repo")).unwrap();
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(binding.root(), &[])
        .unwrap();
        let registry = ToolRegistry::new(binding.clone())
            .with_permissions(permissions)
            .unwrap()
            .with_file_editing();
        let mut store =
            JsonlThreadStore::create(f.0.join("thread.jsonl"), "thread", &binding).unwrap();
        store.inject_io_failure(successful_appends, IoFault::WriteAfterBytes(0));
        let model = ModelScript(VecDeque::from([
            ModelResponse::tool_call(ToolCallIntent::new(ProviderCallId::new("patch"), "apply_patch", serde_json::json!({"patch":"*** Begin Patch\n*** Add File: marker.txt\n+written\n*** End Patch"}).to_string())),
        ]));
        let mut agent = Agent::with_tool_executor(
            model,
            registry,
            AgentLimits::new(1, 2 * 1024 * 1024).unwrap(),
            SessionIdentity::new("thread", "session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(agent.run_turn("edit").await.is_err());
        assert_eq!(binding.root().join("marker.txt").exists(), expected_file);
        // The failed turn must not sample again or claim an Output. A later
        // explicit user turn may recover the journal (block 2, 37d898294), which
        // is covered by next_explicit_turn_recovers_storage_failure_without_replaying_old_tools.
        let (model, _, history) = agent.into_parts();
        assert!(model.0.is_empty());
        assert_eq!(
            history
                .entries()
                .iter()
                .filter(|entry| matches!(entry, HistoryEntry::WorldState(_)))
                .count(),
            1
        );
        assert_eq!(
            history
                .entries()
                .iter()
                .filter(|entry| matches!(entry, HistoryEntry::FunctionCallBatch(_)))
                .count(),
            usize::from(expected_file)
        );
        assert!(
            !history
                .entries()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
        );
        let restored = JsonlThreadStore::open(f.0.join("thread.jsonl")).unwrap();
        assert_eq!(
            restored
                .recovery_events()
                .iter()
                .filter(|event| matches!(
                    event,
                    ThreadRecoveryEvent::CallOutcomeUnknownRecorded { .. }
                ))
                .count(),
            usize::from(expected_file)
        );
        assert_eq!(binding.root().join("marker.txt").exists(), expected_file);
    }
}

#[test]
fn patch_model_receipt_preserves_the_bound_errors_and_unknown_without_diff_fragments() {
    use serde_json::{Value, json};
    let id = CallId::new(1);
    let approval = FunctionCallOutput::failure(
        id,
        json!({"error":{"code":"ApprovalRejected","reason":"Denied"},"started":false}).to_string(),
    );
    assert_eq!(super::patch_model_receipt(&approval), approval.content());
    let unknown = FunctionCallOutput::failure(id, "Tool call outcome unknown");
    assert_eq!(super::patch_model_receipt(&unknown), unknown.content());

    let raw = json!({
        "operation": "apply_patch",
        "status": "failed",
        "paths": ["changed.txt"],
        "changed_count": 1,
        "write_attempted": true,
        "exact": false,
        "truncated": false,
        "diff": "UNNECESSARY_PATCH_BYTES".repeat(800),
        "turn_diff": null,
        "turn_diff_exact": false,
        "error": {"code":"PatchConflict","message":"required context not found"}
    });
    let failure = FunctionCallOutput::failure(id, raw.to_string());
    let compact = super::patch_model_receipt(&failure);
    let receipt: Value = serde_json::from_str(&compact).unwrap();
    assert_eq!(receipt["status"], "failed");
    assert_eq!(receipt["paths"], raw["paths"]);
    assert_eq!(receipt["error"], raw["error"]);
    assert_eq!(receipt["partial"], true);
    assert_eq!(receipt["net_change"], "unknown");
    assert!(receipt.get("diff").is_none());
    assert!(receipt.get("turn_diff").is_none());

    let cut = failure.excerpt_at_most(200).unwrap();
    let clipped = failure.portable(id, Some(cut)).unwrap();
    let receipt = super::patch_model_receipt(&clipped);
    let receipt: Value = serde_json::from_str(&receipt).unwrap();
    assert_eq!(receipt["status"], "failed");
    assert_eq!(receipt["exact"], false);
    assert!(
        receipt.get("error").is_none(),
        "cannot invent the lost error evidence"
    );
    assert!(
        receipt.get("paths").is_none(),
        "cannot infer the confirmed paths"
    );

    let mut very_many = raw;
    very_many["paths"] = json!(vec!["directory/".repeat(60) + "name.txt"; 90]);
    very_many["diff"] = json!("");
    very_many["changed_count"] = json!(90);
    very_many["status"] = json!("applied");
    very_many["exact"] = json!(true);
    very_many["error"] = Value::Null;
    let bounded = super::bounded_result(very_many, false);
    let output = FunctionCallOutput::success(id, bounded.content());
    let compact = super::patch_model_receipt(&output);
    assert!(compact.len() <= crate::tools::MAXIMUM_OUTPUT_BYTES);
    let receipt: Value = serde_json::from_str(&compact).unwrap();
    assert_eq!(receipt["truncated"], true);
    assert_eq!(receipt["changed_count"], 90);
    assert_eq!(receipt["net_change"], "unknown");
    assert!(receipt["paths"].as_array().unwrap().len() < 90);
}

#[tokio::test]
async fn malformed_patch_reports_parse_reason_before_approval_and_can_be_corrected() {
    use crate::approvals::{ApprovalBroker, ApprovalMode};
    use serde_json::{Value, json};

    let malformed = "*** Begin Patch\n*** Add File: marker.txt\nmissing plus\n*** End Patch";
    let reason = coding_patch::parse_patch(malformed)
        .unwrap_err()
        .to_string();
    for mode in [
        ApprovalMode::Ask,
        ApprovalMode::Auto,
        ApprovalMode::FullAccess,
    ] {
        let f = Fixture::new();
        let binding = RepositoryBinding::new(f.0.join("repo")).unwrap();
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(binding.root(), &[])
        .unwrap();
        let broker = ApprovalBroker::new(mode, 8);
        let registry = ToolRegistry::new(binding.clone())
            .with_permissions(permissions)
            .unwrap()
            .with_file_editing()
            .with_approvals(broker.session("thread", "session"));
        let patch_call = |id: &str, patch: &str| {
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new(id),
                "apply_patch",
                json!({"patch":patch}).to_string(),
            ))
        };
        let model = ModelScript(VecDeque::from([
            patch_call("bad", malformed),
            patch_call(
                "good",
                "*** Begin Patch\n*** Add File: corrected.txt\n+written\n*** End Patch",
            ),
            ModelResponse::final_text("done"),
        ]));
        let mut agent = Agent::with_tool_executor(
            model,
            registry,
            AgentLimits::new(1, 2 * 1024 * 1024).unwrap(),
            SessionIdentity::new("thread", "session").unwrap(),
        );
        agent.run_turn("write file").await.unwrap();
        let (_, _, history) = agent.into_parts();
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .collect();
        assert_eq!(outputs.len(), 2);
        assert!(outputs[0].is_error());
        let error: Value = serde_json::from_str(outputs[0].content()).unwrap();
        assert_eq!(error["error"]["code"], "InvalidPatch", "{mode:?}: {error}");
        assert_eq!(error["error"]["message"], reason);
        assert!(outputs[0].approval().is_none());
        assert!(!binding.root().join("marker.txt").exists());
        assert!(!outputs[1].is_error(), "{}", outputs[1].content());
        assert_eq!(
            std::fs::read_to_string(binding.root().join("corrected.txt")).unwrap(),
            "written\n"
        );
        assert!(broker.pending().is_empty());
    }
}
