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
    #[serde(other)]
    Unknown,
}

impl ThreadEvent {
    pub(super) fn unknown_context_transition(&self) -> bool {
        match self {
            Self::InputCompactionCheckpoint { model_context, .. }
            | Self::ImageCompactionCheckpoint { model_context, .. }
            | Self::WorldStateCompactionCheckpoint { model_context, .. }
            | Self::CompactionCheckpoint { model_context, .. }
            | Self::SkillsCompactionCheckpoint { model_context, .. }
            | Self::CollaborationCompactionCheckpoint { model_context, .. } => {
                *model_context == Some(ModelContextTransition::Unknown)
            }
            _ => false,
        }
    }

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

/// Line-oriented decoding keeps the original sequence anchors and raw file intact.
/// Only the invalid final suffix is eligible for truncation by an exclusive writer.
#[derive(Debug)]
pub(super) struct ParsedRecords {
    pub(super) records: Vec<ThreadRecord>,
    pub(super) valid_length: u64,
    pub(super) total_length: u64,
    pub(super) warnings: Vec<ThreadRecoveryEvent>,
}

pub(super) fn parse_reader(
    mut reader: impl std::io::BufRead,
) -> Result<ParsedRecords, ThreadStoreError> {
    let mut result = ParsedRecords {
        records: Vec::new(),
        valid_length: 0,
        total_length: 0,
        warnings: Vec::new(),
    };
    let mut line = Vec::new();
    let mut line_number = 0u64;
    let mut previous = 0u64;
    loop {
        line.clear();
        let count = reader
            .read_until(b'\n', &mut line)
            .map_err(|e| ThreadStoreError::Io(e.kind()))?;
        if count == 0 {
            break;
        }
        line_number += 1;
        result.total_length += count as u64;
        if line.last() != Some(&b'\n') {
            break;
        }
        let bytes = if line_number == 1 {
            line.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&line)
        } else {
            &line
        };
        if bytes.iter().all(u8::is_ascii_whitespace) {
            // Do not accidentally commit an earlier damaged tail with blank padding.
            if result.valid_length == result.total_length - count as u64 {
                result.valid_length = result.total_length;
            }
            continue;
        }
        let record: ThreadRecord = match serde_json::from_slice(bytes) {
            Ok(record) => record,
            // The first non-empty record establishes the ownership boundary.
            // Unlike a damaged body line, a malformed header cannot be skipped.
            Err(_) if result.records.is_empty() => return Err(ThreadStoreError::InvalidRecord),
            Err(_) => {
                tracing::warn!(
                    event = "thread_record_skipped",
                    line = line_number,
                    reason = "decode"
                );
                result
                    .warnings
                    .push(ThreadRecoveryEvent::CompatibilityWarning { line: line_number });
                continue;
            }
        };
        if let Some(first) = result.records.first() {
            if record.thread_id != first.thread_id {
                return Err(ThreadStoreError::ThreadMismatch);
            }
            // These two known schemas describe different root/child ownership.
            // A newer extension is compatible, but contradictory known ownership is not.
            if matches!(
                first.schema_version,
                THREAD_SCHEMA_VERSION | SUBAGENT_SCHEMA_VERSION
            ) && matches!(
                record.schema_version,
                THREAD_SCHEMA_VERSION | SUBAGENT_SCHEMA_VERSION
            ) && first.schema_version != record.schema_version
            {
                return Err(ThreadStoreError::InvalidRecord);
            }
        }
        if record.sequence <= previous {
            tracing::warn!(
                event = "thread_record_skipped",
                line = line_number,
                reason = "non_monotonic_sequence"
            );
            result
                .warnings
                .push(ThreadRecoveryEvent::CompatibilityWarning { line: line_number });
            continue;
        }
        if record.sequence != previous.saturating_add(1)
            || matches!(record.event, ThreadEvent::Unknown)
            || record.event.unknown_context_transition()
            || !matches!(
                record.schema_version,
                THREAD_SCHEMA_VERSION | SUBAGENT_SCHEMA_VERSION
            )
        {
            result
                .warnings
                .push(ThreadRecoveryEvent::CompatibilityWarning { line: line_number });
        }
        previous = record.sequence;
        result.valid_length = result.total_length;
        result.records.push(record);
    }
    Ok(result)
}

pub(super) fn parse_records(
    content: &[u8],
) -> Result<(Vec<ThreadRecord>, usize), ThreadStoreError> {
    let parsed = parse_reader(std::io::Cursor::new(content))?;
    Ok((parsed.records, parsed.valid_length as usize))
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    fn line(sequence: u64, event: &str) -> String {
        format!(r#"{{"schema_version":1,"sequence":{sequence},"thread_id":"t","event":"{event}"}}"#)
    }
    #[test]
    fn streaming_reader_accepts_bom_blank_unknown_and_sequence_gap() {
        let input = format!(
            "\u{feff}{}\n\n{}\n",
            line(1, "future_header"),
            line(4, "future_event")
        );
        let parsed = parse_reader(std::io::Cursor::new(input.as_bytes())).unwrap();
        assert_eq!(parsed.records.len(), 2);
        assert_eq!(parsed.records[1].sequence, 4);
        assert_eq!(parsed.valid_length, input.len() as u64);
        assert!(!parsed.warnings.is_empty());
    }
    #[test]
    fn damaged_final_complete_line_is_a_repairable_tail() {
        let first = format!("{}\n", line(1, "future_event"));
        let input = format!("{first}{{broken\n");
        let parsed = parse_reader(std::io::Cursor::new(input.as_bytes())).unwrap();
        assert_eq!(parsed.valid_length, first.len() as u64);
        assert_eq!(parsed.total_length, input.len() as u64);
    }
    #[test]
    fn damaged_middle_does_not_drop_later_facts_or_renumber() {
        let input = format!(
            "{}\nnot-json\n{}\n",
            line(1, "future_event"),
            line(3, "future_event")
        );
        let parsed = parse_reader(std::io::Cursor::new(input.as_bytes())).unwrap();
        assert_eq!(
            parsed
                .records
                .iter()
                .map(|r| r.sequence)
                .collect::<Vec<_>>(),
            vec![1, 3]
        );
        assert_eq!(parsed.valid_length, input.len() as u64);
    }
    #[test]
    fn foreign_thread_is_still_rejected() {
        let input = format!(
            "{}\n{}\n",
            line(1, "future_event"),
            line(2, "future_event").replace("\"t\"", "\"foreign\"")
        );
        assert!(matches!(
            parse_reader(std::io::Cursor::new(input)),
            Err(ThreadStoreError::ThreadMismatch)
        ));
    }
}
