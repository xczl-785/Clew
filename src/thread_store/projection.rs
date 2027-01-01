use super::{ThreadDisplayAction, edit};
use std::collections::{HashMap, HashSet};

use crate::history::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, InMemoryHistory,
    ProviderCallId,
};

use super::{
    ModelContextTransition, OUTCOME_UNKNOWN_CONTENT, ThreadDisplayEntry, ThreadEvent, ThreadRecord,
    ThreadStoreError, ThreadToolCall, ensure_world_state_update, latest_world_state,
};

pub(super) fn restore_history(
    records: &[ThreadRecord],
    origin: Option<&crate::subagent_context::SubagentOrigin>,
) -> Result<(InMemoryHistory, u64), ThreadStoreError> {
    let (projection, next_call_id) = project_history(records, origin, false)?;
    Ok((projection.history, next_call_id))
}

/// Project a committed snapshot for compaction. A live turn can contribute
/// its actual closed prefix without inventing a completion event.
pub(super) fn compaction_source(
    records: &[ThreadRecord],
) -> Result<super::compaction_window::CompactionProjection, ThreadStoreError> {
    project_history(records, None, true).map(|(projection, _)| projection)
}

fn project_history(
    records: &[ThreadRecord],
    origin: Option<&crate::subagent_context::SubagentOrigin>,
    allow_active: bool,
) -> Result<(super::compaction_window::CompactionProjection, u64), ThreadStoreError> {
    let mut history = origin.map_or_else(InMemoryHistory::new, |origin| origin.initial_history());
    let mut occurrences = vec![None; history.entries().len()];
    let mut pending = Vec::new();
    let mut active_turn: Option<(String, u64)> = None;
    let mut pre_sampling = false;
    let mut call_ids = HashMap::<(String, u64), CallId>::new();
    let mut next_call_id = 1;
    let mut responses_state_seen = false;
    let mut discovery_seen = false;
    let mut world_state_baseline = latest_world_state(&history);
    let mut submitted_images = Vec::<super::PreservedImageInput>::new();

    for (index, record) in records.iter().enumerate() {
        super::images::validate_event(&record.event)?;
        if let ThreadEvent::ImageUserMessageSubmitted {
            content,
            image_attachments,
            ..
        } = &record.event
        {
            submitted_images.push(super::PreservedImageInput {
                content: content.clone(),
                attachments: image_attachments.clone(),
            });
        }
        if let ThreadEvent::WorldState { update } = &record.event {
            ensure_world_state_update(world_state_baseline.as_ref(), update)?;
            world_state_baseline = Some(update.snapshot.clone());
        }
        // Validate durable attachment facts even when an interrupted final is not delivered/replayed.
        if let ThreadEvent::AssistantMessage {
            content,
            assistant_state,
        }
        | ThreadEvent::AssistantMessageCommitted {
            content,
            assistant_state,
        } = &record.event
        {
            assistant_state
                .validate_final(content)
                .map_err(|_| ThreadStoreError::InvalidRecord)?;
        }
        if let ThreadEvent::CollaborationMessage { message } = &record.event
            && !message.is_valid()
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if let ThreadEvent::UserMessageSubmitted { input_id, .. }
        | ThreadEvent::SkillUserMessageSubmitted { input_id, .. } = &record.event
            && input_id.trim().is_empty()
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if matches!(&record.event, ThreadEvent::FunctionCallBatch { assistant_state, .. } | ThreadEvent::AssistantMessage { assistant_state, .. } | ThreadEvent::AssistantMessageCommitted { assistant_state, .. } if assistant_state.responses.is_some())
        {
            responses_state_seen = true;
        }
        match &record.event {
            ThreadEvent::TurnStarted { task_kind, .. } => {
                pre_sampling = task_kind.is_regular();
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
            }
            ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::TurnRevised => {
                ensure_active_scope(record, active_turn.as_ref())?;
                replay_turn(
                    &mut history,
                    &pending,
                    &mut call_ids,
                    &mut next_call_id,
                    true,
                    Some(&mut occurrences),
                )?;
                if history.has_pending_calls() {
                    return Err(ThreadStoreError::InvalidRecord);
                }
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
                replay_turn(
                    &mut history,
                    &pending,
                    &mut call_ids,
                    &mut next_call_id,
                    false,
                    Some(&mut occurrences),
                )?;
                if history.has_pending_calls() {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                active_turn = None;
                pending.clear();
            }
            ThreadEvent::InputCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                model_context,
                pending_collaboration,
                skill_usage,
                world_state,
                preserved_inputs,
                tool_window,
            } => {
                ensure_valid_checkpoint(record, *compacted_through_sequence, summary)?;
                if origin.is_some()
                    || preserved_inputs.is_empty()
                    || !skill_usage.is_valid()
                    || *model_context == Some(ModelContextTransition::PreSamplingDownshift)
                    || (*model_context != Some(ModelContextTransition::Unknown)
                        && ((tool_window.is_some()
                            != model_context
                                .is_some_and(ModelContextTransition::is_public_window))
                            || (tool_window
                                .as_ref()
                                .is_some_and(|window| window.has_excerpts())
                                != (*model_context
                                    == Some(ModelContextTransition::ExcerptedPublicWindow)))))
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                if responses_state_seen && model_context.is_none() {
                    return Err(ThreadStoreError::ResponsesCompactionUnsupported);
                }
                if model_context.is_some() {
                    replay_turn(
                        &mut history,
                        &pending,
                        &mut call_ids,
                        &mut next_call_id,
                        false,
                        Some(&mut occurrences),
                    )?;
                    if history.has_pending_calls() {
                        return Err(ThreadStoreError::IncompleteTurn);
                    }
                    responses_state_seen = false;
                }
                let users = super::CompactionUserInputs {
                    entries: super::compaction_provenance::resolve(
                        &records[..index],
                        preserved_inputs,
                    )?,
                    references: preserved_inputs.clone(),
                };
                let window = if let Some(reference) = tool_window {
                    let projection = super::compaction_window::CompactionProjection {
                        history,
                        occurrences,
                    };
                    let excluded =
                        positions_of_pending(&projection, &records[..index], pending_collaboration);
                    let window = projection.resolve(reference, &excluded)?;
                    history = projection.history;
                    Some(window)
                } else {
                    None
                };
                history.replace_with_compaction_summary_and_skills(
                    summary.clone(),
                    skill_usage.clone(),
                );
                world_state_baseline = world_state.clone();
                if let Some(state) = world_state {
                    let update = state.full_update();
                    if !update.is_valid() {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    history.append_world_state(update);
                }
                occurrences = vec![None; history.entries().len()];
                let retained = super::compaction_window::merge_entries(&users, window.as_ref());
                occurrences.extend(retained.iter().map(|(sequence, _)| Some(*sequence)));
                super::compaction_window::append_entries(
                    &mut history,
                    retained.into_iter().map(|(_, entry)| entry),
                )?;
                let mut ids = HashSet::new();
                for message in pending_collaboration {
                    if !message.is_valid() || !ids.insert(&message.id) {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    history.append_collaboration(message.clone());
                    occurrences.push(collaboration_source(&records[..index], message));
                }
                pre_sampling = false;
                pending.clear();
                call_ids.clear();
                next_call_id = window
                    .as_ref()
                    .map_or(1, super::CompactionToolWindow::next_call_id);
            }
            ThreadEvent::ImageCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                model_context,
                pending_collaboration,
                skill_usage,
                world_state,
                preserved_images,
            } => {
                if responses_state_seen && model_context.is_none() {
                    return Err(ThreadStoreError::ResponsesCompactionUnsupported);
                }
                if preserved_images
                    .iter()
                    .any(|input| !submitted_images.contains(input))
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                ensure_valid_checkpoint(record, *compacted_through_sequence, summary)?;
                if model_context.is_some_and(ModelContextTransition::is_public_window) {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                pre_sampling = false;
                if model_context.is_some() {
                    let mut prefix = history.clone();
                    replay_turn(
                        &mut prefix,
                        &pending,
                        &mut call_ids,
                        &mut next_call_id,
                        false,
                        None,
                    )?;
                    if prefix.has_pending_calls() {
                        return Err(ThreadStoreError::IncompleteTurn);
                    }
                    responses_state_seen = false;
                }
                history.replace_with_compaction_summary_and_skills(
                    summary.clone(),
                    skill_usage.clone(),
                );
                world_state_baseline = world_state.clone();
                if let Some(state) = world_state {
                    history.append_world_state(state.full_update());
                }
                for message in pending_collaboration {
                    history.append_collaboration(message.clone());
                }
                for input in preserved_images {
                    history.append_user_message_with_images(
                        input.content.clone(),
                        input.attachments.clone(),
                    );
                }
                occurrences = vec![None; history.entries().len()];
                pending.clear();
                call_ids.clear();
                next_call_id = 1;
            }
            ThreadEvent::WorldStateCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                model_context,
                ..
            }
            | ThreadEvent::CompactionCheckpoint {
                compacted_through_sequence,
                summary,
                model_context,
            }
            | ThreadEvent::SkillsCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                model_context,
                ..
            }
            | ThreadEvent::CollaborationCompactionCheckpoint {
                compacted_through_sequence,
                summary,
                model_context,
                ..
            } => {
                if model_context.is_some_and(ModelContextTransition::is_public_window) {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                if responses_state_seen && model_context.is_none() {
                    return Err(ThreadStoreError::ResponsesCompactionUnsupported);
                }
                ensure_valid_checkpoint(record, *compacted_through_sequence, summary)?;
                let retained =
                    if *model_context == Some(ModelContextTransition::PreSamplingDownshift) {
                        if !pre_sampling || active_turn.is_none() {
                            return Err(ThreadStoreError::InvalidRecord);
                        }
                        pre_sampling = false;
                        pre_sampling_input(&pending)?
                    } else {
                        pre_sampling = false;
                        Vec::new()
                    };
                if model_context.is_some() {
                    let mut prefix = history.clone();
                    replay_turn(
                        &mut prefix,
                        &pending,
                        &mut call_ids,
                        &mut next_call_id,
                        false,
                        None,
                    )?;
                    if prefix.has_pending_calls() {
                        return Err(ThreadStoreError::IncompleteTurn);
                    }
                    responses_state_seen = false;
                }
                if let ThreadEvent::WorldStateCompactionCheckpoint { skill_usage, .. }
                | ThreadEvent::SkillsCompactionCheckpoint { skill_usage, .. } = &record.event
                {
                    if !skill_usage.is_valid() {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    history.replace_with_compaction_summary_and_skills(
                        summary.clone(),
                        skill_usage.clone(),
                    );
                } else {
                    history.replace_with_compaction_summary(summary.clone());
                }
                if let ThreadEvent::WorldStateCompactionCheckpoint { world_state, .. } =
                    &record.event
                {
                    let update = world_state.full_update();
                    if !update.is_valid() {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    history.append_world_state(update);
                    world_state_baseline = Some(world_state.clone());
                } else {
                    world_state_baseline = None;
                }
                append_retained_inputs(&mut history, retained);
                if let ThreadEvent::WorldStateCompactionCheckpoint {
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
                } = &record.event
                {
                    let mut ids = HashSet::new();
                    for message in pending_collaboration {
                        if !message.is_valid() || !ids.insert(&message.id) {
                            return Err(ThreadStoreError::InvalidRecord);
                        }
                        history.append_collaboration(message.clone());
                    }
                }
                occurrences = vec![None; history.entries().len()];
                pending.clear();
                call_ids.clear();
                next_call_id = 1;
            }
            ThreadEvent::SkillsDiscoveryDirectory { directory } => {
                if discovery_seen
                    || !directory.is_absolute()
                    || active_turn.is_some()
                    || record.session_id.is_some()
                    || record.turn_id.is_some()
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                discovery_seen = true;
            }
            ThreadEvent::CommandActivity { activity } => {
                if !activity.is_valid()
                    || activity.thread_id != record.thread_id
                    || Some(activity.session_id.as_str()) != record.session_id.as_deref()
                    || record.turn_id.is_some()
                    || record.step_id.is_some()
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
            }
            ThreadEvent::CommandCompletions { commands } => {
                ensure_active_scope(record, active_turn.as_ref())?;
                if record.step_id.is_some()
                    || !crate::command_activity::valid_delivery(
                        commands,
                        &record.thread_id,
                        record.session_id.as_deref(),
                    )
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                pending.push(record.clone());
            }
            ThreadEvent::PeerThreadMessage { input, .. } => {
                ensure_active_scope(record, active_turn.as_ref())?;
                if !pre_sampling
                    || origin.is_some()
                    || record.step_id.is_some()
                    || !input.is_valid()
                    || input.source_thread_id() == record.thread_id
                    || !pending.is_empty()
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                pending.push(record.clone());
            }
            ThreadEvent::Unknown => {}
            ThreadEvent::ThreadCreated { .. } => return Err(ThreadStoreError::InvalidRecord),
            _ => {
                ensure_active_scope(record, active_turn.as_ref())?;
                pending.push(record.clone());
            }
        }
    }
    if active_turn.is_some() {
        if !allow_active {
            return Err(ThreadStoreError::IncompleteTurn);
        }
        replay_turn(
            &mut history,
            &pending,
            &mut call_ids,
            &mut next_call_id,
            false,
            Some(&mut occurrences),
        )?;
        if history.has_pending_calls() {
            return Err(ThreadStoreError::IncompleteTurn);
        }
    }
    debug_assert_eq!(history.entries().len(), occurrences.len());
    Ok((
        super::compaction_window::CompactionProjection {
            history,
            occurrences,
        },
        next_call_id,
    ))
}

fn collaboration_source(
    records: &[ThreadRecord],
    message: &crate::collaboration_input::CollaborationMessage,
) -> Option<u64> {
    records.iter().rev().find_map(|record| match &record.event {
        ThreadEvent::CollaborationMessage { message: source } if source == message => {
            Some(record.sequence)
        }
        _ => None,
    })
}

fn positions_of_pending(
    projection: &super::compaction_window::CompactionProjection,
    records: &[ThreadRecord],
    messages: &[crate::collaboration_input::CollaborationMessage],
) -> HashSet<usize> {
    let sources: HashSet<_> = messages
        .iter()
        .filter_map(|message| collaboration_source(records, message))
        .collect();
    projection
        .occurrences
        .iter()
        .enumerate()
        .filter_map(|(index, source)| {
            source
                .is_some_and(|sequence| sources.contains(&sequence))
                .then_some(index)
        })
        .collect()
}

pub(super) fn project_display_history(records: &[ThreadRecord]) -> Vec<ThreadDisplayEntry> {
    project_display_details(records).0
}

/// Entry positions only join metadata to this very display snapshot. Commands
/// use the physical sequence and input id; display ordinals never act as anchors.
pub(super) fn project_display_details(
    records: &[ThreadRecord],
) -> (Vec<ThreadDisplayEntry>, Vec<u64>, Vec<ThreadDisplayAction>) {
    let completed_turns = records
        .iter()
        .filter(|record| matches!(record.event, ThreadEvent::TurnCompleted { .. }))
        .map(|record| {
            (
                record.session_id.clone().unwrap_or_default(),
                record.turn_id.unwrap_or_default(),
            )
        })
        .collect::<HashSet<_>>();
    let mut entries = Vec::new();
    let mut tool_entries = HashMap::<(String, u64), usize>::new();
    let mut displayed_session = None::<&str>;
    let mut entry_sequences = Vec::new();
    let mut actions = Vec::new();
    let last_input = edit::last_anchor(records);
    let mut ordinary = false;
    let mut candidate = None::<ThreadDisplayAction>;
    for record in records {
        if let Some(session_id) = record.session_id.as_deref()
            && displayed_session != Some(session_id)
        {
            entries.push(ThreadDisplayEntry::SessionBoundary {
                session_id: session_id.to_owned(),
            });
            displayed_session = Some(session_id);
        }
        // Process messages are projections of accepted response state, not extra model History.
        let process_state = match &record.event {
            ThreadEvent::FunctionCallBatch {
                assistant_state, ..
            } => Some((assistant_state, true)),
            ThreadEvent::AssistantMessageCommitted {
                assistant_state, ..
            } => Some((assistant_state, false)),
            ThreadEvent::AssistantMessage {
                assistant_state, ..
            } if completed_turns.contains(&(
                record.session_id.clone().unwrap_or_default(),
                record.turn_id.unwrap_or_default(),
            )) =>
            {
                Some((assistant_state, false))
            }
            _ => None,
        };
        if let Some((state, tool_batch)) = process_state {
            for (message_id, content) in
                state.process_messages(record.step_id.unwrap_or(record.sequence), tool_batch)
            {
                entries.push(ThreadDisplayEntry::AssistantProcessMessage {
                    session_id: record.session_id.clone().unwrap_or_default(),
                    turn_id: record.turn_id.unwrap_or_default(),
                    message_id,
                    content,
                });
            }
        }
        match &record.event {
            ThreadEvent::TurnStarted { task_kind, .. } => {
                entries.push(ThreadDisplayEntry::TurnStarted {
                    task_kind: *task_kind,
                    session_id: record.session_id.clone().unwrap_or_default(),
                    turn_id: record.turn_id.unwrap_or_default(),
                })
            }
            ThreadEvent::TurnCompleted { elapsed_ms } => {
                entries.push(ThreadDisplayEntry::TurnCompleted {
                    elapsed_ms: *elapsed_ms,
                })
            }
            ThreadEvent::UserMessage { content }
            | ThreadEvent::SkillUserMessageSubmitted { content, .. }
            | ThreadEvent::UserMessageSubmitted { content, .. } => {
                entries.push(ThreadDisplayEntry::UserMessage(content.clone()))
            }
            ThreadEvent::ImageUserMessageSubmitted {
                content,
                image_attachments,
                ..
            } => {
                entries.push(ThreadDisplayEntry::UserMessageWithImages {
                    content: content.clone(),
                    attachments: image_attachments.clone(),
                });
            }
            ThreadEvent::CollaborationMessage { message } => {
                entries.push(ThreadDisplayEntry::CollaborationMessage(message.clone()))
            }
            ThreadEvent::PeerThreadMessage { input, .. } => {
                entries.push(ThreadDisplayEntry::PeerThreadMessage(input.clone()))
            }
            ThreadEvent::CommandActivity { activity } => {
                entries.push(ThreadDisplayEntry::CommandActivity(activity.clone()));
            }
            ThreadEvent::CommandCompletions { .. } => {}
            ThreadEvent::AssistantMessageCommitted { content, .. } => {
                entries.push(ThreadDisplayEntry::AssistantMessage {
                    content: content.clone(),
                    delivered: true,
                });
            }
            ThreadEvent::AssistantMessage { content, .. } => {
                let delivered = record.session_id.as_ref().zip(record.turn_id).is_some_and(
                    |(session_id, turn_id)| {
                        completed_turns.contains(&(session_id.clone(), turn_id))
                    },
                );
                entries.push(ThreadDisplayEntry::AssistantMessage {
                    content: content.clone(),
                    delivered,
                });
            }
            ThreadEvent::FunctionCallBatch { calls, .. } => {
                for call in calls {
                    let session_id = record.session_id.clone().unwrap_or_default();
                    tool_entries.insert((session_id.clone(), call.call_id), entries.len());
                    entries.push(ThreadDisplayEntry::ToolCall(ThreadToolCall {
                        sequence: record.sequence,
                        session_id,
                        turn_id: record.turn_id.unwrap_or_default(),
                        step_id: record.step_id,
                        call_id: call.call_id,
                        tool_name: call.tool_name.clone(),
                        arguments: call.arguments.clone(),
                        output: None,
                        is_error: false,
                        outcome_unknown: false,
                        approval: None,
                    }));
                }
            }
            ThreadEvent::SkillFunctionCallOutput {
                call_id,
                content,
                approval,
                ..
            } => {
                if let Some(index) =
                    tool_entries.get(&(record.session_id.clone().unwrap_or_default(), *call_id))
                    && let ThreadDisplayEntry::ToolCall(tool) = &mut entries[*index]
                {
                    tool.output = Some(content.clone());
                    tool.is_error = false;
                    tool.approval = approval.clone();
                }
            }
            ThreadEvent::FunctionCallOutput {
                call_id,
                content,
                is_error,
                approval,
                ..
            } => {
                if let Some(index) =
                    tool_entries.get(&(record.session_id.clone().unwrap_or_default(), *call_id))
                    && let ThreadDisplayEntry::ToolCall(tool) = &mut entries[*index]
                {
                    tool.output = Some(content.clone());
                    tool.is_error = *is_error;
                    tool.approval = approval.clone();
                }
            }
            ThreadEvent::CallOutcomeUnknown {
                interrupted_session_id,
                call_id,
                ..
            } => {
                if let Some(index) = tool_entries.get(&(interrupted_session_id.clone(), *call_id))
                    && let ThreadDisplayEntry::ToolCall(tool) = &mut entries[*index]
                {
                    tool.outcome_unknown = true;
                    tool.is_error = true;
                    tool.output = Some(OUTCOME_UNKNOWN_CONTENT.to_owned());
                }
                entries.push(ThreadDisplayEntry::CallOutcomeUnknown);
            }
            ThreadEvent::TurnFailed { kind } => {
                entries.push(ThreadDisplayEntry::TurnFailed { kind: kind.clone() })
            }
            ThreadEvent::TurnCancelled => entries.push(ThreadDisplayEntry::TurnCancelled),
            ThreadEvent::Interrupted { .. } => entries.push(ThreadDisplayEntry::Interrupted),
            ThreadEvent::InputCompactionCheckpoint { .. }
            | ThreadEvent::ImageCompactionCheckpoint { .. }
            | ThreadEvent::WorldStateCompactionCheckpoint { .. }
            | ThreadEvent::CompactionCheckpoint { .. }
            | ThreadEvent::SkillsCompactionCheckpoint { .. }
            | ThreadEvent::CollaborationCompactionCheckpoint { .. } => {
                entries.push(ThreadDisplayEntry::CompactionCheckpoint {
                    sequence: record.sequence,
                })
            }
            ThreadEvent::Unknown
            | ThreadEvent::WorldState { .. }
            | ThreadEvent::ThreadCreated { .. }
            | ThreadEvent::ModelUsageRecorded { .. }
            | ThreadEvent::DownshiftUsageRecorded { .. }
            | ThreadEvent::CompactionUsageRecorded { .. }
            | ThreadEvent::PostCompactionUsageUnreported { .. }
            | ThreadEvent::SkillContexts { .. }
            | ThreadEvent::SkillsDiscoveryDirectory { .. }
            | ThreadEvent::InputReplacement { .. }
            | ThreadEvent::TurnRevised => {}
        }
        entry_sequences.resize(entries.len(), record.sequence);
        let (Some(session_id), Some(turn_id)) = (record.session_id.clone(), record.turn_id) else {
            continue;
        };
        let action = || ThreadDisplayAction {
            entry_index: entries.len().saturating_sub(1),
            sequence: record.sequence,
            session_id: session_id.clone(),
            turn_id,
            step_id: record.step_id,
            edit_input: None,
            fork_cutoff: None,
        };
        match &record.event {
            ThreadEvent::TurnStarted { task_kind, .. } => {
                ordinary = task_kind.is_regular();
                candidate = None;
            }
            ThreadEvent::UserMessage { .. }
            | ThreadEvent::UserMessageSubmitted { .. }
            | ThreadEvent::SkillUserMessageSubmitted { .. }
            | ThreadEvent::ImageUserMessageSubmitted { .. } => {
                // A newly recorded steer, even if not sampled, makes an earlier
                // reply no longer the final answer to this ended turn.
                candidate = None;
                if let Some(anchor) =
                    edit::record_anchor(record).filter(|anchor| Some(anchor) == last_input.as_ref())
                {
                    let mut item = action();
                    item.edit_input = Some(anchor);
                    actions.push(item);
                }
            }
            ThreadEvent::FunctionCallBatch { .. } => candidate = None,
            ThreadEvent::AssistantMessage { .. }
            | ThreadEvent::AssistantMessageCommitted { .. }
                if ordinary =>
            {
                candidate = Some(action());
            }
            ThreadEvent::TurnCompleted { .. } if ordinary => {
                if let Some(mut item) = candidate.take()
                    && item.session_id == session_id
                    && item.turn_id == turn_id
                {
                    item.fork_cutoff = Some(record.sequence);
                    actions.push(item);
                }
                ordinary = false;
            }
            ThreadEvent::TurnRevised
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::TurnCancelled => {
                candidate = None;
                ordinary = false;
            }
            _ => {}
        }
    }
    (entries, entry_sequences, actions)
}

pub(super) fn ensure_recovery_scope(
    record: &ThreadRecord,
    active_turn: Option<&(String, u64)>,
    interrupted_session_id: &str,
    interrupted_turn_id: u64,
) -> Result<(), ThreadStoreError> {
    if record.session_id.is_some() || record.turn_id.is_some() || record.step_id.is_some() {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let Some((session_id, turn_id)) = active_turn else {
        return Err(ThreadStoreError::InvalidRecord);
    };
    if session_id != interrupted_session_id || *turn_id != interrupted_turn_id {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(())
}

pub(super) fn ensure_valid_checkpoint(
    record: &ThreadRecord,
    compacted_through_sequence: u64,
    summary: &str,
) -> Result<(), ThreadStoreError> {
    if record.session_id.is_some()
        || record.turn_id.is_some()
        || record.step_id.is_some()
        || summary.trim().is_empty()
        || compacted_through_sequence.checked_add(1) != Some(record.sequence)
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(())
}

pub(super) fn ensure_active_scope(
    record: &ThreadRecord,
    active_turn: Option<&(String, u64)>,
) -> Result<(), ThreadStoreError> {
    let Some((session_id, turn_id)) = active_turn else {
        return Err(ThreadStoreError::InvalidRecord);
    };
    if record.session_id.as_deref() != Some(session_id.as_str()) || record.turn_id != Some(*turn_id)
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(())
}

/// What is kept verbatim at a pre-sampling checkpoint beyond its summary. Collaboration
/// is retained with its own durable identity in the checkpoint, never duplicated here.
pub(super) fn pre_sampling_input(
    records: &[ThreadRecord],
) -> Result<Vec<HistoryEntry>, ThreadStoreError> {
    let mut retained = Vec::new();
    for record in records {
        if record.step_id.is_some() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        match &record.event {
            ThreadEvent::UserMessage { content }
            | ThreadEvent::UserMessageSubmitted { content, .. }
            | ThreadEvent::SkillUserMessageSubmitted { content, .. }
                if retained.is_empty() =>
            {
                retained.push(HistoryEntry::UserMessage(content.clone()));
            }
            ThreadEvent::ImageUserMessageSubmitted {
                content,
                image_attachments,
                ..
            } if retained.is_empty() => {
                retained.push(HistoryEntry::UserMessageWithImages {
                    content: content.clone(),
                    attachments: image_attachments.clone(),
                });
            }
            ThreadEvent::PeerThreadMessage { input, .. }
                if retained.is_empty() && input.is_valid() =>
            {
                retained.push(HistoryEntry::PeerThread(input.clone()));
            }
            ThreadEvent::SkillContexts { contexts }
                if matches!(
                    retained.first(),
                    Some(HistoryEntry::UserMessage(_) | HistoryEntry::UserMessageWithImages { .. })
                ) =>
            {
                retained.extend(contexts.iter().cloned().map(HistoryEntry::SkillContext));
            }
            ThreadEvent::CommandCompletions { commands } => {
                retained.push(HistoryEntry::CommandCompletions(commands.clone()));
            }
            ThreadEvent::CollaborationMessage { .. }
            | ThreadEvent::CommandActivity { .. }
            | ThreadEvent::DownshiftUsageRecorded { .. } => {}
            _ => return Err(ThreadStoreError::InvalidRecord),
        }
    }
    if retained.is_empty() {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(retained)
}

pub(crate) fn append_retained_inputs(history: &mut InMemoryHistory, retained: Vec<HistoryEntry>) {
    for entry in retained {
        match entry {
            HistoryEntry::UserMessage(content) => history.append_user_message(content),
            HistoryEntry::UserMessageWithImages {
                content,
                attachments,
            } => {
                history.append_user_message_with_images(content, attachments);
            }
            HistoryEntry::Collaboration(message) => history.append_collaboration(message),
            HistoryEntry::PeerThread(input) => history.append_peer_thread(input),
            HistoryEntry::SkillContext(context) => history.append_skill_context(context),
            HistoryEntry::CommandCompletions(commands) => {
                history.append_command_completions(commands)
            }
            _ => unreachable!("only validated user inputs or skill contexts can be retained"),
        }
    }
}

fn replay_turn(
    history: &mut InMemoryHistory,
    records: &[ThreadRecord],
    call_ids: &mut HashMap<(String, u64), CallId>,
    next_call_id: &mut u64,
    include_assistant: bool,
    mut occurrences: Option<&mut Vec<Option<u64>>>,
) -> Result<(), ThreadStoreError> {
    for record in records {
        let before = history.entries().len();
        match &record.event {
            ThreadEvent::UserMessage { content }
            | ThreadEvent::SkillUserMessageSubmitted { content, .. }
            | ThreadEvent::UserMessageSubmitted { content, .. } => {
                history.append_user_message(content.clone())
            }
            ThreadEvent::ImageUserMessageSubmitted {
                content,
                image_attachments,
                ..
            } => {
                history.append_user_message_with_images(content.clone(), image_attachments.clone());
            }
            ThreadEvent::CollaborationMessage { message } => {
                history.append_collaboration(message.clone())
            }
            ThreadEvent::PeerThreadMessage { input, .. } => {
                history.append_peer_thread(input.clone())
            }
            ThreadEvent::CommandCompletions { commands } => {
                history.append_command_completions(commands.clone())
            }
            ThreadEvent::CommandActivity { .. } | ThreadEvent::Unknown => {}
            ThreadEvent::WorldState { update } => {
                if !update.is_valid() {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                history.append_world_state(update.clone());
            }
            ThreadEvent::SkillContexts { contexts } => {
                if contexts.is_empty()
                    || contexts
                        .iter()
                        .any(|c| !c.usage.is_valid() || c.content.is_empty())
                {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                for context in contexts {
                    history.append_skill_context(context.clone());
                }
            }
            ThreadEvent::SkillFunctionCallOutput {
                call_id,
                content,
                usage,
                approval,
            } => {
                if !usage.is_valid() {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                let session = record
                    .session_id
                    .as_ref()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let id = call_ids
                    .get(&(session.clone(), *call_id))
                    .copied()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let mut output =
                    FunctionCallOutput::success(id, content.clone()).with_skill_use(usage.clone());
                if let Some(approval) = approval {
                    output = output.with_approval(approval.clone());
                }
                history
                    .append_output(output)
                    .map_err(ThreadStoreError::InvalidHistory)?;
            }
            ThreadEvent::FunctionCallBatch {
                calls,
                assistant_state,
            } => {
                let session_id = record
                    .session_id
                    .as_ref()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let mut restored_calls = Vec::with_capacity(calls.len());
                for call in calls {
                    let runtime_id = CallId::new(*next_call_id);
                    *next_call_id += 1;
                    if call_ids
                        .insert((session_id.clone(), call.call_id), runtime_id)
                        .is_some()
                    {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    restored_calls.push(FunctionCall::new(
                        runtime_id,
                        ProviderCallId::new(call.provider_call_id.clone()),
                        call.tool_name.clone(),
                        call.arguments.clone(),
                    ));
                }
                history
                    .append_call_batch(
                        FunctionCallBatch::new(restored_calls).with_state(assistant_state.clone()),
                    )
                    .map_err(ThreadStoreError::InvalidHistory)?;
            }
            ThreadEvent::FunctionCallOutput {
                call_id,
                content,
                is_error,
                approval,
                failed_execution,
            } => {
                let session_id = record
                    .session_id
                    .as_ref()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let runtime_id = call_ids
                    .get(&(session_id.clone(), *call_id))
                    .copied()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let mut output = if *is_error {
                    let mut output = FunctionCallOutput::failure(runtime_id, content.clone());
                    output.failed_execution = *failed_execution;
                    output
                } else if failed_execution.is_some() {
                    return Err(ThreadStoreError::InvalidRecord);
                } else {
                    FunctionCallOutput::success(runtime_id, content.clone())
                };
                if let Some(approval) = approval {
                    output = output.with_approval(approval.clone());
                }
                history
                    .append_output(output)
                    .map_err(ThreadStoreError::InvalidHistory)?;
            }
            ThreadEvent::AssistantMessage { .. } if !include_assistant => {}
            ThreadEvent::ModelUsageRecorded { .. }
            | ThreadEvent::DownshiftUsageRecorded { .. }
            | ThreadEvent::CompactionUsageRecorded { .. }
            | ThreadEvent::PostCompactionUsageUnreported { .. } => {}
            ThreadEvent::AssistantMessage {
                content,
                assistant_state,
            }
            | ThreadEvent::AssistantMessageCommitted {
                content,
                assistant_state,
            } => {
                assistant_state
                    .validate_final(content)
                    .map_err(|_| ThreadStoreError::InvalidRecord)?;
                history
                    .append_assistant_message_with_state(content.clone(), assistant_state.clone());
            }
            ThreadEvent::CallOutcomeUnknown {
                interrupted_session_id,
                call_id,
                ..
            } => {
                let runtime_id = call_ids
                    .get(&(interrupted_session_id.clone(), *call_id))
                    .copied()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                history
                    .append_output(FunctionCallOutput::failure(
                        runtime_id,
                        OUTCOME_UNKNOWN_CONTENT,
                    ))
                    .map_err(ThreadStoreError::InvalidHistory)?;
            }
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
        if let Some(occurrences) = occurrences.as_deref_mut() {
            let source = match &record.event {
                ThreadEvent::UserMessage { .. }
                | ThreadEvent::UserMessageSubmitted { .. }
                | ThreadEvent::SkillUserMessageSubmitted { .. }
                | ThreadEvent::ImageUserMessageSubmitted { .. }
                | ThreadEvent::CollaborationMessage { .. }
                | ThreadEvent::PeerThreadMessage { .. }
                | ThreadEvent::CommandCompletions { .. }
                | ThreadEvent::FunctionCallBatch { .. }
                | ThreadEvent::FunctionCallOutput { .. }
                | ThreadEvent::AssistantMessageCommitted { .. }
                | ThreadEvent::AssistantMessage { .. }
                    if history.entries().len() == before + 1 =>
                {
                    Some(record.sequence)
                }
                _ => None,
            };
            occurrences.resize(history.entries().len(), source);
        }
    }
    Ok(())
}

/// A compatible reader may understand the persisted cut and summary even when
/// newer checkpoint metadata cannot be reconstructed. Scope and sequence still
/// use the same validator as the normal replay path.
fn checkpoint_summary(record: &ThreadRecord) -> Option<&str> {
    let (through, summary) = match &record.event {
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
        } => (*compacted_through_sequence, summary),
        _ => return None,
    };
    ensure_valid_checkpoint(record, through, summary).ok()?;
    Some(summary)
}

/// Preserve a checkpoint's verified retained text (and its public tool window
/// if the source projection is still trustworthy). Never revive compacted-away
/// history or reconstruct private provider/permission state from damaged data.
fn readable_checkpoint(
    prefix: &[ThreadRecord],
    record: &ThreadRecord,
    summary: &str,
    origin: Option<&crate::subagent_context::SubagentOrigin>,
) -> (InMemoryHistory, u64) {
    let mut history = InMemoryHistory::new();
    history.replace_with_compaction_summary(summary.to_owned());
    let mut next_call_id = 1;
    match &record.event {
        ThreadEvent::InputCompactionCheckpoint {
            preserved_inputs,
            tool_window,
            pending_collaboration,
            ..
        } => {
            // Each surviving reference must be proven by the original record;
            // a missing reference must not hide its other intact neighbours.
            let mut users = super::CompactionUserInputs {
                references: Vec::new(),
                entries: Vec::new(),
            };
            let mut previous = 0;
            for reference in preserved_inputs {
                if reference.sequence <= previous {
                    continue;
                }
                previous = reference.sequence;
                if let Ok(entries) =
                    super::compaction_provenance::resolve(prefix, std::slice::from_ref(reference))
                {
                    users.references.push(reference.clone());
                    users.entries.extend(entries);
                }
            }
            let window = tool_window.as_ref().and_then(|reference| {
                let (projection, _) = project_history(prefix, origin, true).ok()?;
                let excluded = positions_of_pending(&projection, prefix, pending_collaboration);
                projection.resolve(reference, &excluded).ok()
            });
            if let Some(window) = &window {
                next_call_id = window.next_call_id();
            }
            let retained = super::compaction_window::merge_entries(&users, window.as_ref());
            // Portable window resolution ensures call/output pairs. On an error,
            // retain verified inputs instead of installing a partial tool batch.
            let mut candidate = history.clone();
            if super::compaction_window::append_entries(
                &mut candidate,
                retained.into_iter().map(|(_, e)| e),
            )
            .is_ok()
                && !candidate.has_pending_calls()
            {
                history = candidate;
            } else {
                next_call_id = 1;
                for entry in users.entries {
                    append_retained_inputs(&mut history, vec![entry]);
                }
            }
        }
        ThreadEvent::ImageCompactionCheckpoint {
            preserved_images, ..
        } => {
            for image in preserved_images {
                if prefix.iter().any(|r| matches!(&r.event, ThreadEvent::ImageUserMessageSubmitted {content,image_attachments,..} if content==&image.content && image_attachments==&image.attachments)) {
                    history.append_user_message(format!("{}\n[Historical image retained as text]", image.content));
                }
            }
        }
        ThreadEvent::WorldStateCompactionCheckpoint {
            model_context: Some(ModelContextTransition::PreSamplingDownshift),
            ..
        }
        | ThreadEvent::SkillsCompactionCheckpoint {
            model_context: Some(ModelContextTransition::PreSamplingDownshift),
            ..
        }
        | ThreadEvent::CompactionCheckpoint {
            model_context: Some(ModelContextTransition::PreSamplingDownshift),
            ..
        }
        | ThreadEvent::CollaborationCompactionCheckpoint {
            model_context: Some(ModelContextTransition::PreSamplingDownshift),
            ..
        } => {
            if let Some(start) = prefix
                .iter()
                .rposition(|r| matches!(r.event, ThreadEvent::TurnStarted { .. }))
                && let Ok(inputs) = pre_sampling_input(&prefix[start + 1..])
            {
                append_retained_inputs(&mut history, inputs);
            }
        }
        _ => {}
    }
    let pending_collaboration = match &record.event {
        ThreadEvent::InputCompactionCheckpoint {
            pending_collaboration,
            ..
        }
        | ThreadEvent::ImageCompactionCheckpoint {
            pending_collaboration,
            ..
        }
        | ThreadEvent::WorldStateCompactionCheckpoint {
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
        } => pending_collaboration.as_slice(),
        _ => &[],
    };
    let mut ids = HashSet::new();
    for message in pending_collaboration {
        if message.is_valid()
            && ids.insert(&message.id)
            && collaboration_source(prefix, message).is_some()
        {
            history.append_collaboration(message.clone());
        }
    }
    (history, next_call_id)
}

/// Used only after damaged old records fail normal typed replay. Keep readable
/// conversation and complete Call/Output pairs, never reconstruct permission or
/// opaque provider state from damaged metadata. The physical journal is untouched.
pub(super) fn recover_readable_history(
    records: &[ThreadRecord],
    origin: Option<&crate::subagent_context::SubagentOrigin>,
) -> (InMemoryHistory, u64) {
    let (mut history, mut next_id, start) = if let Some((index, summary)) = records
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, record)| checkpoint_summary(record).map(|summary| (index, summary)))
    {
        match project_history(&records[..=index], origin, true) {
            Ok((projection, next_id)) => (projection.history, next_id, index + 1),
            Err(_) => {
                let (history, next_id) =
                    readable_checkpoint(&records[..index], &records[index], summary, origin);
                (history, next_id, index + 1)
            }
        }
    } else {
        (
            origin.map_or_else(InMemoryHistory::new, |o| o.initial_history()),
            1,
            0,
        )
    };
    let mut pending = HashMap::<(String, u64, u64), CallId>::new();
    fn close(history: &mut InMemoryHistory, pending: &mut HashMap<(String, u64, u64), CallId>) {
        for (_, id) in pending.drain() {
            let _ = history.append_output(FunctionCallOutput::failure(id, OUTCOME_UNKNOWN_CONTENT));
        }
    }
    let completed: HashSet<_> = records
        .iter()
        .filter(|r| matches!(r.event, ThreadEvent::TurnCompleted { .. }))
        .map(|r| (r.session_id.clone(), r.turn_id))
        .collect();
    for record in &records[start..] {
        let scope = record.session_id.clone().zip(record.turn_id);
        match &record.event {
            ThreadEvent::TurnStarted { .. }
            | ThreadEvent::Interrupted { .. }
            | ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::TurnRevised => close(&mut history, &mut pending),
            ThreadEvent::UserMessage { content }
            | ThreadEvent::UserMessageSubmitted { content, .. }
            | ThreadEvent::SkillUserMessageSubmitted { content, .. } => {
                history.append_user_message(content.clone())
            }
            ThreadEvent::ImageUserMessageSubmitted { content, .. } => history.append_user_message(
                format!("{content}\n[Historical image metadata unavailable]"),
            ),
            ThreadEvent::AssistantMessageCommitted { content, .. } => {
                close(&mut history, &mut pending);
                history.append_assistant_message_with_state(content.clone(), Default::default());
            }
            ThreadEvent::AssistantMessage { content, .. }
                if completed.contains(&(record.session_id.clone(), record.turn_id)) =>
            {
                close(&mut history, &mut pending);
                history.append_assistant_message_with_state(content.clone(), Default::default());
            }
            ThreadEvent::FunctionCallBatch { calls, .. } => {
                close(&mut history, &mut pending);
                let Some((session, turn)) = scope else {
                    continue;
                };
                let mut restored = Vec::new();
                let mut keys = Vec::new();
                let mut seen = HashSet::new();
                for call in calls {
                    if !seen.insert(call.call_id) {
                        continue;
                    }
                    let id = CallId::new(next_id);
                    next_id += 1;
                    restored.push(FunctionCall::new(
                        id,
                        ProviderCallId::new(call.provider_call_id.clone()),
                        call.tool_name.clone(),
                        call.arguments.clone(),
                    ));
                    keys.push(((session.clone(), turn, call.call_id), id));
                }
                if history
                    .append_call_batch(FunctionCallBatch::new(restored))
                    .is_ok()
                {
                    pending.extend(keys);
                }
            }
            ThreadEvent::FunctionCallOutput {
                call_id,
                content,
                is_error,
                failed_execution,
                ..
            } => {
                if let Some((session, turn)) = scope
                    && let Some(id) = pending.remove(&(session, turn, *call_id))
                {
                    let mut output = if *is_error {
                        FunctionCallOutput::failure(id, content.clone())
                    } else {
                        FunctionCallOutput::success(id, content.clone())
                    };
                    if *is_error {
                        output.failed_execution = *failed_execution;
                    }
                    let _ = history.append_output(output);
                }
            }
            ThreadEvent::SkillFunctionCallOutput {
                call_id, content, ..
            } => {
                if let Some((session, turn)) = scope
                    && let Some(id) = pending.remove(&(session, turn, *call_id))
                {
                    let _ = history.append_output(FunctionCallOutput::success(id, content.clone()));
                }
            }
            ThreadEvent::CallOutcomeUnknown {
                interrupted_session_id,
                interrupted_turn_id,
                call_id,
            } => {
                if let Some(id) = pending.remove(&(
                    interrupted_session_id.clone(),
                    *interrupted_turn_id,
                    *call_id,
                )) {
                    let _ = history
                        .append_output(FunctionCallOutput::failure(id, OUTCOME_UNKNOWN_CONTENT));
                }
            }
            _ => {}
        }
    }
    close(&mut history, &mut pending);
    (history, next_id)
}
