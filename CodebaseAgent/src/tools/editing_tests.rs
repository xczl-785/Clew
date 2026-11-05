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
