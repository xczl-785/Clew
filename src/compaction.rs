use crate::history::HistoryEntry;
use crate::model::{Model, ModelError, ModelRequest, ModelResponse, TokenUsage};

pub const CODEX_COMPACTION_PROMPT: &str = include_str!("prompts/compact.md");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactionError {
    Model(ModelError),
    DeadlineExceeded,
    Failed(String),
    EmptyReplacement,
}

/// One completed compaction call. Usage, when reported, is independent of whether
/// its text is a valid checkpoint candidate.
pub struct CompactionSample {
    pub summary: Result<String, CompactionError>,
    pub usage: Option<TokenUsage>,
    pub model: Option<crate::usage::UsageModelIdentity>,
}

pub trait Compactor {
    /// Capacity of the selected summary route; custom compactors may own their budget.
    fn set_input_budget(&mut self, _input_capacity: Option<u64>, _max_bytes: usize) {}
    /// A completed overflow attempt may precede cancellation of its smaller retry.
    fn take_pending_usage(&mut self) -> Option<TokenUsage> {
        None
    }
    fn establishes_new_model_context(&self) -> bool {
        false
    }
    fn compact(
        &mut self,
        request: &ModelRequest,
    ) -> impl Future<Output = Result<String, CompactionError>> + Send;

    fn compact_with_usage(
        &mut self,
        request: &ModelRequest,
    ) -> impl Future<Output = Result<CompactionSample, CompactionError>> + Send {
        let compact = self.compact(request);
        async move {
            Ok(CompactionSample {
                summary: Ok(compact.await?),
                usage: None,
                model: None,
            })
        }
    }
}

#[derive(Debug, Default)]
pub struct NoCompactor;

impl Compactor for NoCompactor {
    async fn compact(&mut self, _request: &ModelRequest) -> Result<String, CompactionError> {
        Err(CompactionError::Failed(
            "automatic compaction is not configured".to_owned(),
        ))
    }
}

pub struct ModelCompactor<M> {
    model: M,
    usage_model_identity: Option<crate::usage::UsageModelIdentity>,
    input_capacity: Option<u64>,
    max_bytes: usize,
    pending_usage: Option<TokenUsage>,
}

impl<M> ModelCompactor<M> {
    pub fn new(model: M) -> Self {
        Self {
            model,
            usage_model_identity: None,
            input_capacity: None,
            max_bytes: usize::MAX,
            pending_usage: None,
        }
    }

    pub fn with_usage_model_identity(mut self, identity: crate::usage::UsageModelIdentity) -> Self {
        self.usage_model_identity = Some(identity);
        self
    }

    pub fn into_model(self) -> M {
        self.model
    }
}

impl<M: Model + Send> ModelCompactor<M> {
    fn summary_request(&self, request: &ModelRequest) -> Result<ModelRequest, CompactionError> {
        // Native opaque state is useful only on a compatible summary route.
        // Portable public text and the actual call/output facts remain intact.
        let mut history = request.history().to_vec();
        if !self.model.supports_new_context_compaction() {
            for entry in &mut history {
                match entry {
                    HistoryEntry::AssistantMessageWithState { state, .. }
                        if state.responses.is_some() =>
                    {
                        *state = state.public_transcript(false);
                    }
                    HistoryEntry::FunctionCallBatch(batch)
                        if batch.assistant_state().responses.is_some() =>
                    {
                        *batch = batch
                            .clone()
                            .with_state(batch.assistant_state().public_transcript(true));
                    }
                    _ => {}
                }
            }
        }
        crate::model::history_projection::validate_source(&history)
            .map_err(CompactionError::Model)?;
        history.push(HistoryEntry::UserMessage(
            CODEX_COMPACTION_PROMPT.trim().to_owned(),
        ));
        Ok(
            ModelRequest::new(request.instructions().to_owned(), history, Vec::new())
                .with_project_rule_messages(request.project_rule_messages().clone())
                .with_cache_root_thread_id(request.cache_root_thread_id().map(str::to_owned))
                .with_conversation_thread_id(request.conversation_thread_id().map(str::to_owned)),
        )
    }

    /// Send exactly one ordinary summary request after checking the proven source
    /// model's own budget. The caller owns cancellation and accounting.
    pub(crate) async fn compact_downshift_once(
        &mut self,
        source: &ModelRequest,
        input_capacity: u64,
        max_bytes: usize,
    ) -> Result<(Result<String, CompactionError>, Option<TokenUsage>), CompactionError> {
        self.input_capacity = Some(input_capacity);
        self.max_bytes = max_bytes;
        let request = self.summary_request(source)?;
        if self.model.estimate_request_tokens(&request).is_none() {
            return Err(CompactionError::Failed(
                "the previous model's summary budget is unavailable".into(),
            ));
        }
        let request = self.fit_summary_request(request)?;
        match self.sample_summary(request).await {
            Ok(result) => Ok((result.summary, result.usage)),
            Err(CompactionError::Model(error)) if error.usage().is_some() => {
                let usage = error.usage().copied();
                Ok((Err(CompactionError::Model(error)), usage))
            }
            Err(error) => Err(error),
        }
    }

    fn fit_summary_request(
        &self,
        mut request: ModelRequest,
    ) -> Result<ModelRequest, CompactionError> {
        while request.encoded_size_bytes() > self.max_bytes
            || self.input_capacity.is_some_and(|capacity| {
                self.model
                    .estimate_request_tokens(&request)
                    .is_some_and(|count| count > capacity)
            })
        {
            request = shrink_summary_source(&request).ok_or_else(|| CompactionError::Failed(
                "the summary request cannot fit after reducing historical output and oldest turns".into()
            ))?;
        }
        Ok(request)
    }

    async fn sample_summary(
        &mut self,
        mut request: ModelRequest,
    ) -> Result<CompactionSample, CompactionError> {
        // One explicit overflow reduction, separate from transient transport retries.
        for reduction in 0..=1 {
            match self.model.sample_with_usage(request.clone()).await {
                Ok(sample) => {
                    let (response, usage) = sample.into_parts();
                    return Ok(CompactionSample {
                        summary: summary_text(response),
                        usage: add_usage(self.pending_usage.take(), usage),
                        model: self.usage_model_identity.clone(),
                    });
                }
                Err(error) if reduction == 0 && error.can_compact_input() => {
                    self.pending_usage =
                        add_usage(self.pending_usage.take(), error.usage().copied());
                    if let Some(smaller) = shrink_summary_source(&request) {
                        request = smaller;
                        continue;
                    }
                    return Ok(CompactionSample {
                        summary: Err(CompactionError::Model(error)),
                        usage: self.pending_usage.take(),
                        model: self.usage_model_identity.clone(),
                    });
                }
                Err(error) => {
                    let usage = add_usage(self.pending_usage.take(), error.usage().copied());
                    let error = error.with_usage(usage);
                    if error.is_retryable() || usage.is_none() {
                        return Err(CompactionError::Model(error));
                    }
                    return Ok(CompactionSample {
                        summary: Err(CompactionError::Model(error)),
                        usage,
                        model: self.usage_model_identity.clone(),
                    });
                }
            }
        }
        unreachable!("one bounded overflow reduction")
    }
}

impl<M: Model + Send> Compactor for ModelCompactor<M> {
    fn take_pending_usage(&mut self) -> Option<TokenUsage> {
        self.pending_usage.take()
    }
    fn set_input_budget(&mut self, input_capacity: Option<u64>, max_bytes: usize) {
        self.input_capacity = input_capacity;
        self.max_bytes = max_bytes;
    }
    fn establishes_new_model_context(&self) -> bool {
        self.model.supports_new_context_compaction()
    }
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        self.compact_with_usage(request).await?.summary
    }

    async fn compact_with_usage(
        &mut self,
        request: &ModelRequest,
    ) -> Result<CompactionSample, CompactionError> {
        let request = self.fit_summary_request(self.summary_request(request)?)?;
        self.sample_summary(request).await
    }
}

fn add_usage(a: Option<TokenUsage>, b: Option<TokenUsage>) -> Option<TokenUsage> {
    match (a, b) {
        (Some(a), Some(b)) => Some(TokenUsage::with_cached_and_write(
            a.input_tokens().saturating_add(b.input_tokens()),
            a.cached_input_tokens()
                .zip(b.cached_input_tokens())
                .map(|(a, b)| a.saturating_add(b)),
            a.cache_write_input_tokens()
                .zip(b.cache_write_input_tokens())
                .map(|(a, b)| a.saturating_add(b)),
            a.output_tokens().saturating_add(b.output_tokens()),
        )),
        (a, b) => a.or(b),
    }
}

/// Reduce only the summary request. Durable facts and the later exact input pins
/// are not edited. Every call group is removed as a whole.
fn shrink_summary_source(request: &ModelRequest) -> Option<ModelRequest> {
    let mut history = request.history().to_vec();
    let mut removed = 0;
    let longest = history
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if let HistoryEntry::FunctionCallOutput(output) = entry {
                (output.content().len() > 1024).then_some((index, output.content().len()))
            } else {
                None
            }
        })
        .max_by_key(|(_, size)| *size);
    if let Some((index, size)) = longest {
        let HistoryEntry::FunctionCallOutput(output) = &history[index] else {
            return None;
        };
        let shortened = output.portable(output.call_id(), output.excerpt_at_most(size / 2))?;
        if shortened.content().len() >= size {
            return None;
        }
        history[index] = HistoryEntry::FunctionCallOutput(shortened);
    } else {
        // The final item is the compaction prompt; keep at least one source item.
        if history.len() <= 2 {
            return None;
        }
        removed = 1;
        if matches!(history.first(), Some(HistoryEntry::FunctionCallBatch(_))) {
            while matches!(
                history.get(removed),
                Some(HistoryEntry::FunctionCallOutput(_))
            ) {
                removed += 1;
            }
        }
        if history.len().saturating_sub(removed) < 2 {
            return None;
        }
        history.drain(..removed);
    }
    Some(
        ModelRequest::new(request.instructions().to_owned(), history, Vec::new())
            .with_project_rule_messages(
                request
                    .project_rule_messages()
                    .iter()
                    .filter_map(|(index, message)| {
                        index
                            .checked_sub(removed)
                            .map(|index| (index, message.clone()))
                    })
                    .collect(),
            )
            .with_cache_root_thread_id(request.cache_root_thread_id().map(str::to_owned))
            .with_conversation_thread_id(request.conversation_thread_id().map(str::to_owned)),
    )
}

fn summary_text(response: ModelResponse) -> Result<String, CompactionError> {
    match crate::model::normalize_assistant_reply(response)
        .map_err(CompactionError::Model)?
        .0
    {
        ModelResponse::FinalText(summary) => Ok(summary),
        ModelResponse::WithState { .. } => unreachable!("assistant state normalized"),
        ModelResponse::ToolCalls(_) => Err(CompactionError::Failed(
            "the compaction model returned tool calls".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_state::{ProjectRuleVersion, WorldStateSnapshot};

    struct CaptureModel(Option<ModelRequest>);
    impl Model for CaptureModel {
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.0 = Some(request);
            Ok(ModelResponse::final_text("summary"))
        }
    }

    struct MeteredSummary {
        calls: usize,
        estimate: Option<u64>,
    }

    impl Model for MeteredSummary {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            panic!("the downshift must use the metered request")
        }

        async fn sample_with_usage(
            &mut self,
            request: ModelRequest,
        ) -> Result<crate::model::ModelSample, ModelError> {
            self.calls += 1;
            assert!(request.tools().is_empty());
            assert_eq!(request.history().len(), 2);
            assert!(
                matches!(&request.history()[1], HistoryEntry::UserMessage(text)
                if text == CODEX_COMPACTION_PROMPT.trim())
            );
            Ok(crate::model::ModelSample::new(
                ModelResponse::final_text("summary"),
                Some(TokenUsage::with_cached(90, Some(7), 4)),
            ))
        }

        fn estimate_request_tokens(&self, _: &ModelRequest) -> Option<u64> {
            self.estimate
        }
    }

    #[tokio::test]
    async fn downshift_summary_checks_old_budget_and_returns_its_reported_usage() {
        let source = ModelRequest::new(
            "summary purpose".into(),
            vec![HistoryEntry::UserMessage("old input".into())],
            vec![],
        );
        for (estimate, capacity, byte_capacity) in [
            (None, 100, usize::MAX),
            (Some(101), 100, usize::MAX),
            (Some(90), 100, 1),
        ] {
            let mut compactor = ModelCompactor::new(MeteredSummary { calls: 0, estimate });
            assert!(
                compactor
                    .compact_downshift_once(&source, capacity, byte_capacity)
                    .await
                    .is_err()
            );
            assert_eq!(compactor.into_model().calls, 0);
        }
        let mut compactor = ModelCompactor::new(MeteredSummary {
            calls: 0,
            estimate: Some(90),
        });
        let (result, usage) = compactor
            .compact_downshift_once(&source, 100, usize::MAX)
            .await
            .unwrap();
        assert_eq!(result.unwrap(), "summary");
        assert_eq!(usage, Some(TokenUsage::with_cached(90, Some(7), 4)));
        assert_eq!(compactor.into_model().calls, 1);
    }

    #[tokio::test]
    async fn authorized_rule_projection_survives_tool_free_compactor_request() {
        let marker = WorldStateSnapshot {
            project_rules: Some(ProjectRuleVersion {
                epoch: 1,
                revision: Some("0".repeat(64)),
                projection_scope: None,
            }),
            ..Default::default()
        };
        let request = ModelRequest::new(
            "host system".to_owned(),
            vec![
                HistoryEntry::UserMessage("task".to_owned()),
                HistoryEntry::WorldState(marker.full_update()),
            ],
            vec![],
        )
        .with_project_rule_messages(std::collections::BTreeMap::from([(
            1,
            crate::model::ProjectRuleMessage::new("PRESERVED_PROJECT_RULE"),
        )]))
        .with_cache_root_thread_id(Some("root".into()))
        .with_conversation_thread_id(Some("child".into()));
        let mut compactor = ModelCompactor::new(CaptureModel(None));
        assert_eq!(compactor.compact(&request).await.unwrap(), "summary");
        let sent = compactor.into_model().0.unwrap();
        assert_eq!(
            sent.project_rule_messages()[&1].text(),
            "PRESERVED_PROJECT_RULE"
        );
        assert_eq!(sent.cache_root_thread_id(), Some("root"));
        assert_eq!(sent.conversation_thread_id(), Some("child"));
        assert_eq!(sent.history().len(), 3);
        assert!(sent.tools().is_empty());
    }

    #[tokio::test]
    async fn cross_protocol_summary_strips_opaque_state_but_keeps_public_text() {
        let state = crate::ResponsesReplyState::new(crate::ResponsesReplayScope {
            connection:"old".into(), endpoint:"https://fixture.invalid".into(), model:"old".into(),
        }, "r".into(), vec![
            serde_json::json!({"type":"reasoning","id":"r1","summary":[],"encrypted_content":"OPAQUE_SECRET"}),
            serde_json::json!({"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":"previous public answer"}]}),
        ]).unwrap();
        let request = ModelRequest::new(
            String::new(),
            vec![HistoryEntry::AssistantMessageWithState {
                content: "previous public answer".into(),
                state: crate::AssistantState {
                    responses: Some(state),
                    ..Default::default()
                },
            }],
            vec![],
        );
        let original = request.history().to_vec();
        let mut compactor = ModelCompactor::new(CaptureModel(None));
        compactor.compact(&request).await.unwrap();
        let sent = compactor.into_model().0.unwrap();
        assert!(sent.history().iter().all(|entry| {
            entry
                .assistant_state()
                .is_none_or(|state| state.responses.is_none())
        }));
        assert!(
            matches!(&sent.history()[0], HistoryEntry::AssistantMessageWithState{content,..} if content == "previous public answer")
        );
        assert_eq!(request.history(), original);
    }

    fn output_source() -> ModelRequest {
        use crate::{CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ProviderCallId};
        ModelRequest::new(
            String::new(),
            vec![
                HistoryEntry::UserMessage("old question".repeat(40)),
                HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
                    CallId::new(1),
                    ProviderCallId::new("c"),
                    "read_file",
                    "{}",
                )])),
                HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                    CallId::new(1),
                    "界".repeat(20_000),
                )),
                HistoryEntry::UserMessage("latest task".into()),
            ],
            vec![],
        )
    }

    struct SizedModel {
        requests: Vec<ModelRequest>,
        overflow_once: bool,
    }
    impl Model for SizedModel {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            unreachable!()
        }
        fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
            Some(request.encoded_size_bytes() as u64)
        }
        async fn sample_with_usage(
            &mut self,
            request: ModelRequest,
        ) -> Result<crate::ModelSample, ModelError> {
            self.requests.push(request);
            if self.overflow_once && self.requests.len() == 1 {
                return Err(ModelError::input_overflow().with_usage(Some(TokenUsage::new(10, 2))));
            }
            Ok(crate::ModelSample::new(
                ModelResponse::final_text("summary"),
                Some(TokenUsage::new(20, 3)),
            ))
        }
    }

    #[tokio::test]
    async fn oversized_summary_source_is_reduced_before_sampling_without_breaking_pairs() {
        let source = output_source();
        let original = source.history().to_vec();
        let mut compactor = ModelCompactor::new(SizedModel {
            requests: vec![],
            overflow_once: false,
        });
        compactor.set_input_budget(Some(4000), 4000);
        assert_eq!(compactor.compact(&source).await.unwrap(), "summary");
        let model = compactor.into_model();
        assert_eq!(model.requests.len(), 1);
        let sent = &model.requests[0];
        assert!(sent.encoded_size_bytes() <= 4000);
        crate::model::history_projection::validate_source(sent.history()).unwrap();
        assert!(sent.history().iter().any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.is_historical_excerpt())));
        assert_eq!(source.history(), original);
    }

    #[tokio::test]
    async fn explicit_summary_overflow_reduces_source_once_and_keeps_both_usage_receipts() {
        let mut compactor = ModelCompactor::new(SizedModel {
            requests: vec![],
            overflow_once: true,
        });
        let sample = compactor
            .compact_with_usage(&output_source())
            .await
            .unwrap();
        assert_eq!(sample.summary.unwrap(), "summary");
        assert_eq!(sample.usage, Some(TokenUsage::new(30, 5)));
        let requests = compactor.into_model().requests;
        assert_eq!(requests.len(), 2);
        assert!(requests[1].encoded_size_bytes() < requests[0].encoded_size_bytes());
    }

    #[test]
    fn source_trimming_drops_complete_call_groups_and_rebases_rule_indices() {
        let request = ModelRequest::new(
            String::new(),
            vec![
                HistoryEntry::FunctionCallBatch(crate::FunctionCallBatch::new(vec![
                    crate::FunctionCall::new(
                        crate::CallId::new(1),
                        crate::ProviderCallId::new("c"),
                        "read_file",
                        "{}",
                    ),
                ])),
                HistoryEntry::FunctionCallOutput(crate::FunctionCallOutput::success(
                    crate::CallId::new(1),
                    "small",
                )),
                HistoryEntry::UserMessage("latest".into()),
                HistoryEntry::UserMessage(CODEX_COMPACTION_PROMPT.into()),
            ],
            vec![],
        )
        .with_project_rule_messages(std::collections::BTreeMap::from([(
            2,
            crate::model::ProjectRuleMessage::new("rule"),
        )]));
        let reduced = shrink_summary_source(&request).unwrap();
        assert_eq!(reduced.history().len(), 2);
        assert_eq!(reduced.project_rule_messages()[&0].text(), "rule");
        assert!(
            reduced
                .history()
                .iter()
                .all(|entry| !matches!(entry, HistoryEntry::FunctionCallOutput(_)))
        );
    }
    #[tokio::test(start_paused = true)]
    async fn cancelled_overflow_retry_keeps_the_observed_usage_receipt() {
        struct OverflowThenPending(bool);
        impl Model for OverflowThenPending {
            async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
                unreachable!()
            }
            async fn sample_with_usage(
                &mut self,
                _: ModelRequest,
            ) -> Result<crate::ModelSample, ModelError> {
                if !self.0 {
                    self.0 = true;
                    return Err(
                        ModelError::input_overflow().with_usage(Some(TokenUsage::new(19, 4)))
                    );
                }
                std::future::pending().await
            }
        }
        let mut compactor = ModelCompactor::new(OverflowThenPending(false));
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_secs(1),
                compactor.compact_with_usage(&output_source())
            )
            .await
            .is_err()
        );
        assert_eq!(compactor.take_pending_usage(), Some(TokenUsage::new(19, 4)));
        assert_eq!(compactor.take_pending_usage(), None);
    }
}
