use crate::compaction::{CompactionError, Compactor, NoCompactor};
use crate::history::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, HistoryError,
    InMemoryHistory, ProviderCallId,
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

mod context_limit;
mod diagnostics;
use tracing::Instrument;
mod tool_batch;
mod turn_input;
use context_limit::ContextLimit;
pub use turn_input::{SteerError, TurnInput, TurnInputError, TurnInputHandle};

const CODE_UNDERSTANDING_INSTRUCTIONS: &str = "你是一个只读代码库理解 Agent。回答代码事实前，使用提供的工具获取仓库证据。不要把未验证的实现、调用关系或配置说成事实。只回答用户实际询问的范围。关键结论尽可能引用仓库相对文件路径和行号。如果当前仓库证据不足，明确说明哪些内容无法确认。";
const CANCELLED_TOOL_OUTPUT: &str = r#"{"error":{"code":"CallSkippedDueToCancellation","message":"tool call was not started because the turn was cancelled"}}"#;
const ABORTED_TOOL_OUTPUT: &str = r#"{"error":{"code":"CallAbortedResultUnconfirmed","message":"tool call was aborted; execution result is unconfirmed"}}"#;

#[derive(Debug, Clone)]
pub struct TurnCancellation {
    sender: watch::Sender<bool>,
}

impl Default for TurnCancellation {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnCancellation {
    pub fn new() -> Self {
        let (sender, _) = watch::channel(false);
        Self { sender }
    }

    pub fn cancel(&self) {
        self.sender.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.sender.borrow()
    }

    pub async fn cancelled(&self) {
        let mut receiver = self.sender.subscribe();
        while !*receiver.borrow_and_update() {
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
    max_parallel_tool_calls: usize,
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

    fn input_capacity(self) -> u64 {
        self.context_window_tokens - self.output_reserve_tokens
    }
}

impl AgentLimits {
    pub fn new(
        max_parallel_tool_calls: usize,
        max_model_request_bytes: usize,
    ) -> Result<Self, AgentLimitsError> {
        if max_parallel_tool_calls == 0 {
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

    pub fn max_parallel_tool_calls(self) -> usize {
        self.max_parallel_tool_calls
    }

    pub fn max_model_request_bytes(self) -> usize {
        self.context_limit.limit_bytes()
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
    Model {
        kind: ModelErrorKind,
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
            Self::Model => "model",
            Self::History => "history",
            Self::ContextLimit => "context_limit",
            Self::Compaction => "compaction",
            Self::IneffectiveCompaction => "ineffective_compaction",
            Self::ContextLimitAfterCompaction => "context_limit_after_compaction",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceEvent {
    TurnStarted,
    ModelRequested {
        history_len: usize,
    },
    ModelWaitThresholdReached {
        threshold_millis: u64,
    },
    ModelRetryScheduled {
        failed_attempt: u8,
        kind: ModelErrorKind,
        delay_millis: u64,
    },
    ModelRetryStarted {
        attempt: u8,
    },
    ModelReturnedToolCalls {
        count: usize,
    },
    ModelReturnedFinalAnswer,
    ModelFailed {
        kind: ModelErrorKind,
        reason: Option<ModelErrorReason>,
    },
    ContextTokensMeasured {
        tokens: u64,
        input_capacity_tokens: u64,
        threshold_tokens: u64,
        source: ContextTokenSource,
    },
    ContextLimitReached {
        limit_bytes: usize,
        actual_bytes: usize,
    },
    ContextTokenLimitReached {
        limit_tokens: u64,
        actual_tokens: u64,
    },
    CompactionStarted {
        history_entries: usize,
        before_tokens: Option<u64>,
        before_bytes: usize,
    },
    CompactionWaitThresholdReached {
        threshold_millis: u64,
    },
    CompactionRetryScheduled {
        failed_attempt: u8,
        kind: ModelErrorKind,
        delay_millis: u64,
    },
    CompactionRetryStarted {
        attempt: u8,
    },
    CompactionSucceeded {
        history_entries_before: usize,
        history_entries_after: usize,
        before_tokens: Option<u64>,
        after_tokens: Option<u64>,
        before_bytes: usize,
        after_bytes: usize,
        checkpoint_sequence: u64,
    },
    CompactionFailed {
        reason: CompactionFailureReason,
        before_tokens: Option<u64>,
        after_tokens: Option<u64>,
        before_bytes: usize,
        after_bytes: Option<usize>,
    },
    CallIdAllocated {
        call_id: CallId,
        provider_call_id: ProviderCallId,
    },
    CallRecorded {
        call_id: CallId,
    },
    /// Entered this Step's batch queue, not necessarily blocked on a permit.
    ToolQueued {
        call_id: CallId,
        batch_position: usize,
        concurrency: crate::tools::ToolConcurrency,
        parallel_limit: usize,
        execution_capacity: usize,
    },
    /// Worker accepted by the execution domain; not an OS scheduling timestamp.
    ToolAdmitted {
        call_id: CallId,
        batch_in_flight: usize,
    },
    ToolStarted {
        call_id: CallId,
        tool_name: String,
    },
    ToolFinished {
        call_id: CallId,
        outcome: ToolOutcome,
    },
    ToolSkipped {
        call_id: CallId,
    },
    ToolAborted {
        call_id: CallId,
    },
    ToolRejected {
        call_id: CallId,
    },
    OutputRecorded {
        call_id: CallId,
    },
    HistoryRejected {
        operation: HistoryOperation,
        error: HistoryError,
    },
    TurnCompleted,
    TurnCancelled,
    TurnFailed {
        kind: TurnFailureKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextTokenSource {
    Estimated,
    Hybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactionFailureReason {
    RequestFailed,
    RequestDeadlineExceeded,
    EmptyReplacement,
    IneffectiveReplacement,
    StillOverLimit,
    StoreUnavailable,
    CheckpointPersistenceFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceRecord {
    event_sequence: EventSequence,
    thread_id: ThreadId,
    session_id: SessionId,
    turn_id: TurnId,
    step_id: Option<StepId>,
    event: TraceEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservationDeliveryError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentScope {
    pub thread_id: ThreadId,
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub step_id: StepId,
    pub attempt: u8,
}

/// Display-only public commentary. The canonical id appears after complete
/// protocol validation; only AssistantProcessMessageCommitted makes it durable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessContent {
    pub output_index: u64,
    pub content: String,
    pub message_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunObservation {
    /// Sampling has ended; admission is about to close and remaining input will
    /// be recorded without a model-read guarantee.
    TurnFinishing {
        thread_id: ThreadId,
        session_id: SessionId,
        turn_id: TurnId,
    },
    /// Record acknowledgement; not proof that a model request contains this input.
    UserMessageRecorded {
        thread_id: ThreadId,
        session_id: SessionId,
        turn_id: TurnId,
        input_id: String,
        content: String,
    },
    /// Public process text accepted with the complete response, before tool execution.
    AssistantProcessMessageCommitted {
        thread_id: ThreadId,
        session_id: SessionId,
        turn_id: TurnId,
        step_id: StepId,
        message_id: String,
        content: String,
    },
    /// One complete reply, which need not end its Turn.
    AssistantMessageCommitted {
        thread_id: ThreadId,
        session_id: SessionId,
        turn_id: TurnId,
        step_id: StepId,
        content: String,
    },
    ContentStarted(ContentScope),
    ContentSnapshot {
        scope: ContentScope,
        text: String,
    },
    ContentWithdrawn(ContentScope),
    ProcessSnapshot {
        scope: ContentScope,
        messages: Vec<ProcessContent>,
    },
    Trace(TraceRecord),
    /// Accepted call details, published once before scheduling; not proof of execution.
    ToolInvocation {
        turn_id: TurnId,
        step_id: StepId,
        call_id: CallId,
        tool_name: String,
        arguments: String,
    },
    ToolOutput {
        turn_id: TurnId,
        step_id: StepId,
        call_id: CallId,
        content: String,
        is_error: bool,
    },
}

pub trait RunObserver: Send {
    fn observe(&mut self, observation: &RunObservation) -> Result<(), ObservationDeliveryError>;
}

impl TraceRecord {
    pub fn event_sequence(&self) -> EventSequence {
        self.event_sequence
    }

    pub fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }

    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    pub fn turn_id(&self) -> TurnId {
        self.turn_id
    }

    pub fn step_id(&self) -> Option<StepId> {
        self.step_id
    }

    pub fn event(&self) -> &TraceEvent {
        &self.event
    }
}

impl From<ModelError> for TurnError {
    fn from(error: ModelError) -> Self {
        let facts = error.facts();
        let (kind, _, diagnostic) = error.into_parts();
        Self::Model {
            kind,
            diagnostic,
            facts,
        }
    }
}

impl From<HistoryError> for TurnError {
    fn from(error: HistoryError) -> Self {
        Self::History(error)
    }
}

pub struct Agent<M, T = NoTools, C = NoCompactor> {
    turn_input: TurnInputHandle,
    model: M,
    tool_executor: T,
    tool_runner: ToolExecutionRuntime,
    history: InMemoryHistory,
    limits: AgentLimits,
    next_call_id: u64,
    identity: SessionIdentity,
    next_turn_id: u64,
    next_event_sequence: u64,
    trace_records: Vec<TraceRecord>,
    run_observer: Option<Box<dyn RunObserver>>,
    model_request_timing: Option<ModelRequestTiming>,
    model_retry_policy: Option<ModelRetryPolicy>,
    thread_store: Option<JsonlThreadStore>,
    compactor: C,
    token_anchor: Option<(TokenUsage, u64)>,
    persistence_failed: bool,
}

struct PreparedModelRequest {
    request: ModelRequest,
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
            turn_input: TurnInputHandle::default(),
            tool_executor: NoTools,
            tool_runner: ToolExecutionRuntime::new(limits.max_parallel_tool_calls().max(2)),
            history: InMemoryHistory::new(),
            limits,
            next_call_id: 1,
            identity,
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            token_anchor: None,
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
        Self {
            model,
            turn_input: TurnInputHandle::default(),
            tool_executor,
            tool_runner: ToolExecutionRuntime::new(limits.max_parallel_tool_calls().max(2)),
            history: InMemoryHistory::new(),
            limits,
            next_call_id: 1,
            identity,
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            token_anchor: None,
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
        if threshold_bytes == 0 {
            return Err(AgentLimitsError::ZeroAutoCompactThreshold);
        }
        if threshold_bytes > self.limits.max_model_request_bytes() {
            return Err(AgentLimitsError::AutoCompactThresholdExceedsRequestLimit);
        }
        let mut limits = self.limits;
        limits.auto_compact_threshold_bytes = Some(threshold_bytes);
        Ok(Agent {
            turn_input: self.turn_input,
            model: self.model,
            tool_executor: self.tool_executor,
            tool_runner: self.tool_runner,
            history: self.history,
            limits,
            next_call_id: self.next_call_id,
            identity: self.identity,
            next_turn_id: self.next_turn_id,
            next_event_sequence: self.next_event_sequence,
            trace_records: self.trace_records,
            run_observer: self.run_observer,
            model_request_timing: self.model_request_timing,
            model_retry_policy: self.model_retry_policy,
            thread_store: self.thread_store,
            compactor,
            token_anchor: self.token_anchor,
            persistence_failed: self.persistence_failed,
        })
    }

    /// Applies to Step sampling and compaction, with a fresh deadline for each request operation.
    pub fn with_model_request_timing(mut self, timing: ModelRequestTiming) -> Self {
        self.model_request_timing = Some(timing);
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

    pub fn restored_session_view(&self) -> RestoredSessionView {
        let conversation = self.thread_store.as_ref().map_or_else(
            || {
                self.history
                    .entries()
                    .iter()
                    .map(|entry| match entry {
                        HistoryEntry::CompactionSummary(_) => {
                            RestoredConversationEntry::CompactionBoundary { sequence: None }
                        }
                        HistoryEntry::UserMessage(content) => {
                            RestoredConversationEntry::UserMessage(content.clone())
                        }
                        HistoryEntry::AssistantMessage(content)
                        | HistoryEntry::AssistantMessageWithState { content, .. } => {
                            RestoredConversationEntry::AssistantMessage {
                                content: content.clone(),
                                delivered: true,
                            }
                        }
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
                            session_id,
                            turn_id,
                        } => RestoredConversationEntry::TurnStarted {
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
        let request = ModelRequest::new(
            CODE_UNDERSTANDING_INSTRUCTIONS.to_owned(),
            self.history.entries().to_vec(),
            self.tool_executor.specifications(),
        );
        let context = self.limits.token_context.and_then(|policy| {
            self.model
                .estimate_request_tokens(&request)
                .map(|tokens| RestoredContextState {
                    tokens,
                    input_capacity_tokens: policy.input_capacity(),
                    threshold_tokens: policy.auto_compact_threshold_tokens,
                    source: ContextTokenSource::Estimated,
                })
        });
        RestoredSessionView {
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

    /// Explicit opt-in; existing callers keep their single-input Turn behavior.
    pub async fn run_turn_with_steering(
        &mut self,
        input: TurnInput,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_turn_input(input.content().to_owned(), Some(input), cancellation)
            .await
    }

    pub async fn run_turn_with_cancellation(
        &mut self,
        question: impl Into<String>,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        self.run_turn_input(question.into(), None, cancellation)
            .await
    }

    #[tracing::instrument(skip_all, fields(thread_id = self.identity.thread_id.as_str(), session_id = self.identity.session_id.as_str(), turn_id = tracing::field::Empty))]
    async fn run_turn_input(
        &mut self,
        question: String,
        initial_input: Option<TurnInput>,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        if self.persistence_failed {
            return Err(TurnError::SessionUnavailableAfterPersistenceFailure);
        }
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        self.trace_records.clear();
        let started = std::time::Instant::now();
        let turn_id = self.allocate_turn_id();
        let active = self
            .turn_input
            .begin(turn_id, initial_input.as_ref().map(TurnInput::id));
        let steerable = initial_input.is_some();
        tracing::Span::current().record("turn_id", turn_id.value());
        self.persist_event(turn_id, None, ThreadEvent::TurnStarted)?;
        self.record_trace(turn_id, None, TraceEvent::TurnStarted);
        if let Some(input) = initial_input {
            self.record_turn_input(turn_id, input)?;
        } else {
            self.persist_event(
                turn_id,
                None,
                ThreadEvent::UserMessage {
                    content: question.clone(),
                },
            )?;
            self.history.append_user_message(question);
        }
        let mut step_sequence = 0u64;
        loop {
            let mut answer = self
                .run_turn_steps(
                    turn_id,
                    started,
                    &mut step_sequence,
                    cancellation,
                    &active,
                    steerable,
                )
                .await?;
            if !steerable {
                return Ok(answer);
            }
            // An outer recheck covers input arriving after the sampling loop returned.
            if cancellation.is_cancelled() {
                return self.cancel_turn(turn_id);
            }
            if active.has_pending() {
                continue;
            }
            self.observe_run(RunObservation::TurnFinishing {
                thread_id: self.identity.thread_id.clone(),
                session_id: self.identity.session_id.clone(),
                turn_id,
            });
            if cancellation.is_cancelled() {
                return self.cancel_turn(turn_id);
            }
            // Admission and close share one lock. Extremely late accepted input is
            // recorded by terminal persistence, without promising another sampling.
            answer.elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
            self.persist_event(
                turn_id,
                None,
                ThreadEvent::TurnCompleted {
                    elapsed_ms: Some(answer.elapsed_ms),
                },
            )?;
            self.record_trace(turn_id, None, TraceEvent::TurnCompleted);
            return Ok(answer);
        }
    }

    async fn run_turn_steps(
        &mut self,
        turn_id: TurnId,
        started: std::time::Instant,
        step_sequence: &mut u64,
        cancellation: &TurnCancellation,
        active: &turn_input::ActiveTurnInput,
        steerable: bool,
    ) -> Result<FinalAnswer, TurnError> {
        let mut use_compacted_request_once = false;

        loop {
            if cancellation.is_cancelled() {
                return self.cancel_turn(turn_id);
            }
            // Initial input receives its first sampling before later supplements.
            if *step_sequence > 0 {
                for input in active.take_pending() {
                    self.record_turn_input(turn_id, input)?;
                }
            }
            let prepared = self.prepare_model_request(turn_id);
            let request = prepared.request;
            let request_bytes = prepared.encoded_bytes;
            let request_tokens = prepared.estimated_tokens;
            let should_auto_compact = *step_sequence > 0
                && !use_compacted_request_once
                && match (self.limits.token_context, request_tokens) {
                    (Some(policy), Some(tokens)) => tokens >= policy.auto_compact_threshold_tokens,
                    _ => self
                        .limits
                        .auto_compact_threshold_bytes
                        .is_some_and(|threshold| request_bytes >= threshold),
                };
            if should_auto_compact {
                let has_native_history = request.history().iter().any(|entry| {
                    entry
                        .assistant_state()
                        .is_some_and(|state| state.responses.is_some())
                });
                let establishes_new_context = has_native_history
                    && self.model.supports_new_context_compaction()
                    && self.compactor.establishes_new_model_context();
                // A fresh context has no usage anchor. Compare like-for-like wire capacity
                // proxies, not the old hybrid usage against the fresh conservative estimate.
                let efficacy_before_tokens = if establishes_new_context {
                    self.model.estimate_request_tokens(&request)
                } else {
                    request_tokens
                };
                // The existing trace field has no metric/source tag: do not label that proxy
                // as the old context's hybrid token count. Bytes still report the real reduction.
                let request_tokens = if establishes_new_context {
                    None
                } else {
                    request_tokens
                };
                if has_native_history && !establishes_new_context {
                    return Err(self.fail_compaction(turn_id, TurnFailureKind::Compaction, TurnError::CompactionFailed {
                        error: CompactionError::Failed("ordered Responses state requires chain-preserving compaction; no checkpoint written".to_owned()),
                    }));
                }
                self.record_trace(
                    turn_id,
                    None,
                    TraceEvent::CompactionStarted {
                        history_entries: request.history().len(),
                        before_tokens: request_tokens,
                        before_bytes: request_bytes,
                    },
                );
                let identity = &self.identity;
                let next_event_sequence = &mut self.next_event_sequence;
                let trace_records = &mut self.trace_records;
                let run_observer = &mut self.run_observer;
                let compaction_request = sample_compactor(
                    &mut self.compactor,
                    &request,
                    self.model_request_timing,
                    self.model_retry_policy,
                    |event| {
                        record_trace_into(
                            identity,
                            next_event_sequence,
                            trace_records,
                            run_observer,
                            turn_id,
                            None,
                            event,
                        );
                    },
                );
                let summary_result = tokio::select! {
                    biased;
                    () = cancellation.cancelled() => return self.cancel_turn(turn_id),
                    result = compaction_request => result,
                };
                if cancellation.is_cancelled() {
                    return self.cancel_turn(turn_id);
                }
                let summary = match summary_result {
                    Ok(summary) if !summary.trim().is_empty() => summary,
                    Ok(_) => {
                        self.record_compaction_failed(
                            turn_id,
                            CompactionFailureReason::EmptyReplacement,
                            request_tokens,
                            None,
                            request_bytes,
                            None,
                        );
                        return Err(self.fail_compaction(
                            turn_id,
                            TurnFailureKind::Compaction,
                            TurnError::CompactionFailed {
                                error: CompactionError::EmptyReplacement,
                            },
                        ));
                    }
                    Err(error) => {
                        let reason = if error == CompactionError::DeadlineExceeded {
                            CompactionFailureReason::RequestDeadlineExceeded
                        } else {
                            CompactionFailureReason::RequestFailed
                        };
                        self.record_compaction_failed(
                            turn_id,
                            reason,
                            request_tokens,
                            None,
                            request_bytes,
                            None,
                        );
                        return Err(self.fail_compaction(
                            turn_id,
                            TurnFailureKind::Compaction,
                            TurnError::CompactionFailed { error },
                        ));
                    }
                };
                let compacted_request = ModelRequest::new(
                    CODE_UNDERSTANDING_INSTRUCTIONS.to_owned(),
                    vec![crate::history::HistoryEntry::CompactionSummary(
                        summary.clone(),
                    )],
                    self.tool_executor.specifications(),
                );
                let compacted_bytes = compacted_request.encoded_size_bytes();
                let compacted_tokens = self.model.estimate_request_tokens(&compacted_request);
                if let (Some(before_tokens), Some(after_tokens)) =
                    (efficacy_before_tokens, compacted_tokens)
                    && after_tokens >= before_tokens
                {
                    self.record_compaction_failed(
                        turn_id,
                        CompactionFailureReason::IneffectiveReplacement,
                        request_tokens,
                        compacted_tokens,
                        request_bytes,
                        Some(compacted_bytes),
                    );
                    return Err(self.fail_compaction(
                        turn_id,
                        TurnFailureKind::IneffectiveCompaction,
                        TurnError::IneffectiveCompaction {
                            before_bytes: request_bytes,
                            after_bytes: compacted_bytes,
                        },
                    ));
                }
                if self.limits.token_context.is_none() && compacted_bytes >= request_bytes {
                    self.record_compaction_failed(
                        turn_id,
                        CompactionFailureReason::IneffectiveReplacement,
                        request_tokens,
                        compacted_tokens,
                        request_bytes,
                        Some(compacted_bytes),
                    );
                    return Err(self.fail_compaction(
                        turn_id,
                        TurnFailureKind::IneffectiveCompaction,
                        TurnError::IneffectiveCompaction {
                            before_bytes: request_bytes,
                            after_bytes: compacted_bytes,
                        },
                    ));
                }
                if let Some(usage) = self.limits.context_limit.exceeded_by(&compacted_request) {
                    self.record_compaction_failed(
                        turn_id,
                        CompactionFailureReason::StillOverLimit,
                        request_tokens,
                        compacted_tokens,
                        request_bytes,
                        Some(compacted_bytes),
                    );
                    return Err(self.fail_compaction(
                        turn_id,
                        TurnFailureKind::ContextLimitAfterCompaction,
                        TurnError::ContextLimitExceededAfterCompaction {
                            limit_bytes: usage.limit_bytes,
                            actual_bytes: usage.actual_bytes,
                        },
                    ));
                }
                if let (Some(policy), Some(actual_tokens)) =
                    (self.limits.token_context, compacted_tokens)
                    && actual_tokens > policy.input_capacity()
                {
                    self.record_compaction_failed(
                        turn_id,
                        CompactionFailureReason::StillOverLimit,
                        request_tokens,
                        compacted_tokens,
                        request_bytes,
                        Some(compacted_bytes),
                    );
                    return Err(self.fail_compaction(
                        turn_id,
                        TurnFailureKind::ContextLimitAfterCompaction,
                        TurnError::ContextTokenLimitExceededAfterCompaction {
                            limit_tokens: policy.input_capacity(),
                            actual_tokens,
                        },
                    ));
                }
                // This is the final cancellation boundary before synchronous commit.
                // Once writing starts, resolve durability before responding to cancellation.
                if cancellation.is_cancelled() {
                    return self.cancel_turn(turn_id);
                }
                let Some(thread_store) = self.thread_store.as_mut() else {
                    self.record_compaction_failed(
                        turn_id,
                        CompactionFailureReason::StoreUnavailable,
                        request_tokens,
                        compacted_tokens,
                        request_bytes,
                        Some(compacted_bytes),
                    );
                    return Err(self.fail_compaction(
                        turn_id,
                        TurnFailureKind::Compaction,
                        TurnError::CompactionFailed {
                            error: CompactionError::Failed(
                                "automatic compaction requires a thread store".to_owned(),
                            ),
                        },
                    ));
                };
                let receipt = match if establishes_new_context {
                    thread_store.compact_new_model_context(summary.clone())
                } else {
                    thread_store.compact(summary.clone())
                } {
                    Ok(receipt) => receipt,
                    Err(error) => {
                        self.persistence_failed = true;
                        self.record_compaction_failed(
                            turn_id,
                            CompactionFailureReason::CheckpointPersistenceFailed,
                            request_tokens,
                            compacted_tokens,
                            request_bytes,
                            Some(compacted_bytes),
                        );
                        return Err(TurnError::ThreadStore(error));
                    }
                };
                self.history.replace_with_compaction_summary(summary);
                self.token_anchor = None;
                self.record_trace(
                    turn_id,
                    None,
                    TraceEvent::CompactionSucceeded {
                        history_entries_before: request.history().len(),
                        history_entries_after: compacted_request.history().len(),
                        before_tokens: request_tokens,
                        after_tokens: compacted_tokens,
                        before_bytes: request_bytes,
                        after_bytes: compacted_bytes,
                        checkpoint_sequence: receipt.checkpoint_sequence(),
                    },
                );
                use_compacted_request_once = true;
                continue;
            }
            use_compacted_request_once = false;
            if let (Some(policy), Some(actual_tokens)) = (self.limits.token_context, request_tokens)
                && actual_tokens > policy.input_capacity()
            {
                let limit_tokens = policy.input_capacity();
                self.record_trace(
                    turn_id,
                    None,
                    TraceEvent::ContextTokenLimitReached {
                        limit_tokens,
                        actual_tokens,
                    },
                );
                self.persist_turn_failed(turn_id, TurnFailureKind::ContextLimit)?;
                self.record_trace(
                    turn_id,
                    None,
                    TraceEvent::TurnFailed {
                        kind: TurnFailureKind::ContextLimit,
                    },
                );
                return Err(TurnError::ContextTokenLimitExceeded {
                    limit_tokens,
                    actual_tokens,
                });
            }
            if let Some(usage) = self.limits.context_limit.exceeded_by(&request) {
                let limit_bytes = usage.limit_bytes;
                let actual_bytes = usage.actual_bytes;
                self.record_trace(
                    turn_id,
                    None,
                    TraceEvent::ContextLimitReached {
                        limit_bytes,
                        actual_bytes,
                    },
                );
                self.persist_turn_failed(turn_id, TurnFailureKind::ContextLimit)?;
                self.record_trace(
                    turn_id,
                    None,
                    TraceEvent::TurnFailed {
                        kind: TurnFailureKind::ContextLimit,
                    },
                );
                return Err(TurnError::ContextLimitExceeded {
                    limit_bytes,
                    actual_bytes,
                });
            }
            *step_sequence += 1;
            let step_id = StepId(*step_sequence);
            self.record_trace(
                turn_id,
                Some(step_id),
                TraceEvent::ModelRequested {
                    history_len: request.history().len(),
                },
            );

            let timing = self.model_request_timing;
            let retry_policy = self.model_retry_policy;
            let model = &mut self.model;
            let identity = &self.identity;
            let next_event_sequence = &mut self.next_event_sequence;
            let trace_records = &mut self.trace_records;
            let run_observer = &mut self.run_observer;
            let model_request = sample_model(model, request, timing, retry_policy, |event| {
                let event = match event {
                    ModelSamplingEvent::Trace(event) => event,
                    ModelSamplingEvent::Started(attempt)
                    | ModelSamplingEvent::Content {
                        attempt,
                        update: crate::model::ModelContentUpdate::Withdrawn,
                    } => {
                        let scope = ContentScope {
                            thread_id: identity.thread_id.clone(),
                            session_id: identity.session_id.clone(),
                            turn_id,
                            step_id,
                            attempt,
                        };
                        let observation = if matches!(event, ModelSamplingEvent::Started(_)) {
                            RunObservation::ContentStarted(scope)
                        } else {
                            RunObservation::ContentWithdrawn(scope)
                        };
                        if let Some(observer) = run_observer.as_mut() {
                            let _ = observer.observe(&observation);
                        }
                        return;
                    }
                    ModelSamplingEvent::Content {
                        attempt,
                        update: crate::model::ModelContentUpdate::Snapshot(text),
                    } => {
                        let scope = ContentScope {
                            thread_id: identity.thread_id.clone(),
                            session_id: identity.session_id.clone(),
                            turn_id,
                            step_id,
                            attempt,
                        };
                        if let Some(observer) = run_observer.as_mut() {
                            let _ =
                                observer.observe(&RunObservation::ContentSnapshot { scope, text });
                        }
                        return;
                    }
                    ModelSamplingEvent::Content {
                        attempt,
                        update: crate::model::ModelContentUpdate::ProcessSnapshot(messages),
                    } => {
                        let scope = ContentScope {
                            thread_id: identity.thread_id.clone(),
                            session_id: identity.session_id.clone(),
                            turn_id,
                            step_id,
                            attempt,
                        };
                        let messages = messages
                            .into_iter()
                            .map(|message| ProcessContent {
                                output_index: message.output_index,
                                content: message.content,
                                message_id: message.process_index.map(|index| {
                                    format!("step-{}-process-{index}", step_id.value())
                                }),
                            })
                            .collect();
                        if let Some(observer) = run_observer.as_mut() {
                            let _ = observer
                                .observe(&RunObservation::ProcessSnapshot { scope, messages });
                        }
                        return;
                    }
                };
                record_trace_into(
                    identity,
                    next_event_sequence,
                    trace_records,
                    run_observer,
                    turn_id,
                    Some(step_id),
                    event,
                );
            })
            .instrument(tracing::info_span!(
                "model_request",
                step_id = step_id.value()
            ));
            let model_result = tokio::select! {
                biased;
                () = cancellation.cancelled() => return self.cancel_turn(turn_id),
                result = model_request => result,
            };
            if cancellation.is_cancelled() {
                return self.cancel_turn(turn_id);
            }

            let sample = match model_result {
                Ok(sample) => sample,
                Err(error) => {
                    let facts = error.facts();
                    let (kind, reason, diagnostic) = error.into_parts();
                    self.record_trace(
                        turn_id,
                        Some(step_id),
                        TraceEvent::ModelFailed { kind, reason },
                    );
                    self.persist_turn_failed(turn_id, TurnFailureKind::Model)?;
                    self.record_trace(
                        turn_id,
                        None,
                        TraceEvent::TurnFailed {
                            kind: TurnFailureKind::Model,
                        },
                    );
                    return Err(TurnError::Model {
                        kind,
                        diagnostic,
                        facts,
                    });
                }
            };

            let (response, usage) = sample.into_parts();
            if let (Some(usage), Some(estimate)) = (usage, request_tokens) {
                self.token_anchor = Some((usage, estimate));
            }

            let (response, assistant_state) =
                match crate::model::normalize_responses_reply(response) {
                    Ok(parts) => parts,
                    Err(error) => {
                        let (kind, reason, diagnostic) = error.into_parts();
                        self.record_trace(
                            turn_id,
                            Some(step_id),
                            TraceEvent::ModelFailed { kind, reason },
                        );
                        self.persist_turn_failed(turn_id, TurnFailureKind::Model)?;
                        self.record_trace(
                            turn_id,
                            None,
                            TraceEvent::TurnFailed {
                                kind: TurnFailureKind::Model,
                            },
                        );
                        return Err(TurnError::Model {
                            kind,
                            diagnostic,
                            facts: None,
                        });
                    }
                };
            match response {
                ModelResponse::WithState { .. } => unreachable!("assistant state normalized"),
                ModelResponse::FinalText(content) => {
                    if !steerable {
                        return self.complete_turn(
                            turn_id,
                            step_id,
                            content,
                            assistant_state,
                            started,
                        );
                    }
                    self.record_trace(turn_id, Some(step_id), TraceEvent::ModelReturnedFinalAnswer);
                    self.persist_event(
                        turn_id,
                        Some(step_id),
                        ThreadEvent::AssistantMessageCommitted {
                            content: content.clone(),
                            assistant_state: assistant_state.clone(),
                        },
                    )?;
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
                        return self.cancel_turn(turn_id);
                    }
                    if active.has_pending() {
                        continue;
                    }
                    return Ok(FinalAnswer {
                        content,
                        elapsed_ms: 0,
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

                    self.commit_call_batch(turn_id, step_id, &calls, assistant_state)?;

                    self.run_tool_batch(turn_id, step_id, &calls, cancellation)
                        .await?;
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

    pub fn into_parts(self) -> (M, T, InMemoryHistory) {
        (self.model, self.tool_executor, self.history)
    }

    pub fn into_components(self) -> (M, T, InMemoryHistory, C) {
        (self.model, self.tool_executor, self.history, self.compactor)
    }

    fn prepare_model_request(&mut self, turn_id: TurnId) -> PreparedModelRequest {
        let request = ModelRequest::new(
            CODE_UNDERSTANDING_INSTRUCTIONS.to_owned(),
            self.history.entries().to_vec(),
            self.tool_executor.specifications(),
        );
        let encoded_bytes = request.encoded_size_bytes();
        let estimated_tokens = self
            .model
            .estimate_request_tokens(&request)
            .map(|estimate| {
                self.token_anchor
                    .map_or(estimate, |(observed, baseline_estimate)| {
                        observed
                            .input_tokens()
                            .saturating_add(estimate.saturating_sub(baseline_estimate))
                    })
            });
        if let (Some(policy), Some(tokens)) = (self.limits.token_context, estimated_tokens) {
            let source = if self.token_anchor.is_some() {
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
        PreparedModelRequest {
            request,
            encoded_bytes,
            estimated_tokens,
        }
    }

    fn complete_turn(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        content: String,
        assistant_state: crate::history::AssistantState,
        started: std::time::Instant,
    ) -> Result<FinalAnswer, TurnError> {
        self.record_trace(turn_id, Some(step_id), TraceEvent::ModelReturnedFinalAnswer);
        self.persist_event(
            turn_id,
            Some(step_id),
            ThreadEvent::AssistantMessage {
                content: content.clone(),
                assistant_state: assistant_state.clone(),
            },
        )?;
        let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        self.persist_event(
            turn_id,
            None,
            ThreadEvent::TurnCompleted {
                elapsed_ms: Some(elapsed_ms),
            },
        )?;
        self.observe_process_messages(turn_id, step_id, &assistant_state, false);
        self.history
            .append_assistant_message_with_state(content.clone(), assistant_state);
        self.record_trace(turn_id, None, TraceEvent::TurnCompleted);
        Ok(FinalAnswer {
            content,
            elapsed_ms,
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

    fn commit_call_batch(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        calls: &[FunctionCall],
        assistant_state: crate::history::AssistantState,
    ) -> Result<(), TurnError> {
        let mut updated_history = self.history.clone();
        if let Err(error) = updated_history.append_call_batch(
            FunctionCallBatch::new(calls.to_vec()).with_state(assistant_state.clone()),
        ) {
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
        )?;
        self.observe_process_messages(turn_id, step_id, &assistant_state, true);
        self.history = updated_history;
        for call in calls {
            self.record_trace(
                turn_id,
                Some(step_id),
                TraceEvent::CallRecorded { call_id: call.id() },
            );
        }
        Ok(())
    }

    fn commit_tool_output(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        output: FunctionCallOutput,
    ) -> Result<(), TurnError> {
        let call_id = output.call_id();
        let mut updated_history = self.history.clone();
        if let Err(error) = updated_history.append_output(output.clone()) {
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
            ThreadEvent::FunctionCallOutput {
                call_id: call_id.value(),
                content: output.content().to_owned(),
                is_error: output.is_error(),
            },
        )?;
        self.history = updated_history;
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

    fn record_turn_input(&mut self, turn_id: TurnId, input: TurnInput) -> Result<(), TurnError> {
        self.persist_event(
            turn_id,
            None,
            ThreadEvent::UserMessageSubmitted {
                input_id: input.id().to_owned(),
                content: input.content().to_owned(),
            },
        )?;
        self.history.append_user_message(input.content());
        self.observe_run(RunObservation::UserMessageRecorded {
            thread_id: self.identity.thread_id.clone(),
            session_id: self.identity.session_id.clone(),
            turn_id,
            input_id: input.id().to_owned(),
            content: input.content().to_owned(),
        });
        Ok(())
    }

    fn persist_event(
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
            // own unacknowledged submissions. Other terminal paths preserve records.
            if !matches!(event, ThreadEvent::TurnCancelled) {
                for input in pending {
                    self.record_turn_input(turn_id, input)?;
                }
            }
        }
        let Some(thread_store) = self.thread_store.as_mut() else {
            return Ok(());
        };
        let result = thread_store.append(
            self.identity.session_id.as_str(),
            turn_id.value(),
            step_id.map(StepId::value),
            event,
        );
        if let Err(error) = result {
            tracing::error!(
                event = "session_persistence_failed",
                turn_id = turn_id.value(),
                reason = "session_unavailable"
            );
            self.persistence_failed = true;
            return Err(TurnError::ThreadStore(error));
        }
        Ok(())
    }

    fn persist_turn_failed(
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
    }

    fn cancel_turn(&mut self, turn_id: TurnId) -> Result<FinalAnswer, TurnError> {
        self.persist_event(turn_id, None, ThreadEvent::TurnCancelled)?;
        self.record_trace(turn_id, None, TraceEvent::TurnCancelled);
        Err(TurnError::Cancelled)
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
        if let Err(store_error) = self.persist_turn_failed(turn_id, TurnFailureKind::History) {
            return store_error;
        }
        self.record_trace(
            turn_id,
            None,
            TraceEvent::TurnFailed {
                kind: TurnFailureKind::History,
            },
        );
        TurnError::History(error)
    }

    fn fail_compaction(
        &mut self,
        turn_id: TurnId,
        kind: TurnFailureKind,
        error: TurnError,
    ) -> TurnError {
        if let Err(store_error) = self.persist_turn_failed(turn_id, kind) {
            return store_error;
        }
        self.record_trace(turn_id, None, TraceEvent::TurnFailed { kind });
        error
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

fn record_trace_into(
    identity: &SessionIdentity,
    next_event_sequence: &mut u64,
    trace_records: &mut Vec<TraceRecord>,
    run_observer: &mut Option<Box<dyn RunObserver>>,
    turn_id: TurnId,
    step_id: Option<StepId>,
    event: TraceEvent,
) {
    let record = TraceRecord {
        event_sequence: EventSequence(*next_event_sequence),
        thread_id: identity.thread_id.clone(),
        session_id: identity.session_id.clone(),
        turn_id,
        step_id,
        event,
    };
    *next_event_sequence += 1;
    trace_records.push(record.clone());
    diagnostics::trace(&record);
    if let Some(observer) = run_observer.as_mut() {
        let _ = observer.observe(&RunObservation::Trace(record));
    }
}

// The attempt boundary ends at the first candidate. Validation and checkpoint
// commit stay in Agent::run_turn and can never cause a new provider attempt.
async fn sample_compactor<C: Compactor>(
    compactor: &mut C,
    request: &ModelRequest,
    timing: Option<ModelRequestTiming>,
    retry_policy: Option<ModelRetryPolicy>,
    mut on_event: impl FnMut(TraceEvent),
) -> Result<String, CompactionError> {
    let Some(timing) = timing else {
        return diagnostics::compact(compactor, request, 1).await;
    };
    let started = tokio::time::Instant::now();
    let deadline = started + timing.deadline();
    let notice_at = started + timing.wait_notice_after();
    let mut notice_recorded = false;
    let deadline_error = || CompactionError::DeadlineExceeded;
    let max_attempts = retry_policy.map_or(1, |policy| policy.max_attempts);
    for attempt in 1..=max_attempts {
        if tokio::time::Instant::now() >= deadline {
            return Err(deadline_error());
        }
        if attempt > 1 {
            on_event(TraceEvent::CompactionRetryStarted { attempt });
        }
        let result = {
            let sample = diagnostics::compact(compactor, request, attempt);
            tokio::pin!(sample);
            loop {
                tokio::select! {
                    biased;
                    result = &mut sample => break result,
                    () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                    () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                        notice_recorded = true;
                        on_event(TraceEvent::CompactionWaitThresholdReached {
                            threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                        });
                    }
                }
            }
        };
        if tokio::time::Instant::now() >= deadline {
            return Err(deadline_error());
        }
        match result {
            Err(CompactionError::Model(error))
                if error.is_retryable() && attempt < max_attempts =>
            {
                let policy = retry_policy.expect("retry attempts require a retry policy");
                let delay = policy
                    .initial_backoff
                    .saturating_mul(1_u32 << (attempt - 1).min(31));
                on_event(TraceEvent::CompactionRetryScheduled {
                    failed_attempt: attempt,
                    kind: error.kind(),
                    delay_millis: delay.as_millis().try_into().unwrap_or(u64::MAX),
                });
                let backoff_end = tokio::time::Instant::now() + delay;
                loop {
                    tokio::select! {
                        biased;
                        () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                        () = tokio::time::sleep_until(backoff_end) => break,
                        () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                            notice_recorded = true;
                            on_event(TraceEvent::CompactionWaitThresholdReached {
                                threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                            });
                        }
                    }
                }
            }
            result => return result,
        }
    }
    unreachable!("bounded compaction attempts always return a candidate or error")
}

enum ModelSamplingEvent {
    Trace(TraceEvent),
    Started(u8),
    Content {
        attempt: u8,
        update: crate::model::ModelContentUpdate,
    },
}
struct AttemptContent<'a, F> {
    events: &'a std::sync::Mutex<F>,
    attempt: u8,
}
impl<F: FnMut(ModelSamplingEvent) + Send> crate::model::ModelContentObserver
    for AttemptContent<'_, F>
{
    fn observe(&mut self, update: crate::model::ModelContentUpdate) {
        self.events.lock().unwrap()(ModelSamplingEvent::Content {
            attempt: self.attempt,
            update,
        });
    }
}

async fn sample_model<M: Model + Send>(
    model: &mut M,
    request: ModelRequest,
    timing: Option<ModelRequestTiming>,
    retry_policy: Option<ModelRetryPolicy>,
    on_event: impl FnMut(ModelSamplingEvent) + Send,
) -> Result<ModelSample, ModelError> {
    let events = std::sync::Mutex::new(on_event);
    let Some(timing) = timing else {
        events.lock().unwrap()(ModelSamplingEvent::Started(1));
        let mut observer = AttemptContent {
            events: &events,
            attempt: 1,
        };
        return diagnostics::sample(model, request, &mut observer, 1).await;
    };

    let started = tokio::time::Instant::now();
    let deadline = started + timing.deadline();
    let notice_at = started + timing.wait_notice_after();
    let mut notice_recorded = false;
    let deadline_error = || {
        ModelError::new(
            ModelErrorKind::DeadlineExceeded,
            format!(
                "model request exceeded the {} ms harness deadline",
                timing.deadline().as_millis()
            ),
        )
    };

    let max_attempts = retry_policy.map_or(1, |policy| policy.max_attempts);
    for attempt in 1..=max_attempts {
        if tokio::time::Instant::now() >= deadline {
            return Err(deadline_error());
        }
        if attempt > 1 {
            events.lock().unwrap()(ModelSamplingEvent::Trace(TraceEvent::ModelRetryStarted {
                attempt,
            }));
        }
        events.lock().unwrap()(ModelSamplingEvent::Started(attempt));
        let mut observer = AttemptContent {
            events: &events,
            attempt,
        };
        let sample = diagnostics::sample(model, request.clone(), &mut observer, attempt);
        tokio::pin!(sample);
        let result = loop {
            tokio::select! {
                biased;
                result = &mut sample => break result,
                () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                    notice_recorded = true;
                    events.lock().unwrap()(ModelSamplingEvent::Trace(TraceEvent::ModelWaitThresholdReached {
                        threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                    }));
                }
            }
        };
        if tokio::time::Instant::now() >= deadline {
            return Err(deadline_error());
        }
        match result {
            Ok(sample) => return Ok(sample),
            Err(error) if error.is_retryable() && attempt < max_attempts => {
                let policy = retry_policy.expect("retry attempts require a retry policy");
                let delay = policy
                    .initial_backoff
                    .saturating_mul(1_u32 << (attempt - 1).min(31));
                let delay_millis = delay.as_millis().try_into().unwrap_or(u64::MAX);
                events.lock().unwrap()(ModelSamplingEvent::Trace(
                    TraceEvent::ModelRetryScheduled {
                        failed_attempt: attempt,
                        kind: error.kind(),
                        delay_millis,
                    },
                ));
                let backoff_end = tokio::time::Instant::now() + delay;
                loop {
                    tokio::select! {
                        biased;
                        () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                        () = tokio::time::sleep_until(backoff_end) => break,
                        () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                            notice_recorded = true;
                            events.lock().unwrap()(ModelSamplingEvent::Trace(TraceEvent::ModelWaitThresholdReached {
                                threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                            }));
                        }
                    }
                }
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("bounded model attempts always return a response or error")
}

#[cfg(test)]
mod tests {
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
    use crate::model::{Model, ModelError, ModelRequest, ModelResponse, ToolCallIntent};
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
                ) {
                    if let Some(cancel) = &self.1 {
                        cancel.cancel();
                    }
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
            agent.run_turn("new question").await,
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

    fn failing_thread_store(successful_appends: usize) -> JsonlThreadStore {
        static NEXT_CASE_ID: AtomicU64 = AtomicU64::new(1);
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-persistence-failure-{}-{unique}-{}",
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
                agent.run_turn("must stop").await,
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
            turn_input: super::TurnInputHandle::default(),
            model: EstimatingModel,
            tool_executor: ScriptedTool::respond_with(ToolResult::success("unused")),
            tool_runner: ToolExecutionRuntime::new(limits.max_parallel_tool_calls().max(2)),
            history,
            limits,
            next_call_id: 1,
            identity: SessionIdentity::new("test-thread", "test-session").unwrap(),
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            token_anchor: None,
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
            turn_input: super::TurnInputHandle::default(),
            model,
            tool_executor: tool,
            tool_runner: ToolExecutionRuntime::new(1),
            history,
            limits: AgentLimits::new(1, 1024 * 1024).unwrap(),
            next_call_id: 1,
            identity: SessionIdentity::new("test-thread", "test-session").unwrap(),
            next_turn_id: 1,
            next_event_sequence: 1,
            trace_records: Vec::new(),
            run_observer: None,
            model_request_timing: None,
            model_retry_policy: None,
            thread_store: None,
            compactor: NoCompactor,
            token_anchor: None,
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
            agent.run_turn("must not continue").await,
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
            crate::compaction::ModelCompactor::new(OneResponseModel(Some(
                ModelResponse::final_text("replacement"),
            ))),
            1,
        )
        .unwrap()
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
            agent.run_turn("cannot continue").await,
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
                agent.run_turn("must stop").await,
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
