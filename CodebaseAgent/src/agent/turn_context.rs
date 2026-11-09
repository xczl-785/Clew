//! Private context phases; the Agent retains history, checkpoint and terminal ownership.
use super::*;

impl<M, T, C> Agent<M, T, C>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    pub(super) fn should_auto_compact(
        &self,
        completed_steps: u64,
        just_compacted: bool,
        request_bytes: usize,
        request_tokens: Option<u64>,
    ) -> bool {
        completed_steps > 0
            && !just_compacted
            && match (self.limits.token_context, request_tokens) {
                (Some(policy), Some(tokens)) => tokens >= policy.auto_compact_threshold_tokens,
                _ => self
                    .limits
                    .auto_compact_threshold_bytes
                    .is_some_and(|threshold| request_bytes >= threshold),
            }
    }

    pub(super) async fn compact_before_next_step(
        &mut self,
        turn_id: TurnId,
        prepared: &PreparedModelRequest,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        // Snapshot only already-recorded input. Messages arriving while the compactor
        // awaits remain queued and are recorded at the next normal boundary.
        let pending_collaboration = self
            .collaboration_inbox
            .as_ref()
            .map_or_else(Vec::new, |inbox| inbox.recorded_unsampled());
        let request = &prepared.request;
        let request_bytes = prepared.encoded_bytes;
        let request_tokens = prepared.estimated_tokens;
        let has_native_history = request.history().iter().any(|entry| {
            entry
                .assistant_state()
                .is_some_and(|state| state.responses.is_some())
        });
        let establishes_new_context = has_native_history
            && self.model.supports_new_context_compaction()
            && self.compactor.establishes_new_model_context();
        // A fresh context has no usage anchor. Compare like-for-like wire capacity
        // proxies, not the old hybrid usage against the fresh conservative estimate.
        let efficacy_before_tokens = if establishes_new_context {
            self.model.estimate_request_tokens(request)
        } else {
            request_tokens
        };
        // The existing trace field has no metric/source tag: do not label that proxy
        // as the old context's hybrid token count. Bytes still report the real reduction.
        let request_tokens = if establishes_new_context {
            None
        } else {
            request_tokens
        };
        if has_native_history && !establishes_new_context {
            return Err(self.fail_compaction(turn_id, TurnFailureKind::Compaction, TurnError::CompactionFailed {
                error: CompactionError::Failed("ordered Responses state requires chain-preserving compaction; no checkpoint written".to_owned()),
            }));
        }
        self.record_trace(
            turn_id,
            None,
            TraceEvent::CompactionStarted {
                history_entries: request.history().len(),
                before_tokens: request_tokens,
                before_bytes: request_bytes,
            },
        );
        // Unsampled input is not summarizable history yet. Preserve it verbatim
        // beside the summary rather than asking the compactor to interpret it.
        let preserved_content: Vec<_> = pending_collaboration
            .iter()
            .map(|message| message.model_content())
            .collect();
        let summarized_history = request.history().iter().filter(|entry| {
            !matches!(entry, crate::history::HistoryEntry::UserMessage(content) if preserved_content.contains(content))
        }).cloned().collect();
        let compaction_source = ModelRequest::new(
            request.instructions().to_owned(),
            summarized_history,
            self.tool_executor.specifications(),
        )
        .with_instruction_context(request.instruction_context().cloned())
        .with_cache_root_thread_id(request.cache_root_thread_id().map(str::to_owned))
        .with_conversation_thread_id(request.conversation_thread_id().map(str::to_owned));
        let identity = &self.identity;
        let next_event_sequence = &mut self.next_event_sequence;
        let trace_records = &mut self.trace_records;
        let run_observer = &mut self.run_observer;
        let compaction_request = sample_compactor(
            &mut self.compactor,
            &compaction_source,
            self.model_request_timing,
            self.model_retry_policy,
            |event| {
                record_trace_into(
                    identity,
                    next_event_sequence,
                    trace_records,
                    run_observer,
                    turn_id,
                    None,
                    event,
                );
            },
        );
        let summary_result = tokio::select! {
            biased;
            () = cancellation.cancelled() => return self.cancel_turn(turn_id),
            result = compaction_request => result,
        };
        if cancellation.is_cancelled() {
            return self.cancel_turn(turn_id);
        }
        let summary = match summary_result {
            Ok(summary) if !summary.trim().is_empty() => summary,
            Ok(_) => {
                self.record_compaction_failed(
                    turn_id,
                    CompactionFailureReason::EmptyReplacement,
                    request_tokens,
                    None,
                    request_bytes,
                    None,
                );
                return Err(self.fail_compaction(
                    turn_id,
                    TurnFailureKind::Compaction,
                    TurnError::CompactionFailed {
                        error: CompactionError::EmptyReplacement,
                    },
                ));
            }
            Err(error) => {
                let reason = if error == CompactionError::DeadlineExceeded {
                    CompactionFailureReason::RequestDeadlineExceeded
                } else {
                    CompactionFailureReason::RequestFailed
                };
                self.record_compaction_failed(
                    turn_id,
                    reason,
                    request_tokens,
                    None,
                    request_bytes,
                    None,
                );
                return Err(self.fail_compaction(
                    turn_id,
                    TurnFailureKind::Compaction,
                    TurnError::CompactionFailed { error },
                ));
            }
        };
        let skill_usage = self.compacted_skill_usage(turn_id, cancellation).await?;
        let mut replacement = vec![crate::history::HistoryEntry::CompactionSummary(
            summary.clone(),
        )];
        if !skill_usage.is_empty() {
            replacement.push(HistoryEntry::SkillUsageManifest(skill_usage.clone()));
        }
        // Discovery may change while the summary is generated. Capture once after
        // its final refresh for replacement capacity, checkpoint and installation.
        let current = self
            .current_world_state()
            .map_err(|error| self.fail_skills(turn_id, error))?;
        let world_state = (!current.sections.is_empty()
            || request
                .history()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::WorldState(_))))
        .then_some(current);
        if let Some(snapshot) = &world_state {
            replacement.push(HistoryEntry::WorldState(snapshot.full_update()));
        }
        replacement.extend(
            pending_collaboration
                .iter()
                .map(|message| crate::history::HistoryEntry::UserMessage(message.model_content())),
        );
        let compacted_request = self.model_request_from_history(replacement);
        let compacted_bytes = compacted_request.encoded_size_bytes();
        let compacted_tokens = self.model.estimate_request_tokens(&compacted_request);
        if let (Some(before_tokens), Some(after_tokens)) =
            (efficacy_before_tokens, compacted_tokens)
            && after_tokens >= before_tokens
        {
            self.record_compaction_failed(
                turn_id,
                CompactionFailureReason::IneffectiveReplacement,
                request_tokens,
                compacted_tokens,
                request_bytes,
                Some(compacted_bytes),
            );
            return Err(self.fail_compaction(
                turn_id,
                TurnFailureKind::IneffectiveCompaction,
                TurnError::IneffectiveCompaction {
                    before_bytes: request_bytes,
                    after_bytes: compacted_bytes,
                },
            ));
        }
        if self.limits.token_context.is_none() && compacted_bytes >= request_bytes {
            self.record_compaction_failed(
                turn_id,
                CompactionFailureReason::IneffectiveReplacement,
                request_tokens,
                compacted_tokens,
                request_bytes,
                Some(compacted_bytes),
            );
            return Err(self.fail_compaction(
                turn_id,
                TurnFailureKind::IneffectiveCompaction,
                TurnError::IneffectiveCompaction {
                    before_bytes: request_bytes,
                    after_bytes: compacted_bytes,
                },
            ));
        }
        if let Some(usage) = self.limits.context_limit.exceeded_by(&compacted_request) {
            self.record_compaction_failed(
                turn_id,
                CompactionFailureReason::StillOverLimit,
                request_tokens,
                compacted_tokens,
                request_bytes,
                Some(compacted_bytes),
            );
            return Err(self.fail_compaction(
                turn_id,
                TurnFailureKind::ContextLimitAfterCompaction,
                TurnError::ContextLimitExceededAfterCompaction {
                    limit_bytes: usage.limit_bytes,
                    actual_bytes: usage.actual_bytes,
                },
            ));
        }
        if let (Some(policy), Some(actual_tokens)) = (self.limits.token_context, compacted_tokens)
            && actual_tokens > policy.input_capacity()
        {
            self.record_compaction_failed(
                turn_id,
                CompactionFailureReason::StillOverLimit,
                request_tokens,
                compacted_tokens,
                request_bytes,
                Some(compacted_bytes),
            );
            return Err(self.fail_compaction(
                turn_id,
                TurnFailureKind::ContextLimitAfterCompaction,
                TurnError::ContextTokenLimitExceededAfterCompaction {
                    limit_tokens: policy.input_capacity(),
                    actual_tokens,
                },
            ));
        }
        // This is the final cancellation boundary before synchronous commit.
        // Once writing starts, resolve durability before responding to cancellation.
        if cancellation.is_cancelled() {
            return self.cancel_turn(turn_id);
        }
        let Some(thread_store) = self.thread_store.as_mut() else {
            self.record_compaction_failed(
                turn_id,
                CompactionFailureReason::StoreUnavailable,
                request_tokens,
                compacted_tokens,
                request_bytes,
                Some(compacted_bytes),
            );
            return Err(self.fail_compaction(
                turn_id,
                TurnFailureKind::Compaction,
                TurnError::CompactionFailed {
                    error: CompactionError::Failed(
                        "automatic compaction requires a thread store".to_owned(),
                    ),
                },
            ));
        };
        let receipt = match thread_store.compact_with_skills_and_world_state(
            summary.clone(),
            establishes_new_context,
            pending_collaboration.clone(),
            skill_usage.clone(),
            world_state.clone(),
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                self.persistence_failed = true;
                self.record_compaction_failed(
                    turn_id,
                    CompactionFailureReason::CheckpointPersistenceFailed,
                    request_tokens,
                    compacted_tokens,
                    request_bytes,
                    Some(compacted_bytes),
                );
                return Err(TurnError::ThreadStore(error));
            }
        };
        self.history
            .replace_with_compaction_summary_and_skills(summary, skill_usage);
        if let Some(snapshot) = world_state {
            self.history.append_world_state(snapshot.full_update());
        }
        for message in pending_collaboration {
            self.history.append_user_message(message.model_content());
        }
        self.token_anchor = None;
        self.record_trace(
            turn_id,
            None,
            TraceEvent::CompactionSucceeded {
                history_entries_before: request.history().len(),
                history_entries_after: compacted_request.history().len(),
                before_tokens: request_tokens,
                after_tokens: compacted_tokens,
                before_bytes: request_bytes,
                after_bytes: compacted_bytes,
                checkpoint_sequence: receipt.checkpoint_sequence(),
            },
        );
        Ok(())
    }

    pub(super) fn check_request_capacity(
        &mut self,
        turn_id: TurnId,
        prepared: &PreparedModelRequest,
    ) -> Result<(), TurnError> {
        let request = &prepared.request;
        let request_tokens = prepared.estimated_tokens;
        if let (Some(policy), Some(actual_tokens)) = (self.limits.token_context, request_tokens)
            && actual_tokens > policy.input_capacity()
        {
            let limit_tokens = policy.input_capacity();
            self.record_trace(
                turn_id,
                None,
                TraceEvent::ContextTokenLimitReached {
                    limit_tokens,
                    actual_tokens,
                },
            );
            self.persist_turn_failed(turn_id, TurnFailureKind::ContextLimit)?;
            self.record_trace(
                turn_id,
                None,
                TraceEvent::TurnFailed {
                    kind: TurnFailureKind::ContextLimit,
                },
            );
            return Err(TurnError::ContextTokenLimitExceeded {
                limit_tokens,
                actual_tokens,
            });
        }
        if let Some(usage) = self.limits.context_limit.exceeded_by(request) {
            let limit_bytes = usage.limit_bytes;
            let actual_bytes = usage.actual_bytes;
            self.record_trace(
                turn_id,
                None,
                TraceEvent::ContextLimitReached {
                    limit_bytes,
                    actual_bytes,
                },
            );
            self.persist_turn_failed(turn_id, TurnFailureKind::ContextLimit)?;
            self.record_trace(
                turn_id,
                None,
                TraceEvent::TurnFailed {
                    kind: TurnFailureKind::ContextLimit,
                },
            );
            return Err(TurnError::ContextLimitExceeded {
                limit_bytes,
                actual_bytes,
            });
        }
        Ok(())
    }
}
