//! Shared context compaction; the Agent retains candidate, checkpoint and trace ownership.
use super::*;
use crate::thread_store::{CompactionToolWindow, CompactionUserInputs, compaction_window};
use crate::usage::{CompactionPurpose, CompactionUsageContext, UsageModelIdentity, UsageSample};
use std::collections::HashSet;

// Provider-neutral local estimate; not billed tokens or a total context cap.
const COMPACTION_TAIL_ESTIMATED_TOKENS: u64 = 20_000;

pub(super) enum CompactionTrigger {
    Manual,
    Threshold(u64),
    InputRejected(u64),
}

struct ReplacementInput<'a> {
    turn_id: TurnId,
    request: &'a ModelRequest,
    before_bytes: usize,
    before_tokens: Option<u64>,
    efficacy_before_tokens: Option<u64>,
    establishes_new_context: bool,
    accept_within_capacity: bool,
    pending_collaboration: Vec<crate::collaboration_input::CollaborationMessage>,
    initial_input_range: Option<std::ops::Range<usize>>,
    staged_skill_contexts: &'a [crate::skills::SkillContext],
    retained_user_inputs: Option<CompactionUserInputs>,
    tool_window: Option<CompactionToolWindow>,
}

impl<M, T, C> Agent<M, T, C>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    pub(super) async fn compact_context(
        &mut self,
        turn_id: TurnId,
        trigger: CompactionTrigger,
        prepared: &PreparedModelRequest,
        cancellation: &TurnCancellation,
        user_images: &mut UserTurnImages,
    ) -> Result<crate::thread_store::CompactionReceipt, TurnError> {
        let after_step = match trigger {
            CompactionTrigger::Manual => None,
            CompactionTrigger::Threshold(step) | CompactionTrigger::InputRejected(step) => {
                Some(step)
            }
        };
        // Snapshot only already-recorded input. Messages arriving while the compactor
        // awaits remain queued and are recorded at the next normal boundary.
        let recorded = self
            .collaboration_inbox
            .as_ref()
            .map_or_else(Vec::new, |inbox| inbox.recorded_unsampled_positions());
        let pending_positions: HashSet<_> = recorded.iter().map(|(index, _)| *index).collect();
        let pending_collaboration: Vec<_> =
            recorded.into_iter().map(|(_, message)| message).collect();
        let request = &prepared.request;
        let request_bytes = prepared.encoded_bytes;
        let request_tokens = prepared.estimated_tokens;
        let has_native_history = request.history().iter().any(|entry| {
            entry
                .assistant_state()
                .is_some_and(|state| state.responses.is_some())
        });
        // A portable text summary explicitly starts a new context too, even
        // when the destination cannot replay Responses-owned opaque state.
        let establishes_new_context = has_native_history;
        // A fresh context has no usage anchor. Compare like-for-like wire capacity
        // proxies, not the old hybrid usage against the fresh conservative estimate.
        let efficacy_before_tokens = if establishes_new_context || self.token_anchor.is_some() {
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
        self.record_trace(
            turn_id,
            None,
            TraceEvent::CompactionStarted {
                history_entries: request.history().len(),
                before_tokens: request_tokens,
                before_bytes: request_bytes,
            },
        );
        // Pending Steer keeps its exact occurrence outside the summary. Another
        // message with identical text is not the same admitted input.
        let preserved_images = user_images.preserved(request);
        let (users, source) = match &self.thread_store {
            Some(store) => store
                .compaction_inputs_and_source()
                .map_err(TurnError::ThreadStore)?,
            None => (
                CompactionUserInputs {
                    references: Vec::new(),
                    entries: Vec::new(),
                },
                None,
            ),
        };
        let exact_pins: HashSet<_> = users
            .references
            .iter()
            .filter(|reference| reference.is_exact())
            .map(|reference| reference.sequence)
            .collect();
        // After an explicit remote overflow the local estimate has already
        // failed to predict capacity. Summarize the optional tool tail too,
        // while keeping pinned inputs and host execution evidence intact.
        let tool_window = source
            .as_ref()
            .filter(|_| !matches!(trigger, CompactionTrigger::InputRejected(_)))
            .filter(|source| source.aligns_with(request.history()))
            .and_then(|source| {
                let image_source = preserved_images
                    .iter()
                    .map(|(index, _)| Some((*index, source.marker(*index)?)))
                    .collect::<Option<Vec<_>>>()?;
                self.choose_compaction_window(
                    prepared,
                    &users,
                    source,
                    &pending_positions,
                    &pending_collaboration,
                    &exact_pins,
                    &image_source,
                )
            });
        let mut summarized_history = request
            .history()
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                !pending_positions.contains(index)
                    && !preserved_images
                        .iter()
                        .any(|(preserved, _)| preserved == index)
                // Include the optional recent tool tail in the summary too:
                // if retaining it proves ineffective, summary-only is lossless
                // with respect to the compactor's source, not an unseen tail drop.
            })
            .map(|(_, entry)| entry.clone())
            .collect();
        let project_rules = self.project_rules.append_current(
            &mut summarized_history,
            latest_world_state(request.history()).and_then(|state| state.project_rules.as_ref()),
        );
        let compaction_source = ModelRequest::new(
            request.instructions().to_owned(),
            summarized_history,
            Vec::new(),
        )
        .with_project_rule_messages(project_rules)
        .with_memory_context(request.memory_context().map(str::to_owned))
        .with_cache_root_thread_id(request.cache_root_thread_id().map(str::to_owned))
        .with_conversation_thread_id(request.conversation_thread_id().map(str::to_owned));
        self.compactor.set_input_budget(
            self.limits
                .token_context
                .map(TokenContextPolicy::input_capacity),
            self.limits.max_model_request_bytes(),
        );
        let mut retry_usage = Vec::new();
        let mut compaction_attempt = 1;
        let identity = &self.identity;
        let next_event_sequence = &mut self.next_event_sequence;
        let trace_records = &mut self.trace_records;
        let run_observer = &mut self.run_observer;
        let compaction_request = sample_compactor(
            &mut self.compactor,
            &compaction_source,
            self.model_request_timing,
            self.model_retry_policy,
            |event| match event {
                super::sampling_attempts::CompactorSamplingEvent::Trace(event) => {
                    if let TraceEvent::CompactionRetryStarted { attempt } = &event {
                        compaction_attempt = *attempt;
                    }
                    record_trace_into(
                        identity,
                        next_event_sequence,
                        trace_records,
                        run_observer,
                        turn_id,
                        None,
                        event,
                    )
                }
                super::sampling_attempts::CompactorSamplingEvent::AttemptUsage {
                    attempt,
                    usage,
                } => {
                    retry_usage.push((attempt, usage));
                }
            },
        );
        let summary_result = tokio::select! {
            biased;
            () = cancellation.cancelled() => None,
            result = compaction_request => Some(result),
        };
        if let Some(usage) = self.compactor.take_pending_usage() {
            // The smaller overflow retry was cancelled/timed out after an observed
            // provider receipt. It must still reach durable spending accounting.
            retry_usage.push((compaction_attempt, usage));
        }
        let purpose = if after_step.is_some() {
            CompactionPurpose::Automatic
        } else {
            CompactionPurpose::Manual
        };
        for (attempt, usage) in retry_usage {
            let context =
                self.compaction_usage_context(prepared, purpose, attempt, after_step, None);
            self.persist_event(
                turn_id,
                None,
                ThreadEvent::CompactionUsageRecorded {
                    sample: compaction_usage_sample(self.usage_model_identity.clone(), usage),
                    context,
                },
            )
            .await?;
        }
        let Some(summary_result) = summary_result else {
            return Err(TurnError::Cancelled);
        };
        let summary_result = match summary_result {
            Ok((attempt, sample)) => {
                if let Some(usage) = sample.usage {
                    let purpose = if after_step.is_some() {
                        CompactionPurpose::Automatic
                    } else {
                        CompactionPurpose::Manual
                    };
                    let context =
                        self.compaction_usage_context(prepared, purpose, attempt, after_step, None);
                    self.persist_event(
                        turn_id,
                        None,
                        ThreadEvent::CompactionUsageRecorded {
                            sample: compaction_usage_sample(sample.model, usage),
                            context,
                        },
                    )
                    .await?;
                }
                sample.summary
            }
            Err(error) => Err(error),
        };
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        self.commit_compaction_summary(
            ReplacementInput {
                turn_id,
                request,
                before_bytes: request_bytes,
                before_tokens: request_tokens,
                efficacy_before_tokens,
                establishes_new_context,
                accept_within_capacity: matches!(trigger, CompactionTrigger::InputRejected(_)),
                pending_collaboration,
                initial_input_range: None,
                staged_skill_contexts: &[],
                retained_user_inputs: (!users.references.is_empty()).then_some(users),
                tool_window: tool_window.map(|(window, _)| window),
            },
            summary_result,
            cancellation,
            user_images,
        )
        .await
    }

    pub(super) async fn try_downshift_compaction(
        &mut self,
        turn_id: TurnId,
        initial_input_range: std::ops::Range<usize>,
        staged_skill_contexts: &[crate::skills::SkillContext],
        prepared: &PreparedModelRequest,
        cancellation: &TurnCancellation,
        user_images: &mut UserTurnImages,
    ) -> Result<bool, TurnError> {
        let (Some(policy), Some(estimated)) =
            (self.limits.token_context, prepared.estimated_tokens)
        else {
            return Ok(false);
        };
        let capacity = policy.input_capacity();
        if estimated <= capacity || initial_input_range.start == 0 || self.thread_store.is_none() {
            return Ok(false);
        }
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        let recorded = self
            .collaboration_inbox
            .as_ref()
            .map_or_else(Vec::new, |inbox| inbox.recorded_unsampled_positions());
        let unsampled_positions: std::collections::HashSet<_> =
            recorded.iter().map(|(index, _)| *index).collect();
        let live_ids = recorded
            .iter()
            .map(|(_, message)| message.id.as_str())
            .collect();
        if self
            .thread_store
            .as_ref()
            .is_some_and(|store| store.has_unmatched_collaboration(&live_ids))
        {
            return Ok(false);
        }
        let pending_collaboration: Vec<_> =
            recorded.into_iter().map(|(_, message)| message).collect();
        let history = self.history.entries();
        let prefix = history[..initial_input_range.start]
            .iter()
            .enumerate()
            .filter(|(index, _)| !unsampled_positions.contains(index))
            .map(|(_, entry)| entry.clone())
            .collect::<Vec<_>>();
        let retained = &history[initial_input_range.clone()];
        // If the new input itself cannot fit, do not spend an old model request.
        let mut only_current_history = retained
            .iter()
            .cloned()
            .chain(pending_collaboration.iter().map(
                |message: &crate::collaboration_input::CollaborationMessage| {
                    HistoryEntry::Collaboration(message.clone())
                },
            ))
            .chain(
                staged_skill_contexts
                    .iter()
                    .cloned()
                    .map(HistoryEntry::SkillContext),
            )
            .collect();
        let project_rules = self.project_rules.append_current(
            &mut only_current_history,
            latest_world_state(prepared.request.history())
                .and_then(|state| state.project_rules.as_ref()),
        );
        let only_current = reproject_images(
            self.model_request_from_history(only_current_history)
                .with_project_rule_messages(project_rules),
            &prepared.request,
            user_images
                .preserved(&prepared.request)
                .into_iter()
                .filter_map(|(index, _)| {
                    initial_input_range
                        .contains(&index)
                        .then(|| (index, index - initial_input_range.start))
                }),
        );
        if self
            .limits
            .context_limit
            .exceeded_by(&only_current)
            .is_some()
            || self
                .model
                .estimate_request_tokens(&only_current)
                .is_none_or(|count| count > capacity)
        {
            return Ok(false);
        }
        let Some(previous) = self
            .thread_store
            .as_ref()
            .filter(|store| store.subagent_origin().is_none())
            .and_then(|store| store.last_sampled_model())
            .filter(|model| model.input_capacity > capacity)
        else {
            return Ok(false);
        };
        let Some(models) = self.downshift_source.as_mut() else {
            return Ok(false);
        };
        if previous.model.profile_name == (models.current)().model.profile_name {
            return Ok(false);
        }
        let Some(source) = (models.previous)(previous, capacity) else {
            return Err(TurnError::CompactionFailed {
                error: CompactionError::Failed(
                    "the previous model's original configuration is no longer available".into(),
                ),
            });
        };
        if source.input_capacity <= capacity {
            return Ok(false);
        }
        if prefix.is_empty() {
            return Ok(false);
        }
        // Never attach newly read instructions, tool definitions, images or any
        // unsampled current inputs to the previous provider's implicit request.
        let request = ModelRequest::new(String::new(), prefix, Vec::new())
            .with_cache_root_thread_id(Some(self.prompt_cache_root_thread_id().to_owned()))
            .with_conversation_thread_id(Some(self.identity.thread_id().as_str().to_owned()));
        self.record_prepared_context(turn_id, prepared);
        self.record_trace(
            turn_id,
            None,
            TraceEvent::CompactionStarted {
                history_entries: request.history().len(),
                before_tokens: Some(estimated),
                before_bytes: prepared.encoded_bytes,
            },
        );
        let mut compactor = crate::ModelCompactor::new(source.model);
        let result = {
            let operation = compactor.compact_downshift_once(
                &request,
                source.input_capacity,
                self.limits.context_limit.limit_bytes(),
            );
            let timed = tokio::time::timeout(source.deadline, operation);
            tokio::pin!(timed);
            tokio::select! {
                biased;
                () = cancellation.cancelled() => None,
                result = &mut timed => Some(result.unwrap_or(Err(CompactionError::DeadlineExceeded))),
            }
        };
        let cancelled = result.is_none();
        let mut result = result.unwrap_or(Err(CompactionError::DeadlineExceeded));
        if let Some(usage) = compactor.take_pending_usage() {
            result = Ok((Err(CompactionError::DeadlineExceeded), Some(usage)));
        }
        let summary_result = match result {
            Ok((summary, usage)) => {
                if let Some(usage) = usage {
                    let sample = compaction_usage_sample(Some(source.identity), usage);
                    let context = self.compaction_usage_context(
                        prepared,
                        CompactionPurpose::Downshift,
                        1,
                        None,
                        Some(source.input_capacity),
                    );
                    self.persist_event(
                        turn_id,
                        None,
                        ThreadEvent::DownshiftUsageRecorded {
                            sample: sample.clone(),
                            context: Some(context),
                        },
                    )
                    .await?;
                    self.record_trace(
                        turn_id,
                        None,
                        TraceEvent::ModelUsageMeasured {
                            context: None,
                            ordinary: false,
                            model: sample.model,
                            input_tokens: sample.input_tokens,
                            cached_input_tokens: sample.cached_input_tokens,
                            cache_write_input_tokens: sample.cache_write_input_tokens,
                            output_tokens: sample.output_tokens,
                        },
                    );
                }
                summary
            }
            Err(error) => Err(error),
        };
        if cancelled || cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        self.commit_compaction_summary(
            ReplacementInput {
                turn_id,
                request: &prepared.request,
                before_bytes: prepared.encoded_bytes,
                before_tokens: Some(estimated),
                efficacy_before_tokens: Some(estimated),
                establishes_new_context: true,
                accept_within_capacity: true,
                pending_collaboration,
                initial_input_range: Some(initial_input_range),
                staged_skill_contexts,
                retained_user_inputs: None,
                tool_window: None,
            },
            summary_result,
            cancellation,
            user_images,
        )
        .await?;
        Ok(true)
    }

    fn choose_compaction_window(
        &self,
        prepared: &PreparedModelRequest,
        inputs: &CompactionUserInputs,
        source: &compaction_window::CompactionProjection,
        pending: &HashSet<usize>,
        pending_collaboration: &[crate::collaboration_input::CollaborationMessage],
        exact_pins: &HashSet<u64>,
        image_source: &[(usize, u64)],
    ) -> Option<(CompactionToolWindow, Vec<usize>)> {
        let (indices, cuts) = source.suffix(pending);
        // Preflight the shape and minimum overhead, not a guessed fraction of
        // the old text. The actual generated summary still has to pass the
        // existing replacement capacity and strict-reduction checks.
        let mut minimum_replacement = vec![HistoryEntry::CompactionSummary(String::new())];
        let usage = self.history.skill_usage_manifest();
        if !usage.is_empty() {
            minimum_replacement.push(HistoryEntry::SkillUsageManifest(usage));
        }
        if let Some(snapshot) = latest_world_state(prepared.request.history()) {
            minimum_replacement.push(HistoryEntry::WorldState(snapshot.full_update()));
        }
        let estimate_before = self.model.estimate_request_tokens(&prepared.request);
        let fits = |window: &CompactionToolWindow| {
            if window.tail_estimate() > COMPACTION_TAIL_ESTIMATED_TOKENS {
                return false;
            }
            let mut history = minimum_replacement.clone();
            let retained = compaction_window::merge_entries(inputs, Some(window));
            let mut moved_image = Vec::new();
            for &(old_index, sequence) in image_source {
                let Some(index) = retained.iter().position(|(source, _)| *source == sequence)
                else {
                    return false;
                };
                moved_image.push((old_index, history.len() + index));
            }
            history.extend(retained.into_iter().map(|(_, entry)| entry));
            history.extend(
                pending_collaboration
                    .iter()
                    .map(|message| HistoryEntry::Collaboration(message.clone())),
            );
            self.fits_compaction_tool_window(
                prepared,
                &reproject_images(
                    self.model_request_from_history(history),
                    &prepared.request,
                    moved_image,
                ),
                estimate_before,
            )
        };
        let mut lower = 0;
        let mut upper = cuts.len();
        let mut chosen = None;
        while lower < upper {
            let test = lower + (upper - lower) / 2;
            let selected = &indices[cuts[test]..];
            let leaves_source = (0..selected[0]).any(|i| {
                !pending.contains(&i)
                    && match &prepared.request.history()[i] {
                        HistoryEntry::WorldState(_) | HistoryEntry::SkillUsageManifest(_) => false,
                        HistoryEntry::CompactionSummary(_) | HistoryEntry::SkillContext(_) => true,
                        _ => source
                            .marker(i)
                            .is_some_and(|sequence| !exact_pins.contains(&sequence)),
                    }
            });
            let viable = leaves_source
                .then(|| source.window(selected, self.next_call_id).ok())
                .flatten()
                .filter(&fits);
            if let Some(window) = viable {
                chosen = Some((window, selected.to_vec()));
                lower = test + 1;
            } else {
                upper = test;
            }
        }
        // Try just the next (older) adjacent unit when that unit is a tool
        // group. Spend remaining room on its useful result text without
        // sacrificing the exact newer suffix or separating a call and result.
        if let Some(&start) = cuts.get(lower) {
            let end = lower.checked_sub(1).map_or(indices.len(), |i| cuts[i]);
            let selected = &indices[start..];
            let boundary = &indices[start..end];
            if matches!(
                prepared.request.history()[boundary[0]],
                HistoryEntry::FunctionCallBatch(_)
            ) {
                let mut outputs = boundary
                    .iter()
                    .filter_map(|i| match &prepared.request.history()[*i] {
                        HistoryEntry::FunctionCallOutput(output) => {
                            Some((*i, output.content().len()))
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                // Shorten the fewest results possible, longest UTF-8 body
                // first. Equal lengths use original output order. In
                // particular, a short error stays exact whenever all longer
                // siblings can yield enough room first.
                outputs.sort_unstable_by_key(|&(index, bytes)| (std::cmp::Reverse(bytes), index));
                let largest = outputs.first().map_or(0, |(_, bytes)| *bytes);
                let order = outputs
                    .into_iter()
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                let fit_cut = |count, limit| {
                    source
                        .window_with_output_limit(
                            selected,
                            self.next_call_id,
                            &order[..count],
                            limit,
                        )
                        .ok()
                        .filter(&fits)
                        .filter(CompactionToolWindow::has_excerpts)
                };
                // Try the prefixes in order; different adapters and escaped
                // omission markers need not have monotonic request costs.
                let minimal = (1..=order.len())
                    .find_map(|count| fit_cut(count, 0).map(|window| (count, window)));
                let mut shortened = None;
                if let Some((count, minimum_window)) = minimal {
                    shortened = Some(minimum_window);
                    // Spend any remaining room on the chosen long results
                    // without clipping another (shorter) complete result.
                    let mut low = 0;
                    let mut high = largest;
                    while low < high {
                        let limit = low + (high - low) / 2;
                        if let Some(window) = fit_cut(count, limit) {
                            shortened = Some(window);
                            low = limit + 1;
                        } else {
                            high = limit;
                        }
                    }
                }
                if let Some(window) = shortened {
                    // The summarized source includes this complete, newly
                    // shortened group, giving omitted text to the compactor
                    // in its original tool role rather than as new input.
                    return Some((window, indices[end..].to_vec()));
                }
            }
        }
        chosen.filter(|(_, selected)| {
            selected.iter().any(|i| {
                source
                    .marker(*i)
                    .is_some_and(|sequence| !exact_pins.contains(&sequence))
            })
        })
    }

    fn fits_compaction_tool_window(
        &self,
        prepared: &PreparedModelRequest,
        replacement: &ModelRequest,
        estimate_before: Option<u64>,
    ) -> bool {
        let bytes = replacement.encoded_size_bytes();
        if self.limits.context_limit.exceeded_by(replacement).is_some()
            || self.limits.token_context.is_none() && bytes >= prepared.encoded_bytes
        {
            return false;
        }

        let estimate = self.model.estimate_request_tokens(replacement);
        if let Some(policy) = self.limits.token_context
            && estimate.is_none_or(|count| count > policy.input_capacity())
        {
            return false;
        }
        if let Some(before) = estimate_before
            && estimate.is_some_and(|count| count >= before)
        {
            return false;
        }

        // If the source already crossed the normal trigger, leave room for
        // the next Step instead of re-installing an almost equally full tail.
        // This is only a preference for optional retention: when even the
        // shortest exact tail misses it, use the existing summary-only path.
        !self.should_auto_compact(1, false, prepared.encoded_bytes, prepared.estimated_tokens)
            || !self.should_auto_compact(1, false, bytes, estimate)
    }

    fn compaction_usage_context(
        &self,
        prepared: &PreparedModelRequest,
        purpose: CompactionPurpose,
        attempt: u8,
        after_step: Option<u64>,
        compactor_capacity_input_tokens: Option<u64>,
    ) -> CompactionUsageContext {
        CompactionUsageContext {
            purpose,
            attempt,
            after_step,
            request_bytes: prepared.encoded_bytes,
            capacity_bytes: self.limits.context_limit.limit_bytes(),
            auto_threshold_bytes: self.limits.auto_compact_threshold_bytes,
            capacity_input_tokens: self
                .limits
                .token_context
                .map(TokenContextPolicy::input_capacity),
            auto_threshold_input_tokens: self
                .limits
                .token_context
                .map(|p| p.auto_compact_threshold_tokens),
            compactor_capacity_input_tokens,
            admission_input_token_estimate: prepared.estimated_tokens,
            local_input_token_estimate: self.model.estimate_request_tokens(&prepared.request),
        }
    }

    async fn commit_compaction_summary(
        &mut self,
        input: ReplacementInput<'_>,
        summary_result: Result<String, CompactionError>,
        cancellation: &TurnCancellation,
        user_images: &mut UserTurnImages,
    ) -> Result<crate::thread_store::CompactionReceipt, TurnError> {
        let ReplacementInput {
            turn_id,
            request,
            before_bytes: request_bytes,
            before_tokens: request_tokens,
            efficacy_before_tokens,
            establishes_new_context,
            accept_within_capacity,
            pending_collaboration,
            initial_input_range,
            staged_skill_contexts,
            retained_user_inputs,
            tool_window,
        } = input;
        let preserved_images = user_images.preserved(request);
        let mut summary = match summary_result {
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
        let raw_summary = summary.clone();
        if let Some(store) = &self.thread_store {
            store
                .append_execution_handoff(&mut summary, tool_window.as_ref())
                .map_err(TurnError::ThreadStore)?;
        }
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
        current.project_rules =
            latest_world_state(request.history()).and_then(|state| state.project_rules.clone());
        if self.model.capabilities().mcp_tool_dispatch
            && self.tool_executor.mcp_runtime_view().is_some()
        {
            current.tool_prefix = Some(self.tool_prefix(true));
            let mcp_tools: Vec<_> = self
                .model_tool_specifications()
                .into_iter()
                .filter(|tool| crate::tools::is_mcp_operation(tool.name()))
                .collect();
            current.set_tool_catalog(&mcp_tools);
        } else if self.model.capabilities().incremental_tool_declarations {
            current.set_tool_catalog(
                &self
                    .model_tool_specifications()
                    .into_iter()
                    .filter(|tool| tool.name() != crate::tools::MCP_TOOL_SEARCH)
                    .collect::<Vec<_>>(),
            );
        } else if latest_world_state(request.history())
            .is_some_and(|state| state.tool_prefix.is_some())
        {
            current.tool_prefix = Some(self.tool_prefix(false));
        }
        let world_state = (!current.sections.is_empty()
            || current.tool_catalog.is_some()
            || current.tool_prefix.is_some()
            || current.project_rules.is_some()
            || request
                .history()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::WorldState(_))))
        .then_some(current);
        if let Some(snapshot) = &world_state {
            replacement.push(HistoryEntry::WorldState(snapshot.full_update()));
        }
        // The attached source was frozen before the tool-free request; inputs
        // arriving during sampling still belong to the existing pending inbox.
        let mut retained_user_inputs = retained_user_inputs;
        let mut moved_image = Vec::new();
        if let Some(inputs) = &retained_user_inputs {
            let retained = compaction_window::merge_entries(inputs, tool_window.as_ref());
            for (old_index, input) in &preserved_images {
                let Some(input_id) = user_images.input_id(*old_index) else {
                    append_unavailable_image(&mut summary, &input.content);
                    continue;
                };
                let Some(sequence) = inputs
                    .references
                    .iter()
                    .rfind(|reference| reference.input_id.as_deref() == Some(input_id))
                    .map(|reference| reference.sequence)
                else {
                    tracing::debug!("image source unavailable; keeping text without pixels");
                    append_unavailable_image(&mut summary, &input.content);
                    continue;
                };
                let Some(index) = retained.iter().position(|(source, _)| *source == sequence)
                else {
                    tracing::debug!("image occurrence not retained; keeping text fallback");
                    append_unavailable_image(&mut summary, &input.content);
                    continue;
                };
                moved_image.push((*old_index, replacement.len() + index));
            }
            replacement.extend(retained.into_iter().map(|(_, entry)| entry));
        }
        let retained_initial_input = initial_input_range.as_ref().and_then(|range| {
            let retained = request.history().get(range.clone())?.to_vec();
            for (old_index, _) in &preserved_images {
                if range.contains(old_index) {
                    moved_image.push((*old_index, replacement.len() + *old_index - range.start));
                }
            }
            replacement.extend(retained.iter().cloned());
            Some(retained)
        });
        replacement.extend(
            pending_collaboration
                .iter()
                .map(|message| HistoryEntry::Collaboration(message.clone())),
        );
        replacement.extend(
            staged_skill_contexts
                .iter()
                .cloned()
                .map(HistoryEntry::SkillContext),
        );
        // For downshift the original durable input is already in the retained slice.
        // Ordinary compaction has no retained slice, and records a separate image tail.
        let preserved_images = if initial_input_range.is_none() && retained_user_inputs.is_none() {
            preserved_images
        } else {
            Vec::new()
        };
        for (old_index, input) in &preserved_images {
            moved_image.push((*old_index, replacement.len()));
            replacement.push(HistoryEntry::UserMessageWithImages {
                content: input.content.clone(),
                attachments: input.attachments.clone(),
            });
        }
        if let Some(HistoryEntry::CompactionSummary(text)) = replacement.first_mut() {
            *text = summary.clone();
        }
        let compacted_request = reproject_images(
            self.model_request_from_history(replacement),
            request,
            moved_image.iter().copied(),
        );
        let compacted_bytes = compacted_request.encoded_size_bytes();
        let compacted_tokens = self.model.estimate_request_tokens(&compacted_request);
        if retained_initial_input.is_some() && compacted_tokens.is_none() {
            self.record_compaction_failed(
                turn_id,
                CompactionFailureReason::StillOverLimit,
                request_tokens,
                None,
                request_bytes,
                Some(compacted_bytes),
            );
            return Err(TurnError::CompactionFailed {
                error: CompactionError::Failed(
                    "the replacement budget could not be verified on the selected model".into(),
                ),
            });
        }
        let within_capacity = self
            .limits
            .context_limit
            .exceeded_by(&compacted_request)
            .is_none()
            && self.limits.token_context.is_some_and(|policy| {
                compacted_tokens.is_some_and(|count| count <= policy.input_capacity())
            });
        let ineffective = efficacy_before_tokens
            .zip(compacted_tokens)
            .is_some_and(|(before, after)| after >= before)
            || self.limits.token_context.is_none() && compacted_bytes >= request_bytes;
        if ineffective && tool_window.is_some() {
            // Retry replacement construction, not model sampling. Exact user pins
            // and execution handoff survive; only the optional recent tool tail goes.
            return Box::pin(self.commit_compaction_summary(
                ReplacementInput {
                    turn_id,
                    request,
                    before_bytes: request_bytes,
                    before_tokens: request_tokens,
                    efficacy_before_tokens,
                    establishes_new_context,
                    accept_within_capacity,
                    pending_collaboration,
                    initial_input_range,
                    staged_skill_contexts,
                    retained_user_inputs,
                    tool_window: None,
                },
                Ok(raw_summary),
                cancellation,
                user_images,
            ))
            .await;
        }
        if let (Some(before_tokens), Some(after_tokens)) =
            (efficacy_before_tokens, compacted_tokens)
            && after_tokens >= before_tokens
            && !(accept_within_capacity && within_capacity)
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
        if self.limits.token_context.is_none()
            && compacted_bytes >= request_bytes
            && !(accept_within_capacity && within_capacity)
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
        let baseline_reason = if retained_initial_input.is_some() {
            "smaller_model_compaction"
        } else if establishes_new_context {
            "native_context_compaction"
        } else {
            "summary_compaction"
        };
        let uses_provenance = retained_user_inputs.is_some();
        let commit = match (&retained_initial_input, retained_user_inputs.take()) {
            (Some(input), _) => thread_store.compact_downshift(
                summary.clone(),
                pending_collaboration.clone(),
                skill_usage.clone(),
                world_state.clone(),
                input.clone(),
            ),
            (None, Some(inputs)) => thread_store.compact_with_user_inputs(
                summary.clone(),
                establishes_new_context,
                pending_collaboration.clone(),
                skill_usage.clone(),
                world_state.clone(),
                inputs,
                tool_window,
            ),
            (None, None) => thread_store.compact_with_skills_world_state_and_images(
                summary.clone(),
                establishes_new_context,
                pending_collaboration.clone(),
                skill_usage.clone(),
                world_state.clone(),
                preserved_images
                    .iter()
                    .map(|(_, input)| input.clone())
                    .collect(),
            ),
        };
        let receipt = match commit {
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
        if uses_provenance {
            self.history = thread_store.restored_history().clone();
            let pending_start = self.history.entries().len() - pending_collaboration.len();
            if let Some(inbox) = &self.collaboration_inbox {
                for (offset, message) in pending_collaboration.iter().enumerate() {
                    inbox.recorded(&message.id, pending_start + offset);
                }
            }
        }

        self.project_rules.install(
            world_state
                .as_ref()
                .and_then(|state| state.project_rules.as_ref()),
            true,
        );
        if !uses_provenance {
            self.history
                .replace_with_compaction_summary_and_skills(summary, skill_usage);
            if let Some(snapshot) = world_state {
                self.history.append_world_state(snapshot.full_update());
            }
            if let Some(retained) = retained_initial_input {
                crate::thread_store::append_retained_inputs(&mut self.history, retained);
            }
            for message in pending_collaboration {
                if let Some(inbox) = &self.collaboration_inbox {
                    inbox.recorded(&message.id, self.history.entries().len());
                }
                self.history.append_collaboration(message);
            }
            for (_, input) in preserved_images {
                self.history
                    .append_user_message_with_images(input.content, input.attachments);
            }
        }
        // Do not update the live pixel owner's position until the checkpoint and
        // in-memory replacement agree on the new occurrence.
        user_images.rebase(&moved_image);
        self.token_anchor = None;
        tracing::debug!(
            event = "request_baseline_rebuilt",
            reason = baseline_reason,
            checkpoint_sequence = receipt.checkpoint_sequence(),
        );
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

fn append_unavailable_image(summary: &mut String, content: &str) {
    summary.push_str("\n[Earlier image unavailable: original occurrence could not be retained]\n");
    summary.push_str(content);
}

fn reproject_images(
    target: ModelRequest,
    source: &ModelRequest,
    moved_images: impl IntoIterator<Item = (usize, usize)>,
) -> ModelRequest {
    target.with_user_images(
        moved_images
            .into_iter()
            .filter_map(|(old_index, new_index)| {
                source
                    .user_images_at(old_index)
                    .map(|images| (new_index, images.to_vec()))
            })
            .collect(),
    )
}

fn compaction_usage_sample(model: Option<UsageModelIdentity>, usage: TokenUsage) -> UsageSample {
    UsageSample {
        context: None,
        model,
        input_tokens: usage.input_tokens(),
        cached_input_tokens: usage.cached_input_tokens(),
        cache_write_input_tokens: usage.cache_write_input_tokens(),
        output_tokens: usage.output_tokens(),
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;
    use crate::tools::{ScriptedTool, ToolResult};
    use crate::{RepositoryBinding, ToolCallIntent};
    use std::collections::VecDeque;

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "clew-compaction-fallback-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::create_dir_all(path.join("repo")).unwrap();
            Self(path)
        }
        fn store(&self) -> JsonlThreadStore {
            JsonlThreadStore::create(
                self.0.join("thread.jsonl"),
                "fallback",
                &RepositoryBinding::new(self.0.join("repo")).unwrap(),
            )
            .unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    struct Summary;
    impl Compactor for Summary {
        async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
            assert!(request.tools().is_empty());
            Ok("small summary".into())
        }
    }
    struct EstimatedModel {
        replies: VecDeque<Result<ModelResponse, ModelError>>,
        equal_estimate: bool,
    }
    impl Model for EstimatedModel {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.replies.pop_front().unwrap()
        }
        fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
            if self.equal_estimate {
                return Some(50);
            }
            let summary = request.history().iter().find_map(|entry| {
                if let HistoryEntry::CompactionSummary(text) = entry {
                    Some(text)
                } else {
                    None
                }
            });
            Some(match summary {
                None => 1000,
                Some(text) if text.is_empty() => 500,
                Some(_)
                    if request
                        .history()
                        .iter()
                        .any(|entry| matches!(entry, HistoryEntry::FunctionCallBatch(_))) =>
                {
                    1200
                }
                Some(_) => 600,
            })
        }
    }
    fn limits() -> AgentLimits {
        AgentLimits::new(1, 1024 * 1024)
            .unwrap()
            .with_token_context(TokenContextPolicy::new(2100, 100, 1800).unwrap())
    }
    fn identity() -> SessionIdentity {
        SessionIdentity::new("fallback", "session").unwrap()
    }

    #[tokio::test]
    async fn ineffective_recent_tail_retries_summary_only_without_another_model_call() {
        let fixture = Fixture::new();
        let model = EstimatedModel {
            equal_estimate: false,
            replies: VecDeque::from([
                Ok(ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new("call"),
                    "fixture_read",
                    "{}",
                ))),
                Ok(ModelResponse::final_text(
                    "long previous answer ".repeat(50),
                )),
            ]),
        };
        let mut agent = Agent::with_tool_executor(
            model,
            ScriptedTool::respond_with(ToolResult::success("historical tool output ".repeat(50))),
            limits(),
            identity(),
        )
        .with_thread_store(fixture.store())
        .unwrap()
        .with_auto_compactor(Summary, 512 * 1024)
        .unwrap();
        agent.run_turn("keep the real user task").await.unwrap();
        assert!(matches!(
            agent
                .run_compaction(&TurnCancellation::new())
                .await
                .unwrap(),
            CompactionOutcome::Compacted(_)
        ));
        assert!(
            agent
                .history
                .entries()
                .iter()
                .all(|entry| !matches!(entry, HistoryEntry::FunctionCallBatch(_)))
        );
        assert!(agent.history.entries().iter().any(|entry| matches!(entry,HistoryEntry::UserMessage(text) if text == "keep the real user task")));
        assert!(agent.model.replies.is_empty());
        let log = std::fs::read_to_string(fixture.0.join("thread.jsonl")).unwrap();
        assert_eq!(log.matches("\"event\":\"function_call_output\"").count(), 1);
    }

    #[tokio::test]
    async fn remote_overflow_accepts_same_local_estimate_when_summary_fits_capacity() {
        let fixture = Fixture::new();
        let model = EstimatedModel {
            equal_estimate: true,
            replies: VecDeque::from([
                Err(ModelError::input_overflow()),
                Ok(ModelResponse::final_text("continued")),
            ]),
        };
        let mut agent = Agent::new(model, limits(), identity())
            .with_thread_store(fixture.store())
            .unwrap()
            .with_auto_compactor(Summary, 512 * 1024)
            .unwrap();
        assert_eq!(agent.run_turn("task").await.unwrap().content(), "continued");
        assert!(
            agent
                .history
                .entries()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::CompactionSummary(_)))
        );
    }
}
