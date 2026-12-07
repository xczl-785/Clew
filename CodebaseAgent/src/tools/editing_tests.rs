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
async fn patch_obeys_call_before_effect_and_fail_stop_after_output_persistence_failure() {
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
        assert!(
            agent
                .run_turn("do not continue a failed session")
                .await
                .is_err()
        );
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
