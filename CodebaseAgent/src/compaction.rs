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
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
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
            .map(|response| response.into_assistant_parts().0)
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
