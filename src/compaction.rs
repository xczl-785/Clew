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
}

impl<M> ModelCompactor<M> {
    pub fn new(model: M) -> Self {
        Self {
            model,
            usage_model_identity: None,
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
        if request.history().iter().any(|entry| {
            entry
                .assistant_state()
                .is_some_and(|state| state.responses.is_some())
        }) && !self.establishes_new_model_context()
        {
            return Err(CompactionError::Failed(
                "ordered Responses state requires explicit new-context compaction".to_owned(),
            ));
        }
        // Validate source facts and causality. The selected model, not the first
        // historical source scope, owns the actual summary request projection.
        crate::model::history_projection::validate_source(request.history())
            .map_err(CompactionError::Model)?;
        let mut history = request.history().to_vec();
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
        let request = self.summary_request(source)?;
        if request.encoded_size_bytes() > max_bytes
            || self
                .model
                .estimate_request_tokens(&request)
                .is_none_or(|count| count > input_capacity)
        {
            return Err(CompactionError::Failed(
                "the previous model cannot fit the summary request within its proven budget"
                    .to_owned(),
            ));
        }
        let result = self.sample_summary(request).await?;
        Ok((result.summary, result.usage))
    }

    async fn sample_summary(
        &mut self,
        request: ModelRequest,
    ) -> Result<CompactionSample, CompactionError> {
        let (response, usage) = match self.model.sample_with_usage(request).await {
            Ok(sample) => sample.into_parts(),
            Err(error) if !error.is_retryable() && error.usage().is_some() => {
                // A provider-reported terminal receipt is spending even when
                // no replacement summary can be accepted. Preserve the outer
                // error path for retryable failures so retry policy is unchanged.
                let usage = error.usage().copied();
                return Ok(CompactionSample {
                    summary: Err(CompactionError::Model(error)),
                    usage,
                    model: self.usage_model_identity.clone(),
                });
            }
            Err(error) => return Err(CompactionError::Model(error)),
        };
        Ok(CompactionSample {
            summary: summary_text(response),
            usage,
            model: self.usage_model_identity.clone(),
        })
    }
}

impl<M: Model + Send> Compactor for ModelCompactor<M> {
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
        let request = self.summary_request(request)?;
        self.sample_summary(request).await
    }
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
}
