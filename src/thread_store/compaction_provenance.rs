//! Select from effective input events, not from rendered model strings.
use super::{ThreadEvent, ThreadRecord, ThreadStoreError};
use crate::HistoryEntry;
use serde::{Deserialize, Serialize};

const RECENT_INPUTS: usize = 4;
const RECENT_TEXT_BYTES: usize = 4 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CompactionInputRef {
    pub(crate) sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) input_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    excerpt: Option<(usize, usize)>,
}

impl CompactionInputRef {
    pub(crate) fn is_exact(&self) -> bool {
        self.excerpt.is_none()
    }
}

pub(crate) struct CompactionUserInputs {
    pub(crate) references: Vec<CompactionInputRef>,
    pub(crate) entries: Vec<HistoryEntry>,
}

fn original(record: &ThreadRecord) -> Option<(Option<&str>, &str)> {
    if record.step_id.is_some() || record.session_id.is_none() || record.turn_id.is_none() {
        return None;
    }
    match &record.event {
        ThreadEvent::UserMessage { content } => Some((None, content)),
        ThreadEvent::UserMessageSubmitted { input_id, content }
        | ThreadEvent::SkillUserMessageSubmitted {
            input_id, content, ..
        }
        | ThreadEvent::ImageUserMessageSubmitted {
            input_id, content, ..
        } => Some((Some(input_id), content)),
        ThreadEvent::PeerThreadMessage { input, .. } if input.is_valid() => {
            Some((Some(input.dispatch_id()), input.body()))
        }
        _ => None,
    }
}

fn excerpt(text: &str, remaining: usize) -> Option<(usize, usize)> {
    if text.len() <= remaining {
        return None;
    }
    let mut start = remaining / 2;
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = text.len() - (remaining - start);
    while !text.is_char_boundary(end) {
        end += 1;
    }
    Some((start, end))
}

pub(super) fn select(
    records: &[ThreadRecord],
    active_scope: Option<&(String, u64)>,
) -> Result<CompactionUserInputs, ThreadStoreError> {
    let mut recent_budget = RECENT_TEXT_BYTES;
    let mut recent_count = 0;
    let mut references = Vec::new();
    for record in records.iter().rev() {
        let Some((input_id, content)) = original(record) else {
            continue;
        };
        let current = active_scope.is_some_and(|(session, turn)| {
            record.session_id.as_ref() == Some(session) && record.turn_id == Some(*turn)
        });
        // The active delegated input is exact; prior Peer inputs are not
        // human constraints and never take a slot in the recent-user budget.
        if matches!(
            record.event,
            ThreadEvent::PeerThreadMessage { historical, .. } if !current || historical
        ) {
            continue;
        }
        if !current && (recent_count == RECENT_INPUTS || recent_budget == 0) {
            break;
        }
        // A historical image alone does not supply textual task scope; never
        // turn its old pixels into new live attachments. Current pure images stay.
        if !current && content.trim().is_empty() {
            continue;
        }
        let clip = if current {
            None
        } else {
            recent_count += 1;
            let clip = excerpt(content, recent_budget);
            recent_budget = recent_budget.saturating_sub(content.len());
            clip
        };
        if clip == Some((0, content.len())) {
            // The remaining byte budget may be narrower than a single scalar.
            break;
        }
        references.push(CompactionInputRef {
            sequence: record.sequence,
            input_id: input_id.map(str::to_owned),
            excerpt: clip,
        });
    }
    references.reverse();
    let entries = resolve(records, &references)?;
    Ok(CompactionUserInputs {
        references,
        entries,
    })
}

/// Reconstruct exactly the selected source, including an edited input projected
/// by effective_records. Model and renderer cannot choose or forge these anchors.
pub(super) fn resolve(
    records: &[ThreadRecord],
    references: &[CompactionInputRef],
) -> Result<Vec<HistoryEntry>, ThreadStoreError> {
    let mut cursor = 0;
    let mut previous = 0;
    let mut entries = Vec::with_capacity(references.len());
    for reference in references {
        if reference.sequence <= previous {
            return Err(ThreadStoreError::InvalidRecord);
        }
        previous = reference.sequence;
        while records
            .get(cursor)
            .is_some_and(|record| record.sequence < reference.sequence)
        {
            cursor += 1;
        }
        // An effective edit can project TurnStarted and UserMessageSubmitted
        // from one physical record. Only the latter is a valid source.
        let source = loop {
            let record = records
                .get(cursor)
                .filter(|record| record.sequence == reference.sequence)
                .ok_or(ThreadStoreError::InvalidRecord)?;
            cursor += 1;
            if let Some((id, text)) = original(record) {
                break (record, id, text);
            }
        };
        let (record, input_id, content) = source;
        if input_id != reference.input_id.as_deref() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let entry = if let ThreadEvent::PeerThreadMessage { input, .. } = &record.event {
            if reference.excerpt.is_some() {
                return Err(ThreadStoreError::InvalidRecord);
            }
            HistoryEntry::PeerThread(input.clone())
        } else if let Some((head, tail)) = reference.excerpt {
            if head >= tail || !content.is_char_boundary(head) || !content.is_char_boundary(tail) {
                return Err(ThreadStoreError::InvalidRecord);
            }
            HistoryEntry::UserMessage(format!(
                "[Earlier original user input, excerpt; not a new request]\n{}\n[... omitted ...]\n{}",
                &content[..head],
                &content[tail..],
            ))
        } else {
            match &record.event {
                ThreadEvent::ImageUserMessageSubmitted {
                    image_attachments, ..
                } => HistoryEntry::UserMessageWithImages {
                    content: content.to_owned(),
                    attachments: image_attachments.clone(),
                },
                _ => HistoryEntry::UserMessage(content.to_owned()),
            }
        };
        entries.push(entry);
    }
    Ok(entries)
}

impl super::JsonlThreadStore {
    #[cfg(test)]
    pub(crate) fn compaction_user_inputs(&self) -> Result<CompactionUserInputs, ThreadStoreError> {
        self.compaction_inputs_and_source()
            .map(|(inputs, _)| inputs)
    }

    pub(crate) fn compaction_inputs_and_source(
        &self,
    ) -> Result<
        (
            CompactionUserInputs,
            Option<super::compaction_window::CompactionProjection>,
        ),
        ThreadStoreError,
    > {
        // A child's initial message is a parent assignment, not human chat provenance.
        if self.subagent_origin.is_some() {
            return Ok((
                CompactionUserInputs {
                    references: Vec::new(),
                    entries: Vec::new(),
                },
                None,
            ));
        }
        let raw = self.compaction_records()?;
        let effective = super::edit::effective_records(&raw)?;
        let users = select(&effective, self.active_turn.as_ref())?;
        let recent = if users.references.is_empty() {
            None
        } else {
            match super::projection::compaction_source(&effective[1..]) {
                Ok(projection) => Some(projection),
                Err(ThreadStoreError::IncompleteTurn) => None,
                // The recovered conversation can still be summarized. A tool
                // window with unverified occurrence anchors cannot be retained.
                Err(_) if self.has_compatibility_recovery() => None,
                Err(error) => return Err(error),
            }
        };
        Ok((users, recent))
    }

    pub(super) fn compaction_records(
        &self,
    ) -> Result<std::sync::Arc<[ThreadRecord]>, ThreadStoreError> {
        if let Some((sequence, records)) = &*self
            .compaction_read_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            && *sequence == self.next_sequence
        {
            return Ok(records.clone());
        }
        let parsed = self.read_handle.committed_records()?;
        let raw = parsed.records;
        if parsed.valid_length != parsed.total_length
            || raw.last().and_then(|record| record.sequence.checked_add(1))
                != Some(self.next_sequence)
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let (thread_id, repository) = super::validate_thread_header(&raw, &self.path)?;
        if thread_id != self.thread_id || repository != self.repository {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        let raw: std::sync::Arc<[ThreadRecord]> = raw.into();
        *self
            .compaction_read_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((self.next_sequence, raw.clone()));
        Ok(raw)
    }

    /// Recompute from committed, unrevised occurrences on every compaction.
    /// Model summaries and result text are never parsed as execution evidence.
    pub(crate) fn append_execution_handoff(
        &self,
        summary: &mut String,
        retained: Option<&super::CompactionToolWindow>,
    ) -> Result<(), ThreadStoreError> {
        let raw = self.compaction_records()?;
        let records = super::edit::effective_records(&raw)?;
        append_execution_handoff(summary, &records, retained);
        Ok(())
    }
}

fn append_execution_handoff(
    summary: &mut String,
    records: &[ThreadRecord],
    retained: Option<&super::CompactionToolWindow>,
) {
    use crate::history::FailedExecution;
    let mut added = false;
    for (i, record) in records.iter().enumerate() {
        let ThreadEvent::FunctionCallBatch { calls, .. } = &record.event else {
            continue;
        };
        if retained.is_some_and(|window| window.retains_sequence(record.sequence)) {
            continue;
        }
        // Calls can reuse both provider and local IDs after a checkpoint.
        // Only associate outputs within this batch's durable occurrence.
        let mut outcomes = std::collections::HashMap::new();
        for next in &records[i + 1..] {
            match &next.event {
                ThreadEvent::FunctionCallBatch { .. } => break,
                ThreadEvent::FunctionCallOutput {
                    call_id,
                    is_error,
                    failed_execution,
                    ..
                } => {
                    let status = if *is_error { "error" } else { "completed" };
                    outcomes.insert(
                        *call_id,
                        (
                            status,
                            FailedExecution::status(*is_error, *failed_execution),
                        ),
                    );
                }
                ThreadEvent::SkillFunctionCallOutput { call_id, .. } => {
                    outcomes.insert(*call_id, ("completed", "completed"));
                }
                _ => (),
            }
        }
        let outcome = |call: &super::PersistedCall| {
            outcomes
                .get(&call.call_id)
                .copied()
                .unwrap_or(("unknown", "unknown"))
        };
        if calls.iter().all(|call| outcome(call).1 == "completed") {
            continue;
        }
        if !added {
            summary.push_str("\n\n[Historical tool results recorded by the host. Do not repeat completed calls. Check the target or receipt for unknown or unconfirmed effects. Correct unstarted calls only under current authorization.]");
            added = true;
        }
        for call in calls {
            let (status, execution) = outcome(call);
            summary.push('\n');
            summary.push_str(&serde_json::json!({
                "session":record.session_id,"turn":record.turn_id,"step":record.step_id,
                "call_id":call.call_id,"tool":call.tool_name,"status":status,"execution":execution
            }).to_string());
        }
    }
}
