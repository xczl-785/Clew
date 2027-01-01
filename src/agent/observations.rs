//! Runtime observation vocabulary and trace emission.
use super::{
    CallId, EventSequence, HistoryError, HistoryOperation, ModelErrorKind, ModelErrorReason,
    RestoredConversationEntry, SessionId, SessionIdentity, StepId, TaskKind, ThreadId, ToolOutcome,
    TurnFailureKind, TurnId, diagnostics,
};

use crate::history::ProviderCallId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceEvent {
    TurnStarted {
        task_kind: TaskKind,
    },
    SkillsLoaded {
        count: usize,
    },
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
    /// Low-frequency observation of accepted usage; durable metadata is recorded first.
    /// Never part of model-visible History.
    ModelUsageMeasured {
        context: Option<crate::usage::ContextObservation>,
        ordinary: bool,
        model: Option<crate::usage::UsageModelIdentity>,
        input_tokens: u64,
        cached_input_tokens: Option<u64>,
        cache_write_input_tokens: Option<u64>,
        output_tokens: u64,
    },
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
        parallel_limit: Option<usize>,
        execution_capacity: Option<usize>,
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
    pub(super) event_sequence: EventSequence,
    pub(super) thread_id: ThreadId,
    pub(super) session_id: SessionId,
    pub(super) turn_id: TurnId,
    pub(super) step_id: Option<StepId>,
    pub(super) event: TraceEvent,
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
    /// Non-blocking host/session configuration guidance, not a lifecycle Hook.
    SessionNotice {
        message: String,
    },
    HookNotice {
        notice: crate::hooks::HookNotice,
    },
    CommandActivity {
        activity: crate::command_activity::CommandActivity,
    },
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
        attachments: Vec<crate::user_image::ImageAttachmentRef>,
    },
    /// A Peer Thread record is committed; no model delivery guarantee yet.
    PeerThreadMessage {
        thread_id: ThreadId,
        session_id: SessionId,
        turn_id: TurnId,
        input: crate::collaboration_input::PeerThreadInput,
    },
    /// The old effective suffix was replaced in the journal. The retained
    /// visible prefix precedes the following turn-start and normal input receipt.
    UserInputEdited {
        thread_id: ThreadId,
        session_id: SessionId,
        turn_id: TurnId,
        receipt: crate::EditReceipt,
        retained_conversation: Vec<RestoredConversationEntry>,
    },
    /// No new input was accepted, or the write must be reconciled from storage.
    UserInputEditRejected {
        thread_id: ThreadId,
        session_id: SessionId,
        operation_id: String,
        input_id: String,
        code: String,
        unknown: bool,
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
        approval: Option<crate::approvals::Receipt>,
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

pub(super) fn record_trace_into(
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
