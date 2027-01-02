mod command_delivery;
mod lifecycle_hooks;
mod verification;
use crate::compaction::{CompactionError, Compactor, NoCompactor};
#[cfg(test)]
use crate::history::ProviderCallId;
use crate::history::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, HistoryError,
    InMemoryHistory,
};
use crate::model::{
    Model, ModelError, ModelErrorKind, ModelErrorReason, ModelFailureFacts, ModelRequest,
    ModelResponse, ModelSample, TokenUsage,
};
use crate::thread_store::{
    JsonlThreadStore, PersistedCall, ThreadDisplayEntry, ThreadEvent, ThreadStoreError,
};
use crate::tools::{NoTools, ToolExecutionRuntime, ToolExecutor};
use std::time::Duration;
use tokio::sync::watch;

mod context_compaction;
use context_compaction::CompactionTrigger;
mod context_limit;
mod diagnostics;
mod doom_loop;
mod mcp_images;
mod model_sampling;
mod observations;
mod project_rule_state;
mod sampling_attempts;
mod turn_context;
#[cfg(test)]
mod user_image_tests;
mod user_images;
use tracing::Instrument;
mod skills;
mod tasks;
mod tool_batch;
mod turn_input;
pub(crate) use tasks::TurnExecutionReceipt;
pub use tasks::{CompactionOutcome, TaskKind};
#[cfg(test)]
mod turn_preparation_tests;
use context_limit::ContextLimit;
use mcp_images::McpTurnImages;
use observations::record_trace_into;
pub use observations::{
    CompactionFailureReason, ContentScope, ContextTokenSource, ObservationDeliveryError,
    ProcessContent, RunObservation, RunObserver, TraceEvent, TraceRecord,
};
use sampling_attempts::{ModelSamplingEvent, sample_compactor, sample_model};
pub use turn_input::{SteerError, TurnInput, TurnInputError, TurnInputHandle};
use user_images::UserTurnImages;

const CODING_INSTRUCTIONS: &str = include_str!("../prompts/coding.md");
const CANCELLED_TOOL_OUTPUT: &str = r#"{"error":{"code":"CallSkippedDueToCancellation","message":"tool call was not started because the turn was cancelled"}}"#;
const ABORTED_TOOL_OUTPUT: &str = r#"{"error":{"code":"CallAbortedResultUnconfirmed","message":"tool call was aborted; execution result is unconfirmed"}}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CancellationReason {
    Running,
    Cancelled,
    HookAbort,
}
#[derive(Debug, Clone)]
pub struct TurnCancellation {
    sender: watch::Sender<CancellationReason>,
}

impl Default for TurnCancellation {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnCancellation {
    pub fn new() -> Self {
        let (sender, _) = watch::channel(CancellationReason::Running);
        Self { sender }
    }

    pub fn cancel(&self) {
        self.sender.send_if_modified(|reason| {
            if *reason != CancellationReason::Running {
                return false;
            }
            *reason = CancellationReason::Cancelled;
            true
        });
    }

    pub(crate) fn abort_hook(&self) {
        self.sender.send_replace(CancellationReason::HookAbort);
    }

    /// An explicit Hook confirmation abort must not trigger automatic Steer retries.
    pub fn was_hook_aborted(&self) -> bool {
        *self.sender.borrow() == CancellationReason::HookAbort
    }

    pub fn is_cancelled(&self) -> bool {
        *self.sender.borrow() != CancellationReason::Running
    }

    pub async fn cancelled(&self) {
        let mut receiver = self.sender.subscribe();
        while *receiver.borrow_and_update() == CancellationReason::Running {
            if receiver.changed().await.is_err() {
                break;
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct FinalAnswer {
    content: String,
    elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoredConversationEntry {
    SessionBoundary(String),
    TurnStarted {
        task_kind: TaskKind,
        session_id: String,
        turn_id: u64,
    },
    TurnCompleted {
        elapsed_ms: Option<u64>,
    },
    CompactionBoundary {
        sequence: Option<u64>,
    },
    UserMessage(String),
    UserMessageWithImages {
        content: String,
        attachments: Vec<crate::user_image::ImageAttachmentRef>,
    },
    CollaborationMessage(crate::collaboration_input::CollaborationMessage),
    PeerThreadMessage(crate::collaboration_input::PeerThreadInput),
    CommandActivity(crate::command_activity::CommandActivity),
    AssistantMessage {
        content: String,
        delivered: bool,
    },
    AssistantProcessMessage {
        session_id: String,
        turn_id: u64,
        message_id: String,
        content: String,
    },
    ToolCalls {
        count: usize,
    },
    ToolOutput {
        is_error: bool,
    },
    ToolCall(crate::thread_store::ThreadToolCall),
    CallOutcomeUnknown,
    TurnFailed(String),
    TurnCancelled,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredSessionView {
    pub usage: crate::usage::UsageSnapshot,
    pub history_entries: usize,
    pub conversation: Vec<RestoredConversationEntry>,
    pub context: Option<RestoredContextState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoredContextState {
    pub tokens: u64,
    pub input_capacity_tokens: u64,
    pub threshold_tokens: u64,
    pub source: ContextTokenSource,
}

impl FinalAnswer {
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Total execution time of the successfully completed Turn, excluding client queues.
    pub fn elapsed_ms(&self) -> u64 {
        self.elapsed_ms
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentLimits {
    max_parallel_tool_calls: Option<usize>,
    context_limit: ContextLimit,
    auto_compact_threshold_bytes: Option<usize>,
    token_context: Option<TokenContextPolicy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenContextPolicy {
    context_window_tokens: u64,
    output_reserve_tokens: u64,
    auto_compact_threshold_tokens: u64,
}

impl TokenContextPolicy {
    pub fn new(
        context_window_tokens: u64,
        output_reserve_tokens: u64,
        auto_compact_threshold_tokens: u64,
    ) -> Result<Self, AgentLimitsError> {
        if context_window_tokens == 0 {
            return Err(AgentLimitsError::ZeroTokenContextWindow);
        }
        if output_reserve_tokens >= context_window_tokens {
            return Err(AgentLimitsError::OutputReserveExhaustsContextWindow);
        }
        let input_capacity = context_window_tokens - output_reserve_tokens;
        if auto_compact_threshold_tokens == 0 || auto_compact_threshold_tokens > input_capacity {
            return Err(AgentLimitsError::InvalidTokenAutoCompactThreshold);
        }
        Ok(Self {
            context_window_tokens,
            output_reserve_tokens,
            auto_compact_threshold_tokens,
        })
    }

    pub fn input_capacity(self) -> u64 {
        self.context_window_tokens - self.output_reserve_tokens
    }
}

impl AgentLimits {
    pub fn new(
        max_parallel_tool_calls: usize,
        max_model_request_bytes: usize,
    ) -> Result<Self, AgentLimitsError> {
        Self::with_tool_parallel_limit(Some(max_parallel_tool_calls), max_model_request_bytes)
    }

    /// None leaves ordinary calls to the declared Shared/Exclusive Step order.
    pub fn with_tool_parallel_limit(
        max_parallel_tool_calls: Option<usize>,
        max_model_request_bytes: usize,
    ) -> Result<Self, AgentLimitsError> {
        if max_parallel_tool_calls == Some(0) {
            return Err(AgentLimitsError::ZeroParallelToolCallLimit);
        }
        if max_model_request_bytes == 0 {
            return Err(AgentLimitsError::ZeroModelRequestByteLimit);
        }
        Ok(Self {
            max_parallel_tool_calls,
            context_limit: ContextLimit::new(max_model_request_bytes),
            auto_compact_threshold_bytes: None,
            token_context: None,
        })
    }

    pub fn max_parallel_tool_calls(self) -> Option<usize> {
        self.max_parallel_tool_calls
    }

    pub fn input_capacity_tokens(self) -> Option<u64> {
        self.token_context.map(TokenContextPolicy::input_capacity)
    }

    pub fn max_model_request_bytes(self) -> usize {
        self.context_limit.limit_bytes()
    }

    pub fn with_auto_compact_threshold(
        mut self,
        threshold_bytes: usize,
    ) -> Result<Self, AgentLimitsError> {
        if threshold_bytes == 0 {
            return Err(AgentLimitsError::ZeroAutoCompactThreshold);
        }
        if threshold_bytes > self.max_model_request_bytes() {
            return Err(AgentLimitsError::AutoCompactThresholdExceedsRequestLimit);
        }
        self.auto_compact_threshold_bytes = Some(threshold_bytes);
        Ok(self)
    }

    pub fn with_token_context(mut self, policy: TokenContextPolicy) -> Self {
        self.token_context = Some(policy);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentLimitsError {
    ZeroParallelToolCallLimit,
    ZeroModelRequestByteLimit,
    ZeroAutoCompactThreshold,
    AutoCompactThresholdExceedsRequestLimit,
    ZeroTokenContextWindow,
    OutputReserveExhaustsContextWindow,
    InvalidTokenAutoCompactThreshold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelRequestTiming {
    wait_notice_after: Duration,
    deadline: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelRetryPolicy {
    max_attempts: u8,
    initial_backoff: Duration,
}

impl ModelRetryPolicy {
    pub fn new(max_attempts: u8, initial_backoff: Duration) -> Result<Self, ModelRetryPolicyError> {
        if max_attempts == 0 {
            return Err(ModelRetryPolicyError::ZeroAttempts);
        }
        if initial_backoff.is_zero() {
            return Err(ModelRetryPolicyError::ZeroBackoff);
        }
        Ok(Self {
            max_attempts,
            initial_backoff,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRetryPolicyError {
    ZeroAttempts,
    ZeroBackoff,
    MissingRequestTiming,
}

impl ModelRequestTiming {
    pub fn new(
        wait_notice_after: Duration,
        deadline: Duration,
    ) -> Result<Self, ModelRequestTimingError> {
        if wait_notice_after.is_zero() {
            return Err(ModelRequestTimingError::ZeroWaitNotice);
        }
        if deadline.is_zero() {
            return Err(ModelRequestTimingError::ZeroDeadline);
        }
        if wait_notice_after >= deadline {
            return Err(ModelRequestTimingError::WaitNoticeNotBeforeDeadline);
        }
        Ok(Self {
            wait_notice_after,
            deadline,
        })
    }

    pub fn wait_notice_after(self) -> Duration {
        self.wait_notice_after
    }

    pub fn deadline(self) -> Duration {
        self.deadline
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRequestTimingError {
    ZeroWaitNotice,
    ZeroDeadline,
    WaitNoticeNotBeforeDeadline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadId(String);

impl ThreadId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionId(String);

impl SessionId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionIdentity {
    thread_id: ThreadId,
    session_id: SessionId,
}

impl SessionIdentity {
    pub fn new(
        thread_id: impl Into<String>,
        session_id: impl Into<String>,
    ) -> Result<Self, SessionIdentityError> {
        let thread_id = thread_id.into();
        let session_id = session_id.into();
        if thread_id.trim().is_empty() {
            return Err(SessionIdentityError::EmptyThreadId);
        }
        if session_id.trim().is_empty() {
            return Err(SessionIdentityError::EmptySessionId);
        }
        Ok(Self {
            thread_id: ThreadId(thread_id),
            session_id: SessionId(session_id),
        })
    }

    pub fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }

    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionIdentityError {
    EmptyThreadId,
    EmptySessionId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnId(u64);

impl TurnId {
    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepId(u64);

impl StepId {
    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSequence(u64);

impl EventSequence {
    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum TurnError {
    Cancelled,
    RepeatedToolCalls,
    Skills(crate::skills::SkillError),
    ProjectInstructions(crate::project_instructions::InstructionLoadError),
    Model {
        kind: ModelErrorKind,
        reason: Option<ModelErrorReason>,
        diagnostic: String,
        facts: Option<ModelFailureFacts>,
    },
    History(HistoryError),
    ContextLimitExceeded {
        limit_bytes: usize,
        actual_bytes: usize,
    },
    ContextTokenLimitExceeded {
        limit_tokens: u64,
        actual_tokens: u64,
    },
    CompactionFailed {
        error: CompactionError,
    },
    IneffectiveCompaction {
        before_bytes: usize,
        after_bytes: usize,
    },
    ContextLimitExceededAfterCompaction {
        limit_bytes: usize,
        actual_bytes: usize,
    },
    ContextTokenLimitExceededAfterCompaction {
        limit_tokens: u64,
        actual_tokens: u64,
    },
    ThreadStore(ThreadStoreError),
    SessionUnavailableAfterPersistenceFailure,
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
    RepeatedToolCalls,
    Skills,
    ProjectInstructions,
    Model,
    History,
    ContextLimit,
    Compaction,
    IneffectiveCompaction,
    ContextLimitAfterCompaction,
}

impl TurnFailureKind {
    fn as_persisted_str(self) -> &'static str {
        match self {
            Self::RepeatedToolCalls => "repeated_tool_calls",
            Self::Skills => "skills",
            Self::ProjectInstructions => "project_instructions",
            Self::Model => "model",
            Self::History => "history",
            Self::ContextLimit => "context_limit",
            Self::Compaction => "compaction",
            Self::IneffectiveCompaction => "ineffective_compaction",
            Self::ContextLimitAfterCompaction => "context_limit_after_compaction",
        }
    }
}

impl From<ModelError> for TurnError {
    fn from(error: ModelError) -> Self {
        let facts = error.facts();
        let (kind, reason, diagnostic) = error.into_parts();
        Self::Model {
            kind,
            reason,
            diagnostic,
            facts,
        }
    }
}

impl From<crate::skills::SkillError> for TurnError {
    fn from(error: crate::skills::SkillError) -> Self {
        if error == crate::skills::SkillError::Cancelled {
            Self::Cancelled
        } else {
            Self::Skills(error)
        }
    }
}

impl From<HistoryError> for TurnError {
    fn from(error: HistoryError) -> Self {
        Self::History(error)
    }
}

/// Prepared together at a Turn boundary, without replacing history or tool ownership.
pub struct PreparedTurn<M, C> {
    pub model: M,
    pub compactor: C,
    pub limits: AgentLimits,
    pub notice: Option<String>,
    pub model_request_timing: Option<ModelRequestTiming>,
    pub usage_model_identity: Option<crate::usage::UsageModelIdentity>,
}

type TurnPreparation<M, C> =
    Box<dyn FnMut(&[HistoryEntry]) -> Result<Option<PreparedTurn<M, C>>, ModelError> + Send>;

/// The still-authorized prior model, reconstructed by the application host.
pub struct DownshiftSource<M> {
    pub model: M,
    pub identity: crate::usage::UsageModelIdentity,
    pub input_capacity: u64,
    pub deadline: std::time::Duration,
}

struct DownshiftModels<M> {
    current: Box<dyn Fn() -> crate::thread_store::SampledModelContext + Send>,
    previous: Box<
        dyn FnMut(&crate::thread_store::SampledModelContext, u64) -> Option<DownshiftSource<M>>
            + Send,
    >,
}

pub struct Agent<M, T = NoTools, C = NoCompactor> {
    hooks: Option<crate::hooks::HookManager>,
    verification: Option<crate::verification::Verification>,
    hook_feedback: Vec<String>,
    collaboration_inbox: Option<crate::collaboration_input::CollaborationInbox>,
    command_deliveries: command_delivery::CommandDeliveries,
    turn_input: TurnInputHandle,
    model: M,
    tool_executor: T,
    tool_runner: ToolExecutionRuntime,
    history: InMemoryHistory,
    limits: AgentLimits,
    next_call_id: u64,
    identity: SessionIdentity,
    cache_root_thread_id: Option<String>,
    usage_model_identity: Option<crate::usage::UsageModelIdentity>,
    last_usage_context: Option<crate::usage::UsageSample>,
    next_turn_id: u64,
    next_event_sequence: u64,
    trace_records: Vec<TraceRecord>,
    run_observer: Option<Box<dyn RunObserver>>,
    model_request_timing: Option<ModelRequestTiming>,
    model_retry_policy: Option<ModelRetryPolicy>,
    thread_store: Option<JsonlThreadStore>,
    compactor: C,
    turn_preparation: Option<TurnPreparation<M, C>>,
    downshift_source: Option<DownshiftModels<M>>,
    token_anchor: Option<(u64, u64)>,
    project_rules: project_rule_state::ProjectRuleState,
    persistence_failed: bool,
}

struct PreparedModelRequest {
    request: ModelRequest,
    world_state: Option<crate::world_state::WorldStateUpdate>,
    encoded_bytes: usize,
    estimated_tokens: Option<u64>,
}

impl<M> Agent<M, NoTools, NoCompactor>
where
    M: Model + Send,
{
    pub fn new(model: M, limits: AgentLimits, identity: SessionIdentity) -> Self {
        Self {
            model,
            hooks: None,
            verification: None,
            hook_feedback: Vec::new(),
            collaboration_inbox: None,
            command_deliveries: Default::default(),
            turn_input: TurnInputHandle::default(),
            tool_executor: NoTools,
            tool_runner: ToolExecutionRuntime::with_capacity(None),
            history: InMemoryHistory::new(),
            limits,
            next_call_id: 1,
            identity,
            cache_root_thread_id: None,
            usage_model_identity: None,
            last_usage_context: None,
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            turn_preparation: None,
            downshift_source: None,
            token_anchor: None,
            project_rules: project_rule_state::ProjectRuleState::default(),
            persistence_failed: false,
        }
    }
}

impl<M, T> Agent<M, T, NoCompactor>
where
    M: Model + Send,
    T: ToolExecutor,
{
    pub fn with_tool_executor(
        model: M,
        tool_executor: T,
        limits: AgentLimits,
        identity: SessionIdentity,
    ) -> Self {
        // The local pre-Turn estimate includes the already authorized
        // assembly snapshot; actual sampling always refreshes at Task entry.
        let mut project_rules = project_rule_state::ProjectRuleState::default();
        project_rules.prepare(
            tool_executor.project_instructions(),
            tool_executor.project_instruction_provenance(),
            model.project_rule_projection_scope(),
            false,
        );
        Self {
            model,
            hooks: None,
            verification: None,
            hook_feedback: Vec::new(),
            collaboration_inbox: None,
            command_deliveries: Default::default(),
            turn_input: TurnInputHandle::default(),
            tool_executor,
            tool_runner: ToolExecutionRuntime::with_capacity(None),
            history: InMemoryHistory::new(),
            limits,
            next_call_id: 1,
            identity,
            cache_root_thread_id: None,
            usage_model_identity: None,
            last_usage_context: None,
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            turn_preparation: None,
            downshift_source: None,
            token_anchor: None,
            project_rules,
            persistence_failed: false,
        }
    }
}

impl<M, T, C> Agent<M, T, C>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    pub fn map_tool_executor<U: ToolExecutor>(self, map: impl FnOnce(T) -> U) -> Agent<M, U, C> {
        Agent {
            hooks: self.hooks,
            verification: self.verification,
            hook_feedback: self.hook_feedback,
            collaboration_inbox: self.collaboration_inbox,
            command_deliveries: self.command_deliveries,
            turn_input: self.turn_input,
            model: self.model,
            tool_executor: map(self.tool_executor),
            tool_runner: self.tool_runner,
            history: self.history,
            limits: self.limits,
            next_call_id: self.next_call_id,
            identity: self.identity,
            cache_root_thread_id: self.cache_root_thread_id,
            usage_model_identity: self.usage_model_identity,
            last_usage_context: self.last_usage_context,
            next_turn_id: self.next_turn_id,
            next_event_sequence: self.next_event_sequence,
            trace_records: self.trace_records,
            run_observer: self.run_observer,
            model_request_timing: self.model_request_timing,
            model_retry_policy: self.model_retry_policy,
            thread_store: self.thread_store,
            compactor: self.compactor,
            turn_preparation: self.turn_preparation,
            downshift_source: self.downshift_source,
            token_anchor: self.token_anchor,
            project_rules: self.project_rules,
            persistence_failed: self.persistence_failed,
        }
    }

    pub fn approval_broker(&self) -> Option<crate::approvals::ApprovalBroker> {
        self.tool_executor
            .approval_session()
            .map(|session| session.broker().clone())
    }

    pub fn approval_session(&self) -> Option<crate::approvals::ApprovalSession> {
        self.tool_executor.approval_session().cloned()
    }

    pub fn effective_permissions_snapshot(
        &self,
    ) -> Option<crate::permissions::EffectivePermissions> {
        self.tool_executor.effective_permissions_snapshot()
    }
    pub fn with_collaboration_inbox(
        mut self,
        inbox: crate::collaboration_input::CollaborationInbox,
    ) -> Self {
        self.collaboration_inbox = Some(inbox);
        self
    }
    pub fn is_unavailable(&self) -> bool {
        self.persistence_failed
    }
    pub fn collaboration_inbox(&self) -> Option<crate::collaboration_input::CollaborationInbox> {
        self.collaboration_inbox.clone()
    }
    pub async fn run_collaboration_turn(
        &mut self,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_collaboration_turn_with_receipt(cancellation, &mut TurnExecutionReceipt::default())
            .await
    }

    pub(crate) async fn run_collaboration_turn_with_receipt(
        &mut self,
        cancellation: &TurnCancellation,
        receipt: &mut TurnExecutionReceipt,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_regular_task(tasks::RegularTask::Collaboration, cancellation, receipt)
            .await
    }
    /// Bind a shared execution owner before running this Agent.
    pub fn with_tool_execution_runtime(mut self, runtime: ToolExecutionRuntime) -> Self {
        assert_eq!(
            self.next_turn_id, 1,
            "bind the execution runtime before starting any Turn"
        );
        self.tool_runner = runtime;
        self
    }

    pub fn with_auto_compactor<C2: Compactor>(
        self,
        compactor: C2,
        threshold_bytes: usize,
    ) -> Result<Agent<M, T, C2>, AgentLimitsError> {
        assert!(
            self.turn_preparation.is_none(),
            "bind the Turn preparation after choosing the compactor type"
        );
        let limits = self.limits.with_auto_compact_threshold(threshold_bytes)?;
        Ok(Agent {
            hooks: self.hooks,
            verification: self.verification,
            hook_feedback: self.hook_feedback,
            collaboration_inbox: self.collaboration_inbox,
            command_deliveries: self.command_deliveries,
            turn_input: self.turn_input,
            model: self.model,
            tool_executor: self.tool_executor,
            tool_runner: self.tool_runner,
            history: self.history,
            limits,
            next_call_id: self.next_call_id,
            identity: self.identity,
            cache_root_thread_id: self.cache_root_thread_id,
            usage_model_identity: self.usage_model_identity,
            last_usage_context: self.last_usage_context,
            next_turn_id: self.next_turn_id,
            next_event_sequence: self.next_event_sequence,
            trace_records: self.trace_records,
            run_observer: self.run_observer,
            model_request_timing: self.model_request_timing,
            model_retry_policy: self.model_retry_policy,
            thread_store: self.thread_store,
            compactor,
            turn_preparation: None,
            downshift_source: self.downshift_source,
            token_anchor: self.token_anchor,
            project_rules: self.project_rules,
            persistence_failed: self.persistence_failed,
        })
    }

    /// Resolve the model once immediately before each Turn, before recording its input.
    /// Bind this after selecting the compactor type. An error rejects this Turn;
    /// it never falls back to sampling the previously installed model.
    pub fn with_turn_preparation(
        mut self,
        preparation: impl FnMut(&[HistoryEntry]) -> Result<Option<PreparedTurn<M, C>>, ModelError>
        + Send
        + 'static,
    ) -> Self {
        self.turn_preparation = Some(Box::new(preparation));
        self
    }

    /// Bind a lazy, host-owned prior-model resolver. It is consulted only when an
    /// ordinary first request is measured above the selected model's hard budget.
    pub fn with_downshift_source(
        mut self,
        current: impl Fn() -> crate::thread_store::SampledModelContext + Send + 'static,
        previous: impl FnMut(
            &crate::thread_store::SampledModelContext,
            u64,
        ) -> Option<DownshiftSource<M>>
        + Send
        + 'static,
    ) -> Self {
        self.downshift_source = Some(DownshiftModels {
            current: Box::new(current),
            previous: Box::new(previous),
        });
        self
    }

    /// Applies to Step sampling and compaction, with a fresh deadline for each request operation.
    pub fn with_model_request_timing(mut self, timing: ModelRequestTiming) -> Self {
        self.model_request_timing = Some(timing);
        self
    }

    /// Freeze the actual configured model identity for request accounting.
    pub fn with_usage_model_identity(mut self, identity: crate::usage::UsageModelIdentity) -> Self {
        assert_eq!(
            self.next_turn_id, 1,
            "bind usage identity before starting any Turn"
        );
        self.usage_model_identity = Some(identity);
        self
    }

    /// Root conversation identity for provider prompt-cache affinity. A root
    /// Agent leaves this unset and falls back to its own ThreadId.
    pub fn with_cache_root_thread_id(mut self, thread_id: impl Into<String>) -> Self {
        self.cache_root_thread_id = Some(thread_id.into());
        self
    }

    /// Bounds model and compaction attempts; never retries validation, persistence, or tools.
    pub fn with_model_retry_policy(
        mut self,
        policy: ModelRetryPolicy,
    ) -> Result<Self, ModelRetryPolicyError> {
        if self.model_request_timing.is_none() {
            return Err(ModelRetryPolicyError::MissingRequestTiming);
        }
        self.model_retry_policy = Some(policy);
        Ok(self)
    }

    pub fn with_run_observer(mut self, observer: impl RunObserver + 'static) -> Self {
        self.run_observer = Some(Box::new(observer));
        self
    }

    pub fn with_thread_store(
        mut self,
        thread_store: JsonlThreadStore,
    ) -> Result<Self, ThreadStoreError> {
        if thread_store.thread_id() != self.identity.thread_id.as_str() {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        if self
            .tool_executor
            .repository_binding()
            .is_some_and(|repository| repository.root() != thread_store.repository().root())
        {
            return Err(ThreadStoreError::RepositoryMismatch);
        }
        self.history = thread_store.restored_history().clone();
        self.next_call_id = thread_store.next_call_id();
        self.thread_store = Some(thread_store);
        Ok(self)
    }

    /// A read-only boundary over this writer's successfully committed records.
    pub(crate) fn idle_child_unload_check(
        &self,
    ) -> Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>> {
        self.thread_store.as_ref()?;
        self.tool_executor.idle_child_unload_check()
    }

    /// Only child terminal publication calls this. Ordinary shared children do
    /// not snapshot or allocate a worktree.
    pub(crate) fn finish_worktree(&self) -> Option<serde_json::Value> {
        let root = self.tool_executor.repository_binding()?.root();
        let mut worktree = crate::worktrees::ManagedWorktree::for_path(root).ok()??;
        let safe_to_clean = self.idle_child_unload_check().is_none_or(|check| check());
        Some(
            match if safe_to_clean {
                worktree.finish()
            } else {
                worktree.view()
            } {
                Ok(view) => {
                    serde_json::json!({"id":view.worktree.id,"path":view.worktree.path,"branch":view.worktree.branch,"state":view.worktree.state,"files":view.files,"summary":view.summary})
                }
                Err(error) => serde_json::json!({"path":root,"preserved":true,"error":error}),
            },
        )
    }

    pub fn owns_root_thread(&self) -> bool {
        self.thread_store
            .as_ref()
            .is_some_and(|store| store.subagent_origin().is_none())
    }

    /// Record an acknowledged host selection in this root thread's owned store.
    pub fn persist_working_model_selection(
        &mut self,
        selection: crate::subagent_catalog::SavedModelIdentity,
    ) -> Result<(), ThreadStoreError> {
        self.thread_store
            .as_mut()
            .ok_or(ThreadStoreError::ThreadMismatch)?
            .set_working_model_selection(selection)
    }

    pub fn thread_read_handle(&self) -> Option<crate::thread_store::ThreadReadHandle> {
        self.thread_store
            .as_ref()
            .map(JsonlThreadStore::read_handle)
    }

    pub fn restored_session_view(&self) -> RestoredSessionView {
        let conversation = self.thread_store.as_ref().map_or_else(
            || {
                self.history
                    .entries()
                    .iter()
                    .filter(|entry| !matches!(entry, HistoryEntry::WorldState(_)))
                    .map(|entry| match entry {
                        HistoryEntry::WorldState(_) => {
                            unreachable!("host facts are not conversation messages")
                        }
                        HistoryEntry::CompactionSummary(_) => {
                            RestoredConversationEntry::CompactionBoundary { sequence: None }
                        }
                        HistoryEntry::UserMessage(content) => {
                            RestoredConversationEntry::UserMessage(content.clone())
                        }
                        HistoryEntry::Collaboration(message) => {
                            RestoredConversationEntry::CollaborationMessage(message.clone())
                        }
                        HistoryEntry::PeerThread(input) => {
                            RestoredConversationEntry::PeerThreadMessage(input.clone())
                        }
                        HistoryEntry::UserMessageWithImages {
                            content,
                            attachments,
                        } => RestoredConversationEntry::UserMessageWithImages {
                            content: content.clone(),
                            attachments: attachments.clone(),
                        },
                        HistoryEntry::SkillContext(context) => {
                            RestoredConversationEntry::UserMessage(context.model_content())
                        }
                        HistoryEntry::SkillUsageManifest(manifest) => {
                            RestoredConversationEntry::UserMessage(manifest.model_content())
                        }
                        HistoryEntry::AssistantMessage(content)
                        | HistoryEntry::AssistantMessageWithState { content, .. } => {
                            RestoredConversationEntry::AssistantMessage {
                                content: content.clone(),
                                delivered: true,
                            }
                        }
                        HistoryEntry::CommandCompletions(commands) => commands
                            .last()
                            .cloned()
                            .map(RestoredConversationEntry::CommandActivity)
                            .expect("nonempty command completion batch"),
                        HistoryEntry::FunctionCallBatch(batch) => {
                            RestoredConversationEntry::ToolCalls {
                                count: batch.calls().len(),
                            }
                        }
                        HistoryEntry::FunctionCallOutput(output) => {
                            RestoredConversationEntry::ToolOutput {
                                is_error: output.is_error(),
                            }
                        }
                    })
                    .collect()
            },
            |store| {
                store
                    .display_history()
                    .iter()
                    .map(|entry| match entry {
                        ThreadDisplayEntry::SessionBoundary { session_id } => {
                            RestoredConversationEntry::SessionBoundary(session_id.clone())
                        }
                        ThreadDisplayEntry::TurnStarted {
                            task_kind,
                            session_id,
                            turn_id,
                        } => RestoredConversationEntry::TurnStarted {
                            task_kind: *task_kind,
                            session_id: session_id.clone(),
                            turn_id: *turn_id,
                        },
                        ThreadDisplayEntry::TurnCompleted { elapsed_ms } => {
                            RestoredConversationEntry::TurnCompleted {
                                elapsed_ms: *elapsed_ms,
                            }
                        }
                        ThreadDisplayEntry::UserMessage(content) => {
                            RestoredConversationEntry::UserMessage(content.clone())
                        }
                        ThreadDisplayEntry::UserMessageWithImages {
                            content,
                            attachments,
                        } => RestoredConversationEntry::UserMessageWithImages {
                            content: content.clone(),
                            attachments: attachments.clone(),
                        },
                        ThreadDisplayEntry::CommandActivity(activity) => {
                            let mut activity = activity.clone();
                            if activity.session_id != self.identity.session_id.as_str() {
                                activity.forget_live_state();
                            }
                            RestoredConversationEntry::CommandActivity(activity)
                        }
                        ThreadDisplayEntry::CollaborationMessage(message) => {
                            RestoredConversationEntry::CollaborationMessage(message.clone())
                        }
                        ThreadDisplayEntry::PeerThreadMessage(input) => {
                            RestoredConversationEntry::PeerThreadMessage(input.clone())
                        }
                        ThreadDisplayEntry::AssistantMessage { content, delivered } => {
                            RestoredConversationEntry::AssistantMessage {
                                content: content.clone(),
                                delivered: *delivered,
                            }
                        }
                        ThreadDisplayEntry::AssistantProcessMessage {
                            session_id,
                            turn_id,
                            message_id,
                            content,
                        } => RestoredConversationEntry::AssistantProcessMessage {
                            session_id: session_id.clone(),
                            turn_id: *turn_id,
                            message_id: message_id.clone(),
                            content: content.clone(),
                        },
                        ThreadDisplayEntry::ToolCalls { count } => {
                            RestoredConversationEntry::ToolCalls { count: *count }
                        }
                        ThreadDisplayEntry::ToolOutput { is_error } => {
                            RestoredConversationEntry::ToolOutput {
                                is_error: *is_error,
                            }
                        }
                        ThreadDisplayEntry::ToolCall(tool) => {
                            RestoredConversationEntry::ToolCall(tool.clone())
                        }
                        ThreadDisplayEntry::CallOutcomeUnknown => {
                            RestoredConversationEntry::CallOutcomeUnknown
                        }
                        ThreadDisplayEntry::TurnFailed { kind } => {
                            RestoredConversationEntry::TurnFailed(kind.clone())
                        }
                        ThreadDisplayEntry::TurnCancelled => {
                            RestoredConversationEntry::TurnCancelled
                        }
                        ThreadDisplayEntry::Interrupted => RestoredConversationEntry::Interrupted,
                        ThreadDisplayEntry::CompactionCheckpoint { sequence } => {
                            RestoredConversationEntry::CompactionBoundary {
                                sequence: Some(*sequence),
                            }
                        }
                    })
                    .collect()
            },
        );
        let request = self.model_request(self.history.entries().to_vec()).ok();
        let context = self.limits.token_context.and_then(|policy| {
            self.model
                .estimate_request_tokens(request.as_ref()?)
                .map(|tokens| RestoredContextState {
                    tokens,
                    input_capacity_tokens: policy.input_capacity(),
                    threshold_tokens: policy.auto_compact_threshold_tokens,
                    source: ContextTokenSource::Estimated,
                })
        });
        RestoredSessionView {
            usage: self
                .thread_store
                .as_ref()
                .map(|store| store.usage_snapshot().clone())
                .unwrap_or_default(),
            history_entries: self.history.entries().len(),
            conversation,
            context,
        }
    }

    pub async fn run_turn(
        &mut self,
        question: impl Into<String>,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_turn_with_cancellation(question, &TurnCancellation::new())
            .await
    }

    pub fn turn_input_handle(&self) -> TurnInputHandle {
        self.turn_input.clone()
    }

    pub fn session_identity(&self) -> &SessionIdentity {
        &self.identity
    }

    /// A prediction for the control plane's durable admission record. Only the
    /// single owning SessionPort may compare it with the actual TurnStarted.
    pub fn next_peer_turn_id(&self) -> u64 {
        self.next_turn_id
    }

    /// Starts a separate, non-human top-level Turn. Never enables human Steer,
    /// commits a UserMessageSubmitted, or authorizes Skills from peer text.
    pub async fn run_peer_thread_turn(
        &mut self,
        input: crate::collaboration_input::PeerThreadInput,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        if !input.is_valid()
            || input.source_thread_id() == self.identity.thread_id().as_str()
            || self
                .thread_store
                .as_ref()
                .is_none_or(|store| store.subagent_origin().is_some())
        {
            return Err(TurnError::Model {
                kind: ModelErrorKind::LocalRejected,
                reason: None,
                diagnostic: "invalid_peer_thread_input".into(),
                facts: None,
            });
        }
        self.run_regular_task(
            tasks::RegularTask::PeerThread(input),
            cancellation,
            &mut TurnExecutionReceipt::default(),
        )
        .await
    }

    /// Internal creation acknowledgement, separate from best-effort observers.
    pub(crate) async fn run_turn_with_initial_commit(
        &mut self,
        input: TurnInput,
        cancellation: &TurnCancellation,
        receipt: &mut TurnExecutionReceipt,
        committed: impl FnOnce(TurnId) + Send + 'static,
        subagent_source: Option<crate::collaboration_input::CollaborationSource>,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_regular_task(
            tasks::RegularTask::Submitted {
                input,
                committed: Some(Box::new(committed)),
                subagent_source,
            },
            cancellation,
            receipt,
        )
        .await
    }

    /// Explicit opt-in; existing callers keep their single-input Turn behavior.
    pub async fn run_turn_with_steering(
        &mut self,
        input: TurnInput,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_regular_task(
            tasks::RegularTask::Submitted {
                input,
                committed: None,
                subagent_source: None,
            },
            cancellation,
            &mut TurnExecutionReceipt::default(),
        )
        .await
    }

    pub async fn run_edited_turn(
        &mut self,
        request: crate::EditRequest,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        let operation_id = request.operation_id.clone();
        let input_id = request.input_id.clone();
        let reject = |error: crate::EditError| TurnError::Model {
            kind: ModelErrorKind::LocalRejected,
            reason: None,
            diagnostic: error.code().into(),
            facts: None,
        };
        let prepared = self
            .thread_store
            .as_ref()
            .ok_or(crate::EditError::InvalidSource)
            .and_then(|store| store.prepare_edit(request));
        let mut execution = TurnExecutionReceipt::default();
        let result = match prepared {
            Ok(prepared) => {
                self.run_regular_task(
                    tasks::RegularTask::Edited(Box::new(prepared)),
                    cancellation,
                    &mut execution,
                )
                .await
            }
            Err(error) => Err(reject(error)),
        };
        if let Err(error) = &result
            && execution.started_turn().is_none()
        {
            let (code, unknown) = match error {
                TurnError::Model { diagnostic, .. } if diagnostic.starts_with("edit_") => {
                    (diagnostic.clone(), false)
                }
                TurnError::Model {
                    reason: Some(ModelErrorReason::UnsupportedUserImages),
                    ..
                } => ("model_images_unsupported".into(), false),
                TurnError::ThreadStore(_)
                | TurnError::SessionUnavailableAfterPersistenceFailure => {
                    ("edit_storage_unavailable".into(), true)
                }
                _ => ("edit_not_admitted".into(), false),
            };
            self.observe_run(RunObservation::UserInputEditRejected {
                thread_id: self.identity.thread_id.clone(),
                session_id: self.identity.session_id.clone(),
                operation_id,
                input_id,
                code,
                unknown,
            });
        }
        result
    }

    fn commit_edited_input(
        &mut self,
        turn_id: TurnId,
        prepared: &crate::thread_store::PreparedEdit,
        sampled_model_context: Option<crate::SampledModelContext>,
    ) -> Result<(), TurnError> {
        let store = self
            .thread_store
            .as_mut()
            .ok_or(TurnError::ThreadStore(ThreadStoreError::InvalidRecord))?;
        let (receipt, _) = store
            .commit_edit(
                prepared,
                self.identity.session_id.as_str(),
                turn_id.value(),
                sampled_model_context,
            )
            .map_err(|error| {
                self.persistence_failed = true;
                TurnError::ThreadStore(error)
            })?;
        self.history = store.restored_history().clone();
        self.token_anchor = None;
        let retained_conversation = self.restored_session_view().conversation;
        self.observe_run(RunObservation::UserInputEdited {
            thread_id: self.identity.thread_id.clone(),
            session_id: self.identity.session_id.clone(),
            turn_id,
            receipt,
            retained_conversation,
        });
        Ok(())
    }

    pub async fn run_turn_with_cancellation(
        &mut self,
        question: impl Into<String>,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_regular_task(
            tasks::RegularTask::Question(question.into()),
            cancellation,
            &mut TurnExecutionReceipt::default(),
        )
        .await
    }

    async fn run_turn_steps(
        &mut self,
        task: &mut tasks::TaskContext<'_>,
        step_sequence: &mut u64,
        initial_input_range: &mut Option<std::ops::Range<usize>>,
        mcp_images: &mut McpTurnImages,
        user_images: &mut UserTurnImages,
    ) -> Result<tasks::TaskOutput, TurnError> {
        let (turn_id, cancellation, active, steerable) =
            (task.turn_id, task.cancellation, task.active, task.steerable);
        let peer_dispatch_id = task.peer_dispatch_id;
        let history = self.history.entries();
        let capture_tool_prefix = self.tool_executor.mcp_runtime_view().is_some()
            && !self.incremental_tool_window(history, false)
            && latest_world_state(history)
                .is_none_or(|state| state.tool_prefix.is_none() && state.tool_catalog.is_none());
        let existing_tool_window = !history.iter().all(first_request_input);
        // Discovery before admission is transient. Only the accepted World State
        // can supply this prefix to a later Step or Turn.
        let mut pending_tool_prefix = None;
        if capture_tool_prefix && existing_tool_window && !cancellation.is_cancelled() {
            if let Some(bootstrap) = self
                .tool_executor
                .prepare_initial_tool_catalog(cancellation.clone())
            {
                bootstrap.await;
            }
            if !cancellation.is_cancelled() {
                pending_tool_prefix = Some(self.tool_prefix(false));
            }
        }
        if !cancellation.is_cancelled()
            && let Some(discovery) = self
                .tool_executor
                .prepare_tool_catalog(cancellation.clone())
        {
            // Host lifecycle only. Discovery has its own cancellation/cleanup
            // and is not represented as a model tool call or a history event.
            discovery.await;
        }
        if !cancellation.is_cancelled() {
            let restored = restored_mcp_declarations(self.history.entries());
            if !restored.is_empty() {
                self.tool_executor
                    .restore_mcp_deferred_declarations(&restored);
            }
        }
        if capture_tool_prefix && !existing_tool_window && !cancellation.is_cancelled() {
            pending_tool_prefix =
                Some(self.tool_prefix(self.model.capabilities().mcp_tool_dispatch));
        }
        let mut use_compacted_request_once = false;
        let mut stop_hook_retries = 0usize;
        let mut repetition = doom_loop::Repetition::default();
        let mut repetition_warned = false;
        let mut verification_state = verification::GateTurn::new(self.history.entries());

        loop {
            if cancellation.is_cancelled() {
                return Err(TurnError::Cancelled);
            }
            // Initial input receives its first sampling before later supplements.
            if *step_sequence > 0 {
                let pending = active.take_pending();
                // Admission into the pending queue is not model authorization.
                // A rejected prompt must never be projected, even on a later turn.
                // Preserve all successfully checked inputs before skill resolution.
                for input in &pending {
                    self.check_user_prompt_hook(
                        input.content(),
                        turn_id,
                        StepId(*step_sequence + 1),
                        cancellation,
                    )
                    .await?;
                    let index = self.history.entries().len();
                    self.record_turn_input(turn_id, input.clone()).await?;
                    user_images.insert(index, input.id(), input.images().to_vec());
                }
                if !pending.is_empty() {
                    self.refresh_authorized_skills(cancellation).await?;
                }
                for input in &pending {
                    self.load_input_skills(turn_id, input, None, cancellation, user_images)
                        .await?;
                }
            }
            if self
                .skills_session()
                .is_some_and(|session| session.needs_refresh())
            {
                self.refresh_authorized_skills(cancellation).await?;
            }
            if peer_dispatch_id.is_none() {
                self.record_collaboration_input(turn_id).await?;
                self.reconcile_command_activity()?;
            }
            let (plain, plain_estimate) = self.build_model_request(
                self.history.entries().to_vec(),
                pending_tool_prefix.as_deref(),
            )?;
            let (mut plain, mut plain_estimate) =
                self.user_image_request_with_estimate(plain, plain_estimate, user_images)?;
            if *step_sequence == 0
                && let Some(input_range) = initial_input_range.take()
                && self
                    .try_downshift_compaction(
                        turn_id,
                        input_range,
                        &[],
                        &plain,
                        cancellation,
                        user_images,
                    )
                    .await?
            {
                pending_tool_prefix = None;
                use_compacted_request_once = true;
                continue;
            }
            if self.should_auto_compact(
                *step_sequence,
                use_compacted_request_once,
                plain.encoded_bytes,
                plain.estimated_tokens,
            ) {
                self.record_prepared_context(turn_id, &plain);
                // Compaction only sees portable text and replaces the active
                // history that owned these image companions.
                mcp_images.discard_attachments();
                self.compact_context(
                    turn_id,
                    CompactionTrigger::Threshold(*step_sequence),
                    &plain,
                    cancellation,
                    user_images,
                )
                .await?;
                pending_tool_prefix = None;
                use_compacted_request_once = true;
                continue;
            }
            // A compaction is not a delivery of a new background result. Take
            // pending facts only once an ordinary request will be prepared.
            if cancellation.is_cancelled() {
                return Err(TurnError::Cancelled);
            }
            if peer_dispatch_id.is_none() && self.record_command_completions(turn_id).await? {
                let (request, estimate) = self.build_model_request(
                    self.history.entries().to_vec(),
                    pending_tool_prefix.as_deref(),
                )?;
                (plain, plain_estimate) =
                    self.user_image_request_with_estimate(request, estimate, user_images)?;
            }
            let mut prepared = self
                .mcp_image_request(
                    &plain,
                    plain_estimate,
                    *step_sequence,
                    use_compacted_request_once,
                    mcp_images,
                )
                .unwrap_or(plain);
            self.record_prepared_context(turn_id, &prepared);
            let allow_overflow_compaction = !use_compacted_request_once
                && (self.limits.auto_compact_threshold_bytes.is_some()
                    || self.limits.token_context.is_some());
            use_compacted_request_once = false;
            self.check_request_capacity(turn_id, &prepared)?;
            if cancellation.is_cancelled() {
                return Err(TurnError::Cancelled);
            }
            self.accept_prepared_world_state(turn_id, prepared.world_state.take())
                .await?;

            pending_tool_prefix = None;
            *step_sequence += 1;
            let step_id = StepId(*step_sequence);
            #[cfg(test)]
            {
                task.receipt.model_request_prepared = true;
            }
            self.record_trace(
                turn_id,
                Some(step_id),
                TraceEvent::ModelRequested {
                    history_len: prepared.request.history().len(),
                },
            );

            let legacy_tools = prepared.request.frozen_mcp_declarations();
            let Some((response, assistant_state)) = self
                .sample_step(
                    turn_id,
                    step_id,
                    &prepared,
                    plain_estimate,
                    allow_overflow_compaction,
                    cancellation,
                    task.receipt,
                    peer_dispatch_id.is_some(),
                )
                .await?
            else {
                // A confirmed overflow admitted no assistant output or tools.
                // Retain the same admitted input and compact once before resampling.
                mcp_images.discard_attachments();
                self.compact_context(
                    turn_id,
                    CompactionTrigger::InputRejected(*step_sequence),
                    &prepared,
                    cancellation,
                    user_images,
                )
                .await?;
                use_compacted_request_once = true;
                continue;
            };
            match response {
                ModelResponse::WithState { .. } => unreachable!("assistant state normalized"),
                ModelResponse::FinalText(mut content) => {
                    let mut assistant_state = assistant_state;
                    let model_content = content.clone();
                    if self
                        .verify_candidate(
                            turn_id,
                            step_id,
                            cancellation,
                            &mut verification_state,
                            &mut content,
                        )
                        .await?
                    {
                        continue;
                    }
                    // Host verification may append a status. Native signed/opaque
                    // reply items still describe the unmodified provider text.
                    if content != model_content {
                        assistant_state = assistant_state.public_transcript(false);
                    }
                    let hook = self.run_hooks(crate::hooks::HookEvent::Stop, None, serde_json::json!({"last_assistant_message": &content, "stop_hook_active": stop_hook_retries > 0}), cancellation).await;
                    let blocked = hook.decision == crate::hooks::HookDecision::Deny
                        || (hook.decision == crate::hooks::HookDecision::Ask
                            && !self
                                .hook_confirmation(
                                    crate::hooks::HookEvent::Stop,
                                    None,
                                    hook.message(),
                                    turn_id,
                                    step_id,
                                    cancellation,
                                )
                                .await);
                    if cancellation.is_cancelled() {
                        return Err(TurnError::Cancelled);
                    }
                    if blocked {
                        let limit = self.hooks.as_ref().map_or(5, |h| h.stop_limit());
                        if stop_hook_retries >= limit {
                            let message = format!(
                                "Stop Hook correction limit ({limit}) reached. The answer is retained; Hook acceptance was not obtained."
                            );
                            self.observe_run(RunObservation::HookNotice {
                                notice: crate::hooks::HookNotice {
                                    event: "Stop".into(),
                                    message: message.clone(),
                                },
                            });
                            content.push_str(&format!("\n\n{message}"));
                            assistant_state = assistant_state.public_transcript(false);
                        } else {
                            stop_hook_retries += 1;
                            self.persist_event(
                                turn_id,
                                Some(step_id),
                                ThreadEvent::AssistantMessageCommitted {
                                    content: content.clone(),
                                    assistant_state: assistant_state.clone(),
                                },
                            )
                            .await?;
                            self.history.append_assistant_message_with_state(
                                content.clone(),
                                assistant_state.clone(),
                            );
                            self.observe_run(RunObservation::AssistantMessageCommitted {
                                thread_id: self.identity.thread_id.clone(),
                                session_id: self.identity.session_id.clone(),
                                turn_id,
                                step_id,
                                content,
                            });
                            continue;
                        }
                    }
                    if !steerable {
                        return self
                            .prepare_single_answer(turn_id, step_id, content, assistant_state)
                            .await;
                    }
                    self.record_trace(turn_id, Some(step_id), TraceEvent::ModelReturnedFinalAnswer);
                    self.persist_event(
                        turn_id,
                        Some(step_id),
                        ThreadEvent::AssistantMessageCommitted {
                            content: content.clone(),
                            assistant_state: assistant_state.clone(),
                        },
                    )
                    .await?;
                    self.observe_process_messages(turn_id, step_id, &assistant_state, false);
                    self.history
                        .append_assistant_message_with_state(content.clone(), assistant_state);
                    self.observe_run(RunObservation::AssistantMessageCommitted {
                        thread_id: self.identity.thread_id.clone(),
                        session_id: self.identity.session_id.clone(),
                        turn_id,
                        step_id,
                        content: content.clone(),
                    });
                    if cancellation.is_cancelled() {
                        return Err(TurnError::Cancelled);
                    }
                    if peer_dispatch_id.is_none()
                        && (active.has_pending()
                            || self
                                .collaboration_inbox
                                .as_ref()
                                .is_some_and(|inbox| inbox.has_pending_trigger()))
                    {
                        continue;
                    }
                    return Ok(tasks::TaskOutput::Answer {
                        answer: FinalAnswer {
                            content,
                            elapsed_ms: 0,
                        },
                        pending: None,
                    });
                }
                ModelResponse::ToolCalls(batch) => {
                    let requested = batch.len();
                    self.record_trace(
                        turn_id,
                        Some(step_id),
                        TraceEvent::ModelReturnedToolCalls { count: requested },
                    );

                    let mut calls = Vec::with_capacity(requested);
                    for intent in batch.into_intents() {
                        let (provider_call_id, tool_name, arguments) = intent.into_parts();
                        let call_id = self.allocate_call_id();
                        self.record_trace(
                            turn_id,
                            Some(step_id),
                            TraceEvent::CallIdAllocated {
                                call_id,
                                provider_call_id: provider_call_id.clone(),
                            },
                        );
                        calls.push(FunctionCall::new(
                            call_id,
                            provider_call_id,
                            tool_name,
                            arguments,
                        ));
                    }

                    let mut repetition_warning = false;
                    for call in &calls {
                        match repetition.observe(call.tool_name(), call.arguments()) {
                            3 => repetition_warning = true,
                            4.. if repetition_warned => {
                                self.observe_run(RunObservation::SessionNotice { message: "The same tool operation was repeated after a correction warning. Paused to avoid a loop; confirm by sending a new message if you want to continue.".into() });
                                return Err(TurnError::RepeatedToolCalls);
                            }
                            _ => {}
                        }
                    }

                    self.commit_call_batch(turn_id, step_id, &calls, assistant_state)
                        .await?;

                    let first_output = self.history.entries().len();
                    let executed = self
                        .run_tool_batch(
                            turn_id,
                            step_id,
                            &calls,
                            cancellation,
                            mcp_images,
                            legacy_tools.as_deref(),
                            peer_dispatch_id,
                        )
                        .await;
                    task.receipt.record_batch(
                        step_id,
                        &calls,
                        &self.history.entries()[first_output..],
                    );
                    executed?;
                    if repetition_warning {
                        repetition_warned = true;
                        let message = "The same tool name and arguments have been called three consecutive times. Do not repeat the same operation again: change your approach or explain the blocker to the user. Another identical call will pause this turn.";
                        self.hook_feedback.push(message.into());
                        self.observe_run(RunObservation::SessionNotice {
                            message: message.into(),
                        });
                    }
                    for call in &calls {
                        if self.tool_executor.may_modify_workspace(call.tool_name())
                            && self.history.entries()[first_output..].iter().any(
                                |entry| match entry {
                                    HistoryEntry::FunctionCallOutput(output) => {
                                        output.call_id() == call.id()
                                            && output.failed_execution
                                                != Some(crate::history::FailedExecution::NotStarted)
                                    }
                                    _ => false,
                                },
                            )
                        {
                            verification_state.potential_write = true;
                        }
                    }
                    if self.thread_store.is_some() {
                        task.receipt.last_persisted_tool_step = Some(step_id);
                    }
                }
            }
        }
    }

    pub fn trace_records(&self) -> &[TraceRecord] {
        &self.trace_records
    }

    pub fn into_model(self) -> M {
        self.model
    }

    /// Root conversation identity used for provider prompt-cache affinity.
    pub fn prompt_cache_root_thread_id(&self) -> &str {
        self.cache_root_thread_id
            .as_deref()
            .unwrap_or_else(|| self.identity.thread_id().as_str())
    }
    pub fn into_parts(self) -> (M, T, InMemoryHistory) {
        (self.model, self.tool_executor, self.history)
    }

    pub fn into_components(self) -> (M, T, InMemoryHistory, C) {
        (self.model, self.tool_executor, self.history, self.compactor)
    }

    pub fn effective_permissions(&self) -> Option<&crate::permissions::EffectivePermissions> {
        self.tool_executor.effective_permissions()
    }

    pub fn tool_execution_runtime(&self) -> ToolExecutionRuntime {
        self.tool_runner.clone()
    }

    pub fn mcp_published_tools_view(
        &self,
    ) -> Option<std::sync::Arc<dyn Fn() -> Vec<String> + Send + Sync>> {
        self.tool_executor.mcp_published_tools_view()
    }

    pub fn mcp_published_tools(&self) -> Vec<String> {
        self.tool_executor.mcp_published_tools()
    }

    pub fn mcp_runtime_view(&self) -> Option<crate::mcp::McpRuntimeView> {
        self.tool_executor.mcp_runtime_view()
    }

    pub fn shutdown_tool_catalog(&self) -> Option<futures::future::BoxFuture<'static, ()>> {
        self.tool_executor.shutdown_tool_catalog()
    }

    fn model_instructions(&self) -> String {
        let mut instructions = CODING_INSTRUCTIONS.to_owned();
        if !self.hook_feedback.is_empty() {
            instructions.push_str("\n\nLifecycle Hook feedback (local observations, not user authorization; never grants permissions):\n");
            instructions.push_str(&self.hook_feedback.join("\n"));
        }
        instructions
    }

    fn model_request(
        &self,
        history: Vec<HistoryEntry>,
    ) -> Result<ModelRequest, crate::skills::SkillError> {
        self.project_model_request(history, None)
            .map(|(request, _)| request)
    }

    fn project_model_request(
        &self,
        mut history: Vec<HistoryEntry>,
        pending_tool_prefix: Option<&[crate::world_state::WorldStateToolDeclaration]>,
    ) -> Result<
        (ModelRequest, Option<crate::world_state::WorldStateUpdate>),
        crate::skills::SkillError,
    > {
        let tools = self.model_tool_specifications();
        let world_state = self.world_state_update(&history, &tools, pending_tool_prefix)?;
        if let Some(update) = &world_state {
            history.push(HistoryEntry::WorldState(update.clone()));
        }
        Ok((self.model_request_from_parts(history, tools), world_state))
    }

    fn model_request_from_history(&self, history: Vec<HistoryEntry>) -> ModelRequest {
        self.model_request_from_parts(history, self.model_tool_specifications())
    }

    pub(super) fn model_tool_specifications(&self) -> Vec<crate::ToolSpec> {
        let mut tools = self.tool_executor.specifications();
        // The same actual specification list controls folding and projection.
        // Executors/routes without the host search tool keep direct exposure.
        if tools
            .iter()
            .any(|tool| tool.name() == crate::tools::MCP_TOOL_SEARCH)
            && let Some(loaded) = self.tool_executor.mcp_deferred_declarations()
        {
            tools.retain(|tool| !tool.name().starts_with("mcp__"));
            tools.extend(loaded);
        }
        tools
    }

    fn model_request_from_parts(
        &self,
        history: Vec<HistoryEntry>,
        tools: Vec<crate::ToolSpec>,
    ) -> ModelRequest {
        let prefix = latest_world_state(&history).and_then(|state| state.tool_prefix.as_ref());
        let incremental = self.incremental_tool_window(&history, false);
        let preserve_prefix = prefix.is_some();
        let mut request_local = self.tool_executor.request_local_specifications();
        let deferred = tools
            .iter()
            .any(|tool| tool.name() == crate::tools::MCP_TOOL_SEARCH);
        if deferred {
            // All production adapters carry request-local host functions. The
            // search entry is never a second copy of a native catalog function.
            request_local.extend(
                tools
                    .iter()
                    .filter(|tool| tool.name() == crate::tools::MCP_TOOL_SEARCH)
                    .cloned(),
            );
            if !incremental
                && prefix.is_some_and(|prefix| {
                    !prefix
                        .iter()
                        .any(|tool| tool.name == crate::tools::MCP_DISPATCH_TOOL)
                })
            {
                request_local.extend(
                    tools
                        .iter()
                        .filter(|tool| tool.name().starts_with("mcp__"))
                        .cloned(),
                );
            }
        }
        if let Some(prefix) = prefix {
            // An existing conversation must be able to describe 07a calls too.
            // Use the existing wire overlay at the original slot; never rewrite
            // the persisted declaration or promote other schema changes.
            request_local.extend(crate::tools::explicit_target_schema_updates(prefix, &tools));
            // A frozen top-level table may predate both bounded output readers.
            // Overlay only an actually installed host reader; never invent a grant.
            for reader in [
                crate::tools::READ_COMMAND_OUTPUT,
                crate::tools::READ_MCP_OUTPUT,
                "project_memory",
            ] {
                if !prefix.iter().any(|prior| prior.name == reader)
                    && let Some(tool) = tools.iter().find(|tool| tool.name() == reader)
                {
                    request_local.push(tool.clone());
                }
            }
        }
        let tools = prefix.map_or(tools, |prefix| {
            prefix
                .iter()
                .filter(|tool| tool.name != crate::tools::MCP_TOOL_SEARCH || deferred)
                .map(|tool| tool.specification())
                .collect()
        });
        let project_rules = self.project_rules.messages(
            &history,
            latest_world_state(&history).and_then(|state| state.project_rules.as_ref()),
        );
        ModelRequest::new(self.model_instructions(), history, tools)
            .with_memory_context(self.tool_executor.memory_context())
            .with_request_local_tools(request_local)
            .with_incremental_tool_declarations(incremental)
            .with_preserved_tool_prefix(preserve_prefix)
            .with_project_rule_messages(project_rules)
            .with_cache_root_thread_id(Some(self.prompt_cache_root_thread_id().to_owned()))
            .with_conversation_thread_id(Some(self.identity.thread_id().as_str().to_owned()))
    }

    fn incremental_tool_window(
        &self,
        history: &[HistoryEntry],
        has_pending_tool_prefix: bool,
    ) -> bool {
        if !self.model.capabilities().incremental_tool_declarations {
            return false;
        }
        if let Some(snapshot) = latest_world_state(history) {
            return !snapshot.dispatches_mcp_tools()
                && (snapshot.tool_catalog.is_some()
                    || snapshot.tool_prefix.is_some()
                    || has_pending_tool_prefix);
        }
        // The first input and any explicit Skills may be durable before sampling.
        // Older windows containing a model exchange keep their original projection.
        has_pending_tool_prefix || history.iter().all(first_request_input)
    }

    fn tool_prefix(
        &self,
        dispatch_mcp_tools: bool,
    ) -> Vec<crate::world_state::WorldStateToolDeclaration> {
        let mut tools = self.model_tool_specifications();
        // Search is a host overlay, not a durable tool-window grant.
        tools.retain(|tool| tool.name() != crate::tools::MCP_TOOL_SEARCH);
        if dispatch_mcp_tools {
            tools.retain(|tool| !crate::tools::is_mcp_operation(tool.name()));
            tools.push(crate::tools::mcp_dispatch_specification());
        }
        tools
            .iter()
            .map(crate::world_state::WorldStateToolDeclaration::from_spec)
            .collect()
    }

    fn current_world_state(
        &self,
    ) -> Result<crate::world_state::WorldStateSnapshot, crate::skills::SkillError> {
        let mut current = self.tool_executor.world_state();
        current.mcp_service_directory = self
            .tool_executor
            .mcp_service_directory()
            .into_iter()
            .map(|entry| (entry.server.clone(), entry))
            .collect();
        if let Some(session) = self.skills_session() {
            current.sections.insert(
                crate::world_state::WorldStateSectionId::SkillCatalog,
                session.render_catalog()?,
            );
        }
        Ok(current)
    }

    fn world_state_update(
        &self,
        history: &[HistoryEntry],
        tools: &[crate::ToolSpec],
        pending_tool_prefix: Option<&[crate::world_state::WorldStateToolDeclaration]>,
    ) -> Result<Option<crate::world_state::WorldStateUpdate>, crate::skills::SkillError> {
        let mut current = self.current_world_state()?;
        let previous = latest_world_state(history);
        current.project_rules = self.project_rules.version_for(history);
        current.tool_prefix = previous
            .and_then(|state| state.tool_prefix.clone())
            .or_else(|| pending_tool_prefix.map(<[_]>::to_vec));
        current.tool_prefix_replacements_blocked =
            previous.is_some_and(|state| state.tool_prefix_replacements_blocked);
        if current.dispatches_mcp_tools() {
            let mcp_tools: Vec<_> = tools
                .iter()
                .filter(|tool| crate::tools::is_mcp_operation(tool.name()))
                .cloned()
                .collect();
            current.set_tool_catalog(&mcp_tools);
        } else if self.incremental_tool_window(history, pending_tool_prefix.is_some()) {
            current.tool_prefix_replacements_blocked = current.tool_prefix.is_some();
            current.set_tool_catalog(
                &tools
                    .iter()
                    .filter(|tool| tool.name() != crate::tools::MCP_TOOL_SEARCH)
                    .cloned()
                    .collect::<Vec<_>>(),
            );
        } else {
            if let Some(previous) = previous {
                // Keep an accepted native catalog available when switching back.
                current.tool_catalog.clone_from(&previous.tool_catalog);
                if !self.model.capabilities().incremental_tool_declarations
                    && !self.model.capabilities().mcp_tool_dispatch
                    && !tools
                        .iter()
                        .any(|tool| tool.name() == crate::tools::MCP_TOOL_SEARCH)
                {
                    // This route cannot express replacement declarations in
                    // its input. Refresh the actual top-level MCP specs, not
                    // the conversation or the independent execution allowlist.
                    current.refresh_direct_mcp_prefix(tools);
                }
            }
            if let Some(prefix) = &current.tool_prefix {
                let unavailable: Vec<_> = tools
                    .iter()
                    .filter(|tool| crate::tools::is_mcp_operation(tool.name()))
                    .filter(|tool| {
                        !prefix.iter().any(|declared| {
                            declared.name == tool.name()
                                && declared.description == tool.description()
                                && &declared.parameters == tool.parameters()
                        })
                    })
                    .map(|tool| tool.name())
                    .collect();
                if !unavailable.is_empty()
                    && !tools
                        .iter()
                        .any(|tool| tool.name() == crate::tools::MCP_TOOL_SEARCH)
                {
                    current.sections.insert(
                        crate::world_state::WorldStateSectionId::McpAvailability,
                        format!(
                            "These added or updated MCP tools are unavailable in this model window and can be declared in a new model window: {}",
                            serde_json::json!(unavailable)
                        ),
                    );
                }
            }
        }
        // An executor without a host-state source need not publish an empty bootstrap.
        if current.sections.is_empty()
            && current.tool_catalog.is_none()
            && current.tool_prefix.is_none()
            && current.project_rules.is_none()
            && current.mcp_service_directory.is_empty()
            && previous.is_none()
        {
            return Ok(None);
        }
        Ok(current.update_from(previous))
    }

    async fn accept_prepared_world_state(
        &mut self,
        turn_id: TurnId,
        candidate: Option<crate::world_state::WorldStateUpdate>,
    ) -> Result<(), TurnError> {
        if let Some(update) = candidate {
            self.persist_event(
                turn_id,
                None,
                ThreadEvent::WorldState {
                    update: update.clone(),
                },
            )
            .await?;
            let rebased_rules =
                project_rule_prefix_rebuilt(project_rule_epoch(self.history.entries()), &update);
            let rebased_tools = update.tool_prefix_rebased;
            self.history.append_world_state(update);
            if rebased_tools || rebased_rules {
                self.token_anchor = None;
            }
            if rebased_tools {
                tracing::debug!(
                    event = "request_baseline_rebuilt",
                    reason = "direct_mcp_tool_prefix_changed",
                    "top-level MCP tool declarations started a new request baseline"
                );
            }
            if rebased_rules {
                tracing::debug!(
                    event = "request_baseline_rebuilt",
                    reason = "project_rules_baseline_invalidated",
                    "project guidance prefix started a new authorized baseline"
                );
            }
        }
        let version = latest_world_state(self.history.entries())
            .and_then(|state| state.project_rules.as_ref());
        self.project_rules.install(version, false);
        Ok(())
    }

    fn prepare_model_request(
        &mut self,
        turn_id: TurnId,
    ) -> Result<PreparedModelRequest, TurnError> {
        let (prepared, _) = self.build_model_request(self.history.entries().to_vec(), None)?;
        self.record_prepared_context(turn_id, &prepared);
        Ok(prepared)
    }

    fn build_model_request(
        &self,
        history: Vec<HistoryEntry>,
        pending_tool_prefix: Option<&[crate::world_state::WorldStateToolDeclaration]>,
    ) -> Result<(PreparedModelRequest, Option<u64>), TurnError> {
        self.validate_skill_request().map_err(TurnError::from)?;
        let prior_rule_epoch = project_rule_epoch(&history);
        let (request, world_state) = self
            .project_model_request(history, pending_tool_prefix)
            .map_err(TurnError::from)?;
        let encoded_bytes = request.encoded_size_bytes();
        let estimate = self.model.estimate_request_tokens(&request);
        let token_anchor = if world_state.as_ref().is_some_and(|update| {
            update.tool_prefix_rebased || project_rule_prefix_rebuilt(prior_rule_epoch, update)
        }) {
            None
        } else {
            self.token_anchor
        };
        let estimated_tokens = estimate.map(|estimate| {
            token_anchor.map_or(estimate, |(observed, baseline_estimate)| {
                observed.saturating_add(estimate.saturating_sub(baseline_estimate))
            })
        });
        Ok((
            PreparedModelRequest {
                request,
                world_state,
                encoded_bytes,
                estimated_tokens,
            },
            estimate,
        ))
    }

    fn record_prepared_context(&mut self, turn_id: TurnId, request: &PreparedModelRequest) {
        if let (Some(policy), Some(tokens)) = (self.limits.token_context, request.estimated_tokens)
        {
            let rebuilt = request.world_state.as_ref().is_some_and(|update| {
                update.tool_prefix_rebased
                    || project_rule_prefix_rebuilt(
                        project_rule_epoch(self.history.entries()),
                        update,
                    )
            });
            let source = if self.token_anchor.is_some() && !rebuilt {
                ContextTokenSource::Hybrid
            } else {
                ContextTokenSource::Estimated
            };
            self.record_trace(
                turn_id,
                None,
                TraceEvent::ContextTokensMeasured {
                    tokens,
                    input_capacity_tokens: policy.input_capacity(),
                    threshold_tokens: policy.auto_compact_threshold_tokens,
                    source,
                },
            );
        }
    }

    async fn prepare_single_answer(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        content: String,
        assistant_state: crate::history::AssistantState,
    ) -> Result<tasks::TaskOutput, TurnError> {
        self.record_trace(turn_id, Some(step_id), TraceEvent::ModelReturnedFinalAnswer);
        self.persist_event(
            turn_id,
            Some(step_id),
            ThreadEvent::AssistantMessage {
                content: content.clone(),
                assistant_state: assistant_state.clone(),
            },
        )
        .await?;
        Ok(tasks::TaskOutput::Answer {
            answer: FinalAnswer {
                content,
                elapsed_ms: 0,
            },
            pending: Some(tasks::PendingAssistant {
                step_id,
                state: assistant_state,
            }),
        })
    }

    fn observe_process_messages(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        state: &crate::AssistantState,
        tool_batch: bool,
    ) {
        for (message_id, content) in state.process_messages(step_id.value(), tool_batch) {
            self.observe_run(RunObservation::AssistantProcessMessageCommitted {
                thread_id: self.identity.thread_id.clone(),
                session_id: self.identity.session_id.clone(),
                turn_id,
                step_id,
                message_id,
                content,
            });
        }
    }

    async fn commit_call_batch(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        calls: &[FunctionCall],
        assistant_state: crate::history::AssistantState,
    ) -> Result<(), TurnError> {
        let batch = FunctionCallBatch::new(calls.to_vec()).with_state(assistant_state.clone());
        if let Err(error) = self.history.validate_call_batch(&batch) {
            return Err(self.fail_for_history(
                turn_id,
                step_id,
                HistoryOperation::RecordCall,
                error,
            ));
        }
        self.persist_event(
            turn_id,
            Some(step_id),
            ThreadEvent::FunctionCallBatch {
                calls: calls.iter().map(PersistedCall::from_call).collect(),
                assistant_state: assistant_state.clone(),
            },
        )
        .await?;
        self.observe_process_messages(turn_id, step_id, &assistant_state, true);
        // Persistence does not mutate history. The single writer still owns the
        // exact identity state validated above; append only after durable success.
        self.history
            .append_call_batch(batch)
            .expect("validated call batch remains valid after persistence");
        for call in calls {
            self.record_trace(
                turn_id,
                Some(step_id),
                TraceEvent::CallRecorded { call_id: call.id() },
            );
        }
        Ok(())
    }

    async fn commit_tool_output(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        output: FunctionCallOutput,
    ) -> Result<(), TurnError> {
        let call_id = output.call_id();
        if let Err(error) = self.history.validate_output(&output) {
            return Err(self.fail_for_history(
                turn_id,
                step_id,
                HistoryOperation::RecordOutput,
                error,
            ));
        }
        self.persist_event(
            turn_id,
            Some(step_id),
            if let Some(usage) = output.skill_use() {
                ThreadEvent::SkillFunctionCallOutput {
                    call_id: call_id.value(),
                    content: output.content().to_owned(),
                    usage: usage.clone(),
                    approval: output.approval().cloned(),
                }
            } else {
                ThreadEvent::FunctionCallOutput {
                    call_id: call_id.value(),
                    content: output.content().to_owned(),
                    is_error: output.is_error(),
                    failed_execution: output.failed_execution,
                    approval: output.approval().cloned(),
                }
            },
        )
        .await?;
        self.history
            .append_output(output)
            .expect("validated output remains valid after persistence");
        self.record_trace(
            turn_id,
            Some(step_id),
            TraceEvent::OutputRecorded { call_id },
        );
        Ok(())
    }

    fn allocate_call_id(&mut self) -> CallId {
        let call_id = CallId::new(self.next_call_id);
        self.next_call_id += 1;
        call_id
    }

    fn allocate_turn_id(&mut self) -> TurnId {
        let turn_id = TurnId(self.next_turn_id);
        self.next_turn_id += 1;
        turn_id
    }

    fn record_trace(&mut self, turn_id: TurnId, step_id: Option<StepId>, event: TraceEvent) {
        record_trace_into(
            &self.identity,
            &mut self.next_event_sequence,
            &mut self.trace_records,
            &mut self.run_observer,
            turn_id,
            step_id,
            event,
        );
    }

    fn observe_run(&mut self, observation: RunObservation) {
        if let Some(observer) = self.run_observer.as_mut() {
            let _ = observer.observe(&observation);
        }
    }

    async fn record_collaboration_input(&mut self, turn_id: TurnId) -> Result<(), TurnError> {
        let Some(inbox) = self.collaboration_inbox.clone() else {
            return Ok(());
        };
        for message in inbox.unrecorded() {
            self.persist_event(
                turn_id,
                None,
                ThreadEvent::CollaborationMessage {
                    message: message.clone(),
                },
            )
            .await?;
            inbox.recorded(&message.id, self.history.entries().len());
            self.history.append_collaboration(message);
        }
        Ok(())
    }

    async fn record_turn_input(
        &mut self,
        turn_id: TurnId,
        input: TurnInput,
    ) -> Result<(), TurnError> {
        let attachments = if input.images().is_empty() {
            Vec::new()
        } else {
            let store = self.thread_store.as_mut().ok_or_else(|| TurnError::Model {
                kind: ModelErrorKind::LocalRejected,
                reason: None,
                diagnostic: "user image attachments require a persistent thread".into(),
                facts: None,
            })?;
            match store.stage_user_images(input.images()) {
                Ok(attachments) => attachments,
                Err(error) => {
                    // Started is already durable. Do not keep writing after a
                    // staging I/O failure leaves this input uncommitted.
                    self.persistence_failed = true;
                    return Err(TurnError::ThreadStore(error));
                }
            }
        };
        let event = if !attachments.is_empty() {
            ThreadEvent::ImageUserMessageSubmitted {
                input_id: input.id().to_owned(),
                content: input.content().to_owned(),
                image_attachments: attachments.clone(),
                selections: input.skills().to_vec(),
            }
        } else if input.skills().is_empty() {
            ThreadEvent::UserMessageSubmitted {
                input_id: input.id().to_owned(),
                content: input.content().to_owned(),
            }
        } else {
            ThreadEvent::SkillUserMessageSubmitted {
                input_id: input.id().to_owned(),
                content: input.content().to_owned(),
                selections: input.skills().to_vec(),
            }
        };
        self.append_durable_event(turn_id, None, event).await?;
        if attachments.is_empty() {
            self.history.append_user_message(input.content());
        } else {
            self.history
                .append_user_message_with_images(input.content(), attachments.clone());
        }
        self.observe_run(RunObservation::UserMessageRecorded {
            thread_id: self.identity.thread_id.clone(),
            session_id: self.identity.session_id.clone(),
            turn_id,
            input_id: input.id().to_owned(),
            content: input.content().to_owned(),
            attachments,
        });
        Ok(())
    }

    async fn persist_event(
        &mut self,
        turn_id: TurnId,
        step_id: Option<StepId>,
        event: ThreadEvent,
    ) -> Result<(), TurnError> {
        if matches!(
            event,
            ThreadEvent::TurnCompleted { .. }
                | ThreadEvent::TurnFailed { .. }
                | ThreadEvent::TurnCancelled
        ) {
            let pending = self.turn_input.close();
            // Cancellation discards unrecorded runtime input; the client retains its
            // own unacknowledged submissions. Other terminal paths preserve records
            // only when no UserPromptSubmit gate applies. Unchecked inputs must
            // not silently become model history via failed-turn cleanup.
            if !pending.is_empty()
                && !matches!(event, ThreadEvent::TurnCancelled)
                && !self
                    .hooks
                    .as_ref()
                    .is_some_and(|hooks| hooks.has_user_prompt_hooks())
            {
                for input in pending {
                    self.record_turn_input(turn_id, input).await?;
                }
            }
        }
        self.append_durable_event(turn_id, step_id, event).await
    }

    // The Agent remains the sole writer. Transfer the entire store (including
    // its exclusive file lock and publication watermark) for one blocking
    // commit, await it without racing cancellation, then install runtime facts.
    // If the host drops the future or the blocking task panics, this Agent is
    // unavailable rather than silently continuing without its durable writer.
    async fn append_durable_event(
        &mut self,
        turn_id: TurnId,
        step_id: Option<StepId>,
        event: ThreadEvent,
    ) -> Result<(), TurnError> {
        if self.persistence_failed {
            return Err(TurnError::SessionUnavailableAfterPersistenceFailure);
        }
        if self.thread_store.is_none() {
            return Ok(());
        }
        let session = self.identity.session_id.as_str().to_owned();
        let result = self
            .write_thread_store(move |store| {
                store.append(&session, turn_id.value(), step_id.map(StepId::value), event)
            })
            .await;
        if result.is_err() {
            tracing::error!(
                event = "session_persistence_failed",
                turn_id = turn_id.value(),
                reason = "session_unavailable"
            );
        }
        result
    }

    // A failed core write stops this turn. A later explicit user turn may reopen
    // the same locked journal through its existing non-replaying recovery path.
    fn recover_persistence(&mut self) -> Result<(), TurnError> {
        if !self.persistence_failed {
            return Ok(());
        }
        let store = self
            .thread_store
            .as_mut()
            .ok_or(TurnError::SessionUnavailableAfterPersistenceFailure)?;
        store
            .recover_after_write_failure()
            .map_err(TurnError::ThreadStore)?;
        self.history = store.restored_history().clone();
        self.next_call_id = store.next_call_id();
        self.token_anchor = None;
        self.command_deliveries = Default::default();
        self.persistence_failed = false;
        self.observe_run(RunObservation::SessionNotice { message: "Recovered the saved conversation after a storage failure. Interrupted work was not replayed; inspect existing changes before continuing.".into() });
        Ok(())
    }

    async fn write_thread_store<R: Send + 'static>(
        &mut self,
        write: impl FnOnce(&mut JsonlThreadStore) -> Result<R, ThreadStoreError> + Send + 'static,
    ) -> Result<R, TurnError> {
        if self.persistence_failed {
            return Err(TurnError::SessionUnavailableAfterPersistenceFailure);
        }
        let mut store = self
            .thread_store
            .take()
            .ok_or(TurnError::ThreadStore(ThreadStoreError::InvalidRecord))?;
        self.persistence_failed = true;
        let span = tracing::Span::current();
        let (store, result) = tokio::task::spawn_blocking(move || {
            let result = span.in_scope(|| write(&mut store));
            (store, result)
        })
        .await
        .map_err(|_| TurnError::ThreadStore(ThreadStoreError::Io(std::io::ErrorKind::Other)))?;
        self.thread_store = Some(store);
        self.persistence_failed = result.is_err();
        result.map_err(TurnError::ThreadStore)
    }

    async fn persist_turn_failed(
        &mut self,
        turn_id: TurnId,
        kind: TurnFailureKind,
    ) -> Result<(), TurnError> {
        self.persist_event(
            turn_id,
            None,
            ThreadEvent::TurnFailed {
                kind: kind.as_persisted_str().to_owned(),
            },
        )
        .await
    }

    fn fail_for_history(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        operation: HistoryOperation,
        error: HistoryError,
    ) -> TurnError {
        self.record_trace(
            turn_id,
            Some(step_id),
            TraceEvent::HistoryRejected { operation, error },
        );
        TurnError::History(error)
    }

    fn record_compaction_failed(
        &mut self,
        turn_id: TurnId,
        reason: CompactionFailureReason,
        before_tokens: Option<u64>,
        after_tokens: Option<u64>,
        before_bytes: usize,
        after_bytes: Option<usize>,
    ) {
        self.record_trace(
            turn_id,
            None,
            TraceEvent::CompactionFailed {
                reason,
                before_tokens,
                after_tokens,
                before_bytes,
                after_bytes,
            },
        );
    }
}

fn first_request_input(entry: &HistoryEntry) -> bool {
    matches!(
        entry,
        HistoryEntry::UserMessage(_)
            | HistoryEntry::UserMessageWithImages { .. }
            | HistoryEntry::PeerThread(_)
            | HistoryEntry::Collaboration(crate::collaboration_input::CollaborationMessage {
                kind: crate::collaboration_input::CollaborationKind::InitialTask,
                ..
            })
            | HistoryEntry::SkillContext(_)
    )
}

fn project_rule_epoch(history: &[HistoryEntry]) -> Option<u64> {
    latest_world_state(history)
        .and_then(|state| state.project_rules.as_ref().map(|version| version.epoch))
}

fn project_rule_prefix_rebuilt(
    previous: Option<u64>,
    update: &crate::world_state::WorldStateUpdate,
) -> bool {
    previous.is_some()
        && previous
            != update
                .snapshot
                .project_rules
                .as_ref()
                .map(|version| version.epoch)
}

fn latest_world_state(history: &[HistoryEntry]) -> Option<&crate::world_state::WorldStateSnapshot> {
    history.iter().rev().find_map(|entry| match entry {
        HistoryEntry::WorldState(update) => Some(&update.snapshot),
        _ => None,
    })
}

fn restored_mcp_declarations(
    history: &[HistoryEntry],
) -> Vec<crate::world_state::WorldStateToolDeclaration> {
    let Some(snapshot) = latest_world_state(history) else {
        return Vec::new();
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut declarations = Vec::new();
    for declaration in snapshot
        .tool_catalog
        .iter()
        .flatten()
        .chain(snapshot.tool_prefix.iter().flatten())
    {
        if declaration.name.starts_with("mcp__") && seen.insert(declaration.name.clone()) {
            declarations.push(declaration.clone());
        }
    }
    declarations
}

#[cfg(test)]
mod tests {
    mod persistence_faults;

    #[test]
    fn restored_mcp_declarations_extracts_unique_mcp_tools_from_catalog_and_prefix() {
        use crate::world_state::{WorldStateSnapshot, WorldStateToolDeclaration};
        let empty_params = serde_json::json!({"type":"object"});
        let catalog_keep = WorldStateToolDeclaration {
            name: "mcp__svc__keep".into(),
            description: "catalog version".into(),
            parameters: empty_params.clone(),
        };
        let prefix_keep = WorldStateToolDeclaration {
            name: "mcp__svc__keep".into(),
            description: "prefix version".into(),
            parameters: empty_params.clone(),
        };
        let prefix_extra = WorldStateToolDeclaration {
            name: "mcp__svc__extra".into(),
            description: "extra".into(),
            parameters: empty_params.clone(),
        };
        let builtin = WorldStateToolDeclaration {
            name: "read_file".into(),
            description: "read".into(),
            parameters: empty_params,
        };
        let snapshot = WorldStateSnapshot {
            tool_catalog: Some(vec![builtin.clone(), catalog_keep.clone()]),
            tool_prefix: Some(vec![builtin, prefix_keep, prefix_extra.clone()]),
            ..Default::default()
        };
        let history = vec![super::HistoryEntry::WorldState(snapshot.full_update())];
        let restored = super::restored_mcp_declarations(&history);
        assert_eq!(restored, vec![catalog_keep, prefix_extra]);
    }

    #[tokio::test]
    async fn token_anchor_cannot_survive_rule_epoch_replacement() {
        use crate::world_state::{ProjectRuleVersion, WorldStateSnapshot};
        struct Metered;
        impl crate::Model for Metered {
            async fn sample(
                &mut self,
                _: crate::ModelRequest,
            ) -> Result<crate::ModelResponse, crate::ModelError> {
                unreachable!("preparing and accepting facts must not sample")
            }
            fn estimate_request_tokens(&self, _: &crate::ModelRequest) -> Option<u64> {
                Some(20)
            }
        }
        let mut agent = Agent::new(
            Metered,
            AgentLimits::new(1, 16 * 1024).unwrap(),
            SessionIdentity::new("token-anchor", "fixture").unwrap(),
        );
        let rule_baseline = WorldStateSnapshot {
            project_rules: Some(ProjectRuleVersion {
                epoch: 1,
                revision: Some("a".repeat(64)),
                projection_scope: Some("b".repeat(64)),
            }),
            ..Default::default()
        };
        agent
            .history
            .append_world_state(rule_baseline.full_update());
        agent.token_anchor = Some((9_000, 1_000));
        let (mut candidate, _) = agent
            .build_model_request(agent.history.entries().to_vec(), None)
            .unwrap();
        assert_eq!(
            candidate.estimated_tokens,
            Some(20),
            "old body no longer in the new request"
        );
        assert!(
            agent.token_anchor.is_some(),
            "unadmitted candidate cannot mutate the accepted anchor"
        );
        agent
            .accept_prepared_world_state(super::TurnId(1), candidate.world_state.take())
            .await
            .unwrap();
        assert!(
            agent.token_anchor.is_none(),
            "accepting the new baseline clears the old route estimate"
        );
    }

    use std::collections::VecDeque;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{
        Agent, AgentLimits, ContextTokenSource, HistoryOperation, ModelRequestTiming,
        ModelRetryPolicy, RestoredContextState, RestoredConversationEntry, SessionIdentity,
        TokenContextPolicy, TraceEvent, TurnCancellation, TurnError, TurnFailureKind,
    };
    use crate::compaction::NoCompactor;
    use crate::history::{
        CallId, FunctionCall, FunctionCallBatch, HistoryError, InMemoryHistory, ProviderCallId,
    };
    use crate::model::{
        Model, ModelError, ModelRequest, ModelResponse, ModelSample, TokenUsage, ToolCallIntent,
    };
    use crate::repository::RepositoryBinding;
    use crate::thread_store::JsonlThreadStore;
    use crate::tools::{ScriptedTool, ToolExecutionRuntime, ToolResult};

    #[tokio::test]
    async fn reasoning_is_atomic_with_tool_batch_and_final_reply_and_survives_reopen() {
        use crate::{AssistantState, ReasoningDialect, ReasoningState};
        let state = |text: &str| AssistantState {
            reasoning: Some(ReasoningState {
                dialect: ReasoningDialect::Mimo,
                content: text.to_owned(),
            }),
            text: None,
            responses: None,
            gemini: None,
            anthropic: None,
            chat: None,
            process_messages: Vec::new(),
        };
        let store = failing_thread_store(100);
        let path = store.path().to_path_buf();
        let model = SequenceModel(VecDeque::from([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("reasoned-call"),
                "echo",
                "{}",
            ))
            .with_state(state("private tool reasoning")),
            ModelResponse::final_text("answer").with_state(state("")),
        ]));
        let mut agent = Agent::with_tool_executor(
            model,
            ScriptedTool::respond_with(ToolResult::success("tool output")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "reasoning-session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            agent.run_turn("question").await.unwrap().content(),
            "answer"
        );
        assert!(!format!("{:?}", agent.trace_records()).contains("private tool reasoning"));
        let expected = agent.history.entries().to_vec();
        assert!(
            expected
                .iter()
                .any(|entry| entry.assistant_state().is_some_and(|state| state
                    .reasoning
                    .as_ref()
                    .is_some_and(|reasoning| reasoning.content == "private tool reasoning")))
        );
        drop(agent);
        let log = fs::read_to_string(&path).unwrap();
        let batch: serde_json::Value = log
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .find(|record| record["event"] == "function_call_batch")
            .unwrap();
        assert_eq!(
            batch["assistant_state"]["reasoning"]["content"],
            "private tool reasoning"
        );
        let recovered = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(recovered.restored_history().entries(), expected);
        let mut resumed = Agent::new(
            OneResponseModel(Some(
                ModelResponse::final_text("next answer").with_state(state("next reasoning")),
            )),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "reasoning-resume").unwrap(),
        )
        .with_thread_store(recovered)
        .unwrap();
        resumed.run_turn("follow-up").await.unwrap();
        drop(resumed);
        assert!(
            JsonlThreadStore::open(path)
                .unwrap()
                .restored_history()
                .entries()
                .iter()
                .any(|entry| entry.assistant_state().is_some_and(|state| state
                    .reasoning
                    .as_ref()
                    .is_some_and(|reasoning| reasoning.content.is_empty())))
        );
    }
    #[tokio::test]
    async fn gemini_cold_replay_keeps_signed_call_and_result_only_on_same_scope() {
        use crate::model::{GeminiModelConfig, GeminiRoute};
        use crate::{AssistantState, GeminiReplyState};
        use serde_json::json;

        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("project");
        fs::create_dir(&repository).unwrap();
        let path = root.path().join("thread.jsonl");
        let store = JsonlThreadStore::create(
            &path,
            "gemini-thread",
            &RepositoryBinding::new(repository).unwrap(),
        )
        .unwrap();
        let scope = "a".repeat(64);
        let signed_parts = vec![
            json!({"text":"Checking"}),
            json!({"functionCall": {"name":"echo","args":{},"id":"actual-google-id"},
                "thoughtSignature":"synthetic-signature-do-not-show"}),
        ];
        let call = ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new(GeminiReplyState::call_identity(1)),
            "echo",
            "{}",
        ))
        .with_state(AssistantState {
            gemini: Some(GeminiReplyState::new(scope.clone(), signed_parts.clone()).unwrap()),
            ..Default::default()
        });
        let final_text = ModelResponse::final_text("Done").with_state(AssistantState {
            gemini: Some(
                GeminiReplyState::new(scope.clone(), vec![json!({"text":"Done"})]).unwrap(),
            ),
            ..Default::default()
        });
        let mut agent = Agent::with_tool_executor(
            SequenceModel(VecDeque::from([call, final_text])),
            ScriptedTool::respond_with(ToolResult::success("actual tool result")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("gemini-thread", "initial-session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            agent.run_turn("Check something").await.unwrap().content(),
            "Done"
        );
        let expected = agent.history.entries().to_vec();
        assert!(!format!("{:?}", agent.trace_records()).contains("synthetic-signature"));
        drop(agent);

        let recovered = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(recovered.restored_history().entries(), expected);
        assert!(!format!("{:?}", recovered.display_history()).contains("synthetic-signature"));
        let mut history = expected;
        history.push(crate::HistoryEntry::UserMessage(
            "What did you find?".into(),
        ));
        let request = ModelRequest::new("rules".into(), history, Vec::new());
        let cfg = GeminiModelConfig {
            route: GeminiRoute::Developer,
            model_name: "fixture".into(),
            max_output_tokens: 128,
            connect_timeout: std::time::Duration::from_secs(1),
            read_timeout: std::time::Duration::from_secs(1),
            replay_scope: scope,
            thinking: None,
            image_input: None,
        };
        let request_body = cfg.request_body(&request).unwrap();
        let contents = request_body["contents"].as_array().unwrap();
        let index = contents
            .iter()
            .position(|content| content["parts"] == json!(signed_parts))
            .unwrap();
        assert_eq!(
            contents[index + 1]["parts"][0]["functionResponse"]["id"],
            "actual-google-id",
        );
        assert!(
            contents[index + 1]
                .to_string()
                .contains("actual tool result")
        );
        let other = GeminiModelConfig {
            replay_scope: "b".repeat(64),
            ..cfg
        };
        let portable = other.request_body(&request).unwrap().to_string();
        assert!(!portable.contains("synthetic-signature"));
        assert!(!portable.contains("actual-google-id"));
        assert!(!portable.contains("functionCall"));
        assert!(portable.contains("actual tool result"));
    }

    #[tokio::test]
    async fn reasoning_batch_persistence_failure_runs_no_tool_and_records_no_partial_state() {
        use crate::{AssistantState, ReasoningDialect, ReasoningState};
        let store = failing_thread_store(2);
        let path = store.path().to_path_buf();
        let response = ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("atomic"),
            "echo",
            "{}",
        ))
        .with_state(AssistantState {
            reasoning: Some(ReasoningState {
                dialect: ReasoningDialect::Mimo,
                content: "must-not-persist".to_owned(),
            }),
            text: None,
            responses: None,
            gemini: None,
            anthropic: None,
            chat: None,
            process_messages: Vec::new(),
        });
        let mut agent = Agent::with_tool_executor(
            OneResponseModel(Some(response)),
            ScriptedTool::respond_with(ToolResult::success("must-not-run")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "reasoning-failure").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|record| matches!(record.event(), TraceEvent::ToolStarted { .. }))
        );
        assert!(
            !fs::read_to_string(path)
                .unwrap()
                .contains("must-not-persist")
        );
    }
    #[tokio::test]
    async fn process_reply_receipt_is_atomic_with_batch_and_recovery_preserves_identity() {
        use std::sync::{Arc, Mutex};
        struct Capture(
            Arc<Mutex<Vec<super::RunObservation>>>,
            Option<TurnCancellation>,
        );
        impl super::RunObserver for Capture {
            fn observe(
                &mut self,
                event: &super::RunObservation,
            ) -> Result<(), super::ObservationDeliveryError> {
                self.0.lock().unwrap().push(event.clone());
                if matches!(
                    event,
                    super::RunObservation::AssistantProcessMessageCommitted { .. }
                ) && let Some(cancel) = &self.1
                {
                    cancel.cancel();
                }
                Ok(())
            }
        }
        for native in [false, true] {
            // No batch commit; crash after batch commit; complete; cancelled after commit.
            for (writes, cancel_after_commit) in [(2, false), (3, false), (100, false), (100, true)]
            {
                let response = if native {
                    crate::accept_responses_reply(crate::ResponsesReplayScope { connection: "test".into(), endpoint: "https://example.invalid".into(), model: "test".into() }, serde_json::json!({"id":"reply","status":"completed","output":[
                        {"id":"reasoning","type":"reasoning","summary":[{"type":"summary_text","text":"private"}],"encrypted_content":"secret"},
                        {"id":"msg","type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking files","annotations":[]}]},
                        {"id":"tool","type":"function_call","call_id":"call","name":"echo","arguments":"{}"}
                    ]})).unwrap()
                } else {
                    ModelResponse::tool_call(ToolCallIntent::new(
                        ProviderCallId::new("call"),
                        "echo",
                        "{}",
                    ))
                    .with_state(crate::AssistantState {
                        text: Some("checking files".into()),
                        reasoning: Some(crate::ReasoningState {
                            dialect: crate::ReasoningDialect::Mimo,
                            content: "private".into(),
                        }),
                        ..Default::default()
                    })
                };
                let store = failing_thread_store(writes);
                let path = store.path().to_path_buf();
                let events = Arc::new(Mutex::new(Vec::new()));
                let cancel = TurnCancellation::new();
                let mut agent = Agent::with_tool_executor(
                    SequenceModel(VecDeque::from([
                        response,
                        ModelResponse::final_text("answer"),
                    ])),
                    ScriptedTool::respond_with(ToolResult::success("output")),
                    AgentLimits::new(1, 1_000_000).unwrap(),
                    SessionIdentity::new("test-thread", "process-session").unwrap(),
                )
                .with_thread_store(store)
                .unwrap()
                .with_run_observer(Capture(
                    events.clone(),
                    cancel_after_commit.then(|| cancel.clone()),
                ));
                let result = agent.run_turn_with_cancellation("question", &cancel).await;
                if writes < 100 {
                    assert!(matches!(result, Err(TurnError::ThreadStore(_))));
                } else if cancel_after_commit {
                    assert_eq!(result, Err(TurnError::Cancelled));
                } else {
                    assert_eq!(result.unwrap().content(), "answer");
                }
                let events = events.lock().unwrap();
                let live: Vec<_> = events
                    .iter()
                    .filter_map(|e| match e {
                        super::RunObservation::AssistantProcessMessageCommitted {
                            message_id,
                            content,
                            ..
                        } => Some((message_id.clone(), content.clone())),
                        _ => None,
                    })
                    .collect();
                assert_eq!(live.len(), usize::from(writes >= 3));
                if let Some((_, content)) = live.first() {
                    assert_eq!(content, "checking files");
                }
                let process_index = events.iter().position(|e| {
                    matches!(
                        e,
                        super::RunObservation::AssistantProcessMessageCommitted { .. }
                    )
                });
                let tool_index = events
                    .iter()
                    .position(|e| matches!(e, super::RunObservation::ToolInvocation { .. }));
                if let (Some(process), Some(tool)) = (process_index, tool_index) {
                    assert!(process < tool);
                }
                drop(events);
                let expected_history = agent.history.entries().to_vec();
                drop(agent);
                let restored = JsonlThreadStore::open(path).unwrap();
                let recovered: Vec<_> = restored
                    .display_history()
                    .iter()
                    .filter_map(|entry| match entry {
                        crate::ThreadDisplayEntry::AssistantProcessMessage {
                            message_id,
                            content,
                            ..
                        } => Some((message_id.clone(), content.clone())),
                        _ => None,
                    })
                    .collect();
                assert_eq!(recovered, live);
                if writes == 100 {
                    assert_eq!(restored.restored_history().entries(), expected_history);
                }
                assert!(!format!("{:?}", restored.display_history()).contains("private"));
            }
        }
    }

    #[tokio::test]
    async fn process_reply_final_companion_survives_terminal_failure_without_duplication() {
        use std::sync::{Arc, Mutex};
        struct Capture(Arc<Mutex<Vec<super::RunObservation>>>);
        impl super::RunObserver for Capture {
            fn observe(
                &mut self,
                event: &super::RunObservation,
            ) -> Result<(), super::ObservationDeliveryError> {
                self.0.lock().unwrap().push(event.clone());
                Ok(())
            }
        }
        for native in [false, true] {
            for writes in [2, 3, 100] {
                let reply = if native {
                    crate::accept_responses_reply(crate::ResponsesReplayScope { connection: "test".into(), endpoint: "https://example.invalid".into(), model: "test".into() }, serde_json::json!({"id":"r","status":"completed","output":[
                        {"id":"p1","type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checked files","annotations":[]}]},
                        {"id":"p2","type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"verified result","annotations":[]}]},
                        {"id":"f","type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]}
                    ]})).unwrap()
                } else {
                    ModelResponse::final_text("answer").with_state(crate::AssistantState {
                        process_messages: vec!["checked files".into(), "verified result".into()],
                        ..Default::default()
                    })
                };
                let store = failing_thread_store(writes);
                let path = store.path().to_path_buf();
                let events = Arc::new(Mutex::new(Vec::new()));
                let mut agent = Agent::new(
                    OneResponseModel(Some(reply)),
                    AgentLimits::new(1, 1_000_000).unwrap(),
                    SessionIdentity::new("test-thread", "process-final").unwrap(),
                )
                .with_thread_store(store)
                .unwrap()
                .with_run_observer(Capture(events.clone()));
                let result = agent
                    .run_turn_with_steering(
                        super::TurnInput::new("input", "question").unwrap(),
                        &TurnCancellation::new(),
                    )
                    .await;
                if writes < 100 {
                    assert!(matches!(result, Err(TurnError::ThreadStore(_))));
                } else {
                    assert_eq!(result.unwrap().content(), "answer");
                }
                let live: Vec<_> = events
                    .lock()
                    .unwrap()
                    .iter()
                    .filter_map(|event| match event {
                        super::RunObservation::AssistantProcessMessageCommitted {
                            message_id,
                            content,
                            ..
                        } => Some((message_id.clone(), content.clone())),
                        _ => None,
                    })
                    .collect();
                assert_eq!(live.len(), if writes >= 3 { 2 } else { 0 });
                drop(agent);
                let recovered = JsonlThreadStore::open(path).unwrap();
                let restored: Vec<_> = recovered
                    .display_history()
                    .iter()
                    .filter_map(|entry| match entry {
                        crate::ThreadDisplayEntry::AssistantProcessMessage {
                            message_id,
                            content,
                            ..
                        } => Some((message_id.clone(), content.clone())),
                        _ => None,
                    })
                    .collect();
                assert_eq!(restored, live);
                assert_eq!(
                    recovered.restored_history().entries().len(),
                    if writes >= 3 { 2 } else { 1 },
                    "display messages do not append History rows"
                );
            }
        }
    }

    struct OneResponseModel(Option<ModelResponse>);

    fn responses_final() -> ModelResponse {
        crate::accept_responses_reply(crate::ResponsesReplayScope { connection: "offline".to_owned(), endpoint: "https://example.invalid/responses".to_owned(), model: "m".to_owned() }, serde_json::json!({"id":"r","status":"completed","output":[{"id":"m","type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]}]})).unwrap()
    }

    #[tokio::test]
    async fn responses_uncommitted_final_reopen_cannot_write_an_unreadable_checkpoint() {
        let store = failing_thread_store(3);
        let path = store.path().to_path_buf();
        let mut agent = Agent::new(
            OneResponseModel(Some(responses_final())),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "responses-final-failure").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        drop(agent);
        let mut recovered = JsonlThreadStore::open(&path).unwrap();
        assert!(
            recovered
                .restored_history()
                .entries()
                .iter()
                .all(|entry| entry.assistant_state().is_none())
        );
        assert!(matches!(
            recovered.compact("unsafe"),
            Err(crate::ThreadStoreError::ResponsesCompactionUnsupported)
        ));
        drop(recovered);
        assert!(JsonlThreadStore::open(path).is_ok());
    }

    #[tokio::test]
    async fn responses_uncommitted_final_mixed_state_is_rejected_during_recovery() {
        let store = failing_thread_store(3);
        let path = store.path().to_path_buf();
        let mut agent = Agent::new(
            OneResponseModel(Some(responses_final())),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "responses-mixed-failure").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        drop(agent);
        let records: Vec<String> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| {
                let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
                if record["event"] == "assistant_message" {
                    record["assistant_state"]["reasoning"] =
                        serde_json::json!({"dialect":"mimo","content":"forged"});
                }
                record.to_string()
            })
            .collect();
        fs::write(&path, records.join("\n") + "\n").unwrap();
        assert!(JsonlThreadStore::open(path).is_err());
    }

    #[tokio::test]
    async fn responses_batch_persistence_failure_runs_no_tool_and_records_no_partial_state() {
        let store = failing_thread_store(2);
        let path = store.path().to_path_buf();
        let response = crate::accept_responses_reply(
            crate::ResponsesReplayScope { connection: "offline".to_owned(), endpoint: "https://example.invalid/responses".to_owned(), model: "thinking-model".to_owned() },
            serde_json::json!({"id":"reply","status":"completed","output":[
                {"type":"reasoning","id":"r","summary":[],"encrypted_content":"must-not-persist-responses"},
                {"type":"function_call","id":"f","call_id":"a","name":"echo","arguments":"{}"}
            ]}),
        ).unwrap();
        let mut agent = Agent::with_tool_executor(
            OneResponseModel(Some(response)),
            ScriptedTool::respond_with(ToolResult::success("must-not-run")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "responses-failure").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|record| matches!(record.event(), TraceEvent::ToolStarted { .. }))
        );
        assert!(
            !fs::read_to_string(path)
                .unwrap()
                .contains("must-not-persist-responses")
        );
    }

    struct CaptureModel(Option<ModelRequest>);

    #[test]
    fn incremental_tools_adopt_new_windows_and_keep_legacy_history() {
        use super::latest_world_state;
        use crate::HistoryEntry;

        struct IncrementalModel;
        impl Model for IncrementalModel {
            fn supports_incremental_tool_declarations(&self) -> bool {
                true
            }
            async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
                unreachable!("this test prepares requests without sampling")
            }
        }
        let agent = Agent::new(
            IncrementalModel,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("thread", "window").unwrap(),
        );
        let input = HistoryEntry::UserMessage("first".into());
        let fresh = agent.model_request(vec![input.clone()]).unwrap();
        assert!(fresh.incremental_tool_declarations());
        assert_eq!(
            latest_world_state(fresh.history()).unwrap().tool_catalog,
            Some(vec![])
        );
        let mut resumed = fresh.history().to_vec();
        resumed.push(HistoryEntry::AssistantMessage("seen".into()));
        let resumed = agent.model_request(resumed.clone()).unwrap();
        assert!(resumed.incremental_tool_declarations());
        assert_eq!(resumed.history().len(), fresh.history().len() + 1);

        let legacy = agent
            .model_request(vec![input, HistoryEntry::AssistantMessage("old".into())])
            .unwrap();
        assert!(!legacy.incremental_tool_declarations());
        assert!(latest_world_state(legacy.history()).is_none());
    }

    #[test]
    fn old_fixed_window_advertises_explicit_repository_targets_without_rewriting_history() {
        use crate::ToolExecutor;
        use crate::world_state::{WorldStateSnapshot, WorldStateToolDeclaration};
        let tools = crate::ToolRegistry::new(
            crate::RepositoryBinding::new(env!("CARGO_MANIFEST_DIR")).unwrap(),
        )
        .with_file_editing();
        let current = tools.specifications();
        let agent = Agent::with_tool_executor(
            CaptureModel(None),
            tools,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("existing-thread", "new-runtime").unwrap(),
        );
        let names = [
            "list_files",
            "find_files",
            "search_text",
            "read_file",
            "apply_patch",
        ];
        let mut prefix: Vec<_> = current
            .iter()
            .map(WorldStateToolDeclaration::from_spec)
            .collect();
        for entry in prefix
            .iter_mut()
            .filter(|entry| names.contains(&entry.name.as_str()))
        {
            entry.parameters["properties"]
                .as_object_mut()
                .unwrap()
                .remove("cwd");
            entry.description = "older workspace-bound declaration".into();
        }
        let unrelated = WorldStateToolDeclaration::from_spec(&crate::ToolSpec::new(
            "unrelated_historical_tool",
            "old description retained",
            serde_json::json!({"type":"object"}),
        ));
        prefix.insert(2, unrelated.clone());
        for fixed_dispatch in [false, true] {
            let mut frozen = prefix.clone();
            if fixed_dispatch {
                frozen.push(WorldStateToolDeclaration::from_spec(
                    &crate::tools::mcp_dispatch_specification(),
                ));
            }
            let world = WorldStateSnapshot {
                tool_prefix: Some(frozen.clone()),
                ..Default::default()
            };
            let previous = crate::HistoryEntry::WorldState(world.full_update());
            let history = vec![
                crate::HistoryEntry::UserMessage("previous task".into()),
                previous.clone(),
                crate::HistoryEntry::AssistantMessage("previous output".into()),
            ];
            let request = agent.model_request(history.clone()).unwrap();
            assert_eq!(&request.history()[..history.len()], history.as_slice());
            assert_eq!(
                super::latest_world_state(request.history())
                    .unwrap()
                    .tool_prefix,
                Some(frozen.clone())
            );
            let actual: Vec<_> = request.top_level_tools().collect();
            assert_eq!(
                actual.iter().map(|tool| tool.name()).collect::<Vec<_>>(),
                frozen
                    .iter()
                    .map(|tool| tool.name.as_str())
                    .collect::<Vec<_>>()
            );
            for name in names {
                let declarations: Vec<_> =
                    actual.iter().filter(|tool| tool.name() == name).collect();
                assert_eq!(declarations.len(), 1, "{name}");
                assert_eq!(
                    declarations[0].parameters()["properties"]["cwd"]["type"],
                    serde_json::json!(["string", "null"]),
                    "{name} not upgraded"
                );
            }
            assert_eq!(actual[2].description(), unrelated.description);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn frozen_command_window_announces_only_installed_inspection_tool() {
        use crate::ToolExecutor;
        use crate::tools::READ_COMMAND_OUTPUT;
        use crate::world_state::{WorldStateSnapshot, WorldStateToolDeclaration};
        let binding = crate::RepositoryBinding::new(env!("CARGO_MANIFEST_DIR")).unwrap();
        let permissions = crate::permissions::PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(binding.root(), &[])
        .unwrap();
        let adapter = crate::restricted_execution::ExecutionAdapter::installed().unwrap();
        let tools = crate::ToolRegistry::new(binding.clone())
            .with_command_execution(permissions, adapter)
            .unwrap();
        let current = tools.specifications();
        let old: Vec<_> = current
            .iter()
            .filter(|spec| spec.name() != READ_COMMAND_OUTPUT)
            .map(WorldStateToolDeclaration::from_spec)
            .collect();
        let input = |prefix| {
            let snapshot = WorldStateSnapshot {
                tool_prefix: Some(prefix),
                ..Default::default()
            };
            vec![
                crate::HistoryEntry::UserMessage("old request".into()),
                crate::HistoryEntry::WorldState(snapshot.full_update()),
                crate::HistoryEntry::AssistantMessage("old result".into()),
            ]
        };
        let make_agent = |executor| {
            Agent::with_tool_executor(
                CaptureModel(None),
                executor,
                AgentLimits::new(1, 1024 * 1024).unwrap(),
                SessionIdentity::new("old-thread", "new-sample").unwrap(),
            )
        };
        let agent = make_agent(tools);
        let original_input = input(old.clone());
        let request = agent.model_request(original_input.clone()).unwrap();
        assert_eq!(&request.history()[..original_input.len()], original_input);
        assert_eq!(
            super::latest_world_state(request.history())
                .unwrap()
                .tool_prefix
                .as_deref(),
            Some(old.as_slice())
        );
        let visible: Vec<_> = request.top_level_tools().map(|spec| spec.name()).collect();
        assert_eq!(
            visible,
            old.iter()
                .map(|tool| tool.name.as_str())
                .chain([READ_COMMAND_OUTPUT])
                .collect::<Vec<_>>()
        );

        let already_present = agent
            .model_request(input(
                current
                    .iter()
                    .map(WorldStateToolDeclaration::from_spec)
                    .collect(),
            ))
            .unwrap();
        assert_eq!(
            already_present
                .top_level_tools()
                .filter(|spec| spec.name() == READ_COMMAND_OUTPUT)
                .count(),
            1
        );
        let no_commands = make_agent(crate::ToolRegistry::new(binding));
        let without = no_commands.model_request(original_input).unwrap();
        assert!(
            !without
                .top_level_tools()
                .any(|spec| spec.name() == READ_COMMAND_OUTPUT)
        );
    }

    impl Model for CaptureModel {
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.0 = Some(request);
            Ok(ModelResponse::final_text("answer"))
        }
    }

    #[tokio::test]
    async fn model_request_uses_own_thread_or_inherited_root_cache_identity() {
        for session in ["initial-session", "reopened-session"] {
            for (identity, inherited_root, expected) in [
                ("root-thread", None, "root-thread"),
                ("child-thread", Some("root-thread"), "root-thread"),
                ("nested-child-thread", Some("root-thread"), "root-thread"),
            ] {
                let mut agent = Agent::new(
                    CaptureModel(None),
                    AgentLimits::new(1, 1024 * 1024).unwrap(),
                    SessionIdentity::new(identity, session).unwrap(),
                );
                if let Some(root) = inherited_root {
                    agent = agent.with_cache_root_thread_id(root);
                }
                agent.run_turn("question").await.unwrap();
                let request = agent
                    .into_model()
                    .0
                    .expect("the model must observe one request");
                assert_eq!(request.cache_root_thread_id(), Some(expected));
                assert_eq!(request.conversation_thread_id(), Some(identity));
            }
        }
    }

    #[tokio::test]
    async fn hook_feedback_is_scoped_to_each_turn() {
        let mut agent = Agent::new(
            CaptureModel(None),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("hook-scope", "fixture").unwrap(),
        );
        for feedback in [
            "previous Doom Loop warning",
            "previous PostToolUse feedback",
        ] {
            agent.hook_feedback.push(feedback.into());
            agent.run_turn("next question").await.unwrap();
            assert!(agent.hook_feedback.is_empty());
            assert!(
                !agent
                    .model
                    .0
                    .as_ref()
                    .unwrap()
                    .instructions()
                    .contains(feedback)
            );
        }
    }

    struct SequenceModel(VecDeque<ModelResponse>);

    impl Model for SequenceModel {
        async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(self.0.pop_front().expect("the test model has a response"))
        }
    }

    impl Model for OneResponseModel {
        async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(self.0.take().expect("the test model is sampled once"))
        }
    }

    struct UsageModel(VecDeque<Result<ModelSample, ModelError>>);

    impl Model for UsageModel {
        async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
            panic!("the usage model is sampled through sample_with_usage")
        }

        async fn sample_with_usage(
            &mut self,
            _request: ModelRequest,
        ) -> Result<ModelSample, ModelError> {
            self.0.pop_front().expect("the usage model has a sample")
        }
    }

    fn usage_events<M, T, C>(agent: &Agent<M, T, C>) -> Vec<(u64, Option<u64>, Option<u64>, u64)>
    where
        M: Model + Send,
        T: crate::tools::ToolExecutor,
        C: crate::compaction::Compactor,
    {
        agent
            .trace_records()
            .iter()
            .filter_map(|record| match record.event() {
                TraceEvent::ModelUsageMeasured {
                    model: _,
                    context: _,
                    ordinary: _,
                    input_tokens,
                    cached_input_tokens,
                    cache_write_input_tokens,
                    output_tokens,
                } => Some((
                    *input_tokens,
                    *cached_input_tokens,
                    *cache_write_input_tokens,
                    *output_tokens,
                )),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn accepted_usage_is_durable_before_observation_and_survives_reopen() {
        let store = failing_thread_store(usize::MAX);
        let path = store.path().to_owned();
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([Ok(ModelSample::new(
                ModelResponse::final_text("answer"),
                Some(TokenUsage::with_cached(100, Some(40), 5)),
            ))])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "usage-persistent").unwrap(),
        )
        .with_usage_model_identity(crate::usage::UsageModelIdentity {
            service: "api".into(),
            model: "first-model".into(),
        })
        .with_thread_store(store)
        .unwrap();
        agent.run_turn("question").await.unwrap();
        assert_eq!(usage_events(&agent).len(), 1);
        assert!(agent.last_usage_context.as_ref().unwrap().context.is_some());
        drop(agent);
        let contents = std::fs::read_to_string(&path).unwrap();
        let usage: Vec<_> = contents
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|record| record["event"] == "model_usage_recorded")
            .collect();
        assert_eq!(
            usage.len(),
            1,
            "accepted usage must be recorded in the Thread log"
        );
        let store = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(store.restored_history().entries().len(), 2);
        let first = store.usage_snapshot().clone();
        assert_eq!(first.requests, 1);
        assert!(first.recent.back().unwrap().context.is_some());
        assert_eq!(first.cached_total(), Some(40));
        assert_eq!(
            first.last.as_ref().unwrap().model.as_ref().unwrap().model,
            "first-model"
        );
        drop(store);
        let store = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(store.usage_snapshot(), &first);
        let mut resumed = Agent::new(
            UsageModel(VecDeque::from([Ok(ModelSample::new(
                ModelResponse::final_text("second answer"),
                Some(TokenUsage::with_cached(200, Some(100), 8)),
            ))])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "usage-resumed").unwrap(),
        )
        .with_usage_model_identity(crate::usage::UsageModelIdentity {
            service: "siwc".into(),
            model: "second-model".into(),
        })
        .with_thread_store(store)
        .unwrap();
        assert_eq!(resumed.restored_session_view().usage, first);
        resumed.run_turn("next question").await.unwrap();
        assert_eq!(
            usage_events(&resumed).len(),
            1,
            "old observations are not replayed"
        );
        drop(resumed);
        let store = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(store.usage_snapshot().requests, 2);
        assert_eq!(store.usage_snapshot().input_tokens, 300);
        assert_eq!(store.usage_snapshot().cached_total(), Some(140));
        assert_eq!(
            store
                .usage_snapshot()
                .last
                .as_ref()
                .unwrap()
                .model
                .as_ref()
                .unwrap()
                .model,
            "second-model"
        );
    }

    #[tokio::test]
    async fn rejected_compaction_usage_does_not_replace_the_live_context_anchor() {
        struct EstimatedUsage(UsageModel);
        impl Model for EstimatedUsage {
            async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
                self.0.sample(request).await
            }
            async fn sample_with_usage(
                &mut self,
                request: ModelRequest,
            ) -> Result<ModelSample, ModelError> {
                self.0.sample_with_usage(request).await
            }
            fn estimate_request_tokens(&self, _: &ModelRequest) -> Option<u64> {
                Some(50)
            }
        }
        let ordinary = TokenUsage::with_cached(100, Some(40), 5);
        let compact = TokenUsage::with_cached(900, Some(800), 17);
        let mut agent = Agent::new(
            EstimatedUsage(UsageModel(VecDeque::from([Ok(ModelSample::new(
                ModelResponse::final_text("ordinary"),
                Some(ordinary),
            ))]))),
            AgentLimits::new(1, 1024 * 1024)
                .unwrap()
                .with_token_context(TokenContextPolicy::new(2000, 100, 1400).unwrap()),
            SessionIdentity::new("test-thread", "compaction-spend-not-anchor").unwrap(),
        )
        .with_auto_compactor(
            crate::ModelCompactor::new(UsageModel(VecDeque::from([Ok(ModelSample::new(
                ModelResponse::final_text(""),
                Some(compact),
            ))]))),
            512 * 1024,
        )
        .unwrap()
        .with_thread_store(failing_thread_store(usize::MAX))
        .unwrap();
        agent.run_turn("ordinary input").await.unwrap();
        assert_eq!(agent.token_anchor, Some((ordinary.input_tokens(), 50)));
        assert_eq!(usage_events(&agent), vec![(100, Some(40), None, 5)]);
        assert_eq!(
            agent.run_compaction(&TurnCancellation::new()).await,
            Err(TurnError::CompactionFailed {
                error: crate::CompactionError::EmptyReplacement
            })
        );
        assert_eq!(agent.token_anchor, Some((ordinary.input_tokens(), 50)));
        assert_eq!(agent.restored_session_view().usage.input_tokens, 100);
        assert!(
            usage_events(&agent).is_empty(),
            "manual turn emits no ordinary usage"
        );
    }

    #[tokio::test]
    async fn usage_commit_failure_emits_no_observation_and_stops_session() {
        let store = failing_thread_store(2);
        let path = store.path().to_owned();
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([Ok(ModelSample::new(
                ModelResponse::final_text("answer"),
                Some(TokenUsage::with_cached(100, Some(40), 5)),
            ))])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "usage-write-failure").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert!(agent.is_unavailable());
        assert!(usage_events(&agent).is_empty());
        drop(agent);
        assert_eq!(
            JsonlThreadStore::open(path)
                .unwrap()
                .usage_snapshot()
                .requests,
            0
        );
    }

    #[tokio::test]
    async fn accepted_usage_remains_when_later_answer_commit_fails() {
        let store = failing_thread_store(3);
        let path = store.path().to_owned();
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([Ok(ModelSample::new(
                ModelResponse::final_text("answer"),
                Some(TokenUsage::with_cached(100, Some(40), 5)),
            ))])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "answer-write-failure").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert!(agent.is_unavailable());
        assert_eq!(usage_events(&agent).len(), 1);
        drop(agent);
        let store = JsonlThreadStore::open(path).unwrap();
        assert_eq!(store.usage_snapshot().requests, 1);
        assert_eq!(store.restored_history().entries().len(), 1);
    }

    #[tokio::test]
    async fn accepted_sample_emits_one_usage_observation() {
        let sample = ModelSample::new(
            ModelResponse::final_text("answer"),
            Some(TokenUsage::with_cached(100, Some(40), 5)),
        );
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([Ok(sample)])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "usage-accepted").unwrap(),
        );
        assert_eq!(
            agent.run_turn("question").await.unwrap().content(),
            "answer"
        );
        assert_eq!(usage_events(&agent), vec![(100, Some(40), None, 5)]);
    }

    #[tokio::test]
    async fn failed_sample_emits_no_usage_observation() {
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([Err(ModelError::new(
                crate::ModelErrorKind::Unavailable,
                "offline",
            ))])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "usage-failed").unwrap(),
        );
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::Model { .. })
        ));
        assert!(usage_events(&agent).is_empty());
    }

    #[tokio::test]
    async fn non_natural_model_terminal_keeps_usage_without_admitting_output() {
        for error in [
            ModelError::output_limit(),
            ModelError::context_exhausted(),
            ModelError::refusal(),
            ModelError::with_reason(
                crate::ModelErrorKind::InvalidResponse,
                crate::ModelErrorReason::ProviderResponseParse,
                "invalid provider frame",
            ),
        ] {
            let reason = error.reason();
            let kind = error.kind();
            let store = failing_thread_store(usize::MAX);
            let path = store.path().to_owned();
            let usage = TokenUsage::with_cached_and_write(120, Some(80), Some(10), 16);
            let mut agent = Agent::new(
                UsageModel(VecDeque::from([Err(error.with_usage(Some(usage)))])),
                AgentLimits::new(1, 1024 * 1024).unwrap(),
                SessionIdentity::new("test-thread", "terminal-usage").unwrap(),
            )
            .with_thread_store(store)
            .unwrap();
            assert!(matches!(
                agent.run_turn("question").await,
                Err(TurnError::Model { kind: actual, reason: reported, .. })
                    if actual == kind && reported == reason
            ));
            assert_eq!(usage_events(&agent), vec![(120, Some(80), Some(10), 16)]);
            drop(agent);
            let restored = JsonlThreadStore::open(path).unwrap();
            assert_eq!(restored.usage_snapshot().requests, 1);
            assert_eq!(restored.usage_snapshot().output_tokens, 16);
            assert!(restored.restored_history().entries().iter().all(|entry| {
                !matches!(
                    entry,
                    crate::HistoryEntry::FunctionCallBatch(_)
                        | crate::HistoryEntry::FunctionCallOutput(_)
                        | crate::HistoryEntry::AssistantMessage(_)
                        | crate::HistoryEntry::AssistantMessageWithState { .. }
                )
            }));
        }
    }

    #[tokio::test]
    async fn metered_retry_and_final_failure_each_record_usage_once() {
        let first = ModelError::transient(crate::ModelErrorKind::Unavailable, "read interrupted")
            .with_usage(Some(TokenUsage::new(100, 5)));
        let last = ModelError::output_limit().with_usage(Some(TokenUsage::new(110, 8)));
        let store = failing_thread_store(usize::MAX);
        let path = store.path().to_owned();
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([Err(first), Err(last)])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "metered-retry").unwrap(),
        )
        .with_thread_store(store)
        .unwrap()
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_millis(1), Duration::from_secs(5)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::Model {
                reason: Some(crate::ModelErrorReason::OutputLimitReached),
                ..
            })
        ));
        assert_eq!(
            usage_events(&agent),
            vec![(100, None, None, 5), (110, None, None, 8)]
        );
        drop(agent);
        let rows: Vec<serde_json::Value> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .filter(|row: &serde_json::Value| row["event"] == "model_usage_recorded")
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["step_id"], rows[1]["step_id"]);
        assert!(rows[0].get("attempt").is_none());
        assert_eq!(rows[1]["attempt"], 2);
        let restored = JsonlThreadStore::open(path).unwrap();
        assert_eq!(restored.usage_snapshot().requests, 2);
        assert_eq!(restored.usage_snapshot().output_tokens, 13);
    }

    #[tokio::test]
    async fn cancellation_during_metered_retry_keeps_receipt_and_starts_no_next_attempt() {
        struct StopAfterFirstAttempt {
            cancellation: TurnCancellation,
            attempts: usize,
        }
        impl Model for StopAfterFirstAttempt {
            async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
                unreachable!()
            }

            async fn sample_with_usage(
                &mut self,
                _: ModelRequest,
            ) -> Result<ModelSample, ModelError> {
                self.attempts += 1;
                assert_eq!(self.attempts, 1, "Stop must prevent the next attempt");
                self.cancellation.cancel();
                Err(
                    ModelError::transient(crate::ModelErrorKind::Unavailable, "read interrupted")
                        .with_usage(Some(TokenUsage::new(100, 5))),
                )
            }
        }
        let cancellation = TurnCancellation::new();
        let store = failing_thread_store(usize::MAX);
        let path = store.path().to_owned();
        let mut agent = Agent::new(
            StopAfterFirstAttempt {
                cancellation: cancellation.clone(),
                attempts: 0,
            },
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "retry-stop-usage").unwrap(),
        )
        .with_thread_store(store)
        .unwrap()
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_millis(1), Duration::from_secs(5)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_secs(1)).unwrap())
        .unwrap();
        assert!(matches!(
            agent
                .run_turn_with_cancellation("question", &cancellation)
                .await,
            Err(TurnError::Cancelled)
        ));
        assert_eq!(usage_events(&agent), vec![(100, None, None, 5)]);
        assert_eq!(agent.into_model().attempts, 1);
        let restored = JsonlThreadStore::open(path).unwrap();
        assert_eq!(restored.usage_snapshot().requests, 1);
        assert_eq!(restored.usage_snapshot().output_tokens, 5);
    }

    #[tokio::test]
    async fn normalization_failure_keeps_reported_usage_observation() {
        let native = || {
            let saved = crate::history::ResponsesReplyState::new(
                crate::history::ResponsesReplayScope {
                    connection: "test".into(),
                    endpoint: "https://example.invalid".into(),
                    model: "m".into(),
                },
                "reply".into(),
                vec![serde_json::json!({
                    "id": "msg",
                    "type": "message",
                    "role": "assistant",
                    "phase": "final_answer",
                    "content": [{"type": "output_text", "text": "answer", "annotations": []}]
                })],
            )
            .unwrap();
            crate::history::AssistantState {
                responses: Some(saved),
                ..Default::default()
            }
        };
        let sample = ModelSample::new(
            ModelResponse::final_text("answer")
                .with_state(native())
                .with_state(native()),
            Some(TokenUsage::with_cached(100, Some(40), 5)),
        );
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([Ok(sample)])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "usage-normalization-failed").unwrap(),
        );
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::Model { .. })
        ));
        assert_eq!(usage_events(&agent), vec![(100, Some(40), None, 5)]);
    }

    #[tokio::test]
    async fn retry_success_emits_usage_once() {
        let sample = ModelSample::new(
            ModelResponse::final_text("answer"),
            Some(TokenUsage::with_cached(100, None, 5)),
        );
        let store = failing_thread_store(usize::MAX);
        let path = store.path().to_owned();
        let mut agent = Agent::new(
            UsageModel(VecDeque::from([
                Err(ModelError::transient(
                    crate::ModelErrorKind::Unavailable,
                    "transient offline",
                )),
                Ok(sample),
            ])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "usage-retry").unwrap(),
        )
        .with_thread_store(store)
        .unwrap()
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_millis(1), Duration::from_secs(5)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
        .unwrap();
        assert_eq!(
            agent.run_turn("question").await.unwrap().content(),
            "answer"
        );
        assert_eq!(usage_events(&agent), vec![(100, None, None, 5)]);
        assert!(
            agent
                .trace_records()
                .iter()
                .any(|record| matches!(record.event(), TraceEvent::ModelRetryScheduled { .. }))
        );
        drop(agent);
        let rows: Vec<serde_json::Value> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .filter(|row: &serde_json::Value| row["event"] == "model_usage_recorded")
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0]["attempt"], 2,
            "an unmetered first attempt is not renumbered"
        );
        assert_eq!(
            JsonlThreadStore::open(&path)
                .unwrap()
                .usage_snapshot()
                .requests,
            1
        );
    }

    struct EstimatingModel;

    struct CancellingModel(TurnCancellation);

    impl Model for CancellingModel {
        async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.0.cancel();
            Ok(ModelResponse::final_text("must not be committed"))
        }
    }

    #[tokio::test]
    async fn cancellation_terminal_write_failure_stops_the_session_and_recovers_as_interrupted() {
        let cancellation = TurnCancellation::new();
        let store = failing_thread_store(2);
        let path = store.path().to_path_buf();
        let mut agent = Agent::new(
            CancellingModel(cancellation.clone()),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "cancellation-failure").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();

        assert!(matches!(
            agent
                .run_turn_with_cancellation("question", &cancellation)
                .await,
            Err(TurnError::ThreadStore(_))
        ));
        assert_eq!(
            agent
                .append_durable_event(
                    crate::agent::TurnId(999),
                    None,
                    crate::thread_store::ThreadEvent::TurnCancelled
                )
                .await,
            Err(TurnError::SessionUnavailableAfterPersistenceFailure)
        );
        drop(agent);
        let recovered = JsonlThreadStore::open(path).unwrap();
        assert!(
            recovered
                .display_history()
                .iter()
                .any(|entry| matches!(entry, crate::thread_store::ThreadDisplayEntry::Interrupted))
        );
    }

    #[tokio::test]
    async fn durable_write_wait_keeps_runtime_responsive_and_writer_exclusive() {
        use crate::thread_store::ThreadEvent;
        use crate::{TaskKind, ThreadStoreError};
        let store = failing_thread_store(usize::MAX);
        let path = store.path().to_owned();
        let handle = store.read_handle();
        let before = handle.committed_byte_length();
        let mut agent = Agent::new(
            SequenceModel(VecDeque::new()),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "durable-wait").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let write = agent.write_thread_store(move |store| {
            entered_tx.send(()).unwrap();
            // Test-only guard: a regression must fail, not deadlock the suite.
            release_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            store.append(
                "durable-wait",
                1,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
        });
        let observe = async {
            entered_rx.await.unwrap();
            assert_eq!(handle.committed_byte_length(), before);
            assert!(matches!(
                JsonlThreadStore::open(&path),
                Err(ThreadStoreError::ThreadAlreadyActive)
            ));
            release_tx.send(()).unwrap();
        };
        let (result, ()) = tokio::join!(write, observe);
        result.unwrap();
        assert!(handle.committed_byte_length() > before);
        assert!(!agent.persistence_failed);
        drop(agent);
        assert!(JsonlThreadStore::open(&path).is_ok());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn abandoned_durable_write_cannot_reuse_agent_or_release_writer_early() {
        use crate::ThreadStoreError;
        let store = failing_thread_store(usize::MAX);
        let path = store.path().to_owned();
        let mut agent = Agent::new(
            SequenceModel(VecDeque::new()),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "abandoned-write").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        {
            let write = agent.write_thread_store(move |_| {
                entered_tx.send(()).unwrap();
                release_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                Ok(())
            });
            tokio::pin!(write);
            tokio::select! {
                result = &mut write => panic!("write finished before release: {result:?}"),
                entered = entered_rx => entered.unwrap(),
            }
            // Simulate loss of the owning future, not normal Stop cancellation.
        }
        assert_eq!(
            agent
                .append_durable_event(
                    crate::agent::TurnId(999),
                    None,
                    crate::thread_store::ThreadEvent::TurnCancelled
                )
                .await,
            Err(TurnError::SessionUnavailableAfterPersistenceFailure)
        );
        assert!(matches!(
            JsonlThreadStore::open(&path),
            Err(ThreadStoreError::ThreadAlreadyActive)
        ));
        release_tx.send(()).unwrap();
        drop(agent);
        // Tokio owns the in-flight closure until it returns; reopening is only
        // allowed after the exclusive lease held by that closure has gone.
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match JsonlThreadStore::open(&path) {
                    Ok(store) => {
                        drop(store);
                        break;
                    }
                    Err(ThreadStoreError::ThreadAlreadyActive) => tokio::task::yield_now().await,
                    Err(error) => panic!("unexpected recovery error: {error:?}"),
                }
            }
        })
        .await
        .unwrap();
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    fn failing_thread_store(successful_appends: usize) -> JsonlThreadStore {
        static NEXT_CASE_ID: AtomicU64 = AtomicU64::new(1);
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "clew-persistence-failure-{}-{unique}-{}",
            std::process::id(),
            NEXT_CASE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let repository_root = root.join("repository");
        fs::create_dir_all(&repository_root).unwrap();
        fs::write(repository_root.join("main.rs"), "fn main() {}\n").unwrap();
        let repository = RepositoryBinding::new(repository_root).unwrap();
        let mut store =
            JsonlThreadStore::create(root.join("thread.jsonl"), "test-thread", &repository)
                .unwrap();
        store.fail_after_successful_appends(successful_appends);
        store
    }

    #[tokio::test]
    async fn steer_submission_and_answer_receipts_follow_durable_commit_and_fail_stop() {
        use std::sync::{Arc, Mutex};
        struct Receipts(Arc<Mutex<Vec<super::RunObservation>>>);
        impl super::RunObserver for Receipts {
            fn observe(
                &mut self,
                event: &super::RunObservation,
            ) -> Result<(), super::ObservationDeliveryError> {
                self.0.lock().unwrap().push(event.clone());
                Ok(())
            }
        }
        // Failure at the input, reply, and terminal writes, respectively.
        for successful_writes in [1, 2, 3] {
            let store = failing_thread_store(successful_writes);
            let path = store.path().to_path_buf();
            let receipts = Arc::new(Mutex::new(Vec::new()));
            let mut agent = Agent::new(
                OneResponseModel(Some(ModelResponse::final_text("committed reply"))),
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("test-thread", "test-session").unwrap(),
            )
            .with_thread_store(store)
            .unwrap()
            .with_run_observer(Receipts(receipts.clone()));
            let handle = agent.turn_input_handle();
            assert!(matches!(
                agent
                    .run_turn_with_steering(
                        super::TurnInput::new("initial", "question").unwrap(),
                        &TurnCancellation::new(),
                    )
                    .await,
                Err(TurnError::ThreadStore(_))
            ));
            assert!(handle.active_turn_id().is_none());
            assert_eq!(
                agent
                    .append_durable_event(
                        crate::agent::TurnId(999),
                        None,
                        crate::thread_store::ThreadEvent::TurnCancelled
                    )
                    .await,
                Err(TurnError::SessionUnavailableAfterPersistenceFailure)
            );
            let events = receipts.lock().unwrap();
            assert_eq!(
                events
                    .iter()
                    .filter(|e| matches!(e, super::RunObservation::UserMessageRecorded { .. }))
                    .count(),
                usize::from(successful_writes >= 2)
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|e| matches!(
                        e,
                        super::RunObservation::AssistantMessageCommitted { .. }
                    ))
                    .count(),
                usize::from(successful_writes >= 3)
            );
            drop(events);
            drop(agent);
            let restored = JsonlThreadStore::open(path).unwrap();
            assert_eq!(
                restored
                    .display_history()
                    .iter()
                    .filter(|entry| matches!(
                        entry,
                        crate::ThreadDisplayEntry::AssistantMessage {
                            delivered: true,
                            ..
                        }
                    ))
                    .count(),
                usize::from(successful_writes >= 3)
            );
        }
    }

    impl Model for EstimatingModel {
        async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
            panic!("the recovery projection must not sample the model")
        }

        fn estimate_request_tokens(&self, _request: &ModelRequest) -> Option<u64> {
            Some(420)
        }
    }

    #[test]
    fn restored_session_view_projects_history_and_reestimates_context() {
        let mut history = InMemoryHistory::new();
        history.replace_with_compaction_summary("private summary");
        history.append_user_message("follow-up");
        history.append_assistant_message("answer");
        let limits = AgentLimits::new(1, 1024 * 1024)
            .unwrap()
            .with_token_context(TokenContextPolicy::new(1_000, 100, 800).unwrap());
        let agent = Agent {
            hooks: None,
            verification: None,
            hook_feedback: Vec::new(),
            collaboration_inbox: None,
            command_deliveries: Default::default(),
            turn_input: super::TurnInputHandle::default(),
            model: EstimatingModel,
            tool_executor: ScriptedTool::respond_with(ToolResult::success("unused")),
            tool_runner: ToolExecutionRuntime::with_capacity(None),
            history,
            limits,
            next_call_id: 1,
            identity: SessionIdentity::new("test-thread", "test-session").unwrap(),
            cache_root_thread_id: None,
            usage_model_identity: None,
            last_usage_context: None,
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            turn_preparation: None,
            downshift_source: None,
            token_anchor: None,
            project_rules: super::project_rule_state::ProjectRuleState::default(),
            persistence_failed: false,
        };

        let view = agent.restored_session_view();

        assert_eq!(
            view.conversation,
            vec![
                RestoredConversationEntry::CompactionBoundary { sequence: None },
                RestoredConversationEntry::UserMessage("follow-up".to_owned()),
                RestoredConversationEntry::AssistantMessage {
                    content: "answer".to_owned(),
                    delivered: true,
                },
            ]
        );
        assert_eq!(
            view.context,
            Some(RestoredContextState {
                tokens: 420,
                input_capacity_tokens: 900,
                threshold_tokens: 800,
                source: ContextTokenSource::Estimated,
            })
        );
    }

    #[tokio::test]
    async fn history_rejection_fails_closed_before_the_tool_runs() {
        let mut history = InMemoryHistory::new();
        history
            .append_call_batch(FunctionCallBatch::new(vec![FunctionCall::new(
                CallId::new(1),
                ProviderCallId::new("existing-provider-call"),
                "existing_call",
                "{}",
            )]))
            .expect("test setup should contain call id 1");
        let model = OneResponseModel(Some(ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("provider-call-1"),
            "read_file",
            r#"{"path":"src/main.rs"}"#,
        ))));
        let tool = ScriptedTool::respond_with(ToolResult::success("must not be used"));
        let mut agent = Agent {
            hooks: None,
            verification: None,
            hook_feedback: Vec::new(),
            collaboration_inbox: None,
            command_deliveries: Default::default(),
            turn_input: super::TurnInputHandle::default(),
            model,
            tool_executor: tool,
            tool_runner: ToolExecutionRuntime::new(1),
            history,
            limits: AgentLimits::new(1, 1024 * 1024).unwrap(),
            next_call_id: 1,
            identity: SessionIdentity::new("test-thread", "test-session").unwrap(),
            cache_root_thread_id: None,
            usage_model_identity: None,
            last_usage_context: None,
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            turn_preparation: None,
            downshift_source: None,
            token_anchor: None,
            project_rules: super::project_rule_state::ProjectRuleState::default(),
            persistence_failed: false,
        };

        let error = agent
            .run_turn("触发重复 CallId")
            .await
            .expect_err("History rejection must fail the turn");

        assert_eq!(
            error,
            TurnError::History(HistoryError::DuplicateCall(CallId::new(1)))
        );
        assert!(agent.tool_executor.received_invocations().is_empty());
        assert!(agent.trace_records.iter().any(|record| {
            matches!(
                record.event(),
                TraceEvent::HistoryRejected {
                    operation: HistoryOperation::RecordCall,
                    error: HistoryError::DuplicateCall(call_id),
                } if call_id.value() == 1
            )
        }));
        assert!(matches!(
            agent.trace_records.last().map(|record| record.event()),
            Some(TraceEvent::TurnFailed {
                kind: TurnFailureKind::History,
            })
        ));
    }

    #[tokio::test]
    async fn incremental_call_output_commits_preserve_old_body_allocations() {
        use super::{StepId, TurnId};
        use crate::history::{FunctionCallOutput, HistoryEntry};

        let mut agent = Agent::with_tool_executor(
            OneResponseModel(None),
            ScriptedTool::respond_with(ToolResult::success("unused")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "incremental-history").unwrap(),
        );
        agent
            .history
            .append_user_message("old body".repeat(512 * 1024));
        let body_address = match &agent.history.entries()[0] {
            HistoryEntry::UserMessage(body) => body.as_ptr(),
            _ => unreachable!(),
        };
        let calls: Vec<_> = (1..=16)
            .map(|id| {
                FunctionCall::new(
                    CallId::new(id),
                    ProviderCallId::new(format!("call-{id}")),
                    "read_file",
                    "{}",
                )
            })
            .collect();
        agent
            .commit_call_batch(TurnId(1), StepId(1), &calls, Default::default())
            .await
            .unwrap();
        assert!(
            matches!(&agent.history.entries()[0], HistoryEntry::UserMessage(body) if body.as_ptr() == body_address)
        );
        for call in calls {
            agent
                .commit_tool_output(
                    TurnId(1),
                    StepId(1),
                    FunctionCallOutput::success(call.id(), "x".repeat(1024)),
                )
                .await
                .unwrap();
            assert!(
                matches!(&agent.history.entries()[0], HistoryEntry::UserMessage(body) if body.as_ptr() == body_address)
            );
        }
        assert_eq!(agent.history.entries().len(), 18);
        assert!(!agent.history.has_pending_calls());
    }

    #[tokio::test]
    async fn failed_call_batch_persistence_does_not_advance_runtime_history() {
        let model = OneResponseModel(Some(ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("provider-call-1"),
            "read_file",
            r#"{"path":"main.rs"}"#,
        ))));
        let mut agent = Agent::with_tool_executor(
            model,
            ScriptedTool::respond_with(ToolResult::success("must not be used")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "test-session").unwrap(),
        )
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(3, Duration::from_secs(1)).unwrap())
        .unwrap()
        .with_thread_store(failing_thread_store(2))
        .unwrap();

        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert_eq!(agent.history.entries().len(), 1);
        assert!(matches!(
            agent.history.entries().first(),
            Some(crate::history::HistoryEntry::UserMessage(content)) if content == "question"
        ));
        assert!(agent.tool_executor.received_invocations().is_empty());
        assert!(
            !agent
                .trace_records
                .iter()
                .any(|record| matches!(record.event(), TraceEvent::ModelRetryScheduled { .. }))
        );
        assert_eq!(
            agent
                .append_durable_event(
                    crate::agent::TurnId(999),
                    None,
                    crate::thread_store::ThreadEvent::TurnCancelled
                )
                .await,
            Err(TurnError::SessionUnavailableAfterPersistenceFailure)
        );
    }

    #[tokio::test]
    async fn failed_output_persistence_does_not_advance_runtime_history() {
        let model = SequenceModel(VecDeque::from([ModelResponse::tool_call(
            ToolCallIntent::new(
                ProviderCallId::new("provider-call-1"),
                "read_file",
                r#"{"path":"main.rs"}"#,
            ),
        )]));
        let mut agent = Agent::with_tool_executor(
            model,
            ScriptedTool::respond_with(ToolResult::success("tool output")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "test-session").unwrap(),
        )
        .with_thread_store(failing_thread_store(3))
        .unwrap();

        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert_eq!(agent.history.entries().len(), 2);
        assert!(matches!(
            agent.history.entries().last(),
            Some(crate::history::HistoryEntry::FunctionCallBatch(_))
        ));
        assert_eq!(agent.tool_executor.received_invocations().len(), 1);
    }

    #[tokio::test]
    async fn checkpoint_write_failure_never_resamples_and_requires_recovery() {
        struct CompactionContextModel;
        impl Model for CompactionContextModel {
            async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
                assert_eq!(request.conversation_thread_id(), Some("test-thread"));
                assert_eq!(request.cache_root_thread_id(), Some("cache-root"));
                Ok(ModelResponse::final_text("replacement"))
            }
        }
        let store = failing_thread_store(4);
        let path = store.path().to_path_buf();
        let mut agent = Agent::with_tool_executor(
            OneResponseModel(Some(ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("provider-call-1"),
                "read_file",
                r#"{"path":"main.rs"}"#,
            )))),
            ScriptedTool::respond_with(ToolResult::success("tool output")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "checkpoint-failure").unwrap(),
        )
        .with_auto_compactor(
            crate::compaction::ModelCompactor::new(CompactionContextModel),
            1,
        )
        .unwrap()
        .with_cache_root_thread_id("cache-root")
        .with_thread_store(store)
        .unwrap()
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(3, Duration::from_secs(1)).unwrap())
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert_eq!(agent.history.entries().len(), 3);
        assert!(
            !agent
                .history
                .entries()
                .iter()
                .any(|entry| matches!(entry, crate::history::HistoryEntry::CompactionSummary(_)))
        );
        assert_eq!(agent.tool_executor.received_invocations().len(), 1);
        assert_eq!(
            agent
                .append_durable_event(
                    crate::agent::TurnId(999),
                    None,
                    crate::thread_store::ThreadEvent::TurnCancelled
                )
                .await,
            Err(TurnError::SessionUnavailableAfterPersistenceFailure)
        );
        assert!(!agent.trace_records().iter().any(|record| matches!(
            record.event(),
            TraceEvent::CompactionSucceeded { .. } | TraceEvent::CompactionRetryScheduled { .. }
        )));
        drop(agent);
        let recovered = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(recovered.history_len(), 3);
        assert!(
            recovered
                .display_history()
                .iter()
                .any(|entry| matches!(entry, crate::thread_store::ThreadDisplayEntry::Interrupted))
        );
        let log = fs::read_to_string(&path).unwrap();
        assert!(!log.contains(r#""event":"compaction_checkpoint""#));
        assert!(!log.contains(r#""event":"call_outcome_unknown""#));
        let mut resumed = Agent::new(
            OneResponseModel(Some(ModelResponse::final_text("new turn"))),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("test-thread", "recovered-session").unwrap(),
        )
        .with_thread_store(recovered)
        .unwrap();
        assert_eq!(
            resumed
                .run_turn("continue after reopening")
                .await
                .unwrap()
                .content(),
            "new turn"
        );
    }

    #[tokio::test]
    async fn parallel_output_write_failure_preserves_only_the_durable_prefix() {
        use crate::HistoryEntry;
        for prefix in [1, 2] {
            // TurnStarted, UserMessage, CallBatch, then the accepted Output prefix.
            let store = failing_thread_store(3 + prefix);
            let path = store.path().to_path_buf();
            let calls = ["A", "B", "C"]
                .map(|name| ToolCallIntent::new(ProviderCallId::new(name), name, "{}"));
            let mut agent = Agent::with_tool_executor(
                OneResponseModel(Some(ModelResponse::tool_calls(calls).unwrap())),
                ScriptedTool::from_results(["A", "B", "C"].map(ToolResult::success)),
                AgentLimits::new(2, 1024 * 1024).unwrap(),
                SessionIdentity::new("test-thread", "parallel-prefix").unwrap(),
            )
            .with_thread_store(store)
            .unwrap();
            assert!(matches!(
                agent.run_turn("question").await,
                Err(TurnError::ThreadStore(_))
            ));
            assert_eq!(agent.tool_executor.received_invocations().len(), 3);
            assert_eq!(
                agent
                    .history
                    .entries()
                    .iter()
                    .filter(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
                    .count(),
                prefix
            );
            assert_eq!(
                agent
                    .append_durable_event(
                        crate::agent::TurnId(999),
                        None,
                        crate::thread_store::ThreadEvent::TurnCancelled
                    )
                    .await,
                Err(TurnError::SessionUnavailableAfterPersistenceFailure)
            );
            drop(agent);

            let store = JsonlThreadStore::open(&path).unwrap();
            assert_eq!(
                store
                    .recovery_events()
                    .iter()
                    .filter(|event| matches!(
                        event,
                        crate::ThreadRecoveryEvent::CallOutcomeUnknownRecorded { .. }
                    ))
                    .count(),
                3 - prefix
            );
            let recovered = Agent::new(
                OneResponseModel(None),
                AgentLimits::new(2, 1024 * 1024).unwrap(),
                SessionIdentity::new("test-thread", "recovered-prefix").unwrap(),
            )
            .with_thread_store(store)
            .unwrap();
            let results: Vec<_> = recovered
                .history
                .entries()
                .iter()
                .filter_map(|entry| {
                    if let HistoryEntry::FunctionCallOutput(output) = entry {
                        Some(output)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(results.len(), 3);
            for (index, output) in results.iter().enumerate() {
                assert_eq!(output.call_id().value(), index as u64 + 1);
                if index < prefix {
                    assert_eq!(output.content(), ["A", "B", "C"][index]);
                    assert!(!output.is_error());
                } else {
                    assert!(output.is_error() && output.content().contains("CallOutcomeUnknown"));
                }
            }
            drop(recovered);
            let repaired = fs::read_to_string(&path).unwrap();
            assert!(
                JsonlThreadStore::open(&path)
                    .unwrap()
                    .recovery_events()
                    .is_empty()
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), repaired);
        }
    }
}
