use super::*;
use crate::tools::{ScriptedTool, ToolResult};
use crate::user_image::PreparedUserImage;
use crate::{RepositoryBinding, ToolCallIntent};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex},
};

fn image() -> PreparedUserImage {
    let mut raw = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut raw, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[1, 2, 3, 255, 4, 5, 6, 255])
            .unwrap();
    }
    PreparedUserImage::prepare(&raw).unwrap()
}
fn input() -> TurnInput {
    TurnInput::with_attachments("visual-input", "inspect current image", vec![image()]).unwrap()
}
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "cba-turn-user-images-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(root.join("repo")).unwrap();
        Self(root)
    }
    fn store(&self) -> JsonlThreadStore {
        JsonlThreadStore::create(
            self.0.join("thread.jsonl"),
            "visual",
            &RepositoryBinding::new(self.0.join("repo")).unwrap(),
        )
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct CaptureModel {
    replies: VecDeque<ModelResponse>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    supported: bool,
}
impl CaptureModel {
    fn new(replies: Vec<ModelResponse>) -> Self {
        Self {
            replies: replies.into(),
            requests: Arc::default(),
            supported: true,
        }
    }
}
impl Model for CaptureModel {
    fn supports_user_images(&self) -> bool {
        self.supported
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        Some(request.encoded_size_bytes() as u64)
    }
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.lock().unwrap().push(request);
        Ok(self.replies.pop_front().expect("unexpected sample"))
    }
}
fn tool() -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("tool-1"),
        "fixture_read",
        "{}",
    ))
}
fn identity() -> SessionIdentity {
    SessionIdentity::new("visual", "session").unwrap()
}
struct CaptureCompactor {
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    fail: bool,
    cancel: Option<TurnCancellation>,
}
impl Compactor for CaptureCompactor {
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        self.requests.lock().unwrap().push(request.clone());
        assert!(!request.has_user_images());
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if self.fail {
            Err(CompactionError::DeadlineExceeded)
        } else {
            Ok("old text summary".into())
        }
    }
}
#[test]
fn explicit_image_input_supports_empty_text_and_rejects_empty_or_excessive() {
    assert_eq!(TurnInput::new("id", ""), Err(TurnInputError::EmptyContent));
    assert!(TurnInput::with_attachments("id", "", vec![image()]).is_ok());
    assert_eq!(
        TurnInput::with_attachments("id", "", vec![]),
        Err(TurnInputError::EmptyContent)
    );
    assert_eq!(
        TurnInput::with_attachments("id", "", vec![image(); 5]),
        Err(TurnInputError::TooManyImages)
    );
    let handle = TurnInputHandle::default();
    let _active = handle.begin(TurnId(1), Some("first"), true, TaskKind::Regular);
    assert_eq!(
        handle.steer(TurnId(1), input()),
        Err(SteerError::ImagesRequireNewTurn)
    );
}

#[tokio::test]
async fn user_images_live_only_in_original_turn_even_for_same_text_and_blob() {
    let fixture = Fixture::new();
    let model = CaptureModel::new(vec![
        tool(),
        ModelResponse::final_text("first"),
        ModelResponse::final_text("second"),
        ModelResponse::final_text("explicit again"),
    ]);
    let captures = model.requests.clone();
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("read result")),
        AgentLimits::new(1, 1_000_000).unwrap(),
        identity(),
    )
    .with_thread_store(fixture.store())
    .unwrap();
    agent
        .run_turn_with_steering(input(), &TurnCancellation::new())
        .await
        .unwrap();
    agent.run_turn("inspect current image").await.unwrap();
    agent
        .run_turn_with_steering(
            TurnInput::with_attachments("second-image", "inspect current image", vec![image()])
                .unwrap(),
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    let captured = captures.lock().unwrap();
    assert_eq!(
        captured
            .iter()
            .map(ModelRequest::has_user_images)
            .collect::<Vec<_>>(),
        [true, true, false, true]
    );
    assert_eq!(captured[3].projected_user_images().count(), 1);
    let image_occurrences = captured[3]
        .history()
        .iter()
        .enumerate()
        .filter(|(_, entry)| matches!(entry, HistoryEntry::UserMessageWithImages { .. }))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    assert_eq!(image_occurrences.len(), 2);
    assert!(captured[3].user_images_at(image_occurrences[0]).is_none());
    assert!(captured[3].user_images_at(image_occurrences[1]).is_some());
}

#[tokio::test]
async fn user_image_auto_compaction_keeps_exact_current_input_without_summarizing_pixels() {
    let fixture = Fixture::new();
    let model = CaptureModel::new(vec![
        tool(),
        ModelResponse::final_text("done"),
        ModelResponse::final_text("next"),
    ]);
    let captures = model.requests.clone();
    let summarized = Arc::default();
    let compactor = CaptureCompactor {
        requests: Arc::clone(&summarized),
        fail: false,
        cancel: None,
    };
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("long tool text".repeat(400))),
        AgentLimits::new(1, 100_000).unwrap(),
        identity(),
    )
    .with_auto_compactor(compactor, 1)
    .unwrap()
    .with_thread_store(fixture.store())
    .unwrap();
    agent
        .run_turn_with_steering(input(), &TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(summarized.lock().unwrap().len(), 1);
    assert!(!summarized.lock().unwrap()[0].history().iter().any(|entry|matches!(entry,HistoryEntry::UserMessageWithImages {content,..} if content=="inspect current image")));
    assert!(captures.lock().unwrap()[1].has_user_images());
    assert!(matches!(
        captures.lock().unwrap()[1].history().first(),
        Some(HistoryEntry::CompactionSummary(_))
    ));
    agent.run_turn("next without reattaching").await.unwrap();
    assert!(!captures.lock().unwrap()[2].has_user_images());
    drop(agent);
    let restored = JsonlThreadStore::open(fixture.0.join("thread.jsonl")).unwrap();
    assert!(
        restored
            .restored_history()
            .entries()
            .iter()
            .any(|entry| matches!(entry, HistoryEntry::UserMessageWithImages { .. }))
    );
    let durable = std::fs::read_to_string(fixture.0.join("thread.jsonl")).unwrap();
    assert!(!durable.contains("base64"));
}

#[tokio::test]
async fn image_compaction_failure_or_cancel_has_no_checkpoint_and_next_text_no_image() {
    for cancel_case in [false, true] {
        let fixture = Fixture::new();
        let model = CaptureModel::new(vec![tool(), ModelResponse::final_text("next")]);
        let captures = model.requests.clone();
        let token = TurnCancellation::new();
        let summarized = Arc::default();
        let compactor = CaptureCompactor {
            requests: Arc::clone(&summarized),
            fail: !cancel_case,
            cancel: cancel_case.then(|| token.clone()),
        };
        let mut agent = Agent::with_tool_executor(
            model,
            ScriptedTool::respond_with(ToolResult::success("large text".repeat(200))),
            AgentLimits::new(1, 100_000).unwrap(),
            identity(),
        )
        .with_auto_compactor(compactor, 1)
        .unwrap()
        .with_thread_store(fixture.store())
        .unwrap();
        assert!(agent.run_turn_with_steering(input(), &token).await.is_err());
        assert_eq!(summarized.lock().unwrap().len(), 1);
        assert!(
            !agent
                .history
                .entries()
                .iter()
                .any(|e| matches!(e, HistoryEntry::CompactionSummary(_)))
        );
        assert!(agent.history.entries().iter().any(|e|matches!(e,HistoryEntry::UserMessageWithImages {content,..} if content=="inspect current image")));
        agent.run_turn("ordinary text").await.unwrap();
        assert!(!captures.lock().unwrap()[1].has_user_images());
        let log = std::fs::read_to_string(fixture.0.join("thread.jsonl")).unwrap();
        assert!(!log.contains("compaction_checkpoint"));
        assert!(!log.contains("base64"));
    }
}

#[tokio::test]
async fn unsupported_or_failed_durable_image_input_cannot_be_sampled() {
    let fixture = Fixture::new();
    let mut model = CaptureModel::new(vec![]);
    model.supported = false;
    let mut agent = Agent::new(model, AgentLimits::new(1, 100_000).unwrap(), identity())
        .with_thread_store(fixture.store())
        .unwrap();
    assert!(matches!(
        agent
            .run_turn_with_steering(input(), &TurnCancellation::new())
            .await,
        Err(TurnError::Model {
            kind: ModelErrorKind::RequestRejected,
            ..
        })
    ));
    assert!(agent.history.entries().is_empty());
    drop(agent);
    let fixture = Fixture::new();
    let mut store = fixture.store();
    store.fail_after_successful_appends(1); // Started durable; UserMessage commit fails.
    let model = CaptureModel::new(vec![]);
    let captures = model.requests.clone();
    let mut agent = Agent::new(model, AgentLimits::new(1, 100_000).unwrap(), identity())
        .with_thread_store(store)
        .unwrap();
    assert!(matches!(
        agent
            .run_turn_with_steering(input(), &TurnCancellation::new())
            .await,
        Err(TurnError::ThreadStore(_))
    ));
    assert!(captures.lock().unwrap().is_empty());
    assert!(agent.history.entries().is_empty());
}

#[tokio::test]
async fn explicit_image_over_context_limit_fails_without_silent_omission() {
    let fixture = Fixture::new();
    let model = CaptureModel::new(vec![]);
    let captures = model.requests.clone();
    let mut agent = Agent::new(model, AgentLimits::new(1, 128).unwrap(), identity())
        .with_thread_store(fixture.store())
        .unwrap();
    assert!(matches!(
        agent
            .run_turn_with_steering(input(), &TurnCancellation::new())
            .await,
        Err(TurnError::ContextLimitExceeded { .. })
    ));
    assert!(captures.lock().unwrap().is_empty());
}

#[tokio::test]
async fn failed_image_staging_stops_future_writes_without_sampling() {
    let fixture = Fixture::new();
    std::fs::write(fixture.0.join("thread.images"), "not a managed directory").unwrap();
    let model = CaptureModel::new(vec![]);
    let captures = model.requests.clone();
    let mut agent = Agent::new(model, AgentLimits::new(1, 100_000).unwrap(), identity())
        .with_thread_store(fixture.store())
        .unwrap();
    assert!(matches!(
        agent
            .run_turn_with_steering(input(), &TurnCancellation::new())
            .await,
        Err(TurnError::ThreadStore(_))
    ));
    assert!(agent.persistence_failed);
    assert!(captures.lock().unwrap().is_empty());
    assert!(agent.history.entries().is_empty());
    let durable = std::fs::read(fixture.0.join("thread.jsonl")).unwrap();
    assert!(
        agent
            .run_turn("do not append over failed input")
            .await
            .is_err()
    );
    assert_eq!(
        std::fs::read(fixture.0.join("thread.jsonl")).unwrap(),
        durable
    );
}
