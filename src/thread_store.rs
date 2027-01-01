#[cfg(test)]
mod approval_tests;
mod compaction_provenance;
#[cfg(test)]
mod compatibility_tests;
pub(crate) use compaction_provenance::{CompactionInputRef, CompactionUserInputs};
pub(crate) mod compaction_window;
pub(crate) use compaction_window::{CompactionToolWindow, CompactionToolWindowRef};
mod edit;
mod file_io;
pub(crate) use edit::PreparedEdit;
pub use file_io::is_thread_occupied;
use file_io::{StoreFile, ensure_state_outside_repository};
pub(crate) use file_io::{acquire_thread_lock, thread_lock_path};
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
mod record;
pub(crate) use record::{PersistedCall, PreservedImageInput, ThreadEvent};
use record::{ThreadRecord, parse_records};
mod recovery;
use recovery::{extend_with_repair_records, find_incomplete_turn};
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
use std::fs::{self, File, OpenOptions};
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
    #[serde(other)]
    Unknown,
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
    compaction_read_cache: std::sync::Mutex<Option<(u64, Arc<[ThreadRecord]>)>>,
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
    /// A newer or damaged historical record was skipped; original bytes remain auditable.
    CompatibilityWarning {
        line: u64,
    },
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

// One replacement can retain the live input from pre-sampling facts, or
// preserve a referenced image on the existing in-turn compaction path.
enum ReplacementTail {
    None,
    PreSampling(Vec<crate::HistoryEntry>),
    Image(Vec<PreservedImageInput>),
    UserInputs(CompactionUserInputs, Option<CompactionToolWindow>),
}

impl JsonlThreadStore {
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

    fn has_compatibility_recovery(&self) -> bool {
        self.recovery_events
            .iter()
            .any(|event| matches!(event, ThreadRecoveryEvent::CompatibilityWarning { .. }))
    }

    /// Historical damage may already have been accepted during cold recovery.
    /// Validate the new live scope separately; compatibility never permits
    /// compacting over unresolved calls or a mismatched current turn.
    fn compaction_repair(
        &self,
        records: &[ThreadRecord],
    ) -> Result<Option<recovery::IncompleteTurnRepair>, ThreadStoreError> {
        match find_incomplete_turn(records) {
            Ok(repair) => Ok(repair),
            Err(error) if self.has_compatibility_recovery() => {
                if let Some(scope) = self.active_turn.as_ref() {
                    let start = records
                        .iter()
                        .rposition(|r| matches!(r.event, ThreadEvent::TurnStarted { .. }))
                        .ok_or(error)?;
                    ensure_active_scope(&records[start], Some(scope))?;
                    let repair = find_incomplete_turn(&records[start..])?
                        .ok_or(ThreadStoreError::IncompleteTurn)?;
                    if repair.session_id != scope.0 || repair.turn_id != scope.1 {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    Ok(Some(repair))
                } else {
                    Ok(None)
                }
            }
            Err(error) => Err(error),
        }
    }

    fn validate_new_model_context(
        &self,
        retained: Option<&[crate::HistoryEntry]>,
    ) -> Result<(), ThreadStoreError> {
        let raw = self.compaction_records()?;
        let mut records = edit::effective_records(&raw)?.into_owned();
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
        if let Some(repair) = self.compaction_repair(&records[1..])? {
            if !repair.unresolved_call_ids.is_empty() {
                return Err(ThreadStoreError::IncompleteTurn);
            }
            extend_with_repair_records(&mut records, &self.thread_id, &repair);
        }
        match restore_history(&records[1..], header_origin(&records)) {
            Ok(_) => Ok(()),
            // The current scope and all its pending calls were checked above;
            // only previously accepted compatibility recovery permits old corruption.
            Err(_) if self.has_compatibility_recovery() => Ok(()),
            Err(error) => Err(error),
        }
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
        let raw = self.compaction_records()?;
        let mut records = edit::effective_records(&raw)?.into_owned();
        if let Some(repair) = self.compaction_repair(&records[1..])? {
            extend_with_repair_records(&mut records, &self.thread_id, &repair);
        }
        let (current, _) = match restore_history(&records[1..], header_origin(&records)) {
            Ok(result) => result,
            Err(_) if self.has_compatibility_recovery() => {
                projection::recover_readable_history(&records[1..], header_origin(&records))
            }
            Err(error) => return Err(error),
        };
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

    pub(crate) fn requires_recovery(&self) -> bool {
        self.writer.is_none()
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
            ThreadEvent::Unknown => return Err(ThreadStoreError::InvalidRecord),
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
            if !matches!(source, UsageSource::Ordinary(_)) && !active_usage_scope {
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
        let display_only = matches!(record.event, ThreadEvent::CommandActivity { .. });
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
            if !display_only {
                file_io::retry_io(|| writer.get_ref().sync_data())
                    .map_err(|error| ThreadStoreError::Io(error.kind()))?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            // BufWriter::drop would retry any buffered suffix after a short write.
            // Preserve only bytes already written; recovery owns the on-disk tail.
            let (file, _unwritten) = writer.into_parts();
            drop(file);
            if display_only {
                // A failed presentation append may be discarded only after its
                // exact tail has been rolled back under the existing writer lease.
                if let Ok(mut file) =
                    file_io::retry_io(|| OpenOptions::new().read(true).write(true).open(&self.path))
                {
                    let rollback = file_io::retry_io(|| {
                        file.set_len(self.read_handle.committed_byte_length())
                    })
                    .and_then(|_| file.seek(SeekFrom::End(0)).map(|_| ()))
                    .and_then(|_| file_io::retry_io(|| file.sync_data()));
                    if rollback.is_ok() {
                        self.writer = Some(file_io::buffered_writer(file));
                    }
                }
            }
            return Err(error);
        }
        self.read_handle.publish(encoded.len() as u64);
        self.writer = Some(writer);
        self.next_sequence += 1;
        *self
            .compaction_read_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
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
                if matches!(source, UsageSource::Ordinary(_)) {
                    self.usage_snapshot.record(sample.clone());
                } else {
                    self.usage_snapshot.record_auxiliary(sample.clone());
                }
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
                model_context:
                    Some(ModelContextTransition::NewContext | ModelContextTransition::Unknown),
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
    Step(u64, u8),
    Downshift,
    Compaction(Option<u64>),
}

#[derive(Clone, Copy)]
enum UsageSource<'a> {
    Ordinary(u8),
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
        (UsageSource::Ordinary(attempt), Some(step)) if step > 0 && attempt > 0 => {
            UsagePosition::Step(step, attempt)
        }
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
                    .iter()
                    .find(|cp| cp.sequence == observation.checkpoint_sequence)
                    .is_none_or(|cp| !cp.event.is_compaction_checkpoint()))
        {
            snapshot.history_incomplete = true;
            tracing::warn!(event = "usage_observation_reference_unavailable");
        }
        if let Some((sample, source)) = record.event.usage_sample() {
            let key = match usage_identity(
                record.session_id.as_deref(),
                record.turn_id,
                record.step_id,
                sample,
                source,
            ) {
                Ok(key) => key,
                Err(_) => {
                    snapshot.history_incomplete = true;
                    continue;
                }
            };
            if !samples.insert(key) {
                snapshot.history_incomplete = true;
                tracing::warn!(event = "duplicate_historical_usage_skipped");
                continue;
            }
            if !matches!(source, UsageSource::Compaction(_)) {
                if matches!(source, UsageSource::Ordinary(_)) {
                    snapshot.record(sample.clone());
                } else {
                    snapshot.record_auxiliary(sample.clone());
                }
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
    if first.schema_version <= SUBAGENT_SCHEMA_VERSION
        && (first.schema_version == SUBAGENT_SCHEMA_VERSION) != subagent_origin.is_some()
    {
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
            || origin.cutoff < 1)
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let repository = RepositoryBinding::for_history(repository_root)
        .map_err(ThreadStoreError::RepositoryUnavailable)?;
    if dunce::simplified(repository.root()) != dunce::simplified(repository_root) {
        return Err(ThreadStoreError::RepositoryMismatch);
    }
    ensure_state_outside_repository(path, &repository, true)?;
    Ok((first.thread_id.clone(), repository))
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
    fn malformed_historical_task_kind_is_skipped_without_reclassifying_as_regular() {
        let header = serde_json::json!({"schema_version":1,"sequence":1,"thread_id":"thread","event":"thread_created","repository_root":"/test"});
        let invalid = serde_json::json!({"schema_version":1,"sequence":2,"thread_id":"thread","event":"turn_started","task_kind":"future","session_id":"s","turn_id":1});
        let next = serde_json::json!({"schema_version":1,"sequence":3,"thread_id":"thread","event":"turn_started","task_kind":"compact","session_id":"s","turn_id":2});
        let parsed = record::parse_reader(std::io::Cursor::new(format!(
            "{header}\n{invalid}\n{next}\n"
        )))
        .unwrap();
        assert_eq!(parsed.records.len(), 2);
        assert!(matches!(
            parsed.records[1].event,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Compact,
                ..
            }
        ));
        assert!(!parsed.warnings.is_empty());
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
