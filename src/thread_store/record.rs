//! Persisted JSONL records and compatibility parsing.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ThreadRecord {
    pub(super) schema_version: u32,
    pub(super) sequence: u64,
    pub(super) thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) turn_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) step_id: Option<u64>,
    #[serde(flatten)]
    pub(super) event: ThreadEvent,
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
        /// Omitted in historical single-attempt records, meaning attempt 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attempt: Option<u8>,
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
        failed_execution: Option<crate::history::FailedExecution>,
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
    pub(super) fn usage_sample(&self) -> Option<(&UsageSample, UsageSource<'_>)> {
        match self {
            Self::ModelUsageRecorded {
                sample, attempt, ..
            } => Some((sample, UsageSource::Ordinary(attempt.unwrap_or(1)))),
            Self::DownshiftUsageRecorded { sample, context } => {
                Some((sample, UsageSource::Downshift(context.as_ref())))
            }
            Self::CompactionUsageRecorded { sample, context } => {
                Some((sample, UsageSource::Compaction(context)))
            }
            _ => None,
        }
    }

    pub(super) fn post_compaction_observation(&self) -> Option<PostCompactionRequest> {
        match self {
            Self::ModelUsageRecorded {
                after_compaction, ..
            } => *after_compaction,
            Self::PostCompactionUsageUnreported { after_compaction } => Some(*after_compaction),
            _ => None,
        }
    }

    pub(super) fn is_compaction_checkpoint(&self) -> bool {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedCall {
    pub(super) call_id: u64,
    pub(super) provider_call_id: String,
    pub(super) tool_name: String,
    pub(super) arguments: String,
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

pub(super) fn parse_records(
    content: &[u8],
) -> Result<(Vec<ThreadRecord>, usize), ThreadStoreError> {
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
