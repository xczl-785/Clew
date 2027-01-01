//! Private sampling phase, including attempt observations and response acceptance.
use super::*;

impl<M, T, C> Agent<M, T, C>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    pub(super) async fn sample_step(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        prepared: &PreparedModelRequest,
        request_tokens: Option<u64>,
        allow_overflow_compaction: bool,
        cancellation: &TurnCancellation,
        receipt: &mut tasks::TurnExecutionReceipt,
        peer: bool,
    ) -> Result<Option<(ModelResponse, crate::history::AssistantState)>, TurnError> {
        let request = &prepared.request;
        let mut after_compaction = self
            .thread_store
            .as_ref()
            .and_then(JsonlThreadStore::pending_compaction_observation)
            .map(|checkpoint_sequence| crate::usage::PostCompactionRequest {
                checkpoint_sequence,
                local_input_token_estimate: if request.has_mcp_images() {
                    self.model.estimate_request_tokens(request)
                } else {
                    request_tokens
                },
            });
        let has_images = request.has_mcp_images() || request.has_user_images();
        let timing = self.model_request_timing;
        let retry_policy = self.model_retry_policy;
        let collaboration_inbox = (!peer).then(|| self.collaboration_inbox.clone()).flatten();
        let model = &mut self.model;
        let identity = &self.identity;
        let next_event_sequence = &mut self.next_event_sequence;
        let trace_records = &mut self.trace_records;
        let run_observer = &mut self.run_observer;
        let mut sent = false;
        let mut attempt_usage = Vec::new();
        let mut current_attempt = 1;
        let model_request = sample_model(model, request, timing, retry_policy, |event| {
            if !sent && matches!(event, ModelSamplingEvent::Sent) {
                sent = true;
                receipt.model_sampling_started = true;
                if let Some(inbox) = &collaboration_inbox {
                    inbox.sampled();
                }
            }
            if let ModelSamplingEvent::Started(attempt) = &event {
                current_attempt = *attempt;
            }
            let event = match event {
                ModelSamplingEvent::Sent => return,
                ModelSamplingEvent::AttemptUsage(usage) => {
                    attempt_usage.push((current_attempt, usage));
                    return;
                }
                ModelSamplingEvent::Trace(event) => event,
                ModelSamplingEvent::Started(attempt)
                | ModelSamplingEvent::Content {
                    attempt,
                    update: crate::model::ModelContentUpdate::Withdrawn,
                } => {
                    let scope = ContentScope {
                        thread_id: identity.thread_id.clone(),
                        session_id: identity.session_id.clone(),
                        turn_id,
                        step_id,
                        attempt,
                    };
                    let observation = if matches!(event, ModelSamplingEvent::Started(_)) {
                        RunObservation::ContentStarted(scope)
                    } else {
                        RunObservation::ContentWithdrawn(scope)
                    };
                    if let Some(observer) = run_observer.as_mut() {
                        let _ = observer.observe(&observation);
                    }
                    return;
                }
                ModelSamplingEvent::Content {
                    attempt,
                    update: crate::model::ModelContentUpdate::Snapshot(text),
                } => {
                    let scope = ContentScope {
                        thread_id: identity.thread_id.clone(),
                        session_id: identity.session_id.clone(),
                        turn_id,
                        step_id,
                        attempt,
                    };
                    if let Some(observer) = run_observer.as_mut() {
                        let _ = observer.observe(&RunObservation::ContentSnapshot { scope, text });
                    }
                    return;
                }
                ModelSamplingEvent::Content {
                    attempt,
                    update: crate::model::ModelContentUpdate::ProcessSnapshot(messages),
                } => {
                    let scope = ContentScope {
                        thread_id: identity.thread_id.clone(),
                        session_id: identity.session_id.clone(),
                        turn_id,
                        step_id,
                        attempt,
                    };
                    let messages = messages
                        .into_iter()
                        .map(|message| ProcessContent {
                            output_index: message.output_index,
                            content: message.content,
                            message_id: message
                                .process_index
                                .map(|index| format!("step-{}-process-{index}", step_id.value())),
                        })
                        .collect();
                    if let Some(observer) = run_observer.as_mut() {
                        let _ =
                            observer.observe(&RunObservation::ProcessSnapshot { scope, messages });
                    }
                    return;
                }
            };
            record_trace_into(
                identity,
                next_event_sequence,
                trace_records,
                run_observer,
                turn_id,
                Some(step_id),
                event,
            );
        })
        .instrument(tracing::info_span!(
            "model_request",
            step_id = step_id.value()
        ));
        let model_result = tokio::select! {
            biased;
            // Do not poll a new retry when Stop is already observable.
            // Previously reported attempt usage remains in the ledger buffer.
            () = cancellation.cancelled() => None,
            result = model_request => Some(result),
        };
        if let Some(result) = &model_result {
            let usage = match result {
                Ok(sample) => sample.usage(),
                Err(error) => error.usage(),
            };
            if let Some(usage) = usage {
                attempt_usage.push((current_attempt, *usage));
            }
        }
        // Every reported attempt is spending, independent of whether a final
        // answer or tool batch can be admitted. The checkpoint observation
        // belongs to the first metered request only.
        for (attempt, usage) in attempt_usage {
            self.record_sample_usage(
                turn_id,
                step_id,
                request,
                attempt,
                usage,
                after_compaction.take(),
            )
            .await?;
        }
        if cancellation.is_cancelled() || model_result.is_none() {
            return Err(TurnError::Cancelled);
        }

        let sample = match model_result.expect("sampling completed") {
            Ok(sample) => sample,
            Err(error) if allow_overflow_compaction && error.can_compact_input() => {
                return Ok(None);
            }
            Err(error) => {
                let facts = error.facts();
                let (kind, reason, diagnostic) = error.into_parts();
                self.record_trace(
                    turn_id,
                    Some(step_id),
                    TraceEvent::ModelFailed { kind, reason },
                );
                return Err(TurnError::Model {
                    kind,
                    reason,
                    diagnostic,
                    facts,
                });
            }
        };

        let context_input = sample.context_input();
        let (response, _) = sample.into_parts();
        // Media usage still goes to the durable usage ledger above, but it
        // must never calibrate future portable-text context estimates.
        if !has_images && let (Some(input), Some(estimate)) = (context_input, request_tokens) {
            self.token_anchor = Some((input, estimate));
        }

        let (response, assistant_state) = match crate::model::normalize_assistant_reply(response) {
            Ok(parts) => parts,
            Err(error) => {
                let (kind, reason, diagnostic) = error.into_parts();
                self.record_trace(
                    turn_id,
                    Some(step_id),
                    TraceEvent::ModelFailed { kind, reason },
                );
                return Err(TurnError::Model {
                    kind,
                    reason,
                    diagnostic,
                    facts: None,
                });
            }
        };
        if let Some(after_compaction) = after_compaction {
            self.persist_event(
                turn_id,
                Some(step_id),
                ThreadEvent::PostCompactionUsageUnreported { after_compaction },
            )
            .await?;
        }
        Ok(Some((response, assistant_state)))
    }

    async fn record_sample_usage(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        request: &ModelRequest,
        attempt: u8,
        usage: TokenUsage,
        after_compaction: Option<crate::usage::PostCompactionRequest>,
    ) -> Result<(), TurnError> {
        let mut context = request.usage_context(self.model.project_rule_projection_scope());
        let previous = self.last_usage_context.as_ref().or_else(|| {
            self.thread_store
                .as_ref()
                .and_then(|s| s.usage_snapshot().recent.back())
        });
        context.compare(previous, self.usage_model_identity.as_ref());
        // A new durable checkpoint is a prefix change even if its summary
        // happens to be byte-identical to the preceding checkpoint.
        if after_compaction.is_some()
            && previous.is_some()
            && let Some(changes) = &mut context.changes
            && !changes.contains(&crate::usage::PrefixChange::Checkpoint)
        {
            changes.push(crate::usage::PrefixChange::Checkpoint);
        }
        let sample = crate::usage::UsageSample {
            context: Some(context),
            model: self.usage_model_identity.clone(),
            input_tokens: usage.input_tokens(),
            cached_input_tokens: usage.cached_input_tokens(),
            cache_write_input_tokens: usage.cache_write_input_tokens(),
            output_tokens: usage.output_tokens(),
        };
        self.persist_event(
            turn_id,
            Some(step_id),
            ThreadEvent::ModelUsageRecorded {
                sample: sample.clone(),
                attempt: (attempt != 1).then_some(attempt),
                after_compaction,
            },
        )
        .await?;
        self.last_usage_context = Some(sample.clone());
        self.record_trace(
            turn_id,
            Some(step_id),
            TraceEvent::ModelUsageMeasured {
                context: sample.context,
                ordinary: true,
                model: sample.model,
                input_tokens: sample.input_tokens,
                cached_input_tokens: sample.cached_input_tokens,
                cache_write_input_tokens: sample.cache_write_input_tokens,
                output_tokens: sample.output_tokens,
            },
        );
        Ok(())
    }
}
