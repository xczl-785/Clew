//! Protocol-safe suffixes of the effective projected transcript, by durable occurrence.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

use super::{CompactionUserInputs, ThreadStoreError};
use crate::history::{CallId, FunctionCall, FunctionCallBatch, HistoryEntry, InMemoryHistory};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CompactionToolWindowRef {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sequences: Vec<u64>,
    // Read the already published experimental single-batch candidate without
    // using that format for any new checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    batch_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    output_sequences: Vec<u64>,
    next_call_id: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    output_excerpts: Vec<OutputExcerptRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OutputExcerptRef {
    sequence: u64,
    head_bytes: usize,
    tail_bytes: usize,
}

impl CompactionToolWindowRef {
    pub(super) fn remap(&mut self, mut map: impl FnMut(u64) -> Option<u64>) -> Option<()> {
        if let Some(sequence) = &mut self.batch_sequence {
            *sequence = map(*sequence)?;
        }
        for sequence in self.output_sequences.iter_mut().chain(&mut self.sequences) {
            *sequence = map(*sequence)?;
        }
        for excerpt in &mut self.output_excerpts {
            excerpt.sequence = map(excerpt.sequence)?;
        }
        Some(())
    }

    pub(super) fn has_excerpts(&self) -> bool {
        !self.output_excerpts.is_empty()
    }

    fn source_sequences(&self) -> Option<(Vec<u64>, bool)> {
        match (self.sequences.is_empty(), self.batch_sequence) {
            (false, None) if self.output_sequences.is_empty() => {
                Some((self.sequences.clone(), false))
            }
            (true, Some(batch)) if !self.output_sequences.is_empty() && !self.has_excerpts() => {
                Some((
                    std::iter::once(batch)
                        .chain(self.output_sequences.iter().copied())
                        .collect(),
                    true,
                ))
            }
            _ => None,
        }
    }
}

pub(crate) struct CompactionToolWindow {
    pub(super) reference: CompactionToolWindowRef,
    entries: Vec<HistoryEntry>,
}

impl CompactionToolWindow {
    pub(super) fn retains_sequence(&self, sequence: u64) -> bool {
        self.reference.sequences.contains(&sequence)
            || self.reference.batch_sequence == Some(sequence)
    }

    pub(super) fn next_call_id(&self) -> u64 {
        self.reference.next_call_id
    }

    pub(crate) fn tail_estimate(&self) -> u64 {
        crate::model::ModelRequest::new(String::new(), self.entries.clone(), Vec::new())
            .estimated_history_tokens()
    }

    pub(crate) fn has_excerpts(&self) -> bool {
        self.reference.has_excerpts()
    }
}

/// A source index is the slot of an effective durable occurrence, not a
/// rendered message or a search by text. Host-only entries have no raw tail.
pub(crate) struct CompactionProjection {
    pub(super) history: InMemoryHistory,
    pub(super) occurrences: Vec<Option<u64>>,
}

impl CompactionProjection {
    pub(crate) fn marker(&self, index: usize) -> Option<u64> {
        self.occurrences.get(index).copied().flatten()
    }

    /// The Agent appends the next WorldState at the end of its history. All
    /// actual dialogue slots must already agree with the effective projection.
    pub(crate) fn aligns_with(&self, live: &[HistoryEntry]) -> bool {
        let canonical = self.history.entries();
        let Some(prefix) = live.get(..canonical.len()) else {
            return false;
        };
        if !live[canonical.len()..]
            .iter()
            .all(|entry| matches!(entry, HistoryEntry::WorldState(_)))
        {
            return false;
        }
        let mut ids = HashMap::new();
        for (a, b) in canonical.iter().zip(prefix) {
            match (a, b) {
                (HistoryEntry::FunctionCallBatch(a), HistoryEntry::FunctionCallBatch(b)) => {
                    if a.calls().len() != b.calls().len()
                        || a.assistant_state() != b.assistant_state()
                    {
                        return false;
                    }
                    for (a, b) in a.calls().iter().zip(b.calls()) {
                        if a.provider_call_id() != b.provider_call_id()
                            || a.tool_name() != b.tool_name()
                            || a.arguments() != b.arguments()
                        {
                            return false;
                        }
                        ids.insert(a.id(), b.id());
                    }
                }
                (HistoryEntry::FunctionCallOutput(a), HistoryEntry::FunctionCallOutput(b)) => {
                    if ids.get(&a.call_id()) != Some(&b.call_id())
                        || a.content() != b.content()
                        || a.is_error() != b.is_error()
                        || a.failed_execution != b.failed_execution
                        || a.approval() != b.approval()
                        || a.skill_use() != b.skill_use()
                    {
                        return false;
                    }
                }
                _ if a != b => return false,
                _ => {}
            }
        }
        true
    }

    /// Candidate cut points in newest-to-oldest order. A complete tool
    /// batch is one indivisible unit; unknown or unavailable source is a
    /// barrier. Current host facts are rebuilt, not selected as dialogue.
    pub(crate) fn suffix(&self, excluded: &HashSet<usize>) -> (Vec<usize>, Vec<usize>) {
        let history = self.history.entries();
        let mut units: Vec<Vec<usize>> = Vec::new();
        let mut cursor = history.len();
        while cursor > 0 {
            let index = cursor - 1;
            if excluded.contains(&index)
                || matches!(
                    history[index],
                    HistoryEntry::WorldState(_) | HistoryEntry::SkillUsageManifest(_)
                )
            {
                cursor -= 1;
                continue;
            }
            match &history[index] {
                HistoryEntry::FunctionCallOutput(_) => {
                    let mut start = index;
                    while start > 0 && matches!(history[start], HistoryEntry::FunctionCallOutput(_))
                    {
                        start -= 1;
                    }
                    let HistoryEntry::FunctionCallBatch(batch) = &history[start] else {
                        break;
                    };
                    let mut calls: HashSet<_> =
                        batch.calls().iter().map(FunctionCall::id).collect();
                    if calls.is_empty()
                        || self.marker(start).is_none()
                        || excluded.contains(&start)
                        || !(start + 1..cursor).all(|i| {
                            self.marker(i).is_some()
                                && !excluded.contains(&i)
                                && matches!(&history[i], HistoryEntry::FunctionCallOutput(out)
                                    if calls.remove(&out.call_id()) && out.skill_use().is_none())
                        })
                        || !calls.is_empty()
                    {
                        break;
                    }
                    units.push((start..cursor).collect());
                    cursor = start;
                }
                HistoryEntry::UserMessage(_)
                | HistoryEntry::UserMessageWithImages { .. }
                | HistoryEntry::PeerThread(_)
                | HistoryEntry::Collaboration(_)
                | HistoryEntry::AssistantMessage(_)
                | HistoryEntry::AssistantMessageWithState { .. }
                    if self.marker(index).is_some() =>
                {
                    units.push(vec![index]);
                    cursor -= 1;
                }
                _ => break,
            }
        }
        let mut indexes = Vec::new();
        let mut cuts = Vec::new();
        for unit in units.into_iter().rev() {
            cuts.push(indexes.len());
            indexes.extend(unit);
        }
        cuts.reverse();
        (indexes, cuts)
    }

    pub(crate) fn window(
        &self,
        indices: &[usize],
        next_call_id: u64,
    ) -> Result<CompactionToolWindow, ThreadStoreError> {
        self.window_with_output_limit(indices, next_call_id, &[], 0)
    }

    /// Shortening is only considered for the one adjacent tool group in
    /// `boundary`, not for more recent exchanges that already fit.
    pub(crate) fn window_with_output_limit(
        &self,
        indices: &[usize],
        next_call_id: u64,
        boundary: &[usize],
        output_limit: usize,
    ) -> Result<CompactionToolWindow, ThreadStoreError> {
        let sequences = indices
            .iter()
            .map(|idx| self.marker(*idx).ok_or(ThreadStoreError::InvalidRecord))
            .collect::<Result<Vec<_>, _>>()?;
        let output_excerpts = boundary
            .iter()
            .filter_map(|i| match &self.history.entries()[*i] {
                HistoryEntry::FunctionCallOutput(output) => {
                    let (head_bytes, tail_bytes) = output.excerpt_at_most(output_limit)?;
                    let excerpt =
                        output.portable(output.call_id(), Some((head_bytes, tail_bytes)))?;
                    let original = crate::model::history_text_footprint(output.content());
                    let shortened = crate::model::history_text_footprint(excerpt.content());
                    if shortened.0 > original.0 || shortened.1 > original.1 || shortened == original
                    {
                        return None;
                    }
                    Some(OutputExcerptRef {
                        sequence: self.marker(*i)?,
                        head_bytes,
                        tail_bytes,
                    })
                }
                _ => None,
            })
            .collect();
        let reference = CompactionToolWindowRef {
            sequences,
            next_call_id,
            batch_sequence: None,
            output_sequences: Vec::new(),
            output_excerpts,
        };
        self.portable(indices, reference)
    }

    fn portable(
        &self,
        indices: &[usize],
        reference: CompactionToolWindowRef,
    ) -> Result<CompactionToolWindow, ThreadStoreError> {
        let mut seen = HashSet::new();
        if !indices
            .iter()
            .all(|idx| self.marker(*idx).is_some_and(|seq| seen.insert(seq)))
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let mut cuts = HashMap::new();
        for excerpt in &reference.output_excerpts {
            if cuts
                .insert(excerpt.sequence, (excerpt.head_bytes, excerpt.tail_bytes))
                .is_some()
            {
                return Err(ThreadStoreError::InvalidRecord);
            }
        }
        let mut pending = HashMap::new();
        let mut next_id = 1;
        let mut entries = Vec::with_capacity(indices.len());
        for index in indices {
            let entry = &self.history.entries()[*index];
            let entry = match entry {
                HistoryEntry::FunctionCallBatch(batch) if pending.is_empty() => {
                    let calls = batch
                        .calls()
                        .iter()
                        .map(|call| {
                            let id = CallId::new(next_id);
                            next_id += 1;
                            pending.insert(call.id(), id);
                            FunctionCall::new(
                                id,
                                call.provider_call_id().clone(),
                                call.tool_name(),
                                call.arguments(),
                            )
                        })
                        .collect();
                    HistoryEntry::FunctionCallBatch(
                        FunctionCallBatch::new(calls)
                            .with_state(batch.assistant_state().public_transcript(true)),
                    )
                }
                HistoryEntry::FunctionCallOutput(out) if out.skill_use().is_none() => {
                    let id = pending
                        .remove(&out.call_id())
                        .ok_or(ThreadStoreError::InvalidRecord)?;
                    let cut = self.marker(*index).and_then(|seq| cuts.remove(&seq));
                    HistoryEntry::FunctionCallOutput(
                        out.portable(id, cut)
                            .ok_or(ThreadStoreError::InvalidRecord)?,
                    )
                }
                HistoryEntry::AssistantMessageWithState { content, state }
                    if pending.is_empty() =>
                {
                    let state = state.public_transcript(false);
                    if state.is_empty() {
                        HistoryEntry::AssistantMessage(content.clone())
                    } else {
                        HistoryEntry::AssistantMessageWithState {
                            content: content.clone(),
                            state,
                        }
                    }
                }
                HistoryEntry::UserMessage(_)
                | HistoryEntry::UserMessageWithImages { .. }
                | HistoryEntry::PeerThread(_)
                | HistoryEntry::Collaboration(_)
                | HistoryEntry::AssistantMessage(_)
                    if pending.is_empty() =>
                {
                    entry.clone()
                }
                _ => return Err(ThreadStoreError::InvalidRecord),
            };
            entries.push(entry);
        }
        if !pending.is_empty()
            || !cuts.is_empty()
            || next_id > reference.next_call_id
            || reference.next_call_id == u64::MAX
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        Ok(CompactionToolWindow { reference, entries })
    }

    pub(super) fn resolve(
        &self,
        reference: &CompactionToolWindowRef,
        excluded: &HashSet<usize>,
    ) -> Result<CompactionToolWindow, ThreadStoreError> {
        let (sequences, legacy) = reference
            .source_sequences()
            .ok_or(ThreadStoreError::InvalidRecord)?;
        let indices = if legacy {
            // f34793d stored only a contiguous call+result group, even if
            // more recent public replies followed it.
            let start = self
                .occurrences
                .iter()
                .rposition(|seq| *seq == Some(sequences[0]))
                .ok_or(ThreadStoreError::InvalidRecord)?;
            let end = start
                .checked_add(sequences.len())
                .ok_or(ThreadStoreError::InvalidRecord)?;
            if !self.occurrences.get(start..end).is_some_and(|actual| {
                actual
                    .iter()
                    .copied()
                    .eq(sequences.iter().copied().map(Some))
            }) {
                return Err(ThreadStoreError::InvalidRecord);
            }
            (start..end).collect::<Vec<_>>()
        } else {
            let (indexes, cuts) = self.suffix(excluded);
            let start = indexes
                .len()
                .checked_sub(sequences.len())
                .ok_or(ThreadStoreError::InvalidRecord)?;
            if !cuts.contains(&start)
                || !indexes[start..]
                    .iter()
                    .map(|i| self.marker(*i))
                    .eq(sequences.into_iter().map(Some))
            {
                return Err(ThreadStoreError::InvalidRecord);
            }
            indexes[start..].to_vec()
        };
        self.portable(&indices, reference.clone())
    }
}

/// The same occurrence can be a mandatory 01 input and part of the suffix.
/// The projected suffix supplies the exact value; never deduplicate by text.
pub(crate) fn merge_entries(
    inputs: &CompactionUserInputs,
    window: Option<&CompactionToolWindow>,
) -> Vec<(u64, HistoryEntry)> {
    let originals: Vec<_> = inputs
        .references
        .iter()
        .zip(&inputs.entries)
        .map(|(reference, entry)| (reference.sequence, entry.clone()))
        .collect();
    let Some(window) = window else {
        return originals;
    };
    let Some((sequences, legacy)) = window.reference.source_sequences() else {
        return originals;
    };
    if !legacy {
        let selected: HashSet<_> = sequences.iter().copied().collect();
        // Mandatory older inputs precede the exact projected suffix. An
        // earlier checkpoint may have placed a pending collaboration input
        // at the end of its window, so do not re-sort the suffix by log seq.
        originals
            .into_iter()
            .filter(|(sequence, _)| !selected.contains(sequence))
            .chain(sequences.into_iter().zip(window.entries.iter().cloned()))
            .collect()
    } else {
        let mut merged: BTreeMap<_, _> = originals.into_iter().collect();
        merged.extend(sequences.into_iter().zip(window.entries.iter().cloned()));
        merged.into_iter().collect()
    }
}

pub(super) fn append_entries(
    history: &mut InMemoryHistory,
    entries: impl IntoIterator<Item = HistoryEntry>,
) -> Result<(), ThreadStoreError> {
    for entry in entries {
        match entry {
            HistoryEntry::FunctionCallBatch(batch) => history
                .append_call_batch(batch)
                .map_err(ThreadStoreError::InvalidHistory)?,
            HistoryEntry::FunctionCallOutput(output) => history
                .append_output(output)
                .map_err(ThreadStoreError::InvalidHistory)?,
            HistoryEntry::AssistantMessage(content) => history.append_assistant_message(content),
            HistoryEntry::AssistantMessageWithState { content, state } => {
                history.append_assistant_message_with_state(content, state)
            }
            input => super::append_retained_inputs(history, vec![input]),
        }
    }
    Ok(())
}
