use crate::history::{
    CallId, FunctionCall, FunctionCallOutput, HistoryError, InMemoryHistory, ProviderCallId,
};
use crate::model::{Model, ModelError, ModelErrorKind, ModelRequest, ModelResponse};
use crate::tools::{NoTools, ToolExecutor};

#[derive(Debug, PartialEq, Eq)]
pub struct FinalAnswer {
    content: String,
}

impl FinalAnswer {
    pub fn content(&self) -> &str {
        &self.content
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentLimits {
    max_model_requests_per_turn: usize,
}

impl AgentLimits {
    pub fn new(max_model_requests_per_turn: usize) -> Result<Self, AgentLimitsError> {
        if max_model_requests_per_turn == 0 {
            return Err(AgentLimitsError::ZeroModelRequestLimit);
        }
        Ok(Self {
            max_model_requests_per_turn,
        })
    }

    pub fn max_model_requests_per_turn(self) -> usize {
        self.max_model_requests_per_turn
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentLimitsError {
    ZeroModelRequestLimit,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TurnError {
    Model {
        kind: ModelErrorKind,
        diagnostic: String,
    },
    History(HistoryError),
    ModelRequestLimitExceeded {
        limit: usize,
        used: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOutcome {
    Success,
    Failure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryOperation {
    RecordCall,
    RecordOutput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnFailureKind {
    Model,
    History,
    ModelRequestLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceEvent {
    TurnStarted,
    ModelRequested {
        history_len: usize,
    },
    ModelReturnedToolIntent {
        tool_name: String,
    },
    ModelReturnedFinalAnswer,
    ModelFailed {
        kind: ModelErrorKind,
    },
    ModelRequestLimitReached {
        limit: usize,
        used: usize,
    },
    CallIdAllocated {
        call_id: CallId,
        provider_call_id: ProviderCallId,
    },
    CallRecorded {
        call_id: CallId,
    },
    ToolStarted {
        call_id: CallId,
        tool_name: String,
    },
    ToolFinished {
        call_id: CallId,
        outcome: ToolOutcome,
    },
    OutputRecorded {
        call_id: CallId,
    },
    HistoryRejected {
        operation: HistoryOperation,
        error: HistoryError,
    },
    TurnCompleted,
    TurnFailed {
        kind: TurnFailureKind,
    },
}

impl From<ModelError> for TurnError {
    fn from(error: ModelError) -> Self {
        let (kind, diagnostic) = error.into_parts();
        Self::Model { kind, diagnostic }
    }
}

impl From<HistoryError> for TurnError {
    fn from(error: HistoryError) -> Self {
        Self::History(error)
    }
}

pub struct Agent<M, T = NoTools> {
    model: M,
    tool_executor: T,
    history: InMemoryHistory,
    limits: AgentLimits,
    next_call_id: u64,
    trace_events: Vec<TraceEvent>,
}

impl<M> Agent<M, NoTools>
where
    M: Model,
{
    pub fn new(model: M, limits: AgentLimits) -> Self {
        Self {
            model,
            tool_executor: NoTools,
            history: InMemoryHistory::new(),
            limits,
            next_call_id: 1,
            trace_events: Vec::new(),
        }
    }
}

impl<M, T> Agent<M, T>
where
    M: Model,
    T: ToolExecutor,
{
    pub fn with_tool_executor(model: M, tool_executor: T, limits: AgentLimits) -> Self {
        Self {
            model,
            tool_executor,
            history: InMemoryHistory::new(),
            limits,
            next_call_id: 1,
            trace_events: Vec::new(),
        }
    }

    pub fn run_turn(&mut self, question: impl Into<String>) -> Result<FinalAnswer, TurnError> {
        self.trace_events.clear();
        self.trace_events.push(TraceEvent::TurnStarted);
        self.history.append_user_message(question);
        let mut model_requests_used = 0usize;

        loop {
            let model_request_limit = self.limits.max_model_requests_per_turn();
            if model_requests_used == model_request_limit {
                self.trace_events
                    .push(TraceEvent::ModelRequestLimitReached {
                        limit: model_request_limit,
                        used: model_requests_used,
                    });
                self.trace_events.push(TraceEvent::TurnFailed {
                    kind: TurnFailureKind::ModelRequestLimit,
                });
                return Err(TurnError::ModelRequestLimitExceeded {
                    limit: model_request_limit,
                    used: model_requests_used,
                });
            }

            let request = ModelRequest::from_history(self.history.entries().to_vec());
            model_requests_used += 1;
            self.trace_events.push(TraceEvent::ModelRequested {
                history_len: request.history().len(),
            });

            let response = match self.model.sample(request) {
                Ok(response) => response,
                Err(error) => {
                    let (kind, diagnostic) = error.into_parts();
                    self.trace_events.push(TraceEvent::ModelFailed { kind });
                    self.trace_events.push(TraceEvent::TurnFailed {
                        kind: TurnFailureKind::Model,
                    });
                    return Err(TurnError::Model { kind, diagnostic });
                }
            };

            match response {
                ModelResponse::FinalText(content) => {
                    self.trace_events.push(TraceEvent::ModelReturnedFinalAnswer);
                    self.history.append_assistant_message(content.clone());
                    self.trace_events.push(TraceEvent::TurnCompleted);
                    return Ok(FinalAnswer { content });
                }
                ModelResponse::ToolCall(intent) => {
                    let (provider_call_id, tool_name, arguments) = intent.into_parts();
                    self.trace_events.push(TraceEvent::ModelReturnedToolIntent {
                        tool_name: tool_name.clone(),
                    });
                    let call_id = self.allocate_call_id();
                    self.trace_events.push(TraceEvent::CallIdAllocated {
                        call_id,
                        provider_call_id: provider_call_id.clone(),
                    });
                    let call = FunctionCall::new(call_id, provider_call_id, tool_name, arguments);

                    if let Err(error) = self.history.append_call(call.clone()) {
                        return Err(self.fail_for_history(HistoryOperation::RecordCall, error));
                    }
                    self.trace_events.push(TraceEvent::CallRecorded { call_id });

                    self.trace_events.push(TraceEvent::ToolStarted {
                        call_id,
                        tool_name: call.tool_name().to_owned(),
                    });
                    let result = self
                        .tool_executor
                        .execute(call.tool_name(), call.arguments());
                    let outcome = if result.is_error() {
                        ToolOutcome::Failure
                    } else {
                        ToolOutcome::Success
                    };
                    self.trace_events
                        .push(TraceEvent::ToolFinished { call_id, outcome });
                    let output = if result.is_error() {
                        FunctionCallOutput::failure(call_id, result.content())
                    } else {
                        FunctionCallOutput::success(call_id, result.content())
                    };

                    if let Err(error) = self.history.append_output(output) {
                        return Err(self.fail_for_history(HistoryOperation::RecordOutput, error));
                    }
                    self.trace_events
                        .push(TraceEvent::OutputRecorded { call_id });
                }
            }
        }
    }

    pub fn trace_events(&self) -> &[TraceEvent] {
        &self.trace_events
    }

    pub fn into_model(self) -> M {
        self.model
    }

    pub fn into_parts(self) -> (M, T, InMemoryHistory) {
        (self.model, self.tool_executor, self.history)
    }

    fn allocate_call_id(&mut self) -> CallId {
        let call_id = CallId::new(self.next_call_id);
        self.next_call_id += 1;
        call_id
    }

    fn fail_for_history(&mut self, operation: HistoryOperation, error: HistoryError) -> TurnError {
        self.trace_events
            .push(TraceEvent::HistoryRejected { operation, error });
        self.trace_events.push(TraceEvent::TurnFailed {
            kind: TurnFailureKind::History,
        });
        TurnError::History(error)
    }
}

#[cfg(test)]
mod tests {
    use super::{Agent, AgentLimits, HistoryOperation, TraceEvent, TurnError, TurnFailureKind};
    use crate::history::{CallId, FunctionCall, HistoryError, InMemoryHistory, ProviderCallId};
    use crate::model::{ModelResponse, ScriptedModel, ToolCallIntent};
    use crate::tools::{ScriptedTool, ToolResult};

    #[test]
    fn history_rejection_fails_closed_before_the_tool_runs() {
        let mut history = InMemoryHistory::new();
        history
            .append_call(FunctionCall::new(
                CallId::new(1),
                ProviderCallId::new("existing-provider-call"),
                "existing_call",
                "{}",
            ))
            .expect("test setup should contain call id 1");
        let model = ScriptedModel::from_responses([ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("provider-call-1"),
            "read_file",
            r#"{"path":"src/main.rs"}"#,
        ))]);
        let tool = ScriptedTool::respond_with(ToolResult::success("must not be used"));
        let mut agent = Agent {
            model,
            tool_executor: tool,
            history,
            limits: AgentLimits::new(1).unwrap(),
            next_call_id: 1,
            trace_events: Vec::new(),
        };

        let error = agent
            .run_turn("触发重复 CallId")
            .expect_err("History rejection must fail the turn");

        assert_eq!(
            error,
            TurnError::History(HistoryError::DuplicateCall(CallId::new(1)))
        );
        assert!(agent.tool_executor.received_invocations().is_empty());
        assert!(agent.trace_events.contains(&TraceEvent::HistoryRejected {
            operation: HistoryOperation::RecordCall,
            error: HistoryError::DuplicateCall(CallId::new(1)),
        }));
        assert_eq!(
            agent.trace_events.last(),
            Some(&TraceEvent::TurnFailed {
                kind: TurnFailureKind::History,
            })
        );
    }
}
