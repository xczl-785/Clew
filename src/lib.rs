//! Deterministic harness for learning and validating code-understanding agent behavior.

mod agent;
pub mod app_server_client;
pub mod application_settings;
pub mod approvals;
pub mod collaboration_input;
pub mod command_activity;
pub mod execpolicy;

#[cfg(any(windows, target_os = "macos"))]
mod child_environment;
// One pure predicate is shared with the standalone MXC helper.
#[cfg(any(windows, target_os = "macos"))]
#[path = "../crates/restricted-execution-mxc/src/environment_filter.rs"]
mod child_environment_filter;
mod compaction;
mod conversation_catalog;
pub mod desktop_display;
pub mod external_plugin_package;
pub mod file_search;
mod history;
mod http_client;
pub mod i18n;
pub mod local_data_root;
pub mod logging;
#[cfg(target_os = "macos")]
mod macos_shell;
pub mod mcp;
mod model;
#[doc(hidden)]
pub mod model_reference;
pub mod network_policy;
pub mod permissions;
pub mod plugins;
pub mod project_instructions;
pub mod project_memory;
pub mod protected_store;
mod repository;
#[cfg(any(windows, target_os = "macos"))]
pub mod restricted_execution;
pub mod rewind;
pub mod siwc_auth;
pub mod skills;

mod state_files;
pub mod subagent_catalog;
pub mod subagent_context;
pub mod subagents;
mod thread_store;
mod tools;
pub mod usage;
pub mod user_image;
pub mod web;
#[cfg(windows)]
mod windows_powershell;
pub mod world_state;
pub use http_client::{HttpClient, HttpClientBuilder, HttpError, http_client_builder};

pub use agent::{
    Agent, AgentLimits, AgentLimitsError, CompactionFailureReason, CompactionOutcome, ContentScope,
    ContextTokenSource, DownshiftSource, EventSequence, FinalAnswer, HistoryOperation,
    ModelRequestTiming, ModelRequestTimingError, ModelRetryPolicy, ModelRetryPolicyError,
    ObservationDeliveryError, PreparedTurn, ProcessContent, RestoredContextState,
    RestoredConversationEntry, RestoredSessionView, RunObservation, RunObserver, SessionId,
    SessionIdentity, SessionIdentityError, SteerError, StepId, TaskKind, ThreadId,
    TokenContextPolicy, ToolOutcome, TraceEvent, TraceRecord, TurnCancellation, TurnError,
    TurnFailureKind, TurnId, TurnInput, TurnInputError, TurnInputHandle,
};
pub use compaction::{
    CODEX_COMPACTION_PROMPT, CompactionError, CompactionSample, Compactor, ModelCompactor,
    NoCompactor,
};
pub use conversation_catalog::desktop as desktop_catalog;
pub use conversation_catalog::{
    ConversationArchiveFilter, ConversationCatalog, ConversationCatalogEntry,
    ConversationCatalogError,
};
pub use history::{
    AnthropicReplyState, AssistantState, CallId, FunctionCall, FunctionCallBatch,
    FunctionCallOutput, GeminiReplyState, HistoryEntry, HistoryError, InMemoryHistory,
    ProviderCallId, ReasoningDialect, ReasoningState, ResponsesReplayScope, ResponsesReplyState,
};
pub use model::{
    ANTHROPIC_API_VERSION, AnthropicEffort, AnthropicModel, AnthropicModelConfig,
    AnthropicThinking, ConfiguredModel, ConfiguredModelConfig, ConfiguredModelConfigError,
    GeminiFailureReason, GeminiHeaders, GeminiProviderConfig, GeminiThinkingConfig,
    ImageCapabilities, ImageInputFormats, Model, ModelAuth, ModelCapabilities,
    ModelContentObserver, ModelContentUpdate, ModelError, ModelErrorKind, ModelErrorReason,
    ModelFailureFacts, ModelProcessMessage, ModelProtocol, ModelRequest, ModelResponse,
    ModelSample, ModelTransportKind, ProductionModel, ProductionModelConfig, ReasoningDeclaration,
    ReasoningEncoding, ReasoningOptions, ReasoningPolicy, SdkModelConfig, SdkProvider, SiwcModel,
    SiwcModelConfig, TokenUsage, ToolCallBatch, ToolCallBatchError, ToolCallIntent,
    VertexAdcCredentials, VertexAdcError, accept_responses_reply, gemini_request_error,
    replay_responses_history, vertex_publisher_catalog_endpoint,
};
pub use repository::{
    RepositoryBinding, RepositoryEntry, RepositoryEntryKind, RepositoryError, RepositoryFile,
    RepositoryPath,
};
pub use thread_store::{
    CompactionReceipt, ConversationFork, ConversationForkError, EditError, EditInputAnchor,
    EditInputDraft, EditReceipt, EditRequest, ForkPoint, ForkPoints, JsonlThreadStore,
    SampledModelContext, ThreadDisplayAction, ThreadDisplayEntry, ThreadDisplaySnapshot,
    ThreadHeaderSnapshot, ThreadInspection, ThreadPermissionStore, ThreadReadHandle,
    ThreadRecoveryEvent, ThreadStoreError, ThreadToolCall, is_thread_occupied,
};
pub use tools::{
    ManagedToolJob, NoTools, PluginManagement, PluginRequest, ScriptedTool,
    ToolAuthorizationFuture, ToolCallContext, ToolConcurrency, ToolExecutionKind,
    ToolExecutionRuntime, ToolExecutionSnapshot, ToolExecutor, ToolFuture, ToolInvocation, ToolJob,
    ToolRegistry, ToolResult, ToolResultPublisher, ToolSpec,
};

pub mod hooks;
pub mod verification;
pub mod worktrees;
