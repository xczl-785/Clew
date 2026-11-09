use crate::history::HistoryEntry;
use crate::model::{Model, ModelError, ModelRequest, ModelResponse};

pub const CODEX_COMPACTION_PROMPT: &str = include_str!("prompts/compact.md");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactionError {
    Model(ModelError),
    DeadlineExceeded,
    Failed(String),
    EmptyReplacement,
}

pub trait Compactor {
    fn establishes_new_model_context(&self) -> bool {
        false
    }
    fn compact(
        &mut self,
        request: &ModelRequest,
    ) -> impl Future<Output = Result<String, CompactionError>> + Send;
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
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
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
                .with_cache_root_thread_id(request.cache_root_thread_id().map(str::to_owned))
                .with_conversation_thread_id(request.conversation_thread_id().map(str::to_owned));

        match self
            .model
            .sample(compaction_request)
            .await
            .and_then(crate::model::normalize_responses_reply)
            .map(|(response, _)| response)
        {
            Ok(ModelResponse::FinalText(summary)) => Ok(summary),
            Ok(ModelResponse::WithState { .. }) => unreachable!("assistant state normalized"),
            Ok(ModelResponse::ToolCalls(_)) => Err(CompactionError::Failed(
                "the compaction model returned tool calls".to_owned(),
            )),
            Err(error) => Err(CompactionError::Model(error)),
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
            discovery: Default::default(),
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
        .with_cache_root_thread_id(Some("root".into()))
        .with_conversation_thread_id(Some("child".into()));
        let mut compactor = ModelCompactor::new(CaptureModel(None));
        assert_eq!(compactor.compact(&request).await.unwrap(), "summary");
        let sent = compactor.into_model().0.unwrap();
        assert_eq!(sent.instruction_context(), Some(&snapshot));
        assert_eq!(sent.cache_root_thread_id(), Some("root"));
        assert_eq!(sent.conversation_thread_id(), Some("child"));
        assert_eq!(sent.history().len(), 2);
        assert!(sent.tools().is_empty());
    }
}
