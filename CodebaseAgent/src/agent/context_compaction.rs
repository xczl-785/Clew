//! Shared context compaction; the Agent retains candidate, checkpoint and trace ownership.
use super::*;

impl<M, T, C> Agent<M, T, C>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    pub(super) async fn compact_context(
        &mut self,
        turn_id: TurnId,
        prepared: &PreparedModelRequest,
        cancellation: &TurnCancellation,
        user_images: &mut UserTurnImages,
    ) -> Result<crate::thread_store::CompactionReceipt, TurnError> {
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
            return Err(TurnError::CompactionFailed {
                error: CompactionError::Failed("ordered Responses state requires chain-preserving compaction; no checkpoint written".to_owned()),
            });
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
        // The current explicit visual input is retained verbatim. The compactor
        // must neither pretend to see its pixels nor replace its unsummarized intent.
        let preserved_image = user_images.preserved(request);
        let summarized_history = request.history().iter().enumerate().filter(|(index, entry)| {
            preserved_image.as_ref().is_none_or(|(preserved, _)| preserved != index)
                && !matches!(entry, crate::history::HistoryEntry::UserMessage(content) if preserved_content.contains(content))
        }).map(|(_, entry)| entry.clone()).collect();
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
            () = cancellation.cancelled() => return Err(TurnError::Cancelled),
            result = compaction_request => result,
        };
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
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
                return Err(TurnError::CompactionFailed {
                    error: CompactionError::EmptyReplacement,
                });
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
                return Err(TurnError::CompactionFailed { error });
            }
        };
        let skill_usage = self.compacted_skill_usage(cancellation).await?;
        let mut replacement = vec![crate::history::HistoryEntry::CompactionSummary(
            summary.clone(),
        )];
        if !skill_usage.is_empty() {
            replacement.push(HistoryEntry::SkillUsageManifest(skill_usage.clone()));
        }
        // Discovery may change while the summary is generated. Capture once after
        // its final refresh for replacement capacity, checkpoint and installation.
        let mut current = self.current_world_state().map_err(TurnError::from)?;
        if self.model.supports_mcp_tool_dispatch()
            && self.tool_executor.mcp_runtime_view().is_some()
        {
            current.tool_prefix = Some(self.tool_prefix(true));
            let mcp_tools: Vec<_> = self
                .tool_executor
                .specifications()
                .into_iter()
                .filter(|tool| crate::tools::is_mcp_operation(tool.name()))
                .collect();
            current.set_tool_catalog(&mcp_tools);
        } else if self.model.supports_incremental_tool_declarations() {
            current.set_tool_catalog(&self.tool_executor.specifications());
        } else if latest_world_state(request.history())
            .is_some_and(|state| state.tool_prefix.is_some())
        {
            current.tool_prefix = Some(self.tool_prefix(false));
        }
        let world_state = (!current.sections.is_empty()
            || current.tool_catalog.is_some()
            || current.tool_prefix.is_some()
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
        let image_index = replacement.len();
        if let Some((_, input)) = &preserved_image {
            replacement.push(HistoryEntry::UserMessageWithImages {
                content: input.content.clone(),
                attachments: input.attachments.clone(),
            });
        }
        let mut compacted_request = self.model_request_from_history(replacement);
        if preserved_image.is_some() {
            // Candidate projection uses the new occurrence index, but live ownership
            // is not changed until the checkpoint commit below succeeds.
            compacted_request =
                compacted_request.with_user_images(std::collections::HashMap::from([(
                    image_index,
                    request
                        .user_images_at(preserved_image.as_ref().unwrap().0)
                        .unwrap()
                        .to_vec(),
                )]));
        }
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
            return Err(TurnError::IneffectiveCompaction {
                before_bytes: request_bytes,
                after_bytes: compacted_bytes,
            });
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
            return Err(TurnError::IneffectiveCompaction {
                before_bytes: request_bytes,
                after_bytes: compacted_bytes,
            });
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
            return Err(TurnError::ContextLimitExceededAfterCompaction {
                limit_bytes: usage.limit_bytes,
                actual_bytes: usage.actual_bytes,
            });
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
            return Err(TurnError::ContextTokenLimitExceededAfterCompaction {
                limit_tokens: policy.input_capacity(),
                actual_tokens,
            });
        }
        // This is the final cancellation boundary before synchronous commit.
        // Once writing starts, resolve durability before responding to cancellation.
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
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
            return Err(TurnError::CompactionFailed {
                error: CompactionError::Failed(
                    "automatic compaction requires a thread store".to_owned(),
                ),
            });
        };
        let receipt = match thread_store.compact_with_skills_world_state_and_images(
            summary.clone(),
            establishes_new_context,
            pending_collaboration.clone(),
            skill_usage.clone(),
            world_state.clone(),
            preserved_image
                .iter()
                .map(|(_, input)| input.clone())
                .collect(),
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
        if let Some((_, input)) = preserved_image {
            self.history
                .append_user_message_with_images(input.content, input.attachments);
            user_images.rebase(image_index);
        }
        self.token_anchor = None;
        self.pending_tool_prefix = None;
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
        Ok(receipt)
    }
}
