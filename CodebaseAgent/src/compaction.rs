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

/// Accepted compaction reply plus the provider usage that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactionOutput {
    summary: String,
    usage: Option<TokenUsage>,
}

impl CompactionOutput {
    pub fn new(summary: String, usage: Option<TokenUsage>) -> Self {
        Self { summary, usage }
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn into_parts(self) -> (String, Option<TokenUsage>) {
        (self.summary, self.usage)
    }
}

pub trait Compactor {
    fn establishes_new_model_context(&self) -> bool {
        false
    }
    fn compact(
        &mut self,
        request: &ModelRequest,
    ) -> impl Future<Output = Result<CompactionOutput, CompactionError>> + Send;
}

#[derive(Debug, Default)]
pub struct NoCompactor;

impl Compactor for NoCompactor {
    async fn compact(
        &mut self,
        _request: &ModelRequest,
    ) -> Result<CompactionOutput, CompactionError> {
        Err(CompactionError::Failed(
            "automatic compaction is not configured".to_owned(),
        ))
    }
}

pub struct ModelCompactor<M> {
    model: M,
}

impl<M> ModelCompactor<M> {
    pub fn new(model: M) -> Self {
        Self { model }
    }

    pub fn into_model(self) -> M {
        self.model
    }
}

impl<M> Compactor for ModelCompactor<M>
where
    M: Model + Send,
{
    fn establishes_new_model_context(&self) -> bool {
        self.model.supports_new_context_compaction()
    }
    async fn compact(
        &mut self,
        request: &ModelRequest,
    ) -> Result<CompactionOutput, CompactionError> {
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
        let compaction_request =
            ModelRequest::new(request.instructions().to_owned(), history, Vec::new())
                .with_instruction_context(request.instruction_context().cloned())
                .with_cache_root_thread_id(request.cache_root_thread_id().map(str::to_owned));

        let sample = self
            .model
            .sample_with_usage(compaction_request)
            .await
            .map_err(CompactionError::Model)?;
        let (response, usage) = sample.into_parts();
        let (response, _) =
            crate::model::normalize_responses_reply(response).map_err(CompactionError::Model)?;
        match response {
            ModelResponse::FinalText(summary) => Ok(CompactionOutput::new(summary, usage)),
            ModelResponse::WithState { .. } => unreachable!("assistant state normalized"),
            ModelResponse::ToolCalls(_) => Err(CompactionError::Failed(
                "the compaction model returned tool calls".to_owned(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_instructions::{InstructionDocument, InstructionScope, InstructionSnapshot};

    struct CaptureModel(Option<ModelRequest>);
    impl Model for CaptureModel {
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.0 = Some(request);
            Ok(ModelResponse::final_text("summary"))
        }
    }

    #[tokio::test]
    async fn instruction_context_survives_tool_free_compactor_request() {
        let snapshot = InstructionSnapshot {
            documents: vec![InstructionDocument {
                source: "/fixture/AGENTS.md".into(),
                scope: InstructionScope::Directory("/fixture".into()),
                content: "PRESERVED_PROJECT_RULE".to_owned(),
                truncated: false,
            }],
        };
        let request = ModelRequest::new(
            "host system".to_owned(),
            vec![HistoryEntry::UserMessage("task".to_owned())],
            vec![],
        )
        .with_instruction_context(Some(snapshot.clone()))
        .with_cache_root_thread_id(Some("root-thread".to_owned()));
        let mut compactor = ModelCompactor::new(CaptureModel(None));
        assert_eq!(
            compactor.compact(&request).await.unwrap().summary(),
            "summary"
        );
        let sent = compactor.into_model().0.unwrap();
        assert_eq!(sent.instruction_context(), Some(&snapshot));
        assert_eq!(sent.cache_root_thread_id(), Some("root-thread"));
        assert_eq!(sent.history().len(), 2);
        assert!(sent.tools().is_empty());
    }

    #[tokio::test]
    async fn model_compactor_returns_the_usage_of_its_accepted_sample() {
        struct UsageModel;
        impl Model for UsageModel {
            async fn sample(
                &mut self,
                _request: ModelRequest,
            ) -> Result<ModelResponse, ModelError> {
                panic!("the compactor reads usage through sample_with_usage")
            }

            async fn sample_with_usage(
                &mut self,
                _request: ModelRequest,
            ) -> Result<crate::model::ModelSample, ModelError> {
                Ok(crate::model::ModelSample::new(
                    ModelResponse::final_text("summary"),
                    Some(TokenUsage::with_cached_and_write(
                        100,
                        Some(40),
                        Some(10),
                        5,
                    )),
                ))
            }
        }

        let request = ModelRequest::new(
            "host system".to_owned(),
            vec![HistoryEntry::UserMessage("task".to_owned())],
            vec![],
        );
        let (summary, usage) = ModelCompactor::new(UsageModel)
            .compact(&request)
            .await
            .unwrap()
            .into_parts();
        assert_eq!(summary, "summary");
        assert_eq!(
            usage,
            Some(TokenUsage::with_cached_and_write(
                100,
                Some(40),
                Some(10),
                5
            ))
        );
    }
}
