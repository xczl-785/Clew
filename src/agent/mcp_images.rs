//! Private typed companions to this Turn's durably recorded tool outputs.
use super::*;
use crate::mcp::image::{MAX_OUTPUT_PNG_BYTES, VerifiedMcpImage};
use std::collections::HashMap;

const MAX_TURN_IMAGES: usize = 16;
// Admit a full two-image MCP result; the model request still has its own byte/token budget.
const MAX_TURN_PNG_BYTES: usize = 2 * MAX_OUTPUT_PNG_BYTES;

pub(super) struct McpTurnImages {
    enabled: bool,
    images: HashMap<CallId, Vec<VerifiedMcpImage>>,
    admitted: usize,
    admitted_bytes: usize,
}

impl McpTurnImages {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            images: HashMap::new(),
            admitted: 0,
            admitted_bytes: 0,
        }
    }

    /// Called only after successful durable output commit and while uncancelled.
    pub(super) fn admit_committed(&mut self, call_id: CallId, images: &[VerifiedMcpImage]) {
        if !self.enabled || self.images.contains_key(&call_id) {
            return;
        }
        // Protocol owns its per-tool/per-resource caps; repeat the broad
        // per-result guard here so transfer cannot bypass the Turn budget.
        for image in images.iter().take(2) {
            let byte_count = image.png_len();
            if byte_count > MAX_OUTPUT_PNG_BYTES
                || self.admitted == MAX_TURN_IMAGES
                || self.admitted_bytes + byte_count > MAX_TURN_PNG_BYTES
            {
                break;
            }
            self.images.entry(call_id).or_default().push(image.clone());
            self.admitted += 1;
            self.admitted_bytes += byte_count;
        }
    }

    pub(super) fn discard_attachments(&mut self) {
        self.images.clear();
        // Still the same Turn: do not reset the admission budget.
    }
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    pub fn supports_tool_images(&self) -> bool {
        self.model.capabilities().tool_images
    }

    /// Optional media cannot make an otherwise usable text request hit a hard
    /// limit or enter compaction. Fall back to the durable portable text.
    pub(super) fn mcp_image_request(
        &self,
        plain: &PreparedModelRequest,
        plain_estimate: Option<u64>,
        completed_steps: u64,
        just_compacted: bool,
        images: &McpTurnImages,
    ) -> Option<PreparedModelRequest> {
        if images.images.is_empty() || !self.model.capabilities().tool_images {
            return None;
        }
        let request = plain.request.clone().with_mcp_images(images.images.clone());
        let encoded_bytes = request.encoded_size_bytes();
        if encoded_bytes > self.limits.max_model_request_bytes() {
            return None;
        }
        let image_estimate = self.model.estimate_request_tokens(&request);
        let estimated_tokens = match (image_estimate, plain_estimate, plain.estimated_tokens) {
            (Some(with_images), Some(text), Some(text_hybrid)) => {
                // Only the plain-text sample calibrated this anchor. Add the
                // conservative image delta for this request, never in reverse.
                Some(with_images.max(text_hybrid.saturating_add(with_images.saturating_sub(text))))
            }
            (estimate, _, _) => estimate,
        };
        if self.limits.token_context.is_some_and(|policy| {
            // A known token capacity needs a bound on the media estimate.
            estimated_tokens.is_none_or(|tokens| tokens > policy.input_capacity())
        }) || self.should_auto_compact(
            completed_steps,
            just_compacted,
            encoded_bytes,
            estimated_tokens,
        ) {
            return None;
        }
        Some(PreparedModelRequest {
            request,
            world_state: plain.world_state.clone(),
            encoded_bytes,
            estimated_tokens,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolCallIntent;
    use crate::tools::{ScriptedTool, ToolResult};
    use std::{
        collections::VecDeque,
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z1D/HwAF/gJ+XplHqgAAAABJRU5ErkJggg==";
    const PORTABLE: &str = r#"{"image_summary":{"verified_pngs":1,"omitted_images":0}}"#;

    fn image() -> VerifiedMcpImage {
        VerifiedMcpImage::from_mcp("image/png", PNG).unwrap()
    }

    fn image_result() -> ToolResult {
        ToolResult::success(PORTABLE).with_mcp_images(vec![image()])
    }

    fn identity(session: &str) -> SessionIdentity {
        SessionIdentity::new("mcp-image-thread", session).unwrap()
    }

    struct FixtureRoot(PathBuf);

    impl Drop for FixtureRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn persistent_fixture() -> (FixtureRoot, JsonlThreadStore) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cba-mcp-turn-images-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&root).unwrap();
        let root = FixtureRoot(root);
        let repo = root.0.join("repo");
        fs::create_dir(&repo).unwrap();
        let repo = crate::RepositoryBinding::new(repo).unwrap();
        let store =
            JsonlThreadStore::create(root.0.join("thread.jsonl"), "mcp-image-thread", &repo)
                .unwrap();
        (root, store)
    }

    fn tool_call() -> ModelResponse {
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("image-provider-call"),
            "mcp__fixture__screenshot",
            "{}",
        ))
    }

    struct FixtureModel {
        remaining: VecDeque<(ModelResponse, Option<u64>)>,
        captures: Vec<(Option<CallId>, usize)>,
        durable_path: Option<PathBuf>,
        expected_image: VerifiedMcpImage,
    }

    impl FixtureModel {
        fn new(
            path: Option<PathBuf>,
            samples: impl IntoIterator<Item = (ModelResponse, Option<u64>)>,
        ) -> Self {
            Self {
                remaining: samples.into_iter().collect(),
                captures: Vec::new(),
                durable_path: path,
                expected_image: image(),
            }
        }

        fn reply(&mut self, request: ModelRequest) -> ModelSample {
            let images = request.mcp_images();
            let call_id = images.keys().next().copied();
            if let Some(call_id) = call_id {
                assert_eq!(images.len(), 1);
                assert_eq!(images[&call_id], [self.expected_image.clone()]);
                assert!(
                    request.history().iter().any(|entry| {
                        matches!(entry, HistoryEntry::FunctionCallOutput(output)
                            if output.call_id() == call_id && output.content() == PORTABLE)
                    }),
                    "typed data must belong to the exact successful output"
                );
                let durable = fs::read_to_string(self.durable_path.as_ref().unwrap()).unwrap();
                assert!(durable.lines().any(|line| {
                    let row: serde_json::Value = serde_json::from_str(line).unwrap();
                    row["event"] == "function_call_output"
                        && row["call_id"] == call_id.value()
                        && row["content"] == PORTABLE
                }));
                assert_no_png(&durable);
            }
            let text_bytes = request.with_mcp_images(HashMap::new()).encoded_size_bytes();
            self.captures.push((call_id, text_bytes));
            let (response, input) = self
                .remaining
                .pop_front()
                .expect("unexpected model request");
            ModelSample::new(response, input.map(|tokens| TokenUsage::new(tokens, 5)))
        }
    }

    impl Model for FixtureModel {
        fn supports_tool_images(&self) -> bool {
            true
        }

        fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
            Some(if request.has_mcp_images() { 180 } else { 100 })
        }

        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(self.reply(request).into_parts().0)
        }

        async fn sample_with_usage(
            &mut self,
            request: ModelRequest,
        ) -> Result<ModelSample, ModelError> {
            Ok(self.reply(request))
        }
    }

    fn assert_no_png(projected: &str) {
        assert!(!projected.contains("data:image"));
        assert!(!projected.contains("iVBORw0KGgo"));
    }

    #[tokio::test]
    async fn durable_image_is_bound_to_its_call_only_in_this_turn_and_usage_stays_real() {
        let (_root, store) = persistent_fixture();
        let path = store.path().to_owned();
        let limits = AgentLimits::new(1, 1024 * 1024)
            .unwrap()
            .with_token_context(TokenContextPolicy::new(500, 10, 400).unwrap());
        let model = FixtureModel::new(
            Some(path.clone()),
            [
                (tool_call(), Some(110)),
                (ModelResponse::final_text("image read"), Some(350)),
                (ModelResponse::final_text("next turn"), Some(120)),
            ],
        );
        let mut agent = Agent::with_tool_executor(
            model,
            ScriptedTool::respond_with(image_result()),
            limits,
            identity("first"),
        )
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            agent.run_turn("view image").await.unwrap().content(),
            "image read"
        );
        assert_eq!(agent.token_anchor, Some((110, 100)));
        let measured = |agent: &Agent<FixtureModel, ScriptedTool>| {
            agent
                .trace_records()
                .iter()
                .filter_map(|trace| match trace.event() {
                    TraceEvent::ContextTokensMeasured { tokens, .. } => Some(*tokens),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(measured(&agent), [100, 190]);
        assert_eq!(
            agent.run_turn("follow-up").await.unwrap().content(),
            "next turn"
        );
        assert_eq!(measured(&agent), [110]);
        assert_eq!(
            agent
                .model
                .captures
                .iter()
                .map(|capture| capture.0)
                .collect::<Vec<_>>(),
            [None, Some(CallId::new(1)), None]
        );
        assert_eq!(agent.restored_session_view().usage.input_tokens, 580);
        assert_no_png(&format!("{:?}", agent.restored_session_view()));
        drop(agent);

        let store = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(store.usage_snapshot().input_tokens, 580);
        let mut reopened = Agent::new(
            FixtureModel::new(
                Some(path.clone()),
                [(ModelResponse::final_text("reopened"), None)],
            ),
            limits,
            identity("reopened"),
        )
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            reopened.run_turn("after restart").await.unwrap().content(),
            "reopened"
        );
        assert_eq!(reopened.model.captures[0].0, None);
        assert_no_png(&fs::read_to_string(path).unwrap());
    }

    #[tokio::test]
    async fn uncommitted_image_never_reaches_model_and_ephemeral_agent_does_not_attach() {
        let (_root, mut store) = persistent_fixture();
        let path = store.path().to_owned();
        // TurnStarted, UserMessage, FunctionCallBatch succeed; output fails.
        store.fail_after_successful_appends(3);
        let limits = AgentLimits::new(1, 1024 * 1024).unwrap();
        let mut agent = Agent::with_tool_executor(
            FixtureModel::new(Some(path.clone()), [(tool_call(), None)]),
            ScriptedTool::respond_with(image_result()),
            limits,
            identity("failure"),
        )
        .with_thread_store(store)
        .unwrap();

        assert!(matches!(
            agent.run_turn("failed output").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert_eq!(agent.model.captures.len(), 1);
        assert!(agent.tool_executor.received_invocations().len() == 1);
        assert!(
            !agent
                .history
                .entries()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
        );
        drop(agent);
        let mut reopened = Agent::new(
            FixtureModel::new(
                Some(path.clone()),
                [(ModelResponse::final_text("safe"), None)],
            ),
            limits,
            identity("after-failure"),
        )
        .with_thread_store(JsonlThreadStore::open(path).unwrap())
        .unwrap();
        reopened.run_turn("recover").await.unwrap();
        assert_eq!(reopened.model.captures[0].0, None);

        let mut ephemeral = Agent::with_tool_executor(
            FixtureModel::new(
                None,
                [
                    (tool_call(), None),
                    (ModelResponse::final_text("text only"), None),
                ],
            ),
            ScriptedTool::respond_with(image_result()),
            limits,
            identity("ephemeral"),
        );
        ephemeral.run_turn("no durable recorder").await.unwrap();
        assert!(
            ephemeral
                .model
                .captures
                .iter()
                .all(|capture| capture.0.is_none())
        );
    }

    #[tokio::test]
    async fn cancelled_ready_result_records_portable_text_but_never_projects_image() {
        struct CancelOnOutput(TurnCancellation);
        impl RunObserver for CancelOnOutput {
            fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
                if let RunObservation::ToolOutput { content, .. } = event {
                    assert_eq!(content, PORTABLE);
                    self.0.cancel();
                }
                Ok(())
            }
        }

        let (_root, store) = persistent_fixture();
        let path = store.path().to_owned();
        let cancellation = TurnCancellation::new();
        let mut agent = Agent::with_tool_executor(
            FixtureModel::new(
                Some(path.clone()),
                [
                    (tool_call(), None),
                    (ModelResponse::final_text("new turn"), None),
                ],
            ),
            ScriptedTool::respond_with(image_result()),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            identity("cancel-ready"),
        )
        .with_thread_store(store)
        .unwrap()
        .with_run_observer(CancelOnOutput(cancellation.clone()));
        assert_eq!(
            agent
                .run_turn_with_cancellation("cancel", &cancellation)
                .await,
            Err(TurnError::Cancelled)
        );
        assert_eq!(agent.model.captures.len(), 1);
        assert!(agent.history.entries().iter().any(|entry| {
            matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.content() == PORTABLE)
        }));
        agent.run_turn("new turn").await.unwrap();
        assert!(
            agent
                .model
                .captures
                .iter()
                .all(|capture| capture.0.is_none())
        );
        assert_no_png(&fs::read_to_string(path).unwrap());
    }

    async fn budget_run(limits: AgentLimits) -> (Vec<(Option<CallId>, usize)>, bool) {
        let (_root, store) = persistent_fixture();
        let path = store.path().to_owned();
        let mut agent = Agent::with_tool_executor(
            FixtureModel::new(
                Some(path),
                [
                    (tool_call(), None),
                    (ModelResponse::final_text("answer"), None),
                ],
            ),
            ScriptedTool::respond_with(image_result()),
            limits,
            identity("budget"),
        )
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            agent.run_turn("view image").await.unwrap().content(),
            "answer"
        );
        let compacted = agent.trace_records().iter().any(|trace| {
            matches!(
                trace.event(),
                TraceEvent::CompactionStarted { .. }
                    | TraceEvent::ContextLimitReached { .. }
                    | TraceEvent::ContextTokenLimitReached { .. }
            )
        });
        (agent.model.captures, compacted)
    }

    #[tokio::test]
    async fn image_does_not_force_compaction_or_fail_at_byte_or_token_boundaries() {
        let ample = AgentLimits::new(1, 1024 * 1024).unwrap();
        let (reference, _) = budget_run(ample).await;
        let (sample, text_bytes) = reference[1];
        assert_eq!(sample, Some(CallId::new(1)));
        let cases = [
            AgentLimits::new(1, text_bytes).unwrap(),
            ample.with_auto_compact_threshold(text_bytes + 1).unwrap(),
            ample.with_token_context(TokenContextPolicy::new(170, 10, 150).unwrap()),
            ample.with_token_context(TokenContextPolicy::new(300, 10, 150).unwrap()),
        ];
        for limits in cases {
            let (samples, changed_context) = budget_run(limits).await;
            assert_eq!(samples[1], (None, text_bytes));
            assert!(!changed_context);
        }
    }

    #[tokio::test]
    async fn multi_megabyte_image_reaches_the_next_model_request_after_durable_commit() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let mut state = 0x12345678_u32;
        let pixels: Vec<u8> = (0..1024 * 1024 * 3)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1024, 1024);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&pixels)
                .unwrap();
        }
        let large = VerifiedMcpImage::from_mcp("image/png", &STANDARD.encode(bytes)).unwrap();
        assert!(large.png_len() > 2 * 1024 * 1024);
        let (_root, store) = persistent_fixture();
        let mut model = FixtureModel::new(
            Some(store.path().to_owned()),
            [
                (tool_call(), Some(110)),
                (ModelResponse::final_text("large image read"), Some(350)),
            ],
        );
        model.expected_image = large.clone();
        // Match the shipped application request-size safety limit.
        let limits = AgentLimits::new(1, 16 * 1024 * 1024).unwrap();
        let mut agent = Agent::with_tool_executor(
            model,
            ScriptedTool::respond_with(ToolResult::success(PORTABLE).with_mcp_images(vec![large])),
            limits,
            identity("large-image"),
        )
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            agent.run_turn("view large image").await.unwrap().content(),
            "large image read"
        );
        assert_eq!(agent.model.captures[1].0, Some(CallId::new(1)));
    }

    #[test]
    fn discarded_attachments_do_not_reset_the_turn_budget() {
        let mut images = McpTurnImages::new(true);
        let image = image();
        let excessive = [image.clone(), image.clone(), image.clone()];
        images.admit_committed(CallId::new(1), &excessive);
        assert_eq!(images.images[&CallId::new(1)].len(), 2);
        images.discard_attachments();
        for id in 2..=9 {
            images.admit_committed(CallId::new(id), &excessive);
        }
        assert_eq!(images.admitted, MAX_TURN_IMAGES);
        assert_eq!(images.images.len(), (MAX_TURN_IMAGES - 2) / 2);
        assert_eq!(images.images[&CallId::new(2)].len(), 2);
        assert!(!images.images.contains_key(&CallId::new(9)));
    }
}
