//! Library integration only: independent Agents share real repository access and
//! an execution domain. Production spawn/inheritance is covered separately.
use codebase_agent::permissions::{EffectivePermissions, PermissionSettings};
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, InMemoryHistory, Model, ModelError, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent,
    ToolExecutionRuntime, ToolRegistry,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::sync::{Barrier, Notify};

mod support;
use support::ScriptedModel;

struct Fixture(PathBuf);
impl Fixture {
    fn new(text: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "cba-multi-patch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("shared.txt"), text).unwrap();
        Self(std::fs::canonicalize(root).unwrap())
    }
    fn permissions(&self) -> EffectivePermissions {
        PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&self.0, &[])
        .unwrap()
    }
    fn registry(&self, permissions: &EffectivePermissions) -> ToolRegistry {
        ToolRegistry::new(RepositoryBinding::new(&self.0).unwrap())
            .with_permissions(permissions.clone())
            .unwrap()
            .with_file_editing()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn call(step: usize, name: &str, arguments: Value) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new(format!("call-{step}")),
        name,
        arguments.to_string(),
    ))
}
fn read(step: usize) -> ModelResponse {
    call(
        step,
        "read_file",
        json!({"path":"shared.txt", "start_line":1, "end_line":3}),
    )
}
fn patch(step: usize, from: &str, to: &str) -> ModelResponse {
    call(
        step,
        "apply_patch",
        json!({"patch":format!(
            "*** Begin Patch\n*** Update File: shared.txt\n@@\n-{from}\n+{to}\n*** End Patch"
        )}),
    )
}
fn outputs(history: &InMemoryHistory) -> Vec<Value> {
    history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => {
                Some(serde_json::from_str(output.content()).unwrap())
            }
            _ => None,
        })
        .collect()
}

struct EditingModel {
    first: bool,
    overlap: bool,
    step: usize,
    both_read: Arc<Barrier>,
    first_finished: Arc<Notify>,
}
impl Model for EditingModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        let step = self.step;
        self.step += 1;
        if step == 0 {
            return Ok(read(step));
        }
        if step == 1 {
            // Both real read_file outputs reached their respective model before
            // either patch begins. Only the patch Calls are exclusive.
            self.both_read.wait().await;
            if self.first {
                return Ok(patch(step, "left=1", "left=2"));
            }
            self.first_finished.notified().await;
            return Ok(if self.overlap {
                patch(step, "left=1", "left=3")
            } else {
                patch(step, "right=1", "right=2")
            });
        }
        if self.first {
            return Ok(match step {
                2 => call(step, "get_turn_diff", json!({})),
                3 => {
                    self.first_finished.notify_one();
                    ModelResponse::final_text("first edit complete")
                }
                _ => panic!("unexpected first Agent model step {step}"),
            });
        }
        Ok(match (self.overlap, step) {
            (true, 2) => read(step),
            (true, 3) => patch(step, "left=2", "left=3"),
            (true, 4) | (false, 2) => call(step, "get_turn_diff", json!({})),
            (true, 5) | (false, 3) => ModelResponse::final_text("second edit complete"),
            _ => panic!("unexpected second Agent model step {step}"),
        })
    }
}

async fn run_pair(fixture: &Fixture, overlap: bool) -> (Vec<Value>, Vec<Value>) {
    let permissions = fixture.permissions();
    let runtime = ToolExecutionRuntime::new(2);
    let both_read = Arc::new(Barrier::new(2));
    let first_finished = Arc::new(Notify::new());
    let model = |first| EditingModel {
        first,
        overlap,
        step: 0,
        both_read: both_read.clone(),
        first_finished: first_finished.clone(),
    };
    let mut first = Agent::with_tool_executor(
        model(true),
        fixture.registry(&permissions),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("writer-a", "session-a").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let mut second = Agent::with_tool_executor(
        model(false),
        fixture.registry(&permissions),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("writer-b", "session-b").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let (first_result, second_result) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            first.run_turn("edit left"),
            second.run_turn("edit with earlier read")
        )
    })
    .await
    .expect("gated editing must finish");
    first_result.unwrap();
    second_result.unwrap();
    assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
    let (_, _, first_history) = first.into_parts();
    let (_, _, second_history) = second.into_parts();
    (outputs(&first_history), outputs(&second_history))
}

#[tokio::test]
async fn stale_same_line_conflicts_then_explicit_reread_and_new_patch_continue() {
    let fixture = Fixture::new("left=1\nspacer\nright=1\n");
    let (first, second) = run_pair(&fixture, true).await;
    assert_eq!(
        first[0], second[0],
        "both writers observed the same preimage"
    );
    assert_eq!(first[1]["status"], "applied");
    assert_eq!(second[1]["status"], "failed");
    assert_eq!(second[1]["error"]["code"], "PatchConflict");
    assert_eq!(second[1]["changed_count"], 0);
    assert_eq!(second[1]["turn_diff"], "");
    assert_eq!(second[1]["turn_diff_exact"], true);
    assert_eq!(
        second[2]["lines"][0]["text"], "left=2",
        "failed stale patch preserved the first edit"
    );
    assert_eq!(second[3]["status"], "applied");
    let first_diff = first[2]["diff"].as_str().unwrap();
    let second_diff = second[4]["diff"].as_str().unwrap();
    assert!(first_diff.contains("-left=1\n+left=2"), "{first_diff}");
    assert!(second_diff.contains("-left=2\n+left=3"), "{second_diff}");
    assert!(
        !second_diff.contains("-left=1"),
        "second writer must not claim the first writer's delta"
    );
    assert_eq!(first[2]["scope"]["thread_id"], "writer-a");
    assert_eq!(second[4]["scope"]["thread_id"], "writer-b");
    assert_eq!(first[2]["exact"], true);
    assert_eq!(second[4]["exact"], true);
    assert_eq!(
        std::fs::read_to_string(fixture.0.join("shared.txt")).unwrap(),
        "left=3\nspacer\nright=1\n"
    );
}

#[tokio::test]
async fn nonoverlapping_stale_preimages_can_both_apply_without_a_file_version_lock() {
    let fixture = Fixture::new("left=1\nspacer\nright=1\n");
    let (first, second) = run_pair(&fixture, false).await;
    assert_eq!(first[0], second[0]);
    assert_eq!(first[1]["status"], "applied");
    assert_eq!(second[1]["status"], "applied");
    let second_diff = second[2]["diff"].as_str().unwrap();
    assert!(second_diff.contains("-right=1\n+right=2"), "{second_diff}");
    assert!(!second_diff.contains("+left=2"));
    assert_eq!(first[2]["scope"]["thread_id"], "writer-a");
    assert_eq!(second[2]["scope"]["thread_id"], "writer-b");
    assert_eq!(
        std::fs::read_to_string(fixture.0.join("shared.txt")).unwrap(),
        "left=2\nspacer\nright=2\n"
    );
}

#[tokio::test]
async fn independent_registries_enforce_the_same_host_permission_snapshot() {
    let fixture = Fixture::new("left=1\nspacer\nright=1\n");
    let permissions = PermissionSettings {
        include_temp: false,
        readonly: vec![fixture.0.join("shared.txt")],
        ..Default::default()
    }
    .resolve(&fixture.0, &[])
    .unwrap();
    let runtime = ToolExecutionRuntime::new(2);
    for thread in ["writer-a", "writer-b"] {
        let model = ScriptedModel::from_responses([
            patch(0, "left=1", "left=2"),
            ModelResponse::final_text("permission denied"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            fixture.registry(&permissions),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(thread, "permission-session").unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        agent.run_turn("attempt forbidden edit").await.unwrap();
        let (_, _, history) = agent.into_parts();
        assert_eq!(outputs(&history)[0]["error"]["code"], "AccessDenied");
    }
    assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
    assert_eq!(
        std::fs::read_to_string(fixture.0.join("shared.txt")).unwrap(),
        "left=1\nspacer\nright=1\n"
    );
}
