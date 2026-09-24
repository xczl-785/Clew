#![allow(dead_code)]

use std::collections::VecDeque;

use codebase_agent::{
    HistoryEntry, Model, ModelError, ModelErrorKind, ModelRequest, ModelResponse,
};

/// Deterministic Model test double. It is deliberately owned by the test tree,
/// not exported by the product library or selectable by the CLI.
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

    pub fn from_results(
        results: impl IntoIterator<Item = Result<ModelResponse, ModelError>>,
    ) -> Self {
        Self {
            results: results.into_iter().collect(),
            received_questions: Vec::new(),
            received_requests: Vec::new(),
        }
    }
}

impl Model for ScriptedModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let current_question = request
            .history()
            .iter()
            .rev()
            .find_map(|entry| match entry {
                HistoryEntry::UserMessage(content) => Some(content.clone()),
                _ => None,
            })
            .unwrap_or_default();
        self.received_questions.push(current_question);
        self.received_requests.push(request);

        self.results.pop_front().unwrap_or_else(|| {
            Err(ModelError::new(
                ModelErrorKind::InvalidResponse,
                "scripted test model has no response remaining",
            ))
        })
    }
}
