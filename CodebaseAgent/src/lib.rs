//! Deterministic harness for learning and validating code-understanding agent behavior.

mod agent;
mod compaction;
mod conversation_catalog;
mod history;
mod model;
mod repository;
mod thread_store;
mod tools;

pub use agent::{
    Agent, AgentLimits, AgentLimitsError, CompactionFailureReason, ContextTokenSource,
    EventSequence, FinalAnswer, HistoryOperation, ModelRequestTiming, ModelRequestTimingError,
    ModelRetryPolicy, ModelRetryPolicyError, ObservationDeliveryError, RestoredContextState,
    RestoredConversationEntry, RestoredSessionView, RunObservation, RunObserver, SessionId,
    SessionIdentity, SessionIdentityError, StepId, ThreadId, TokenContextPolicy, ToolOutcome,
    TraceEvent, TraceRecord, TurnCancellation, TurnError, TurnFailureKind, TurnId,
};
pub use compaction::{
    CODEX_COMPACTION_PROMPT, CompactionError, Compactor, ModelCompactor, NoCompactor,
};
pub use conversation_catalog::{
    ConversationCatalog, ConversationCatalogEntry, ConversationCatalogError,
};
pub use history::{
    AssistantState, CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry,
    HistoryError, InMemoryHistory, ProviderCallId, ReasoningDialect, ReasoningState,
};
pub use model::{
    ConfiguredModel, ConfiguredModelConfig, ConfiguredModelConfigError, Model, ModelAuth,
    ModelError, ModelErrorKind, ModelErrorReason, ModelFailureFacts, ModelProtocol, ModelRequest,
    ModelResponse, ModelSample, ModelTransportKind, ProductionModel, ProductionModelConfig,
    ReasoningDeclaration, ReasoningOptions, ReasoningPolicy, SdkModelConfig, SdkProvider,
    TokenUsage, ToolCallBatch, ToolCallBatchError, ToolCallIntent,
};
pub use repository::{
    RepositoryBinding, RepositoryEntry, RepositoryEntryKind, RepositoryError, RepositoryFile,
    RepositoryPath,
};
pub use thread_store::{
    CompactionReceipt, JsonlThreadStore, ThreadDisplayEntry, ThreadInspection, ThreadRecoveryEvent,
    ThreadStoreError, ThreadToolCall,
};
pub use tools::{
    NoTools, ScriptedTool, ToolConcurrency, ToolExecutionRuntime, ToolExecutionSnapshot,
    ToolExecutor, ToolInvocation, ToolJob, ToolRegistry, ToolResult, ToolSpec,
};
