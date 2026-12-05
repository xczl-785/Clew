//! A bounded recent tool exchange retained by durable record identity, never a
//! second execution or a provider-native continuation.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;

use super::{CompactionUserInputs, ThreadEvent, ThreadRecord, ThreadStoreError};
use crate::history::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, InMemoryHistory,
    ProviderCallId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CompactionToolWindowRef {
    pub(crate) batch_sequence: u64,
    pub(super) output_sequences: Vec<u64>,
    // Captured from the live Agent before committing the replacement. New
    // Calls must give the same portable alias before and after reopening.
    next_call_id: u64,
}

pub(crate) struct CompactionToolWindow {
    pub(super) reference: CompactionToolWindowRef,
    entries: Vec<HistoryEntry>,
}

fn is_latest_regular_turn(records: &[ThreadRecord], batch: &ThreadRecord) -> bool {
    records.iter().rev().find(|record| {
        matches!(&record.event, ThreadEvent::TurnStarted { task_kind, .. } if task_kind.is_regular())
    }).is_some_and(|started| batch.session_id == started.session_id && batch.turn_id == started.turn_id)
}

// Use only a complete most recent ordinary batch in the current active window.
// A previous checkpoint, open or mixed-scope batch, special Skill receipt or
// unknown outcome is not permission to reconstruct/simulate a tool result.
pub(super) fn select(
    records: &[ThreadRecord],
    next_call_id: u64,
) -> Result<Option<CompactionToolWindow>, ThreadStoreError> {
    let Some(index) = records.iter().rposition(|record| {
        record.event.is_compaction_checkpoint()
            || matches!(record.event, ThreadEvent::FunctionCallBatch { .. })
    }) else {
        return Ok(None);
    };
    let batch = &records[index];
    let ThreadEvent::FunctionCallBatch { calls, .. } = &batch.event else {
        return Ok(None);
    };
    let output_sequences: Vec<_> = records[index + 1..]
        .iter()
        .take_while(|record| {
            record.session_id == batch.session_id
                && record.turn_id == batch.turn_id
                && record.step_id == batch.step_id
        })
        .take_while(|record| matches!(record.event, ThreadEvent::FunctionCallOutput { .. }))
        .map(|record| record.sequence)
        .collect();
    if calls.is_empty()
        || output_sequences.len() != calls.len()
        || !is_latest_regular_turn(records, batch)
    {
        return Ok(None);
    }
    resolve(
        records,
        &CompactionToolWindowRef {
            batch_sequence: batch.sequence,
            output_sequences,
            next_call_id,
        },
    )
    .map(Some)
}

pub(super) fn resolve(
    records: &[ThreadRecord],
    reference: &CompactionToolWindowRef,
) -> Result<CompactionToolWindow, ThreadStoreError> {
    let index = records.partition_point(|record| record.sequence < reference.batch_sequence);
    let batch = records
        .get(index)
        .filter(|record| record.sequence == reference.batch_sequence)
        .ok_or(ThreadStoreError::InvalidRecord)?;
    let ThreadEvent::FunctionCallBatch {
        calls,
        assistant_state,
    } = &batch.event
    else {
        return Err(ThreadStoreError::InvalidRecord);
    };
    if calls.is_empty()
        || reference.next_call_id <= calls.len() as u64
        || reference.next_call_id == u64::MAX
        || calls.len() != reference.output_sequences.len()
        || batch.session_id.is_none()
        || batch.turn_id.is_none()
        || batch.step_id.is_none()
        || !is_latest_regular_turn(records, batch)
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let mut ids = HashMap::new();
    let calls: Vec<_> = calls
        .iter()
        .enumerate()
        .map(|(index, call)| {
            let id = CallId::new(index as u64 + 1);
            ids.insert(call.call_id, id);
            FunctionCall::new(
                id,
                ProviderCallId::new(call.provider_call_id.clone()),
                call.tool_name.clone(),
                call.arguments.clone(),
            )
        })
        .collect();
    if ids.len() != calls.len() {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let mut entries = vec![HistoryEntry::FunctionCallBatch(
        FunctionCallBatch::new(calls).with_state(assistant_state.public_transcript(true)),
    )];
    for (offset, sequence) in reference.output_sequences.iter().enumerate() {
        let output = records
            .get(index + 1 + offset)
            .filter(|record| {
                record.sequence == *sequence
                    && record.session_id == batch.session_id
                    && record.turn_id == batch.turn_id
                    && record.step_id == batch.step_id
            })
            .ok_or(ThreadStoreError::InvalidRecord)?;
        let ThreadEvent::FunctionCallOutput {
            call_id,
            content,
            is_error,
            ..
        } = &output.event
        else {
            return Err(ThreadStoreError::InvalidRecord);
        };
        let id = ids.remove(call_id).ok_or(ThreadStoreError::InvalidRecord)?;
        // The result is a historical fact; its former approval is not carried.
        let output = if *is_error {
            FunctionCallOutput::failure(id, content.clone())
        } else {
            FunctionCallOutput::success(id, content.clone())
        };
        entries.push(HistoryEntry::FunctionCallOutput(output));
    }
    if records[index + entries.len()..]
        .iter()
        .any(|record| record.event.is_compaction_checkpoint())
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(CompactionToolWindow {
        reference: reference.clone(),
        entries,
    })
}

impl CompactionToolWindow {
    // Canonical request history retains the actual latest batch. Match its
    // structured identity and closed shape, not rendering or user text.
    pub(crate) fn source_range(&self, history: &[HistoryEntry]) -> Option<Range<usize>> {
        let start = history
            .iter()
            .rposition(|entry| matches!(entry, HistoryEntry::FunctionCallBatch(_)))?;
        let mut current = history
            .get(start..start.checked_add(self.entries.len())?)?
            .iter();
        let (
            Some(HistoryEntry::FunctionCallBatch(live)),
            HistoryEntry::FunctionCallBatch(retained),
        ) = (current.next(), &self.entries[0])
        else {
            return None;
        };
        if live.calls().len() != retained.calls().len()
            || !live.calls().iter().zip(retained.calls()).all(|(a, b)| {
                a.provider_call_id() == b.provider_call_id()
                    && a.tool_name() == b.tool_name()
                    && a.arguments() == b.arguments()
            })
        {
            return None;
        }
        for (a, b) in current.zip(&self.entries[1..]) {
            let (HistoryEntry::FunctionCallOutput(a), HistoryEntry::FunctionCallOutput(b)) = (a, b)
            else {
                return None;
            };
            let caller = live
                .calls()
                .iter()
                .position(|call| call.id() == a.call_id());
            let referent = retained
                .calls()
                .iter()
                .position(|call| call.id() == b.call_id());
            if caller != referent
                || caller.is_none()
                || a.content() != b.content()
                || a.is_error() != b.is_error()
            {
                return None;
            }
        }
        Some(start..start + self.entries.len())
    }

    pub(crate) fn entries_before_user(&self, sequence: u64) -> usize {
        if self.reference.batch_sequence < sequence {
            self.entries.len()
        } else {
            0
        }
    }

    pub(super) fn next_call_id(&self) -> u64 {
        self.reference.next_call_id
    }
}

pub(crate) fn merge_entries(
    inputs: &CompactionUserInputs,
    window: Option<&CompactionToolWindow>,
) -> Vec<HistoryEntry> {
    let mut entries = inputs.entries.clone();
    if let Some(window) = window {
        let at = inputs
            .references
            .partition_point(|input| input.sequence < window.reference.batch_sequence);
        entries.splice(at..at, window.entries.iter().cloned());
    }
    entries
}

pub(super) fn append_entries(
    history: &mut InMemoryHistory,
    entries: Vec<HistoryEntry>,
) -> Result<(), ThreadStoreError> {
    for entry in entries {
        match entry {
            HistoryEntry::FunctionCallBatch(batch) => history
                .append_call_batch(batch)
                .map_err(ThreadStoreError::InvalidHistory)?,
            HistoryEntry::FunctionCallOutput(output) => history
                .append_output(output)
                .map_err(ThreadStoreError::InvalidHistory)?,
            input => super::append_retained_inputs(history, vec![input]),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::AssistantState;
    use crate::thread_store::{PersistedCall, THREAD_SCHEMA_VERSION};

    fn record(sequence: u64, event: ThreadEvent) -> ThreadRecord {
        ThreadRecord {
            schema_version: THREAD_SCHEMA_VERSION,
            sequence,
            thread_id: "fixture".into(),
            session_id: Some("fixture-session".into()),
            turn_id: Some(1),
            step_id: Some(1),
            event,
        }
    }

    fn batch() -> Vec<ThreadRecord> {
        let calls = [1, 2]
            .into_iter()
            .map(|id| {
                PersistedCall::from_call(&FunctionCall::new(
                    CallId::new(id),
                    ProviderCallId::new(format!("fixture-{id}")),
                    "fixture_tool",
                    "{}",
                ))
            })
            .collect();
        let output = |sequence, call_id| {
            record(
                sequence,
                ThreadEvent::FunctionCallOutput {
                    call_id,
                    content: format!("result-{call_id}"),
                    is_error: false,
                    approval: None,
                },
            )
        };
        vec![
            record(
                1,
                ThreadEvent::TurnStarted {
                    task_kind: crate::TaskKind::Regular,
                    sampled_model_context: None,
                },
            ),
            record(
                2,
                ThreadEvent::FunctionCallBatch {
                    calls,
                    assistant_state: AssistantState::default(),
                },
            ),
            output(3, 2),
            output(4, 1),
        ]
    }

    #[test]
    fn retained_window_refuses_partial_cross_scope_or_already_retired_batches() {
        let mut records = batch();
        let window = select(&records, 7).unwrap().unwrap();
        assert_eq!(window.entries.len(), 3);
        assert_eq!(window.next_call_id(), 7);
        assert!(select(&records[..3], 7).unwrap().is_none());
        let mut partial = window.reference.clone();
        partial.output_sequences.pop();
        assert!(resolve(&records, &partial).is_err());
        let mut overlapping = window.reference.clone();
        overlapping.next_call_id = 2;
        assert!(resolve(&records, &overlapping).is_err());
        records[3].session_id = Some("other-session".into());
        assert!(select(&records, 7).unwrap().is_none());
        assert!(resolve(&records, &window.reference).is_err());
        records[3].session_id = Some("fixture-session".into());
        records.push(record(
            5,
            ThreadEvent::CompactionCheckpoint {
                compacted_through_sequence: 4,
                summary: "already retired".into(),
                model_context: None,
            },
        ));
        assert!(select(&records, 7).unwrap().is_none());
        assert!(resolve(&records, &window.reference).is_err());
    }
}
