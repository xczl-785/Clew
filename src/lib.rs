//! Deterministic harness for learning and validating code-understanding agent behavior.

mod agent;
mod history;
mod model;
mod repository;
mod tools;

pub use agent::{
    Agent, AgentLimits, AgentLimitsError, FinalAnswer, HistoryOperation, ToolOutcome, TraceEvent,
    TurnError, TurnFailureKind,
};
pub use history::{
    CallId, FunctionCall, FunctionCallOutput, HistoryEntry, HistoryError, InMemoryHistory,
    ProviderCallId,
};
pub use model::{
    Model, ModelError, ModelErrorKind, ModelRequest, ModelResponse, ScriptedModel, ToolCallIntent,
};
pub use repository::{
    RepositoryBinding, RepositoryEntry, RepositoryEntryKind, RepositoryError, RepositoryFile,
    RepositoryPath,
};
pub use tools::{NoTools, ScriptedTool, ToolExecutor, ToolInvocation, ToolRegistry, ToolResult};
