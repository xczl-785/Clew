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
        let saved = request.history().iter().find_map(|entry| {
            entry
                .assistant_state()
                .and_then(|state| state.responses.as_ref())
        });
        if request.history().iter().any(|entry| {
            entry
                .assistant_state()
                .is_some_and(|state| state.responses.is_some())
        }) && !self.establishes_new_model_context()
        {
            return Err(CompactionError::Failed(
                "ordered Responses state requires chain-preserving compaction".to_owned(),
            ));
        }
        if let Some(saved) = saved {
            crate::replay_responses_history(saved.scope(), request.history())
                .map_err(CompactionError::Model)?;
        }
        let mut history = request.history().to_vec();
        history.push(HistoryEntry::UserMessage(
            CODEX_COMPACTION_PROMPT.trim().to_owned(),
        ));
        let compaction_request =
            ModelRequest::new(request.instructions().to_owned(), history, Vec::new());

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
