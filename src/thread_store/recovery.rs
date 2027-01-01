//! Detect interrupted turns and synthesize the existing repair records.
use super::*;

#[derive(Debug)]
pub(super) struct IncompleteTurnRepair {
    pub(super) session_id: String,
    pub(super) turn_id: u64,
    pub(super) unresolved_call_ids: Vec<u64>,
}

pub(super) fn find_incomplete_turn(
    records: &[ThreadRecord],
) -> Result<Option<IncompleteTurnRepair>, ThreadStoreError> {
    let mut active_turn: Option<(String, u64)> = None;
    let mut pending = Vec::new();
    let mut repair_started = false;

    for record in records {
        if record.event.unknown_context_transition() {
            continue;
        }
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
            ThreadEvent::CommandActivity { .. } | ThreadEvent::Unknown => {}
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
            ThreadEvent::Unknown
            | ThreadEvent::WorldState { .. }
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

pub(super) fn extend_with_repair_records(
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
            sequence: records.last().map_or(1, |r| r.sequence.saturating_add(1)),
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
        sequence: records.last().map_or(1, |r| r.sequence.saturating_add(1)),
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
