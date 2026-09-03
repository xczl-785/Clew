use std::collections::{HashSet, VecDeque};
use std::future::Future;

use crate::history::{HistoryEntry, ProviderCallId};
use crate::tools::ToolSpec;

mod deepseek;

pub use deepseek::{DeepSeekModel, DeepSeekModelConfig, DeepSeekModelConfigError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelErrorKind {
    Authentication,
    RateLimited,
    RequestRejected,
    Unavailable,
    InvalidResponse,
    DeadlineExceeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelErrorReason {
    EmptyResponse,
    MissingTerminalEvent,
    IncompleteToolIdentity,
    MalformedToolArguments,
    DuplicateToolCallId,
    ProviderResponseParse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolCallBatchError {
    Empty,
    DuplicateProviderCallId(ProviderCallId),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ModelError {
    kind: ModelErrorKind,
    reason: Option<ModelErrorReason>,
    diagnostic: String,
}

impl ModelError {
    pub fn new(kind: ModelErrorKind, diagnostic: impl Into<String>) -> Self {
        Self {
            kind,
            reason: None,
            diagnostic: diagnostic.into(),
        }
    }

    pub fn with_reason(
        kind: ModelErrorKind,
        reason: ModelErrorReason,
        diagnostic: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            reason: Some(reason),
            diagnostic: diagnostic.into(),
        }
    }

    pub(crate) fn into_parts(self) -> (ModelErrorKind, Option<ModelErrorReason>, String) {
        (self.kind, self.reason, self.diagnostic)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallIntent {
    provider_call_id: ProviderCallId,
    tool_name: String,
    arguments: String,
}

impl ToolCallIntent {
    pub fn new(
        provider_call_id: ProviderCallId,
        tool_name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            provider_call_id,
            tool_name: tool_name.into(),
            arguments: arguments.into(),
        }
    }

    pub fn provider_call_id(&self) -> &ProviderCallId {
        &self.provider_call_id
    }

    pub fn tool_name(&self) -> &str {
        &self.tool_name
    }

    pub fn arguments(&self) -> &str {
        &self.arguments
    }

    pub(crate) fn into_parts(self) -> (ProviderCallId, String, String) {
        (self.provider_call_id, self.tool_name, self.arguments)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallBatch {
    intents: Vec<ToolCallIntent>,
}

impl ToolCallBatch {
    pub fn new(
        intents: impl IntoIterator<Item = ToolCallIntent>,
    ) -> Result<Self, ToolCallBatchError> {
        let intents = intents.into_iter().collect::<Vec<_>>();
        if intents.is_empty() {
            return Err(ToolCallBatchError::Empty);
        }

        let mut provider_call_ids = HashSet::new();
        for intent in &intents {
            if !provider_call_ids.insert(intent.provider_call_id().clone()) {
                return Err(ToolCallBatchError::DuplicateProviderCallId(
                    intent.provider_call_id().clone(),
                ));
            }
        }

        Ok(Self { intents })
    }

    pub fn intents(&self) -> &[ToolCallIntent] {
        &self.intents
    }

    pub fn len(&self) -> usize {
        self.intents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.intents.is_empty()
    }

    pub fn into_intents(self) -> Vec<ToolCallIntent> {
        self.intents
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRequest {
    instructions: String,
    history: Vec<HistoryEntry>,
    tools: Vec<ToolSpec>,
}

impl ModelRequest {
    pub(crate) fn new(
        instructions: String,
        history: Vec<HistoryEntry>,
        tools: Vec<ToolSpec>,
    ) -> Self {
        Self {
            instructions,
            history,
            tools,
        }
    }

    pub fn instructions(&self) -> &str {
        &self.instructions
    }

    pub fn question(&self) -> &str {
        self.history
            .iter()
            .find_map(|entry| match entry {
                HistoryEntry::UserMessage(content) => Some(content.as_str()),
                _ => None,
            })
            .unwrap_or_default()
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelResponse {
    FinalText(String),
    ToolCalls(ToolCallBatch),
}

impl ModelResponse {
    pub fn final_text(content: impl Into<String>) -> Self {
        Self::FinalText(content.into())
    }

    pub fn tool_call(intent: ToolCallIntent) -> Self {
        Self::ToolCalls(ToolCallBatch {
            intents: vec![intent],
        })
    }

    pub fn tool_calls(
        intents: impl IntoIterator<Item = ToolCallIntent>,
    ) -> Result<Self, ToolCallBatchError> {
        ToolCallBatch::new(intents).map(Self::ToolCalls)
    }
}

pub trait Model {
    fn sample(
        &mut self,
        request: ModelRequest,
    ) -> impl Future<Output = Result<ModelResponse, ModelError>> + Send;
}

pub struct ScriptedModel {
    results: VecDeque<Result<ModelResponse, ModelError>>,
    received_questions: Vec<String>,
    received_requests: Vec<ModelRequest>,
}

impl ScriptedModel {
    pub fn respond_with(content: impl Into<String>) -> Self {
        Self::from_results([Ok(ModelResponse::final_text(content))])
    }

    pub fn fail_with(error: ModelError) -> Self {
        Self::from_results([Err(error)])
    }

    pub fn from_responses(responses: impl IntoIterator<Item = ModelResponse>) -> Self {
        Self::from_results(responses.into_iter().map(Ok))
    }

    pub fn received_questions(&self) -> &[String] {
        &self.received_questions
    }

    pub fn received_requests(&self) -> &[ModelRequest] {
        &self.received_requests
    }

    fn from_results(results: impl IntoIterator<Item = Result<ModelResponse, ModelError>>) -> Self {
        Self {
            results: results.into_iter().collect(),
            received_questions: Vec::new(),
            received_requests: Vec::new(),
        }
    }
}

impl Model for ScriptedModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.received_questions.push(request.question().to_owned());
        self.received_requests.push(request);

        self.results.pop_front().unwrap_or_else(|| {
            Err(ModelError::new(
                ModelErrorKind::InvalidResponse,
                "scripted model has no response remaining",
            ))
        })
    }
}
