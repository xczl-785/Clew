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
    image_with_red(1)
}

fn image_with_red(red: u8) -> PreparedUserImage {
    let mut raw = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut raw, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[red, 2, 3, 255, 4, 5, 6, 255])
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
            kind: ModelErrorKind::LocalRejected,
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
async fn failed_image_staging_does_not_sample_and_next_explicit_text_recovers() {
    let fixture = Fixture::new();
    std::fs::write(fixture.0.join("thread.images"), "not a managed directory").unwrap();
    let model = CaptureModel::new(vec![ModelResponse::final_text("recovered text")]);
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
    assert_eq!(
        agent
            .run_turn("continue with text only")
            .await
            .unwrap()
            .content(),
        "recovered text"
    );
    assert!(!agent.persistence_failed);
    let requests = captures.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert!(!requests[0].has_user_images());
    assert!(
        !requests[0]
            .history()
            .iter()
            .any(|entry| matches!(entry, HistoryEntry::UserMessageWithImages { .. }))
    );
}

// The combined case is distinct from ordinary auto-compaction: the old provider
// does not get either image's pixels or the unexamined current user's text.
#[tokio::test]
async fn downshift_with_old_and_new_user_images_keeps_only_current_live_pixels() {
    use crate::{ModelProtocol, ReasoningPolicy, SampledModelContext};
    use std::time::Duration;

    const OLD_INPUT: &str = "old visual input";
    const OLD_ANSWER: &str = "old visual analysis";
    const NEW_INPUT: &str = "new visual input";
    const SUMMARY: &str = "old textual summary";

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Route {
        Original,
        PriorSummary,
        Target,
        Recovery,
    }

    #[derive(Clone)]
    struct WindowModel {
        route: Route,
        captures: Arc<Mutex<Vec<(Route, ModelRequest)>>>,
        fail_summary: bool,
    }

    impl Model for WindowModel {
        fn supports_user_images(&self) -> bool {
            true
        }
        fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
            let old = request.history().iter().any(
                |item| matches!(item, HistoryEntry::AssistantMessage(text) if text == OLD_ANSWER),
            );
            // Previous history plus the current image, rather than just old
            // history or only the new image, crosses the smaller hard budget.
            Some(100 + u64::from(old) * 800 + u64::from(request.has_user_images()) * 200)
        }
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.captures.lock().unwrap().push((self.route, request));
            match self.route {
                Route::Original => Ok(ModelResponse::final_text(OLD_ANSWER)),
                Route::PriorSummary if self.fail_summary => Err(ModelError::new(
                    ModelErrorKind::Unavailable,
                    "isolated prior summary failure",
                )),
                Route::PriorSummary => Ok(ModelResponse::final_text(SUMMARY)),
                Route::Target => Ok(ModelResponse::final_text("target answer")),
                Route::Recovery => Ok(ModelResponse::final_text("later text answer")),
            }
        }
    }
    fn limits(capacity: u64) -> AgentLimits {
        AgentLimits::new(1, 100_000)
            .unwrap()
            .with_token_context(TokenContextPolicy::new(capacity + 100, 100, capacity).unwrap())
    }
    fn sampled(profile: &str, input_capacity: u64) -> SampledModelContext {
        SampledModelContext {
            model: crate::subagent_catalog::SavedModelIdentity {
                profile_name: profile.into(),
                service_id: profile.into(),
                model: format!("{profile}-model"),
                protocol: ModelProtocol::Responses,
                reasoning: ReasoningPolicy::ServiceDefault,
            },
            input_capacity,
        }
    }

    for fail_summary in [false, true] {
        let fixture = Fixture::new();
        let captures = Arc::new(Mutex::new(Vec::new()));
        let model = |route| WindowModel {
            route,
            captures: captures.clone(),
            fail_summary,
        };
        let old_image = image();
        let new_image = image_with_red(17);
        let mut original = Agent::new(model(Route::Original), limits(5_000), identity())
            .with_downshift_source(
                || sampled("old", 5_000),
                |_, _| panic!("no downshift on initial model"),
            )
            .with_thread_store(fixture.store())
            .unwrap();
        original
            .run_turn_with_steering(
                TurnInput::with_attachments("old-image", OLD_INPUT, vec![old_image.clone()])
                    .unwrap(),
                &TurnCancellation::new(),
            )
            .await
            .unwrap();
        drop(original);

        let path = fixture.0.join("thread.jsonl");
        let summary_model = model(Route::PriorSummary);
        let mut target = Agent::new(model(Route::Target), limits(1_000), identity())
            .with_downshift_source(
                || sampled("target", 1_000),
                move |previous, capacity| {
                    assert_eq!(previous, &sampled("old", 5_000));
                    assert_eq!(capacity, 1_000);
                    Some(DownshiftSource {
                        model: summary_model.clone(),
                        identity: crate::usage::UsageModelIdentity {
                            service: previous.model.service_id.clone(),
                            model: previous.model.model.clone(),
                        },
                        input_capacity: previous.input_capacity,
                        deadline: Duration::from_secs(2),
                    })
                },
            )
            .with_thread_store(JsonlThreadStore::open(&path).unwrap())
            .unwrap();
        let result = target
            .run_turn_with_steering(
                TurnInput::with_attachments("new-image", NEW_INPUT, vec![new_image.clone()])
                    .unwrap(),
                &TurnCancellation::new(),
            )
            .await;
        if fail_summary {
            assert!(matches!(result, Err(TurnError::CompactionFailed { .. })));
        } else {
            assert_eq!(result.unwrap().content(), "target answer");
        }
        drop(target);

        {
            let calls = captures.lock().unwrap();
            let expected = if fail_summary {
                vec![Route::Original, Route::PriorSummary]
            } else {
                vec![Route::Original, Route::PriorSummary, Route::Target]
            };
            assert_eq!(
                calls.iter().map(|(route, _)| *route).collect::<Vec<_>>(),
                expected
            );
            assert_eq!(
                calls[0].1.projected_user_images().collect::<Vec<_>>(),
                [&old_image]
            );
            let request = &calls[1].1;
            assert!(!request.has_user_images());
            assert!(request.history().iter().any(
                |item| matches!(item, HistoryEntry::UserMessageWithImages { content, .. } if content == OLD_INPUT),
            ));
            assert!(!request.history().iter().any(
                |item| matches!(item, HistoryEntry::UserMessageWithImages { content, .. } if content == NEW_INPUT),
            ));
            let prior_body = crate::model::fixed_responses_test_body(request);
            assert!(prior_body.to_string().contains(OLD_INPUT));
            assert!(!prior_body.to_string().contains(NEW_INPUT));
            assert!(!prior_body.to_string().contains("input_image"));
            assert!(!prior_body.to_string().contains("data:image/"));
            if !fail_summary {
                let target_request = &calls[2].1;
                let target_body = crate::model::fixed_responses_test_body(target_request);
                let pixels = target_body["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|item| item["role"] == "user")
                    .filter_map(|item| item["content"].as_array())
                    .flatten()
                    .filter(|part| part["type"] == "input_image")
                    .map(|part| part["image_url"].as_str().unwrap())
                    .collect::<Vec<_>>();
                assert_eq!(pixels, [new_image.data_url()]);
                assert!(!target_body.to_string().contains(&old_image.data_url()));
                assert_eq!(
                    target_request.projected_user_images().collect::<Vec<_>>(),
                    [&new_image]
                );
                assert_eq!(target_request.history().iter().filter(
                    |item| matches!(item, HistoryEntry::UserMessageWithImages { content, .. } if content == NEW_INPUT),
                ).count(), 1);
                assert!(target_request.history().iter().any(
                    |item| matches!(item, HistoryEntry::CompactionSummary(text) if text == SUMMARY),
                ));
            }
        }

        let reopened = JsonlThreadStore::open(&path).unwrap();
        let retained = reopened.restored_history().entries();
        assert!(
            retained
                .iter()
                .any(|item| matches!(item, HistoryEntry::UserMessageWithImages {
            content, attachments,
        } if content == NEW_INPUT && attachments == &[new_image.reference().clone()]))
        );
        assert_eq!(retained.iter().any(
            |item| matches!(item, HistoryEntry::UserMessageWithImages { content, .. } if content == OLD_INPUT),
        ), fail_summary);
        let durable = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            durable
                .matches(r#""model_context":"pre_sampling_downshift""#)
                .count(),
            usize::from(!fail_summary)
        );
        assert!(!durable.contains("data:image"));
        let mut recovery = Agent::new(model(Route::Recovery), limits(5_000), identity())
            .with_thread_store(reopened)
            .unwrap();
        assert_eq!(
            recovery
                .run_turn("text after reopening")
                .await
                .unwrap()
                .content(),
            "later text answer"
        );
        assert!(!captures.lock().unwrap().last().unwrap().1.has_user_images());
    }
}

#[tokio::test]
async fn image_steer_keeps_each_input_in_next_safe_request_and_compaction() {
    struct SteeredModel {
        captures: Arc<Mutex<Vec<ModelRequest>>>,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }
    impl Model for SteeredModel {
        fn supports_user_images(&self) -> bool {
            true
        }
        fn estimate_request_tokens(&self, r: &ModelRequest) -> Option<u64> {
            Some(r.encoded_size_bytes() as u64)
        }
        async fn sample(&mut self, r: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.captures.lock().unwrap().push(r);
            if self.captures.lock().unwrap().len() == 1 {
                self.entered.notify_one();
                self.release.notified().await;
                Ok(tool())
            } else {
                Ok(ModelResponse::final_text("done"))
            }
        }
    }
    let fixture = Fixture::new();
    let captures = Arc::default();
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let summarized = Arc::default();
    let mut agent = Agent::with_tool_executor(
        SteeredModel {
            captures: Arc::clone(&captures),
            entered: entered.clone(),
            release: release.clone(),
        },
        ScriptedTool::respond_with(ToolResult::success("long tool text".repeat(400))),
        AgentLimits::new(1, 100_000).unwrap(),
        identity(),
    )
    .with_auto_compactor(
        CaptureCompactor {
            requests: Arc::clone(&summarized),
            fail: false,
            cancel: None,
        },
        1,
    )
    .unwrap()
    .with_thread_store(fixture.store())
    .unwrap();
    let steer = agent.turn_input_handle();
    let token = TurnCancellation::new();
    let running = agent.run_turn_with_steering(input(), &token);
    let insert = async {
        entered.notified().await;
        let turn = steer.active_turn_id().unwrap();
        assert_eq!(
            steer.steer(
                turn,
                TurnInput::with_attachments("pure-image", "", vec![image_with_red(20)]).unwrap()
            ),
            Ok(turn)
        );
        assert_eq!(
            steer.steer(
                turn,
                TurnInput::with_attachments("mixed", "compare", vec![image_with_red(30)]).unwrap()
            ),
            Ok(turn)
        );
        assert_eq!(
            steer.steer(turn, TurnInput::new("text", "also explain").unwrap()),
            Ok(turn)
        );
        release.notify_one();
    };
    let (result, ()) = tokio::join!(running, insert);
    result.unwrap();
    let requests = captures.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].projected_user_images().count(), 1);
    assert_eq!(requests[1].projected_user_images().count(), 3);
    for (text, red) in [("inspect current image", 1), ("", 20), ("compare", 30)] {
        let index = requests[1]
            .history()
            .iter()
            .position(
                |e| matches!(e,HistoryEntry::UserMessageWithImages{content,..} if content==text),
            )
            .unwrap();
        assert_eq!(
            requests[1].user_images_at(index).unwrap(),
            [image_with_red(red)]
        );
    }
    assert_eq!(summarized.lock().unwrap().len(), 1);
    assert!(
        !summarized.lock().unwrap()[0]
            .history()
            .iter()
            .any(|e| matches!(e, HistoryEntry::UserMessageWithImages { .. }))
    );
    drop(requests);
    drop(agent);
    let restored = JsonlThreadStore::open(fixture.0.join("thread.jsonl")).unwrap();
    assert_eq!(
        restored
            .restored_history()
            .entries()
            .iter()
            .filter(|e| matches!(e, HistoryEntry::UserMessageWithImages { .. }))
            .count(),
        3
    );
    let log = std::fs::read_to_string(fixture.0.join("thread.jsonl")).unwrap();
    assert_eq!(log.matches("image_user_message_submitted").count(), 3);
    assert!(!log.contains("base64"));
}

#[test]
fn image_steer_admission_checks_turn_capability_and_duplicate_before_consumption() {
    let handle = TurnInputHandle::default();
    assert_eq!(
        handle.steer(TurnId(1), input()),
        Err(SteerError::NoActiveTurn)
    );
    {
        let _active = handle.begin(
            TurnId(1),
            Some("initial"),
            true,
            TaskKind::Regular,
            false,
            &[],
        );
        assert!(matches!(
            handle.steer(TurnId(2), input()),
            Err(SteerError::ExpectedTurnMismatch { .. })
        ));
        assert_eq!(
            handle.steer(TurnId(1), input()),
            Err(SteerError::ImagesUnsupported)
        );
        assert!(!handle.has_pending_input());
    }
    let active = handle.begin(
        TurnId(2),
        Some("initial"),
        true,
        TaskKind::Regular,
        true,
        &[],
    );
    assert_eq!(handle.steer(TurnId(2), input()), Ok(TurnId(2)));
    assert_eq!(
        handle.steer(TurnId(2), input()),
        Err(SteerError::DuplicateInput)
    );
    assert_eq!(active.take_pending(), vec![input()]);
}

#[tokio::test]
async fn cancelled_unrecorded_image_steer_is_not_sampled_committed_or_replayed() {
    struct CancelModel {
        handle: TurnInputHandle,
        token: TurnCancellation,
        requests: Arc<Mutex<Vec<ModelRequest>>>,
    }
    impl Model for CancelModel {
        fn supports_user_images(&self) -> bool {
            true
        }
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.requests.lock().unwrap().push(request);
            if self.requests.lock().unwrap().len() == 1 {
                self.handle
                    .steer(self.handle.active_turn_id().unwrap(), input())
                    .unwrap();
                self.token.cancel();
                std::future::pending().await
            } else {
                Ok(ModelResponse::final_text("next"))
            }
        }
    }
    let fixture = Fixture::new();
    let token = TurnCancellation::new();
    let requests = Arc::default();
    let mut agent = Agent::new(
        CancelModel {
            handle: TurnInputHandle::default(),
            token: token.clone(),
            requests: Arc::clone(&requests),
        },
        AgentLimits::new(1, 100_000).unwrap(),
        identity(),
    )
    .with_thread_store(fixture.store())
    .unwrap();
    agent.model.handle = agent.turn_input_handle();
    assert!(matches!(
        agent
            .run_turn_with_steering(TurnInput::new("first", "start").unwrap(), &token)
            .await,
        Err(TurnError::Cancelled)
    ));
    agent.run_turn("next text").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert!(
        requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| !request.has_user_images())
    );
    drop(agent);
    let log = std::fs::read_to_string(fixture.0.join("thread.jsonl")).unwrap();
    assert_eq!(log.matches("image_user_message_submitted").count(), 0);
    assert!(JsonlThreadStore::open(fixture.0.join("thread.jsonl")).is_ok());
}

#[tokio::test]
async fn image_steer_during_compaction_keeps_new_and_rebased_occurrences_separate() {
    struct InsertDuringSummary(TurnInputHandle);
    impl Compactor for InsertDuringSummary {
        async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
            assert!(!request.has_user_images());
            self.0
                .steer(
                    self.0.active_turn_id().unwrap(),
                    TurnInput::with_attachments(
                        "during-summary",
                        "same text",
                        vec![image_with_red(22)],
                    )
                    .unwrap(),
                )
                .unwrap();
            Ok("summary".into())
        }
    }
    let fixture = Fixture::new();
    let model = CaptureModel::new(vec![tool(), ModelResponse::final_text("done")]);
    let captures = model.requests.clone();
    let agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("large result".repeat(500))),
        AgentLimits::new(1, 100_000).unwrap(),
        identity(),
    );
    let steer = agent.turn_input_handle();
    let mut agent = agent
        .with_auto_compactor(InsertDuringSummary(steer), 1)
        .unwrap()
        .with_thread_store(fixture.store())
        .unwrap();
    agent
        .run_turn_with_steering(
            TurnInput::with_attachments("initial-image", "same text", vec![image_with_red(11)])
                .unwrap(),
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    let requests = captures.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let images = requests[1]
        .history()
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            matches!(entry, HistoryEntry::UserMessageWithImages { .. })
                .then(|| requests[1].user_images_at(index).unwrap().to_vec())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        images,
        vec![vec![image_with_red(11)], vec![image_with_red(22)]]
    );
    drop(requests);
    drop(agent);
    assert!(JsonlThreadStore::open(fixture.0.join("thread.jsonl")).is_ok());
    assert_eq!(
        std::fs::read_to_string(fixture.0.join("thread.jsonl"))
            .unwrap()
            .matches("image_user_message_submitted")
            .count(),
        2
    );
}

#[tokio::test]
async fn image_steer_turn_budget_counts_initial_and_pending_but_resets_next_turn() {
    struct BudgetModel {
        handle: TurnInputHandle,
        captures: Arc<Mutex<Vec<ModelRequest>>>,
    }
    impl Model for BudgetModel {
        fn supports_user_images(&self) -> bool {
            true
        }
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.captures.lock().unwrap().push(request);
            if self.captures.lock().unwrap().len() == 1 {
                let turn = self.handle.active_turn_id().unwrap();
                self.handle
                    .steer(
                        turn,
                        TurnInput::with_attachments("three-more", "three", vec![image(); 3])
                            .unwrap(),
                    )
                    .unwrap();
                let fifth = self.handle.steer(
                    turn,
                    TurnInput::with_attachments("rejected-id", "fifth", vec![image()]).unwrap(),
                );
                assert_eq!(
                    fifth,
                    Err(SteerError::TurnImageBudgetExceeded),
                    "initial + 3 pending images must exhaust this Turn budget"
                );
                // A rejected image does not claim the id or stop ordinary text.
                self.handle
                    .steer(
                        turn,
                        TurnInput::new("rejected-id", "keep working with text").unwrap(),
                    )
                    .unwrap();
            }
            Ok(ModelResponse::final_text("done"))
        }
    }
    let fixture = Fixture::new();
    let captures = Arc::default();
    let mut agent = Agent::new(
        BudgetModel {
            handle: TurnInputHandle::default(),
            captures: Arc::clone(&captures),
        },
        AgentLimits::new(1, 1_000_000).unwrap(),
        identity(),
    )
    .with_thread_store(fixture.store())
    .unwrap();
    agent.model.handle = agent.turn_input_handle();
    agent
        .run_turn_with_steering(input(), &TurnCancellation::new())
        .await
        .unwrap();
    agent
        .run_turn_with_steering(
            TurnInput::with_attachments("next-four", "next", vec![image(); 4]).unwrap(),
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    let requests = captures.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .map(|r| r.projected_user_images().count())
            .collect::<Vec<_>>(),
        [1, 4, 4]
    );
    assert!(
        requests[1]
            .history()
            .iter()
            .any(|e| matches!(e,HistoryEntry::UserMessage(text) if text=="keep working with text"))
    );
}

#[tokio::test]
async fn explicit_input_rejection_compacts_once_even_after_transport_retry() {
    struct Interrupted(VecDeque<Result<ModelResponse, ModelError>>);
    impl Model for Interrupted {
        fn supports_user_images(&self) -> bool {
            true
        }
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            assert!(request.has_user_images());
            self.0.pop_front().expect("no extra attempts")
        }
    }
    for uncertain in [false, true] {
        let fixture = Fixture::new();
        let mut replies = VecDeque::from([Ok(tool())]);
        if uncertain {
            replies.push_back(Err(ModelError::transient(
                ModelErrorKind::Unavailable,
                "transport",
            )));
        }
        replies.push_back(Err(ModelError::input_overflow()));
        replies.push_back(Ok(ModelResponse::final_text("done")));
        let summarized = Arc::default();
        let mut agent = Agent::with_tool_executor(
            Interrupted(replies),
            ScriptedTool::respond_with(ToolResult::success("old data".repeat(800))),
            AgentLimits::new(1, 100_000).unwrap(),
            identity(),
        )
        .with_auto_compactor(
            CaptureCompactor {
                requests: Arc::clone(&summarized),
                fail: false,
                cancel: None,
            },
            99_000,
        )
        .unwrap()
        .with_thread_store(fixture.store())
        .unwrap()
        .with_model_request_timing(
            ModelRequestTiming::new(
                std::time::Duration::from_secs(1),
                std::time::Duration::from_secs(10),
            )
            .unwrap(),
        )
        .with_model_retry_policy(
            ModelRetryPolicy::new(2, std::time::Duration::from_millis(1)).unwrap(),
        )
        .unwrap();
        let result = agent
            .run_turn_with_steering(input(), &TurnCancellation::new())
            .await;
        assert_eq!(result.unwrap().content(), "done");
        let summarized = summarized.lock().unwrap();
        assert_eq!(summarized.len(), 1);
        assert!(
            summarized[0]
                .history()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
        );
        assert!(agent.model.0.is_empty());
    }
}
