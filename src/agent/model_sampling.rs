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
        prepared: PreparedModelRequest,
        cancellation: &TurnCancellation,
        receipt: &mut tasks::TurnExecutionReceipt,
        peer: bool,
    ) -> Result<(ModelResponse, crate::history::AssistantState), TurnError> {
        let request = prepared.request;
        let request_tokens = prepared.estimated_tokens;
        let after_compaction = self
            .thread_store
            .as_ref()
            .filter(|_| !peer)
            .and_then(JsonlThreadStore::pending_compaction_observation)
            .map(|checkpoint_sequence| crate::usage::PostCompactionRequest {
                checkpoint_sequence,
                local_input_token_estimate: self.model.estimate_request_tokens(&request),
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
        let model_request = sample_model(model, request, timing, retry_policy, |event| {
            if matches!(event, ModelSamplingEvent::Started(1)) {
                receipt.model_sampling_started = true;
                if let Some(inbox) = &collaboration_inbox {
                    inbox.sampled();
                }
            }
            let event = match event {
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
            () = cancellation.cancelled() => return Err(TurnError::Cancelled),
            result = model_request => result,
        };
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }

        let sample = match model_result {
            Ok(sample) => sample,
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

        let (response, usage) = sample.into_parts();
        // Media usage still goes to the durable usage ledger below, but it
        // must never calibrate future portable-text context estimates.
        if !peer
            && !has_images
            && let (Some(usage), Some(estimate)) = (usage, request_tokens)
        {
            self.token_anchor = Some((usage, estimate));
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
        if let Some(usage) = usage {
            let sample = crate::usage::UsageSample {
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
                    after_compaction,
                },
            )?;
            self.record_trace(
                turn_id,
                Some(step_id),
                TraceEvent::ModelUsageMeasured {
                    model: sample.model,
                    input_tokens: sample.input_tokens,
                    cached_input_tokens: sample.cached_input_tokens,
                    cache_write_input_tokens: sample.cache_write_input_tokens,
                    output_tokens: sample.output_tokens,
                },
            );
        } else if let Some(after_compaction) = after_compaction {
            self.persist_event(
                turn_id,
                Some(step_id),
                ThreadEvent::PostCompactionUsageUnreported { after_compaction },
            )?;
        }
        Ok((response, assistant_state))
    }
}
