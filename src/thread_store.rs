#[cfg(test)]
mod approval_tests;
mod compaction_provenance;
pub(crate) use compaction_provenance::{CompactionInputRef, CompactionUserInputs};
pub(crate) mod compaction_window;
pub(crate) use compaction_window::{CompactionToolWindow, CompactionToolWindowRef};
mod edit;
pub(crate) use edit::PreparedEdit;
#[cfg(test)]
pub(crate) mod fault_injection;
pub use edit::{EditError, EditInputAnchor, EditInputDraft, EditReceipt, EditRequest};
mod fork;
#[cfg(test)]
mod image_tests;
pub(crate) use fork::ForkOrigin;
pub use fork::{ConversationFork, ConversationForkError, ForkPoint, ForkPoints};
pub(crate) mod images;
mod permissions;
pub use permissions::ThreadPermissionStore;
#[cfg(test)]
mod permission_tests;
mod projection;
pub(crate) use projection::append_retained_inputs;
mod read;
pub(crate) mod working_model;
pub use read::{
    ThreadDisplayAction, ThreadDisplaySnapshot, ThreadHeaderSnapshot, ThreadReadHandle,
};
#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod skills_tests;
#[cfg(test)]
mod subagent_tests;
#[cfg(test)]
mod usage_tests;
#[cfg(test)]
mod world_state_tests;

use crate::subagent_catalog::SavedModelIdentity;
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::history::{FunctionCall, HistoryError, InMemoryHistory};
use crate::repository::{RepositoryBinding, RepositoryError};
use crate::subagent_context::SubagentOrigin;
use crate::usage::{
    CompactionPurpose, CompactionUsageContext, PostCompactionRequest, UsageSample, UsageSnapshot,
};
use crate::user_image::ImageAttachmentRef;
use crate::world_state::{WorldStateSnapshot, WorldStateUpdate};

use projection::{
    ensure_active_scope, ensure_recovery_scope, ensure_valid_checkpoint, project_display_history,
    restore_history,
};

#[cfg(test)]
use fault_injection::FaultFile as StoreFile;
#[cfg(not(test))]
type StoreFile = File;

fn buffered_writer(file: File) -> BufWriter<StoreFile> {
    #[cfg(test)]
    let file = StoreFile::new(file);
    BufWriter::new(file)
}

const THREAD_SCHEMA_VERSION: u32 = 1;
const SUBAGENT_SCHEMA_VERSION: u32 = 2;
const OUTCOME_UNKNOWN_CONTENT: &str = r#"{"error":{"code":"CallOutcomeUnknown","message":"tool outcome is unknown after session interruption; do not treat it as repository evidence"}}"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadStoreError {
    AlreadyExists,
    NotFound,
    EmptyThreadId,
    Io(ErrorKind),
    InvalidRecord,
    UnsupportedSchema(u32),
    InvalidSequence { expected: u64, actual: u64 },
    MissingThreadCreated,
    ThreadMismatch,
    RepositoryUnavailable(RepositoryError),
    RepositoryMismatch,
    StateInsideRepository,
    ThreadAlreadyActive,
    ThreadArchived,
    InvalidArchiveState,
    IncompleteTurn,
    EmptyCompactionSummary,
    ResponsesCompactionUnsupported,
    InvalidHistory(HistoryError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ModelContextTransition {
    NewContext,
    PreSamplingDownshift,
    // Revision discriminator: an older reader must not silently drop the
    // public exchange that the summary intentionally did not cover.
    RetainedPublicWindow,
    // Older builds must not silently ignore cuts and replay the omitted text.
    ExcerptedPublicWindow,
}

impl ModelContextTransition {
    fn is_public_window(self) -> bool {
        matches!(
            self,
            Self::RetainedPublicWindow | Self::ExcerptedPublicWindow
        )
    }
}

/// The exact existing configured profile_instance and service_instance used for
/// a durable ordinary model response. Never carries credentials or connection URLs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampledModelContext {
    pub model: crate::subagent_catalog::SavedModelIdentity,
    pub input_capacity: u64,
}

impl SampledModelContext {
    fn valid(&self) -> bool {
        self.input_capacity > 0
            && [
                &self.model.profile_name,
                &self.model.service_id,
                &self.model.model,
            ]
            .iter()
            .all(|id| !id.trim().is_empty())
    }
}

#[derive(Debug, Default)]
struct SampledModelProjection {
    active_selection: Option<SampledModelContext>,
    active_peer: bool,
    last_sampled: Option<SampledModelContext>,
    unsampled_collaboration: HashSet<String>,
}

impl SampledModelProjection {
    fn record(&mut self, record: &ThreadRecord) {
        match &record.event {
            ThreadEvent::TurnStarted {
                sampled_model_context,
                ..
            } => {
                self.active_peer = false;
                self.active_selection = sampled_model_context
                    .clone()
                    .filter(SampledModelContext::valid);
            }
            ThreadEvent::FunctionCallBatch { .. }
            | ThreadEvent::AssistantMessage { .. }
            | ThreadEvent::AssistantMessageCommitted { .. }
                if !self.active_peer && record.step_id.is_some_and(|step| step > 0) =>
            {
                // No authority from a selection alone, compaction, reviewer or a
                // usage report. Unknown older ordinary samples clear stale authority.
                self.last_sampled = self.active_selection.clone();
                self.unsampled_collaboration.clear();
            }
            ThreadEvent::CollaborationMessage { message }
                if message.kind != crate::collaboration_input::CollaborationKind::InitialTask =>
            {
                self.unsampled_collaboration.insert(message.id.clone());
            }
            ThreadEvent::PeerThreadMessage { .. } => {
                self.active_peer = true;
            }
            ThreadEvent::WorldStateCompactionCheckpoint {
                pending_collaboration,
                ..
            }
            | ThreadEvent::SkillsCompactionCheckpoint {
                pending_collaboration,
                ..
            }
            | ThreadEvent::CollaborationCompactionCheckpoint {
                pending_collaboration,
                ..
            }
            | ThreadEvent::InputCompactionCheckpoint {
                pending_collaboration,
                ..
            }
            | ThreadEvent::ImageCompactionCheckpoint {
                pending_collaboration,
                ..
            } => {
                self.unsampled_collaboration = pending_collaboration
                    .iter()
                    .map(|message| message.id.clone())
                    .collect();
            }
            ThreadEvent::CompactionCheckpoint { .. } => self.unsampled_collaboration.clear(),
            ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::Interrupted { .. } => {
                self.active_selection = None;
                self.active_peer = false;
            }
            _ => {}
        }
    }
}

#[derive(Debug)]
pub struct JsonlThreadStore {
    path: PathBuf,
    read_handle: ThreadReadHandle,
    _lock: Arc<File>,
    // None after a failed commit: reopening is required before any more writes.
    writer: Option<BufWriter<StoreFile>>,
    thread_id: String,
    subagent_origin: Option<SubagentOrigin>,
    skills_discovery_directory: Option<PathBuf>,
    repository: RepositoryBinding,
    restored_history: InMemoryHistory,
    display_history: Vec<ThreadDisplayEntry>,
    recovery_events: Vec<ThreadRecoveryEvent>,
    next_sequence: u64,
    next_call_id: u64,
    responses_state_seen: bool,
    usage_snapshot: UsageSnapshot,
    usage_samples: HashSet<UsageKey>,
    pending_compaction_observation: Option<u64>,
    active_turn: Option<(String, u64)>,
    sampled_models: SampledModelProjection,
    working_model_selection: Option<SavedModelIdentity>,
    working_model_selection_invalid: bool,
    #[cfg(test)]
    successful_appends_before_failure: Option<usize>,
    #[cfg(test)]
    io_failure_after_appends: Option<(usize, fault_injection::IoFault)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadDisplayEntry {
    SessionBoundary {
        session_id: String,
    },
    TurnStarted {
        session_id: String,
        turn_id: u64,
        task_kind: crate::TaskKind,
    },
    TurnCompleted {
        elapsed_ms: Option<u64>,
    },
    UserMessage(String),
    UserMessageWithImages {
        content: String,
        attachments: Vec<ImageAttachmentRef>,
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
    ToolCall(ThreadToolCall),
    CallOutcomeUnknown,
    TurnFailed {
        kind: String,
    },
    TurnCancelled,
    Interrupted,
    CompactionCheckpoint {
        sequence: u64,
    },
}

/// Human-visible projection of durable Call/Output facts, not a replayed Trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadToolCall {
    pub sequence: u64,
    pub session_id: String,
    pub turn_id: u64,
    pub step_id: Option<u64>,
    pub call_id: u64,
    pub tool_name: String,
    pub arguments: String,
    pub output: Option<String>,
    pub is_error: bool,
    pub outcome_unknown: bool,
    pub approval: Option<crate::approvals::Receipt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadRecoveryEvent {
    TailBytesDiscarded {
        bytes: u64,
    },
    CallOutcomeUnknownRecorded {
        interrupted_session_id: String,
        interrupted_turn_id: u64,
        call_id: u64,
    },
    InterruptedRecorded {
        interrupted_session_id: String,
        interrupted_turn_id: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactionReceipt {
    checkpoint_sequence: u64,
    compacted_through_sequence: u64,
    summary_bytes: usize,
}

impl CompactionReceipt {
    pub fn checkpoint_sequence(&self) -> u64 {
        self.checkpoint_sequence
    }

    pub fn compacted_through_sequence(&self) -> u64 {
        self.compacted_through_sequence
    }

    pub fn summary_bytes(&self) -> usize {
        self.summary_bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadInspection {
    path: PathBuf,
    thread_id: String,
    repository: RepositoryBinding,
    history_len: usize,
    recovery_required: bool,
    user_messages: Vec<String>,
    working_model_selection: Option<SavedModelIdentity>,
    working_model_selection_invalid: bool,
    last_sampled_model_identity: Option<SavedModelIdentity>,
    subagent_origin: Option<SubagentOrigin>,
}

impl ThreadInspection {
    pub fn working_model_selection(&self) -> Option<&SavedModelIdentity> {
        self.working_model_selection.as_ref()
    }

    pub fn working_model_selection_invalid(&self) -> bool {
        self.working_model_selection_invalid
    }

    pub fn last_sampled_model_identity(&self) -> Option<&SavedModelIdentity> {
        self.last_sampled_model_identity.as_ref()
    }

    pub fn subagent_origin(&self) -> Option<&SubagentOrigin> {
        self.subagent_origin.as_ref()
    }
    /// Original user messages, independent of model context compaction.
    pub fn user_messages(&self) -> &[String] {
        &self.user_messages
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    pub fn repository(&self) -> &RepositoryBinding {
        &self.repository
    }

    pub fn history_len(&self) -> usize {
        self.history_len
    }

    pub fn recovery_required(&self) -> bool {
        self.recovery_required
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ThreadRecord {
    schema_version: u32,
    sequence: u64,
    thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    step_id: Option<u64>,
    #[serde(flatten)]
    event: ThreadEvent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(crate) enum ThreadEvent {
    WorldState {
        update: WorldStateUpdate,
    },
    InputCompactionCheckpoint {
        compacted_through_sequence: u64,
        summary: String,
        model_context: Option<ModelContextTransition>,
        pending_collaboration: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: Option<WorldStateSnapshot>,
        preserved_inputs: Vec<CompactionInputRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_window: Option<CompactionToolWindowRef>,
    },
    WorldStateCompactionCheckpoint {
        compacted_through_sequence: u64,
        summary: String,
        model_context: Option<ModelContextTransition>,
        pending_collaboration: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: WorldStateSnapshot,
    },
    ThreadCreated {
        repository_root: PathBuf,
        #[serde(default)]
        usage_tracking: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_origin: Option<SubagentOrigin>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fork_origin: Option<ForkOrigin>,
    },
    SkillsDiscoveryDirectory {
        directory: PathBuf,
    },
    SkillContexts {
        contexts: Vec<crate::skills::SkillContext>,
    },
    SkillUserMessageSubmitted {
        input_id: String,
        content: String,
        selections: Vec<crate::skills::SkillSelection>,
    },
    ImageUserMessageSubmitted {
        input_id: String,
        content: String,
        image_attachments: Vec<ImageAttachmentRef>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        selections: Vec<crate::skills::SkillSelection>,
    },
    ImageCompactionCheckpoint {
        compacted_through_sequence: u64,
        summary: String,
        model_context: Option<ModelContextTransition>,
        pending_collaboration: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: Option<WorldStateSnapshot>,
        preserved_images: Vec<PreservedImageInput>,
    },
    SkillFunctionCallOutput {
        call_id: u64,
        content: String,
        usage: crate::skills::SkillUse,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approval: Option<crate::approvals::Receipt>,
    },
    SkillsCompactionCheckpoint {
        compacted_through_sequence: u64,
        summary: String,
        model_context: Option<ModelContextTransition>,
        pending_collaboration: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
    },
    TurnStarted {
        #[serde(default, skip_serializing_if = "crate::TaskKind::is_regular")]
        task_kind: crate::TaskKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sampled_model_context: Option<SampledModelContext>,
    },
    ModelUsageRecorded {
        sample: UsageSample,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after_compaction: Option<PostCompactionRequest>,
    },
    DownshiftUsageRecorded {
        sample: UsageSample,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<CompactionUsageContext>,
    },
    CompactionUsageRecorded {
        sample: UsageSample,
        context: CompactionUsageContext,
    },
    PostCompactionUsageUnreported {
        after_compaction: PostCompactionRequest,
    },
    UserMessage {
        content: String,
    },
    CollaborationMessage {
        message: crate::collaboration_input::CollaborationMessage,
    },
    PeerThreadMessage {
        input: crate::collaboration_input::PeerThreadInput,
        /// Materialized history is not a delivery in the forked Thread.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        historical: bool,
    },
    CommandActivity {
        activity: crate::command_activity::CommandActivity,
    },
    CommandCompletions {
        commands: Vec<crate::command_activity::CommandActivity>,
    },
    UserMessageSubmitted {
        input_id: String,
        content: String,
    },
    InputReplacement {
        anchor: EditInputAnchor,
        operation_id: String,
        input_id: String,
        content: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sampled_model_context: Option<SampledModelContext>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        image_attachments: Vec<ImageAttachmentRef>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        selections: Vec<crate::skills::SkillSelection>,
    },
    TurnRevised,
    FunctionCallBatch {
        calls: Vec<PersistedCall>,
        #[serde(
            default,
            skip_serializing_if = "crate::history::AssistantState::is_empty"
        )]
        assistant_state: crate::history::AssistantState,
    },
    FunctionCallOutput {
        call_id: u64,
        content: String,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approval: Option<crate::approvals::Receipt>,
    },
    AssistantMessage {
        content: String,
        #[serde(
            default,
            skip_serializing_if = "crate::history::AssistantState::is_empty"
        )]
        assistant_state: crate::history::AssistantState,
    },
    AssistantMessageCommitted {
        content: String,
        #[serde(
            default,
            skip_serializing_if = "crate::history::AssistantState::is_empty"
        )]
        assistant_state: crate::history::AssistantState,
    },
    TurnCompleted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elapsed_ms: Option<u64>,
    },
    TurnFailed {
        kind: String,
    },
    TurnCancelled,
    CallOutcomeUnknown {
        interrupted_session_id: String,
        interrupted_turn_id: u64,
        call_id: u64,
    },
    Interrupted {
        interrupted_session_id: String,
        interrupted_turn_id: u64,
    },
    CollaborationCompactionCheckpoint {
        compacted_through_sequence: u64,
        summary: String,
        model_context: Option<ModelContextTransition>,
        pending_collaboration: Vec<crate::collaboration_input::CollaborationMessage>,
    },
    CompactionCheckpoint {
        compacted_through_sequence: u64,
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model_context: Option<ModelContextTransition>,
    },
}

impl ThreadEvent {
    fn usage_sample(&self) -> Option<(&UsageSample, UsageSource<'_>)> {
        match self {
            Self::ModelUsageRecorded { sample, .. } => Some((sample, UsageSource::Ordinary)),
            Self::DownshiftUsageRecorded { sample, context } => {
                Some((sample, UsageSource::Downshift(context.as_ref())))
            }
            Self::CompactionUsageRecorded { sample, context } => {
                Some((sample, UsageSource::Compaction(context)))
            }
            _ => None,
        }
    }

    fn post_compaction_observation(&self) -> Option<PostCompactionRequest> {
        match self {
            Self::ModelUsageRecorded {
                after_compaction, ..
            } => *after_compaction,
            Self::PostCompactionUsageUnreported { after_compaction } => Some(*after_compaction),
            _ => None,
        }
    }

    fn is_compaction_checkpoint(&self) -> bool {
        matches!(
            self,
            Self::CompactionCheckpoint { .. }
                | Self::SkillsCompactionCheckpoint { .. }
                | Self::WorldStateCompactionCheckpoint { .. }
                | Self::ImageCompactionCheckpoint { .. }
                | Self::InputCompactionCheckpoint { .. }
                | Self::CollaborationCompactionCheckpoint { .. }
        )
    }
}

/// The current un-summarized image input; never carries byte payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PreservedImageInput {
    pub content: String,
    pub attachments: Vec<ImageAttachmentRef>,
}

// One replacement can retain the live input from pre-sampling facts, or
// preserve a referenced image on the existing in-turn compaction path.
enum ReplacementTail {
    None,
    PreSampling(Vec<crate::HistoryEntry>),
    Image(Vec<PreservedImageInput>),
    UserInputs(CompactionUserInputs, Option<CompactionToolWindow>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedCall {
    call_id: u64,
    provider_call_id: String,
    tool_name: String,
    arguments: String,
}

impl PersistedCall {
    pub(crate) fn from_call(call: &FunctionCall) -> Self {
        Self {
            call_id: call.id().value(),
            provider_call_id: call.provider_call_id().as_str().to_owned(),
            tool_name: call.tool_name().to_owned(),
            arguments: call.arguments().to_owned(),
        }
    }
}

impl JsonlThreadStore {
    pub fn create(
        path: impl AsRef<Path>,
        thread_id: impl Into<String>,
        repository: &RepositoryBinding,
    ) -> Result<Self, ThreadStoreError> {
        let operation_id = crate::logging::new_operation_id();
        let span = tracing::info_span!("thread_creation", operation_id = operation_id.as_str());
        let _entered = span.enter();
        let started = std::time::Instant::now();
        tracing::info!(event = "thread_create_started");
        let result = Self::create_inner(path, thread_id, repository, None);
        let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        match &result {
            Ok(store) => tracing::info!(
                event = "thread_create_finished",
                thread_id = store.thread_id.as_str(),
                result = "success",
                elapsed_ms
            ),
            Err(error) => tracing::error!(
                event = "thread_create_finished",
                result = "failure",
                elapsed_ms,
                reason = error.log_name()
            ),
        }
        result
    }

    pub fn create_subagent(
        path: impl AsRef<Path>,
        thread_id: impl Into<String>,
        repository: &RepositoryBinding,
        origin: SubagentOrigin,
    ) -> Result<Self, ThreadStoreError> {
        origin
            .validate()
            .map_err(|_| ThreadStoreError::InvalidRecord)?;
        Self::create_inner(path, thread_id, repository, Some(origin))
    }

    fn create_inner(
        path: impl AsRef<Path>,
        thread_id: impl Into<String>,
        repository: &RepositoryBinding,
        subagent_origin: Option<SubagentOrigin>,
    ) -> Result<Self, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let thread_id = thread_id.into();
        if thread_id.trim().is_empty() {
            return Err(ThreadStoreError::EmptyThreadId);
        }
        if subagent_origin
            .as_ref()
            .is_some_and(|origin| origin.parent_thread_id() == thread_id)
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        ensure_state_outside_repository(&path, repository, false)?;
        let lock = Arc::new(acquire_thread_lock(&path)?);
        working_model::ensure_absent(&path)?;
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| match error.kind() {
                ErrorKind::AlreadyExists => ThreadStoreError::AlreadyExists,
                kind => ThreadStoreError::Io(kind),
            })?;
        let mut store = Self {
            read_handle: ThreadReadHandle::new(
                &path,
                &thread_id,
                repository,
                subagent_origin.clone(),
                0,
                Arc::downgrade(&lock),
            ),
            path,
            _lock: lock,
            writer: Some(buffered_writer(file)),
            thread_id,
            repository: repository.clone(),
            restored_history: subagent_origin
                .as_ref()
                .map_or_else(InMemoryHistory::new, SubagentOrigin::initial_history),
            subagent_origin: subagent_origin.clone(),
            skills_discovery_directory: None,
            display_history: Vec::new(),
            recovery_events: Vec::new(),
            next_sequence: 1,
            responses_state_seen: false,
            next_call_id: 1,
            usage_snapshot: UsageSnapshot::default(),
            usage_samples: HashSet::new(),
            pending_compaction_observation: None,
            active_turn: None,
            sampled_models: SampledModelProjection::default(),
            working_model_selection: None,
            working_model_selection_invalid: false,
            #[cfg(test)]
            successful_appends_before_failure: None,
            #[cfg(test)]
            io_failure_after_appends: None,
        };
        store.append_scoped(
            None,
            None,
            None,
            ThreadEvent::ThreadCreated {
                repository_root: repository.root().to_path_buf(),
                usage_tracking: true,
                subagent_origin,
                fork_origin: None,
            },
        )?;
        Ok(store)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, ThreadStoreError> {
        let operation_id = crate::logging::new_operation_id();
        let span = tracing::info_span!("thread_recovery", operation_id = operation_id.as_str());
        let _entered = span.enter();
        let started = std::time::Instant::now();
        tracing::info!(event = "thread_open_started");
        let result = Self::open_inner(path);
        let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        match &result {
            Ok(store) => tracing::info!(
                event = "thread_open_finished",
                thread_id = store.thread_id.as_str(),
                result = "success",
                count = store.recovery_events.len(),
                elapsed_ms
            ),
            Err(error) => tracing::error!(
                event = "thread_open_finished",
                result = "failure",
                elapsed_ms,
                reason = error.log_name()
            ),
        }
        result
    }

    fn open_inner(path: impl AsRef<Path>) -> Result<Self, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let inspected = Self::inspect(&path)?;
        let canonical =
            fs::canonicalize(&path).map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let managed_root = inspected.subagent_origin().is_none()
            && crate::conversation_catalog::is_managed_root_path(
                &canonical,
                inspected.repository(),
                inspected.thread_id(),
            );
        // A managed pathname and any alias must use the exact same writer
        // lock and marker, before opening a writable handle or repairing.
        let path = if managed_root { canonical } else { path };
        let lock = Arc::new(acquire_thread_lock(&path)?);
        if managed_root {
            use crate::conversation_catalog::{ConversationCatalog, ConversationCatalogError};
            ConversationCatalog::ensure_resumable(&path).map_err(|e| match e {
                ConversationCatalogError::ThreadArchived => ThreadStoreError::ThreadArchived,
                ConversationCatalogError::Io(kind) => ThreadStoreError::Io(kind),
                _ => ThreadStoreError::InvalidArchiveState,
            })?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => ThreadStoreError::NotFound,
                kind => ThreadStoreError::Io(kind),
            })?;
        let mut content = Vec::new();
        file.read_to_end(&mut content)
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let (records, valid_length) = parse_records(&content)?;
        let (thread_id, repository) = validate_thread_header(&records, &path)?;
        let subagent_origin = header_origin(&records).cloned();
        let selected_model =
            working_model::observe(&path, &repository, &thread_id, subagent_origin.is_some());
        let mut recovery_events = Vec::new();
        if valid_length < content.len() {
            recovery_events.push(ThreadRecoveryEvent::TailBytesDiscarded {
                bytes: (content.len() - valid_length) as u64,
            });
            file.set_len(valid_length as u64)
                .map_err(|error| ThreadStoreError::Io(error.kind()))?;
            file.sync_data()
                .map_err(|error| ThreadStoreError::Io(error.kind()))?;
            tracing::warn!(
                event = "thread_tail_repaired",
                thread_id = thread_id.as_str(),
                bytes = content.len() - valid_length
            );
        }
        file.seek(SeekFrom::End(0))
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let mut virtual_records = edit::effective_records(&records)?.into_owned();
        let repair = find_incomplete_turn(&virtual_records[1..])?;
        if let Some(repair) = &repair {
            extend_with_repair_records(&mut virtual_records, &thread_id, repair);
        }
        let (restored_history, next_call_id) =
            restore_history(&virtual_records[1..], subagent_origin.as_ref())?;
        let display_history = project_display_history(&virtual_records[1..]);
        let (usage_snapshot, usage_samples) = restore_usage(&records)?;
        let responses_state_seen = responses_state_seen(&virtual_records);
        let sampled_models = sampled_model_projection(&virtual_records);
        let mut store = Self {
            read_handle: ThreadReadHandle::new(
                &path,
                &thread_id,
                &repository,
                subagent_origin.clone(),
                valid_length as u64,
                Arc::downgrade(&lock),
            ),
            path,
            _lock: lock,
            writer: Some(buffered_writer(file)),
            thread_id,
            repository,
            subagent_origin,
            skills_discovery_directory: records.iter().find_map(|r| {
                if let ThreadEvent::SkillsDiscoveryDirectory { directory } = &r.event {
                    Some(directory.clone())
                } else {
                    None
                }
            }),
            restored_history,
            display_history,
            recovery_events,
            next_sequence: records.len() as u64 + 1,
            responses_state_seen,
            next_call_id,
            usage_snapshot,
            usage_samples,
            pending_compaction_observation: pending_compaction_observation(&virtual_records)?,
            active_turn: None,
            sampled_models,
            working_model_selection: selected_model.selection,
            working_model_selection_invalid: selected_model.invalid,
            #[cfg(test)]
            successful_appends_before_failure: None,
            #[cfg(test)]
            io_failure_after_appends: None,
        };
        if let Some(repair) = repair {
            for call_id in repair.unresolved_call_ids {
                store.append_recovery(ThreadEvent::CallOutcomeUnknown {
                    interrupted_session_id: repair.session_id.clone(),
                    interrupted_turn_id: repair.turn_id,
                    call_id,
                })?;
                store
                    .recovery_events
                    .push(ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
                        interrupted_session_id: repair.session_id.clone(),
                        interrupted_turn_id: repair.turn_id,
                        call_id,
                    });
            }
            store.append_recovery(ThreadEvent::Interrupted {
                interrupted_session_id: repair.session_id.clone(),
                interrupted_turn_id: repair.turn_id,
            })?;
            store
                .recovery_events
                .push(ThreadRecoveryEvent::InterruptedRecorded {
                    interrupted_session_id: repair.session_id,
                    interrupted_turn_id: repair.turn_id,
                });
        }
        images::cleanup_orphans(&store.path, &records);
        Ok(store)
    }

    pub fn inspect(path: impl AsRef<Path>) -> Result<ThreadInspection, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let content = fs::read(&path).map_err(|error| match error.kind() {
            ErrorKind::NotFound => ThreadStoreError::NotFound,
            kind => ThreadStoreError::Io(kind),
        })?;
        let (records, valid_length) = parse_records(&content)?;
        let (thread_id, repository) = validate_thread_header(&records, &path)?;
        let effective = edit::effective_records(&records)?;
        pending_compaction_observation(&effective)?;
        let repair = find_incomplete_turn(&effective[1..])?;
        let recovery_required = valid_length < content.len() || repair.is_some();
        let user_messages = effective
            .iter()
            .filter_map(|record| match &record.event {
                ThreadEvent::UserMessage { content }
                | ThreadEvent::SkillUserMessageSubmitted { content, .. }
                | ThreadEvent::ImageUserMessageSubmitted { content, .. }
                | ThreadEvent::UserMessageSubmitted { content, .. } => {
                    let text = content.split_whitespace().collect::<Vec<_>>().join(" ");
                    (!text.is_empty()).then_some(text)
                }
                _ => None,
            })
            .collect();
        let mut virtual_records = effective.into_owned();
        if let Some(repair) = &repair {
            extend_with_repair_records(&mut virtual_records, &thread_id, repair);
        }
        let (history, _) = restore_history(&virtual_records[1..], header_origin(&virtual_records))?;
        restore_usage(&records)?;
        let selected_model = working_model::observe(
            &path,
            &repository,
            &thread_id,
            header_origin(&virtual_records).is_some(),
        );
        Ok(ThreadInspection {
            path,
            thread_id,
            repository,
            history_len: history.entries().len(),
            recovery_required,
            user_messages,
            working_model_selection: selected_model.selection,
            working_model_selection_invalid: selected_model.invalid,
            last_sampled_model_identity: sampled_model_projection(&virtual_records)
                .last_sampled
                .map(|context| context.model),
            subagent_origin: header_origin(&virtual_records).cloned(),
        })
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// Metering facts across the complete Thread, independent of compacted model History.
    pub(crate) fn has_unmatched_collaboration(&self, live: &HashSet<&str>) -> bool {
        self.sampled_models
            .unsampled_collaboration
            .iter()
            .any(|id| !live.contains(id.as_str()))
    }

    /// The latest explicit working-model choice durably accepted by this Thread.
    pub fn working_model_selection(&self) -> Option<&SavedModelIdentity> {
        self.working_model_selection.as_ref()
    }

    /// Damaged settings are not equivalent to an unbound Thread.
    pub fn working_model_selection_invalid(&self) -> bool {
        self.working_model_selection_invalid
    }

    /// Ordinary sampling provenance is a legacy hint, not a settings write.
    pub fn last_sampled_model_identity(&self) -> Option<&SavedModelIdentity> {
        self.last_sampled_model().map(|context| &context.model)
    }

    /// Checkpoint a root Thread's idle selection before publishing it to the caller.
    pub fn set_working_model_selection(
        &mut self,
        selection: SavedModelIdentity,
    ) -> Result<(), ThreadStoreError> {
        if self.subagent_origin.is_some()
            || self.active_turn.is_some()
            || !valid_working_model_selection(&selection)
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if self.writer.is_none() {
            return Err(ThreadStoreError::Io(ErrorKind::BrokenPipe));
        }
        // Check under the existing writer lease. Only an explicit new choice
        // can repair malformed settings, and only at the verified Thread path.
        let header = Self::inspect_header(&self.path)?;
        if header.thread_id != self.thread_id
            || header.repository != self.repository
            || header.subagent_origin.is_some()
        {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        let existing = working_model::observe(&self.path, &self.repository, &self.thread_id, false);
        if existing.selection.as_ref() != Some(&selection) {
            working_model::write(&self.path, &self.repository, &self.thread_id, &selection)?;
        }
        self.working_model_selection = Some(selection);
        self.working_model_selection_invalid = false;
        Ok(())
    }

    pub(crate) fn last_sampled_model(&self) -> Option<&SampledModelContext> {
        self.sampled_models.last_sampled.as_ref()
    }

    pub(crate) fn pending_compaction_observation(&self) -> Option<u64> {
        self.pending_compaction_observation
    }

    pub fn usage_snapshot(&self) -> &UsageSnapshot {
        &self.usage_snapshot
    }

    pub fn subagent_origin(&self) -> Option<&SubagentOrigin> {
        self.subagent_origin.as_ref()
    }

    pub fn repository(&self) -> &RepositoryBinding {
        &self.repository
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn history_len(&self) -> usize {
        self.restored_history.entries().len()
    }

    pub fn recovery_events(&self) -> &[ThreadRecoveryEvent] {
        &self.recovery_events
    }

    pub fn display_history(&self) -> &[ThreadDisplayEntry] {
        &self.display_history
    }

    pub fn compact(
        &mut self,
        summary: impl Into<String>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        if self.responses_state_seen {
            return Err(ThreadStoreError::ResponsesCompactionUnsupported);
        }
        self.commit_compaction(summary.into(), None, Vec::new())
    }

    /// Installs a local summary as an explicitly fresh model context. Durable facts remain intact.
    pub fn compact_new_model_context(
        &mut self,
        summary: impl Into<String>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        self.validate_new_model_context(None)?;
        self.commit_compaction(
            summary.into(),
            Some(ModelContextTransition::NewContext),
            Vec::new(),
        )
    }

    fn validate_new_model_context(
        &self,
        retained: Option<&[crate::HistoryEntry]>,
    ) -> Result<(), ThreadStoreError> {
        let bytes = fs::read(&self.path).map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let (raw, valid_length) = parse_records(&bytes)?;
        let mut records = edit::effective_records(&raw)?.into_owned();
        if valid_length != bytes.len() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if let Some(retained) = retained {
            // The tail is the live regular turn's input, with no ordinary model
            // sample yet. Verify against the same bytes used for recovery checks.
            let start = records.iter().rposition(|r| matches!(r.event, ThreadEvent::TurnStarted { task_kind, .. } if task_kind.is_regular()))
                .ok_or(ThreadStoreError::InvalidRecord)?;
            let scope = self
                .active_turn
                .as_ref()
                .ok_or(ThreadStoreError::InvalidRecord)?;
            ensure_active_scope(&records[start], Some(scope))?;
            if projection::pre_sampling_input(&records[start + 1..])? != retained {
                return Err(ThreadStoreError::InvalidRecord);
            }
        }
        if let Some(repair) = find_incomplete_turn(&records[1..])? {
            if !repair.unresolved_call_ids.is_empty() {
                return Err(ThreadStoreError::IncompleteTurn);
            }
            extend_with_repair_records(&mut records, &self.thread_id, &repair);
        }
        restore_history(&records[1..], header_origin(&records))?;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn compact_with_pending_collaboration(
        &mut self,
        summary: String,
        new_context: bool,
        pending: Vec<crate::collaboration_input::CollaborationMessage>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        if new_context {
            self.validate_new_model_context(None)?;
        } else if self.responses_state_seen {
            return Err(ThreadStoreError::ResponsesCompactionUnsupported);
        }
        self.commit_compaction(
            summary,
            new_context.then_some(ModelContextTransition::NewContext),
            pending,
        )
    }

    fn commit_compaction(
        &mut self,
        summary: String,
        model_context: Option<ModelContextTransition>,
        pending_collaboration: Vec<crate::collaboration_input::CollaborationMessage>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        // Derive usage from durable accepted facts, never from mutable tool state.
        let bytes = fs::read(&self.path).map_err(|e| ThreadStoreError::Io(e.kind()))?;
        let (raw, _) = parse_records(&bytes)?;
        let mut records = edit::effective_records(&raw)?.into_owned();
        if let Some(repair) = find_incomplete_turn(&records[1..])? {
            extend_with_repair_records(&mut records, &self.thread_id, &repair);
        }
        let (current, _) = restore_history(&records[1..], header_origin(&records))?;
        let mut manifest = current.skill_usage_manifest();
        // Administrative compaction has no live catalog. Preserve clues without
        // claiming that the old availability observation is still current.
        for item in &mut manifest.items {
            item.status = crate::skills::SkillUsageStatus::Unverified;
        }
        self.compact_with_skills_and_world_state(
            summary,
            model_context.is_some(),
            pending_collaboration,
            manifest,
            latest_world_state(&current),
        )
    }

    pub fn skills_discovery_directory(&self) -> Option<&Path> {
        self.skills_discovery_directory.as_deref()
    }
    pub fn ensure_skills_discovery_directory(
        &mut self,
        directory: &Path,
    ) -> Result<(), ThreadStoreError> {
        if let Some(saved) = &self.skills_discovery_directory {
            return if saved == directory {
                Ok(())
            } else {
                Err(ThreadStoreError::InvalidRecord)
            };
        }
        if !directory.is_absolute() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        self.append_recovery(ThreadEvent::SkillsDiscoveryDirectory {
            directory: directory.to_owned(),
        })?;
        self.skills_discovery_directory = Some(directory.to_owned());
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn compact_with_skills(
        &mut self,
        summary: String,
        new_context: bool,
        pending: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        let world_state = latest_world_state(&self.restored_history);
        self.compact_with_skills_and_world_state(
            summary,
            new_context,
            pending,
            skill_usage,
            world_state,
        )
    }

    pub(crate) fn compact_with_skills_and_world_state(
        &mut self,
        summary: String,
        new_context: bool,
        pending: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: Option<WorldStateSnapshot>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        self.commit_context_replacement(
            summary,
            new_context.then_some(ModelContextTransition::NewContext),
            pending,
            skill_usage,
            world_state,
            ReplacementTail::None,
        )
    }

    pub(crate) fn compact_with_skills_world_state_and_images(
        &mut self,
        summary: String,
        new_context: bool,
        pending: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: Option<WorldStateSnapshot>,
        preserved_images: Vec<PreservedImageInput>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        let tail = if preserved_images.is_empty() {
            ReplacementTail::None
        } else {
            ReplacementTail::Image(preserved_images)
        };
        self.commit_context_replacement(
            summary,
            new_context.then_some(ModelContextTransition::NewContext),
            pending,
            skill_usage,
            world_state,
            tail,
        )
    }

    pub(crate) fn compact_with_user_inputs(
        &mut self,
        summary: String,
        new_context: bool,
        pending: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: Option<WorldStateSnapshot>,
        inputs: CompactionUserInputs,
        tool_window: Option<CompactionToolWindow>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        let model_context = tool_window.as_ref().map_or(
            new_context.then_some(ModelContextTransition::NewContext),
            |window| {
                Some(if window.has_excerpts() {
                    ModelContextTransition::ExcerptedPublicWindow
                } else {
                    ModelContextTransition::RetainedPublicWindow
                })
            },
        );
        self.commit_context_replacement(
            summary,
            model_context,
            pending,
            skill_usage,
            world_state,
            ReplacementTail::UserInputs(inputs, tool_window),
        )
    }

    pub(crate) fn compact_downshift(
        &mut self,
        summary: String,
        pending: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: Option<WorldStateSnapshot>,
        retained: Vec<crate::HistoryEntry>,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        self.commit_context_replacement(
            summary,
            Some(ModelContextTransition::PreSamplingDownshift),
            pending,
            skill_usage,
            world_state,
            ReplacementTail::PreSampling(retained),
        )
    }

    fn commit_context_replacement(
        &mut self,
        summary: String,
        model_context: Option<ModelContextTransition>,
        pending: Vec<crate::collaboration_input::CollaborationMessage>,
        skill_usage: crate::skills::SkillUsageManifest,
        world_state: Option<WorldStateSnapshot>,
        tail: ReplacementTail,
    ) -> Result<CompactionReceipt, ThreadStoreError> {
        if world_state
            .as_ref()
            .is_some_and(|state| !state.full_update().is_valid())
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if !skill_usage.is_valid() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if model_context.is_some() {
            let retained = match &tail {
                ReplacementTail::PreSampling(input) => Some(input.as_slice()),
                _ => None,
            };
            self.validate_new_model_context(retained)?;
        } else if self.responses_state_seen {
            return Err(ThreadStoreError::ResponsesCompactionUnsupported);
        }
        if summary.trim().is_empty() {
            return Err(ThreadStoreError::EmptyCompactionSummary);
        }
        if let ReplacementTail::Image(preserved_images) = &tail {
            let snapshot = self.read_handle.snapshot()?;
            if preserved_images.iter().any(|input| {
                !snapshot.entries.iter().any(|entry| {
                    matches!(entry, ThreadDisplayEntry::UserMessageWithImages {content, attachments}
                    if content == &input.content && attachments == &input.attachments)
                })
            }) {
                return Err(ThreadStoreError::InvalidRecord);
            }
        }
        // Build and validate the exact same portable entries before committing.
        let mut retained_history = InMemoryHistory::new();
        let next_call_id = if let ReplacementTail::UserInputs(inputs, window) = &tail {
            compaction_window::append_entries(
                &mut retained_history,
                compaction_window::merge_entries(inputs, window.as_ref())
                    .into_iter()
                    .map(|(_, entry)| entry),
            )?;
            window
                .as_ref()
                .map_or(1, CompactionToolWindow::next_call_id)
        } else {
            1
        };
        let compacted_through_sequence = self.next_sequence - 1;
        let checkpoint_sequence = self.next_sequence;
        let checkpoint = if let ReplacementTail::UserInputs(inputs, window) = &tail {
            ThreadEvent::InputCompactionCheckpoint {
                compacted_through_sequence,
                summary: summary.clone(),
                model_context,
                pending_collaboration: pending.clone(),
                skill_usage: skill_usage.clone(),
                world_state: world_state.clone(),
                preserved_inputs: inputs.references.clone(),
                tool_window: window.as_ref().map(|w| w.reference.clone()),
            }
        } else if let ReplacementTail::Image(preserved_images) = &tail {
            ThreadEvent::ImageCompactionCheckpoint {
                compacted_through_sequence,
                summary: summary.clone(),
                model_context,
                pending_collaboration: pending.clone(),
                skill_usage: skill_usage.clone(),
                world_state: world_state.clone(),
                preserved_images: preserved_images.clone(),
            }
        } else if let Some(world_state) = &world_state {
            ThreadEvent::WorldStateCompactionCheckpoint {
                compacted_through_sequence,
                summary: summary.clone(),
                model_context,
                pending_collaboration: pending.clone(),
                skill_usage: skill_usage.clone(),
                world_state: world_state.clone(),
            }
        } else if skill_usage.is_empty() {
            if pending.is_empty() {
                ThreadEvent::CompactionCheckpoint {
                    compacted_through_sequence,
                    summary: summary.clone(),
                    model_context,
                }
            } else {
                ThreadEvent::CollaborationCompactionCheckpoint {
                    compacted_through_sequence,
                    summary: summary.clone(),
                    model_context,
                    pending_collaboration: pending.clone(),
                }
            }
        } else {
            ThreadEvent::SkillsCompactionCheckpoint {
                compacted_through_sequence,
                summary: summary.clone(),
                model_context,
                pending_collaboration: pending.clone(),
                skill_usage: skill_usage.clone(),
            }
        };
        self.append_recovery(checkpoint)?;
        self.restored_history
            .replace_with_compaction_summary_and_skills(summary.clone(), skill_usage);
        if let Some(snapshot) = world_state {
            self.restored_history
                .append_world_state(snapshot.full_update());
        }
        let preserved_images = match tail {
            ReplacementTail::PreSampling(retained) => {
                projection::append_retained_inputs(&mut self.restored_history, retained);
                Vec::new()
            }
            ReplacementTail::UserInputs(..) => {
                compaction_window::append_entries(
                    &mut self.restored_history,
                    retained_history.entries().to_vec(),
                )?;
                Vec::new()
            }
            ReplacementTail::Image(input) => input,
            ReplacementTail::None => Vec::new(),
        };
        for message in pending {
            self.restored_history.append_collaboration(message);
        }
        for input in preserved_images {
            self.restored_history
                .append_user_message_with_images(input.content, input.attachments);
        }
        self.next_call_id = next_call_id;
        Ok(CompactionReceipt {
            checkpoint_sequence,
            compacted_through_sequence,
            summary_bytes: summary.len(),
        })
    }
    pub fn restored_history(&self) -> &InMemoryHistory {
        &self.restored_history
    }

    pub(crate) fn next_call_id(&self) -> u64 {
        self.next_call_id
    }

    pub(crate) fn append(
        &mut self,
        session_id: &str,
        turn_id: u64,
        step_id: Option<u64>,
        event: ThreadEvent,
    ) -> Result<(), ThreadStoreError> {
        self.append_scoped(Some(session_id.to_owned()), Some(turn_id), step_id, event)
    }

    pub(crate) fn append_command_activity(
        &mut self,
        activity: crate::command_activity::CommandActivity,
    ) -> Result<(), ThreadStoreError> {
        if activity.thread_id != self.thread_id || !activity.is_valid() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        self.append_scoped(
            Some(activity.session_id.clone()),
            None,
            None,
            ThreadEvent::CommandActivity { activity },
        )
    }

    #[cfg(test)]
    pub(crate) fn fail_after_successful_appends(&mut self, count: usize) {
        self.successful_appends_before_failure = Some(count);
    }

    #[cfg(test)]
    pub(crate) fn inject_io_failure(&mut self, count: usize, fault: fault_injection::IoFault) {
        self.successful_appends_before_failure = None;
        self.io_failure_after_appends = Some((count, fault));
    }

    fn append_recovery(&mut self, event: ThreadEvent) -> Result<(), ThreadStoreError> {
        self.append_scoped(None, None, None, event)
    }

    fn append_scoped(
        &mut self,
        session_id: Option<String>,
        turn_id: Option<u64>,
        step_id: Option<u64>,
        event: ThreadEvent,
    ) -> Result<(), ThreadStoreError> {
        let stage = match &event {
            ThreadEvent::WorldState { .. } => "world_state",
            ThreadEvent::WorldStateCompactionCheckpoint { .. } => {
                "world_state_compaction_checkpoint"
            }
            ThreadEvent::ThreadCreated { .. } => "thread_created",
            ThreadEvent::SkillsDiscoveryDirectory { .. } => "skills_discovery_directory",
            ThreadEvent::SkillContexts { .. } => "skill_contexts",
            ThreadEvent::SkillUserMessageSubmitted { .. } => "skill_user_message_submitted",
            ThreadEvent::ImageUserMessageSubmitted { .. } => "image_user_message_submitted",
            ThreadEvent::ImageCompactionCheckpoint { .. } => "image_compaction_checkpoint",
            ThreadEvent::InputCompactionCheckpoint { .. } => "input_compaction_checkpoint",
            ThreadEvent::SkillFunctionCallOutput { .. } => "skill_tool_output",
            ThreadEvent::SkillsCompactionCheckpoint { .. } => "skills_compaction_checkpoint",
            ThreadEvent::TurnStarted { .. } => "turn_started",
            ThreadEvent::ModelUsageRecorded { .. } => "model_usage_recorded",
            ThreadEvent::DownshiftUsageRecorded { .. } => "downshift_usage_recorded",
            ThreadEvent::CompactionUsageRecorded { .. } => "compaction_usage_recorded",
            ThreadEvent::PostCompactionUsageUnreported { .. } => "post_compaction_usage_unreported",
            ThreadEvent::UserMessage { .. } => "user_message",
            ThreadEvent::UserMessageSubmitted { .. } => "user_message_submitted",
            ThreadEvent::InputReplacement { .. } => "input_replacement",
            ThreadEvent::TurnRevised => return Err(ThreadStoreError::InvalidRecord),
            ThreadEvent::CollaborationMessage { .. } => "collaboration_message",
            ThreadEvent::PeerThreadMessage { .. } => "peer_thread_message",
            ThreadEvent::CommandActivity { .. } => "command_activity",
            ThreadEvent::CommandCompletions { .. } => "command_completions",
            ThreadEvent::FunctionCallBatch { .. } => "call_batch",
            ThreadEvent::FunctionCallOutput { .. } => "tool_output",
            ThreadEvent::AssistantMessage { .. } => "assistant_message",
            ThreadEvent::AssistantMessageCommitted { .. } => "assistant_message_committed",
            ThreadEvent::TurnCompleted { .. } => "turn_completed",
            ThreadEvent::TurnFailed { .. } => "turn_failed",
            ThreadEvent::TurnCancelled => "turn_cancelled",
            ThreadEvent::CallOutcomeUnknown { .. } => "unknown_call_recovery",
            ThreadEvent::Interrupted { .. } => "interrupted_recovery",
            ThreadEvent::CompactionCheckpoint { .. } => "compaction_checkpoint",
            ThreadEvent::CollaborationCompactionCheckpoint { .. } => {
                "collaboration_compaction_checkpoint"
            }
        };
        let span = tracing::info_span!(
            "thread_commit",
            thread_id = self.thread_id.as_str(),
            session_id = tracing::field::Empty,
            turn_id = tracing::field::Empty,
            step_id = tracing::field::Empty,
            sequence = self.next_sequence
        );
        if let Some(id) = &session_id {
            span.record("session_id", id.as_str());
        }
        if let Some(id) = turn_id {
            span.record("turn_id", id);
        }
        if let Some(id) = step_id {
            span.record("step_id", id);
        }
        let _entered = span.enter();
        let started = std::time::Instant::now();
        let result = self.append_record(session_id, turn_id, step_id, event);
        let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        match &result {
            Ok(()) => tracing::info!(event = "history_committed", stage, elapsed_ms),
            Err(error) => tracing::error!(
                event = "history_commit_failed",
                stage,
                elapsed_ms,
                reason = error.log_name()
            ),
        }
        result
    }

    fn append_record(
        &mut self,
        session_id: Option<String>,
        turn_id: Option<u64>,
        step_id: Option<u64>,
        event: ThreadEvent,
    ) -> Result<(), ThreadStoreError> {
        if matches!(&event, ThreadEvent::WorldState { .. })
            && self.active_turn.as_ref().is_none_or(|(session, turn)| {
                session_id.as_deref() != Some(session.as_str()) || turn_id != Some(*turn)
            })
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        images::validate_event(&event)?;
        if let ThreadEvent::ImageUserMessageSubmitted {
            image_attachments, ..
        } = &event
        {
            for reference in image_attachments {
                images::read_blob(&self.path, reference)?;
            }
        }
        let active_usage_scope = self.active_turn.as_ref().is_some_and(|(session, turn)| {
            session_id.as_deref() == Some(session.as_str()) && turn_id == Some(*turn)
        });
        if let Some(observation) = event.post_compaction_observation()
            && (!active_usage_scope
                || step_id.is_none_or(|step| step == 0)
                || Some(observation.checkpoint_sequence) != self.pending_compaction_observation)
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let usage_key = if let Some((sample, source)) = event.usage_sample() {
            if !matches!(source, UsageSource::Ordinary) && !active_usage_scope {
                return Err(ThreadStoreError::InvalidRecord);
            }
            let key = usage_identity(session_id.as_deref(), turn_id, step_id, sample, source)?;
            if self.usage_samples.contains(&key) {
                return Err(ThreadStoreError::InvalidRecord);
            }
            Some(key)
        } else {
            None
        };
        if let ThreadEvent::CommandCompletions { commands } = &event
            && (!active_usage_scope
                || step_id.is_some()
                || !crate::command_activity::valid_delivery(
                    commands,
                    &self.thread_id,
                    session_id.as_deref(),
                ))
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if let ThreadEvent::PeerThreadMessage { input, historical } = &event
            && (!active_usage_scope
                || *historical
                || self.subagent_origin.is_some()
                || self.sampled_models.active_peer
                || step_id.is_some()
                || !input.is_valid()
                || input.source_thread_id() == self.thread_id)
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if matches!(&event, ThreadEvent::CollaborationMessage { message } if !message.is_valid()) {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if matches!(&event, ThreadEvent::UserMessageSubmitted { input_id, .. } | ThreadEvent::SkillUserMessageSubmitted { input_id, .. } if input_id.trim().is_empty())
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        match &event {
            ThreadEvent::SkillContexts { contexts } => {
                let mut ids = HashSet::new();
                if contexts.is_empty()
                    || contexts.iter().any(|c| {
                        !c.usage.is_valid() || c.content.is_empty() || !ids.insert(&c.usage.id)
                    })
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
            }
            ThreadEvent::SkillFunctionCallOutput { usage, .. } if !usage.is_valid() => {
                return Err(ThreadStoreError::InvalidRecord);
            }
            ThreadEvent::SkillFunctionCallOutput {
                approval: Some(approval),
                ..
            }
            | ThreadEvent::FunctionCallOutput {
                approval: Some(approval),
                ..
            } if !approval.is_valid() => {
                return Err(ThreadStoreError::InvalidRecord);
            }
            ThreadEvent::WorldState { update } => {
                ensure_world_state_update(
                    latest_world_state(&self.restored_history).as_ref(),
                    update,
                )?;
            }
            ThreadEvent::WorldStateCompactionCheckpoint { world_state, .. }
                if !world_state.full_update().is_valid() =>
            {
                return Err(ThreadStoreError::InvalidRecord);
            }
            ThreadEvent::WorldStateCompactionCheckpoint {
                skill_usage,
                pending_collaboration,
                ..
            }
            | ThreadEvent::InputCompactionCheckpoint {
                skill_usage,
                pending_collaboration,
                ..
            }
            | ThreadEvent::SkillsCompactionCheckpoint {
                skill_usage,
                pending_collaboration,
                ..
            } => {
                let mut ids = HashSet::new();
                if !skill_usage.is_valid()
                    || pending_collaboration
                        .iter()
                        .any(|m| !m.is_valid() || !ids.insert(&m.id))
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
            }
            _ => {}
        }
        #[cfg(test)]
        if let Some(remaining) = self.successful_appends_before_failure.as_mut() {
            if *remaining == 0 {
                return Err(ThreadStoreError::Io(ErrorKind::Other));
            }
            *remaining -= 1;
        }
        let record = ThreadRecord {
            schema_version: if self.subagent_origin.is_some() {
                SUBAGENT_SCHEMA_VERSION
            } else {
                THREAD_SCHEMA_VERSION
            },
            sequence: self.next_sequence,
            thread_id: self.thread_id.clone(),
            session_id,
            turn_id,
            step_id,
            event,
        };
        let mut encoded =
            serde_json::to_vec(&record).map_err(|_| ThreadStoreError::InvalidRecord)?;
        encoded.push(b'\n');
        let mut writer = self
            .writer
            .take()
            .ok_or(ThreadStoreError::Io(ErrorKind::BrokenPipe))?;
        #[cfg(test)]
        if let Some((remaining, fault)) = self.io_failure_after_appends.as_mut() {
            if *remaining == 0 {
                writer.get_ref().inject(*fault);
                self.io_failure_after_appends = None;
            } else {
                *remaining -= 1;
            }
        }
        let result = (|| {
            writer
                .write_all(&encoded)
                .map_err(|error| ThreadStoreError::Io(error.kind()))?;
            writer
                .flush()
                .map_err(|error| ThreadStoreError::Io(error.kind()))?;
            writer
                .get_ref()
                .sync_data()
                .map_err(|error| ThreadStoreError::Io(error.kind()))
        })();
        if let Err(error) = result {
            // BufWriter::drop would retry any buffered suffix after a short write.
            // Preserve only bytes already written; recovery owns the on-disk tail.
            let (_file, _unwritten) = writer.into_parts();
            return Err(error);
        }
        self.read_handle.publish(encoded.len() as u64);
        self.writer = Some(writer);
        self.next_sequence += 1;
        self.sampled_models.record(&record);
        match &record.event {
            ThreadEvent::TurnStarted { .. } | ThreadEvent::InputReplacement { .. } => {
                self.active_turn = record.session_id.clone().zip(record.turn_id);
            }
            ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::Interrupted { .. } => self.active_turn = None,
            ThreadEvent::WorldState { update } => {
                self.restored_history.append_world_state(update.clone())
            }
            _ => {}
        }
        update_pending_compaction_observation(&mut self.pending_compaction_observation, &record);
        if let Some((sample, source)) = record.event.usage_sample() {
            if !matches!(source, UsageSource::Compaction(_)) {
                self.usage_snapshot.record(sample.clone());
            }
            self.usage_samples
                .insert(usage_key.expect("usage record has a validated identity"));
        }
        if matches!(
            &record.event,
            ThreadEvent::WorldStateCompactionCheckpoint {
                model_context: Some(_),
                ..
            } | ThreadEvent::CompactionCheckpoint {
                model_context: Some(_),
                ..
            } | ThreadEvent::SkillsCompactionCheckpoint {
                model_context: Some(_),
                ..
            } | ThreadEvent::InputCompactionCheckpoint {
                model_context: Some(_),
                ..
            } | ThreadEvent::ImageCompactionCheckpoint {
                model_context: Some(ModelContextTransition::NewContext),
                ..
            } | ThreadEvent::CollaborationCompactionCheckpoint {
                model_context: Some(_),
                ..
            }
        ) {
            self.responses_state_seen = false;
        }
        if matches!(&record.event, ThreadEvent::FunctionCallBatch { assistant_state, .. } | ThreadEvent::AssistantMessage { assistant_state, .. } | ThreadEvent::AssistantMessageCommitted { assistant_state, .. } if assistant_state.responses.is_some())
        {
            self.responses_state_seen = true;
        }
        Ok(())
    }
}

fn responses_state_seen(records: &[ThreadRecord]) -> bool {
    records
        .iter()
        .fold(false, |seen, record| match &record.event {
            ThreadEvent::WorldStateCompactionCheckpoint {
                model_context: Some(_),
                ..
            }
            | ThreadEvent::CompactionCheckpoint {
                model_context: Some(_),
                ..
            }
            | ThreadEvent::InputCompactionCheckpoint {
                model_context: Some(_),
                ..
            }
            | ThreadEvent::ImageCompactionCheckpoint {
                model_context: Some(ModelContextTransition::NewContext),
                ..
            }
            | ThreadEvent::SkillsCompactionCheckpoint {
                model_context: Some(_),
                ..
            }
            | ThreadEvent::CollaborationCompactionCheckpoint {
                model_context: Some(_),
                ..
            } => false,
            ThreadEvent::FunctionCallBatch {
                assistant_state, ..
            }
            | ThreadEvent::AssistantMessage {
                assistant_state, ..
            }
            | ThreadEvent::AssistantMessageCommitted {
                assistant_state, ..
            } if assistant_state.responses.is_some() => true,
            _ => seen,
        })
}

#[derive(Debug, Hash, PartialEq, Eq)]
enum UsagePosition {
    Step(u64),
    Downshift,
    Compaction(Option<u64>),
}

#[derive(Clone, Copy)]
enum UsageSource<'a> {
    Ordinary,
    Downshift(Option<&'a CompactionUsageContext>),
    Compaction(&'a CompactionUsageContext),
}

type UsageKey = (String, u64, UsagePosition);

fn usage_identity(
    session_id: Option<&str>,
    turn_id: Option<u64>,
    step_id: Option<u64>,
    sample: &UsageSample,
    source: UsageSource<'_>,
) -> Result<UsageKey, ThreadStoreError> {
    let session = session_id
        .filter(|id| !id.trim().is_empty())
        .ok_or(ThreadStoreError::InvalidRecord)?;
    let turn = turn_id
        .filter(|id| *id > 0)
        .ok_or(ThreadStoreError::InvalidRecord)?;
    let position = match (source, step_id) {
        (UsageSource::Ordinary, Some(step)) if step > 0 => UsagePosition::Step(step),
        (UsageSource::Downshift(context), None)
            if sample.model.is_some()
                && context.is_none_or(|c| {
                    c.purpose == CompactionPurpose::Downshift
                        && c.attempt == 1
                        && c.after_step.is_none()
                        && c.compactor_capacity_input_tokens.is_some()
                }) =>
        {
            UsagePosition::Downshift
        }
        (UsageSource::Compaction(context), None)
            if context.attempt > 0
                && match (context.purpose, context.after_step) {
                    (CompactionPurpose::Automatic, Some(step)) => step > 0,
                    (CompactionPurpose::Manual, None) => true,
                    _ => false,
                } =>
        {
            UsagePosition::Compaction(context.after_step)
        }
        _ => return Err(ThreadStoreError::InvalidRecord),
    };
    if sample
        .model
        .as_ref()
        .is_some_and(|model| model.service.trim().is_empty() || model.model.trim().is_empty())
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok((session.to_owned(), turn, position))
}

fn update_pending_compaction_observation(pending: &mut Option<u64>, record: &ThreadRecord) {
    if record.event.is_compaction_checkpoint() {
        *pending = Some(record.sequence);
    } else if record.event.post_compaction_observation().is_some()
        || matches!(
            record.event,
            ThreadEvent::ModelUsageRecorded { .. }
                | ThreadEvent::FunctionCallBatch { .. }
                | ThreadEvent::AssistantMessage { .. }
                | ThreadEvent::AssistantMessageCommitted { .. }
        )
    {
        // A legacy ordinary usage record also proves the checkpoint already
        // had an accepted sample; upgrading must not attribute a later sample.
        *pending = None;
    }
}

fn pending_compaction_observation(
    records: &[ThreadRecord],
) -> Result<Option<u64>, ThreadStoreError> {
    let mut pending = None;
    let mut active_turn = None;
    for record in records {
        match &record.event {
            ThreadEvent::TurnStarted { .. } | ThreadEvent::InputReplacement { .. } => {
                active_turn = record.session_id.as_deref().zip(record.turn_id);
            }
            ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::Interrupted { .. } => active_turn = None,
            _ => {}
        }
        if let Some(observation) = record.event.post_compaction_observation()
            && (Some(observation.checkpoint_sequence) != pending
                || record.step_id.is_none_or(|step| step == 0)
                || active_turn.is_none()
                || active_turn != record.session_id.as_deref().zip(record.turn_id))
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        update_pending_compaction_observation(&mut pending, record);
    }
    Ok(pending)
}

fn restore_usage(
    records: &[ThreadRecord],
) -> Result<(UsageSnapshot, HashSet<UsageKey>), ThreadStoreError> {
    let mut snapshot = UsageSnapshot::default();
    snapshot.history_incomplete = !matches!(
        records.first().map(|r| &r.event),
        Some(ThreadEvent::ThreadCreated {
            usage_tracking: true,
            ..
        })
    );
    let mut samples = HashSet::new();
    for record in records {
        if let Some(observation) = record.event.post_compaction_observation()
            && (observation.checkpoint_sequence >= record.sequence
                || records
                    .get(observation.checkpoint_sequence.saturating_sub(1) as usize)
                    .is_none_or(|cp| {
                        cp.sequence != observation.checkpoint_sequence
                            || !cp.event.is_compaction_checkpoint()
                    }))
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if let Some((sample, source)) = record.event.usage_sample() {
            let key = usage_identity(
                record.session_id.as_deref(),
                record.turn_id,
                record.step_id,
                sample,
                source,
            )?;
            if !samples.insert(key) {
                return Err(ThreadStoreError::InvalidRecord);
            }
            if !matches!(source, UsageSource::Compaction(_)) {
                snapshot.record(sample.clone());
            }
        }
    }
    Ok((snapshot, samples))
}

fn header_origin(records: &[ThreadRecord]) -> Option<&SubagentOrigin> {
    match &records.first()?.event {
        ThreadEvent::ThreadCreated {
            subagent_origin, ..
        } => subagent_origin.as_ref(),
        _ => None,
    }
}

fn validate_thread_header(
    records: &[ThreadRecord],
    path: &Path,
) -> Result<(String, RepositoryBinding), ThreadStoreError> {
    let first = records
        .first()
        .ok_or(ThreadStoreError::MissingThreadCreated)?;
    if first.thread_id.trim().is_empty() {
        return Err(ThreadStoreError::EmptyThreadId);
    }
    let ThreadEvent::ThreadCreated {
        repository_root,
        subagent_origin,
        fork_origin,
        ..
    } = &first.event
    else {
        return Err(ThreadStoreError::MissingThreadCreated);
    };
    if (first.schema_version == SUBAGENT_SCHEMA_VERSION) != subagent_origin.is_some() {
        return Err(ThreadStoreError::InvalidRecord);
    }
    if let Some(origin) = subagent_origin {
        origin
            .validate()
            .map_err(|_| ThreadStoreError::InvalidRecord)?;
        if origin.parent_thread_id() == first.thread_id {
            return Err(ThreadStoreError::InvalidRecord);
        }
    }
    if let Some(origin) = fork_origin
        && (subagent_origin.is_some()
            || origin.thread_id == first.thread_id
            || !crate::conversation_catalog::valid_thread_id(&origin.thread_id)
            || origin.cutoff < 2)
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let repository =
        RepositoryBinding::new(repository_root).map_err(ThreadStoreError::RepositoryUnavailable)?;
    if repository.root() != repository_root {
        return Err(ThreadStoreError::RepositoryMismatch);
    }
    ensure_state_outside_repository(path, &repository, true)?;
    Ok((first.thread_id.clone(), repository))
}

pub(crate) fn acquire_thread_lock(path: &Path) -> Result<File, ThreadStoreError> {
    let lock_path = thread_lock_path(path);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|error| ThreadStoreError::Io(error.kind()))?;
    file.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => ThreadStoreError::ThreadAlreadyActive,
        TryLockError::Error(error) => ThreadStoreError::Io(error.kind()),
    })?;
    Ok(file)
}

pub(crate) fn thread_lock_path(path: &Path) -> PathBuf {
    let mut lock_path = path.as_os_str().to_os_string();
    lock_path.push(".lock");
    PathBuf::from(lock_path)
}

/// Non-blocking probe for whether another process currently holds the exclusive
/// writer lock for `path`. Does not acquire a writer lease.
pub fn is_thread_occupied(path: &Path) -> bool {
    let lock_path = thread_lock_path(path);
    let Ok(metadata) = fs::symlink_metadata(&lock_path) else {
        return false;
    };
    if !metadata.file_type().is_file() {
        return false;
    }
    let Ok(file) = File::open(&lock_path) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

fn ensure_state_outside_repository(
    path: &Path,
    repository: &RepositoryBinding,
    state_exists: bool,
) -> Result<(), ThreadStoreError> {
    let candidate = if state_exists {
        fs::canonicalize(path).map_err(|error| ThreadStoreError::Io(error.kind()))?
    } else {
        let parent = path.parent().filter(|value| !value.as_os_str().is_empty());
        let parent = fs::canonicalize(parent.unwrap_or_else(|| Path::new(".")))
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let file_name = path.file_name().ok_or(ThreadStoreError::InvalidRecord)?;
        parent.join(file_name)
    };
    if candidate.starts_with(repository.root()) {
        return Err(ThreadStoreError::StateInsideRepository);
    }
    Ok(())
}

fn valid_working_model_selection(selection: &SavedModelIdentity) -> bool {
    let valid = |value: &str| {
        !value.trim().is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
    };
    [
        selection.profile_name.as_str(),
        selection.service_id.as_str(),
        selection.model.as_str(),
    ]
    .into_iter()
    .all(valid)
        && selection.reasoning.effort().is_none_or(valid)
}

fn sampled_model_projection(records: &[ThreadRecord]) -> SampledModelProjection {
    let mut projection = SampledModelProjection::default();
    for record in records {
        projection.record(record);
    }
    projection
}

fn parse_records(content: &[u8]) -> Result<(Vec<ThreadRecord>, usize), ThreadStoreError> {
    let valid_length = content
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1);
    let complete = std::str::from_utf8(&content[..valid_length])
        .map_err(|_| ThreadStoreError::InvalidRecord)?;
    let mut records = Vec::new();
    let mut thread_id: Option<String> = None;
    for (expected_sequence, line) in (1_u64..).zip(complete.lines()) {
        if line.trim().is_empty() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let record: ThreadRecord =
            serde_json::from_str(line).map_err(|_| ThreadStoreError::InvalidRecord)?;
        if !matches!(
            record.schema_version,
            THREAD_SCHEMA_VERSION | SUBAGENT_SCHEMA_VERSION
        ) {
            return Err(ThreadStoreError::UnsupportedSchema(record.schema_version));
        }
        if records
            .first()
            .is_some_and(|first: &ThreadRecord| first.schema_version != record.schema_version)
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if record.sequence != expected_sequence {
            return Err(ThreadStoreError::InvalidSequence {
                expected: expected_sequence,
                actual: record.sequence,
            });
        }
        if let Some(expected_thread_id) = thread_id.as_deref() {
            if record.thread_id != expected_thread_id {
                return Err(ThreadStoreError::ThreadMismatch);
            }
        } else {
            thread_id = Some(record.thread_id.clone());
        }
        records.push(record);
    }
    Ok((records, valid_length))
}

#[derive(Debug)]
struct IncompleteTurnRepair {
    session_id: String,
    turn_id: u64,
    unresolved_call_ids: Vec<u64>,
}

fn find_incomplete_turn(
    records: &[ThreadRecord],
) -> Result<Option<IncompleteTurnRepair>, ThreadStoreError> {
    let mut active_turn: Option<(String, u64)> = None;
    let mut pending = Vec::new();
    let mut repair_started = false;

    for record in records {
        match &record.event {
            ThreadEvent::TurnStarted { .. } => {
                if active_turn.is_some() {
                    return Err(ThreadStoreError::IncompleteTurn);
                }
                let session_id = record
                    .session_id
                    .clone()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let turn_id = record.turn_id.ok_or(ThreadStoreError::InvalidRecord)?;
                active_turn = Some((session_id, turn_id));
                pending.clear();
                repair_started = false;
            }
            ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::TurnRevised => {
                if repair_started {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                ensure_active_scope(record, active_turn.as_ref())?;
                active_turn = None;
                pending.clear();
            }
            ThreadEvent::CallOutcomeUnknown {
                interrupted_session_id,
                interrupted_turn_id,
                ..
            } => {
                ensure_recovery_scope(
                    record,
                    active_turn.as_ref(),
                    interrupted_session_id,
                    *interrupted_turn_id,
                )?;
                repair_started = true;
                pending.push(record.clone());
            }
            ThreadEvent::Interrupted {
                interrupted_session_id,
                interrupted_turn_id,
            } => {
                ensure_recovery_scope(
                    record,
                    active_turn.as_ref(),
                    interrupted_session_id,
                    *interrupted_turn_id,
                )?;
                active_turn = None;
                pending.clear();
                repair_started = false;
            }
            ThreadEvent::InputCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                ..
            }
            | ThreadEvent::ImageCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                ..
            }
            | ThreadEvent::WorldStateCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                ..
            }
            | ThreadEvent::CompactionCheckpoint {
                compacted_through_sequence,
                summary,
                ..
            }
            | ThreadEvent::SkillsCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                ..
            }
            | ThreadEvent::CollaborationCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                ..
            } => {
                if repair_started {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                ensure_valid_checkpoint(record, *compacted_through_sequence, summary)?;
                pending.clear();
            }
            ThreadEvent::SkillsDiscoveryDirectory { directory } => {
                if !directory.is_absolute()
                    || record.session_id.is_some()
                    || record.turn_id.is_some()
                    || active_turn.is_some()
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
            }
            ThreadEvent::CommandActivity { .. } => {}
            ThreadEvent::ThreadCreated { .. } => return Err(ThreadStoreError::InvalidRecord),
            _ => {
                if repair_started {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                ensure_active_scope(record, active_turn.as_ref())?;
                pending.push(record.clone());
            }
        }
    }

    let Some((session_id, turn_id)) = active_turn else {
        return Ok(None);
    };
    let unresolved_call_ids = unresolved_call_ids(&pending, &session_id, turn_id)?;
    Ok(Some(IncompleteTurnRepair {
        session_id,
        turn_id,
        unresolved_call_ids,
    }))
}

fn unresolved_call_ids(
    records: &[ThreadRecord],
    session_id: &str,
    turn_id: u64,
) -> Result<Vec<u64>, ThreadStoreError> {
    let mut call_order = Vec::new();
    let mut calls = HashSet::new();
    let mut resolved = HashSet::new();
    for record in records {
        match &record.event {
            ThreadEvent::FunctionCallBatch { calls: batch, .. } => {
                for call in batch {
                    if !calls.insert(call.call_id) {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    call_order.push(call.call_id);
                }
            }
            ThreadEvent::FunctionCallOutput { call_id, .. }
            | ThreadEvent::SkillFunctionCallOutput { call_id, .. } => {
                if !calls.contains(call_id) || !resolved.insert(*call_id) {
                    return Err(ThreadStoreError::InvalidRecord);
                }
            }
            ThreadEvent::CallOutcomeUnknown {
                interrupted_session_id,
                interrupted_turn_id,
                call_id,
            } => {
                if interrupted_session_id != session_id
                    || *interrupted_turn_id != turn_id
                    || !calls.contains(call_id)
                    || !resolved.insert(*call_id)
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
            }
            ThreadEvent::WorldState { .. }
            | ThreadEvent::UserMessage { .. }
            | ThreadEvent::ModelUsageRecorded { .. }
            | ThreadEvent::DownshiftUsageRecorded { .. }
            | ThreadEvent::CompactionUsageRecorded { .. }
            | ThreadEvent::PostCompactionUsageUnreported { .. }
            | ThreadEvent::SkillContexts { .. }
            | ThreadEvent::SkillUserMessageSubmitted { .. }
            | ThreadEvent::ImageUserMessageSubmitted { .. }
            | ThreadEvent::UserMessageSubmitted { .. }
            | ThreadEvent::CollaborationMessage { .. }
            | ThreadEvent::PeerThreadMessage { .. }
            | ThreadEvent::CommandCompletions { .. }
            | ThreadEvent::CommandActivity { .. }
            | ThreadEvent::AssistantMessage { .. }
            | ThreadEvent::AssistantMessageCommitted { .. } => {}
            ThreadEvent::TurnStarted { .. }
            | ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::TurnRevised
            | ThreadEvent::InputReplacement { .. }
            | ThreadEvent::Interrupted { .. }
            | ThreadEvent::SkillsDiscoveryDirectory { .. }
            | ThreadEvent::SkillsCompactionCheckpoint { .. }
            | ThreadEvent::InputCompactionCheckpoint { .. }
            | ThreadEvent::ImageCompactionCheckpoint { .. }
            | ThreadEvent::WorldStateCompactionCheckpoint { .. }
            | ThreadEvent::CompactionCheckpoint { .. }
            | ThreadEvent::CollaborationCompactionCheckpoint { .. }
            | ThreadEvent::ThreadCreated { .. } => return Err(ThreadStoreError::InvalidRecord),
        }
    }
    Ok(call_order
        .into_iter()
        .filter(|call_id| !resolved.contains(call_id))
        .collect())
}

fn extend_with_repair_records(
    records: &mut Vec<ThreadRecord>,
    thread_id: &str,
    repair: &IncompleteTurnRepair,
) {
    let schema_version = records
        .first()
        .map_or(THREAD_SCHEMA_VERSION, |record| record.schema_version);
    for call_id in &repair.unresolved_call_ids {
        records.push(ThreadRecord {
            schema_version,
            sequence: records.len() as u64 + 1,
            thread_id: thread_id.to_owned(),
            session_id: None,
            turn_id: None,
            step_id: None,
            event: ThreadEvent::CallOutcomeUnknown {
                interrupted_session_id: repair.session_id.clone(),
                interrupted_turn_id: repair.turn_id,
                call_id: *call_id,
            },
        });
    }
    records.push(ThreadRecord {
        schema_version,
        sequence: records.len() as u64 + 1,
        thread_id: thread_id.to_owned(),
        session_id: None,
        turn_id: None,
        step_id: None,
        event: ThreadEvent::Interrupted {
            interrupted_session_id: repair.session_id.clone(),
            interrupted_turn_id: repair.turn_id,
        },
    });
}

impl ThreadStoreError {
    fn log_name(&self) -> &'static str {
        match self {
            Self::AlreadyExists => "already_exists",
            Self::NotFound => "not_found",
            Self::EmptyThreadId => "empty_thread_id",
            Self::Io(_) => "io",
            Self::InvalidRecord => "invalid_record",
            Self::UnsupportedSchema(_) => "unsupported_schema",
            Self::InvalidSequence { .. } => "invalid_sequence",
            Self::MissingThreadCreated => "missing_header",
            Self::ThreadMismatch => "thread_mismatch",
            Self::RepositoryUnavailable(_) => "repository_unavailable",
            Self::RepositoryMismatch => "repository_mismatch",
            Self::StateInsideRepository => "state_inside_repository",
            Self::ThreadAlreadyActive => "thread_active",
            Self::ThreadArchived => "thread_archived",
            Self::InvalidArchiveState => "invalid_archive_state",
            Self::IncompleteTurn => "incomplete_turn",
            Self::EmptyCompactionSummary => "empty_summary",
            Self::ResponsesCompactionUnsupported => "unsupported_compaction",
            Self::InvalidHistory(_) => "invalid_history",
        }
    }
}

fn latest_world_state(history: &InMemoryHistory) -> Option<WorldStateSnapshot> {
    history
        .entries()
        .iter()
        .rev()
        .find_map(|entry| match entry {
            crate::history::HistoryEntry::WorldState(update) => Some(update.snapshot.clone()),
            _ => None,
        })
}

fn ensure_world_state_update(
    previous: Option<&WorldStateSnapshot>,
    update: &WorldStateUpdate,
) -> Result<(), ThreadStoreError> {
    let previous_rule = previous.and_then(|state| state.project_rules.as_ref());
    let next_rule = update.snapshot.project_rules.as_ref();
    let rule_order_valid = match (previous_rule, next_rule) {
        (None, None) => true,
        (None, Some(next)) => next.epoch == 1,
        (Some(_), None) => false, // Withdrawals remain typed versions, not silent omission.
        (Some(previous), Some(next)) => {
            (next.epoch == previous.epoch && next.projection_scope == previous.projection_scope)
                || previous.epoch.checked_add(1) == Some(next.epoch)
        }
    };
    let existing_tool_prefix_changed = previous.is_some_and(|state| {
        state.tool_prefix.is_some() && state.tool_prefix != update.snapshot.tool_prefix
    });
    if !rule_order_valid
        || !update.is_valid()
        || existing_tool_prefix_changed != update.tool_prefix_rebased
        || update.snapshot.update_from(previous).as_ref() != Some(update)
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(())
}

#[cfg(test)]
mod direct_mcp_prefix_tests {
    use super::*;
    use crate::world_state::WorldStateToolDeclaration;

    fn spec(name: &str, description: &str) -> crate::ToolSpec {
        crate::ToolSpec::new(name, description, serde_json::json!({"type":"object"}))
    }

    #[test]
    fn direct_mcp_rebase_keeps_order_and_requires_exact_ledger_marker() {
        let base = WorldStateSnapshot {
            tool_prefix: Some(
                [
                    spec("read_file", "read"),
                    spec("mcp__fixture__existing", "old schema"),
                    spec("apply_patch", "write"),
                    spec("mcp__fixture__retired", "retired"),
                ]
                .iter()
                .map(WorldStateToolDeclaration::from_spec)
                .collect(),
            ),
            ..Default::default()
        };
        let mut next = base.clone();
        next.refresh_direct_mcp_prefix(&[
            spec(
                "apply_patch",
                "changed non-MCP must not enter this baseline",
            ),
            spec("mcp__fixture__added", "new tool"),
            spec("mcp__fixture__existing", "new schema"),
        ]);
        let prefix = next.tool_prefix.as_ref().unwrap();
        let projected: Vec<_> = prefix
            .iter()
            .map(|tool| (tool.name.as_str(), tool.description.as_str()))
            .collect();
        assert_eq!(
            projected,
            [
                ("read_file", "read"),
                ("mcp__fixture__existing", "new schema"),
                ("apply_patch", "write"),
                ("mcp__fixture__added", "new tool"),
            ]
        );

        let update = next.update_from(Some(&base)).unwrap();
        assert!(update.tool_prefix_rebased);
        assert!(ensure_world_state_update(Some(&base), &update).is_ok());
        assert_eq!(next.update_from(Some(&next)), None);
        let wire = serde_json::to_value(&update).unwrap();
        assert_eq!(wire["tool_prefix_rebased"], true);
        assert!(
            serde_json::to_value(base.full_update())
                .unwrap()
                .get("tool_prefix_rebased")
                .is_none()
        );

        let mut missing = update.clone();
        missing.tool_prefix_rebased = false;
        assert!(ensure_world_state_update(Some(&base), &missing).is_err());

        let mut fabricated = next.full_update();
        fabricated.tool_prefix_rebased = true;
        assert!(ensure_world_state_update(None, &fabricated).is_err());
        assert!(ensure_world_state_update(Some(&next), &fabricated).is_err());

        let mut changed_static = update.clone();
        changed_static
            .snapshot
            .tool_prefix
            .as_mut()
            .unwrap()
            .swap(0, 2);
        assert!(ensure_world_state_update(Some(&base), &changed_static).is_err());

        let mut changed_placement = update.clone();
        changed_placement
            .snapshot
            .tool_prefix
            .as_mut()
            .unwrap()
            .swap(1, 3);
        assert!(ensure_world_state_update(Some(&base), &changed_placement).is_err());

        let mut native = update.clone();
        native.snapshot.tool_catalog = Some(vec![]);
        assert!(ensure_world_state_update(Some(&base), &native).is_err());

        let mut hybrid = update.clone();
        hybrid.snapshot.tool_prefix_replacements_blocked = true;
        assert!(ensure_world_state_update(Some(&base), &hybrid).is_err());

        let mut dispatcher = update;
        dispatcher.snapshot.tool_prefix.as_mut().unwrap().push(
            WorldStateToolDeclaration::from_spec(&crate::tools::mcp_dispatch_specification()),
        );
        assert!(ensure_world_state_update(Some(&base), &dispatcher).is_err());
    }
}

#[cfg(test)]
mod task_kind_tests {
    use super::*;

    fn record(event: serde_json::Value, sequence: u64) -> ThreadRecord {
        let mut value = serde_json::json!({
            "schema_version": THREAD_SCHEMA_VERSION,
            "sequence": sequence,
            "thread_id": "thread",
            "session_id": "session",
            "turn_id": 1,
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(event.as_object().unwrap().clone());
        let mut record: ThreadRecord = serde_json::from_value(value).unwrap();
        // Recovery events are outside a live session scope; their target is in
        // the interrupted_* fields, exactly as append_recovery writes them.
        if matches!(record.event, ThreadEvent::Interrupted { .. }) {
            record.session_id = None;
            record.turn_id = None;
        }
        record
    }

    #[test]
    fn legacy_regular_turn_wire_stays_unchanged_and_compact_is_explicit() {
        for kind in [None, Some("regular"), Some("compact")] {
            let mut event = serde_json::json!({"event": "turn_started"});
            if let Some(kind) = kind {
                event["task_kind"] = kind.into();
            }
            let start = record(event, 1);
            let expected = if kind == Some("compact") {
                crate::TaskKind::Compact
            } else {
                crate::TaskKind::Regular
            };
            assert!(
                matches!(start.event, ThreadEvent::TurnStarted { task_kind, .. } if task_kind == expected)
            );
            let wire = serde_json::to_value(&start).unwrap();
            if expected == crate::TaskKind::Regular {
                assert!(wire.get("task_kind").is_none());
            } else {
                assert_eq!(wire["task_kind"], "compact");
            }
            let (parsed, _) = parse_records(format!("{}\n", wire).as_bytes()).unwrap();
            assert!(
                matches!(parsed[0].event, ThreadEvent::TurnStarted { task_kind, .. } if task_kind == expected)
            );
        }
    }

    #[test]
    fn unknown_or_malformed_task_kind_is_rejected_by_log_parser() {
        for kind in [
            serde_json::json!("future"),
            serde_json::json!(null),
            serde_json::json!(7),
        ] {
            let value = serde_json::json!({"schema_version": THREAD_SCHEMA_VERSION, "sequence": 1, "thread_id": "thread", "event": "turn_started", "task_kind": kind});
            assert!(matches!(
                parse_records(format!("{}\n", value).as_bytes()),
                Err(ThreadStoreError::InvalidRecord)
            ));
        }
    }

    #[test]
    fn compact_classification_survives_terminal_and_interruption_projection() {
        for terminal in [
            serde_json::json!({"event": "turn_completed"}),
            serde_json::json!({"event": "turn_failed", "kind": "model"}),
            serde_json::json!({"event": "turn_cancelled"}),
            serde_json::json!({"event": "interrupted", "interrupted_session_id": "session", "interrupted_turn_id": 1}),
        ] {
            let records = vec![
                record(
                    serde_json::json!({"event": "turn_started", "task_kind": "compact"}),
                    1,
                ),
                record(terminal, 2),
            ];
            assert!(find_incomplete_turn(&records).unwrap().is_none());
            let (history, _) = projection::restore_history(&records, None).unwrap();
            assert!(history.entries().is_empty());
            assert!(
                project_display_history(&records)
                    .iter()
                    .any(|entry| matches!(
                        entry,
                        ThreadDisplayEntry::TurnStarted {
                            task_kind: crate::TaskKind::Compact,
                            ..
                        }
                    ))
            );
        }
        let records = vec![record(
            serde_json::json!({"event": "turn_started", "task_kind": "compact"}),
            1,
        )];
        let repair = find_incomplete_turn(&records).unwrap().unwrap();
        assert_eq!((repair.session_id.as_str(), repair.turn_id), ("session", 1));
        assert!(matches!(
            projection::restore_history(&records, None),
            Err(ThreadStoreError::IncompleteTurn)
        ));
    }

    #[test]
    fn checkpoint_recovery_preserves_summary_without_reclassifying_regular_tasks() {
        for task_kind in [crate::TaskKind::Regular, crate::TaskKind::Compact] {
            let start = record(
                serde_json::json!({"event": "turn_started", "task_kind": task_kind}),
                1,
            );
            let mut checkpoint = record(
                serde_json::json!({"event": "compaction_checkpoint", "compacted_through_sequence": 1, "summary": "saved summary"}),
                2,
            );
            checkpoint.session_id = None;
            checkpoint.turn_id = None;
            let records = vec![
                start,
                checkpoint,
                record(
                    serde_json::json!({"event": "interrupted", "interrupted_session_id": "session", "interrupted_turn_id": 1}),
                    3,
                ),
            ];
            assert!(find_incomplete_turn(&records).unwrap().is_none());
            let (history, _) = projection::restore_history(&records, None).unwrap();
            assert!(
                matches!(history.entries(), [crate::history::HistoryEntry::CompactionSummary(summary)] if summary == "saved summary")
            );
            let display = project_display_history(&records);
            assert!(display.iter().any(|entry| matches!(entry, ThreadDisplayEntry::TurnStarted { task_kind: kind, .. } if *kind == task_kind)));
            assert!(display.iter().any(|entry| matches!(
                entry,
                ThreadDisplayEntry::CompactionCheckpoint { sequence: 2 }
            )));
            assert!(
                display
                    .iter()
                    .any(|entry| matches!(entry, ThreadDisplayEntry::Interrupted))
            );
            assert!(
                !display
                    .iter()
                    .any(|entry| matches!(entry, ThreadDisplayEntry::AssistantMessage { .. }))
            );
        }
    }
}
