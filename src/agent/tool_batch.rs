//! Private Agent stage: workers return results; only Agent changes history.

use super::*;
use crate::tools::{ToolConcurrency, ToolExecutionKind, ToolFuture, ToolResult};
use futures::FutureExt;
use futures::stream::{FuturesUnordered, StreamExt};
use tokio::sync::oneshot;

enum CallState {
    Waiting,
    Running,
    Finished(ToolResult),
    Recorded,
}

async fn receive_result(index: usize, result: ToolFuture) -> (usize, ToolResult) {
    (index, result.await)
}

fn worker_result(receiver: oneshot::Receiver<ToolResult>) -> ToolFuture {
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| ToolResult::failure("tool worker ended without a result"))
    })
}

impl<M, T, C> Agent<M, T, C>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    pub(super) async fn run_tool_batch(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        calls: &[FunctionCall],
        cancellation: &TurnCancellation,
        mcp_images: &mut McpTurnImages,
        legacy_tools: Option<&[crate::ToolSpec]>,
        peer_dispatch_id: Option<&str>,
    ) -> Result<(), TurnError> {
        let limit = self.limits.max_parallel_tool_calls();
        let capabilities: Vec<_> = calls
            .iter()
            .map(|call| self.tool_executor.concurrency(call.tool_name()))
            .collect();
        let execution_kinds: Vec<_> = calls
            .iter()
            .map(|call| self.tool_executor.execution_kind(call.tool_name()))
            .collect();
        let mut ordinary_in_flight = 0;
        let mut states: Vec<_> = calls.iter().map(|_| CallState::Waiting).collect();
        let mut running = FuturesUnordered::new();
        let mut next = 0;
        let mut post_error = None;

        let execution_capacity = self.tool_runner.snapshot().capacity;
        for (index, call) in calls.iter().enumerate() {
            self.observe_run(RunObservation::ToolInvocation {
                turn_id,
                step_id,
                call_id: call.id(),
                tool_name: call.tool_name().to_owned(),
                arguments: call.arguments().to_owned(),
            });

            self.record_trace(
                turn_id,
                Some(step_id),
                TraceEvent::ToolQueued {
                    call_id: call.id(),
                    batch_position: index + 1,
                    concurrency: capabilities[index],
                    parallel_limit: limit,
                    execution_capacity,
                },
            );
        }

        loop {
            if cancellation.is_cancelled() || post_error.is_some() {
                // Collect every already available real result before classifying
                // unfinished calls. Never wait here for a worker to exit.
                while let Some(Some((index, result))) = running.next().now_or_never() {
                    self.accept_batch_result(turn_id, step_id, &calls[index], &result);
                    states[index] = CallState::Finished(result);
                }
                for (index, state) in states.iter_mut().enumerate() {
                    let call_id = calls[index].id();
                    let result = match state {
                        CallState::Waiting => {
                            self.record_trace(
                                turn_id,
                                Some(step_id),
                                TraceEvent::ToolSkipped { call_id },
                            );
                            if !cancellation.is_cancelled() && post_error.is_some() {
                                ToolResult::failure("Tool skipped: PostToolUse confirmation denied")
                                    .not_started()
                            } else {
                                ToolResult::failure(CANCELLED_TOOL_OUTPUT).not_started()
                            }
                        }
                        CallState::Running => {
                            self.record_trace(
                                turn_id,
                                Some(step_id),
                                TraceEvent::ToolAborted { call_id },
                            );
                            let mut result = ToolResult::failure(ABORTED_TOOL_OUTPUT);
                            result.failed_execution =
                                Some(crate::history::FailedExecution::StartedUnconfirmed);
                            result
                        }
                        CallState::Finished(_) | CallState::Recorded => continue,
                    };
                    self.observe_batch_output(turn_id, step_id, call_id, &result);
                    *state = CallState::Finished(result);
                }
                break;
            }

            while next < calls.len()
                && limit.is_none_or(|limit| running.len() < limit)
                && !cancellation.is_cancelled()
            {
                let kind = execution_kinds[next];
                if kind != ToolExecutionKind::Coordination
                    && execution_capacity.is_some_and(|capacity| ordinary_in_flight >= capacity)
                {
                    // An explicit shared capacity also bounds this Step's own
                    // outstanding Workers, without turning sibling Calls into
                    // rejected bursts. It is not a Coordination worker permit.
                    break;
                }
                let exclusive_running = states.iter().enumerate().any(|(index, state)| {
                    matches!(state, CallState::Running)
                        && capabilities[index] == ToolConcurrency::Exclusive
                });
                if exclusive_running
                    || (capabilities[next] == ToolConcurrency::Exclusive && !running.is_empty())
                {
                    // Input-order admission: later Shared calls cannot bypass
                    // an Exclusive at the head of the remaining batch.
                    break;
                }
                let call = &calls[next];
                let hook = self.run_hooks(crate::hooks::HookEvent::PreToolUse, Some(call.tool_name()), serde_json::json!({"tool_input":serde_json::from_str::<serde_json::Value>(call.arguments()).unwrap_or_else(|_| serde_json::json!(call.arguments()))}), cancellation).await;
                let hook_blocked = hook.decision == crate::hooks::HookDecision::Deny
                    || (hook.decision == crate::hooks::HookDecision::Ask
                        && !self
                            .hook_confirmation(
                                crate::hooks::HookEvent::PreToolUse,
                                Some(call),
                                hook.message(),
                                turn_id,
                                step_id,
                                cancellation,
                            )
                            .await);
                if cancellation.is_cancelled() {
                    break;
                }
                if hook_blocked {
                    let result = ToolResult::failure(format!(
                        "Hook blocked tool before execution: {}",
                        hook.message()
                    ))
                    .not_started();
                    self.record_trace(
                        turn_id,
                        Some(step_id),
                        TraceEvent::ToolRejected { call_id: call.id() },
                    );
                    self.observe_batch_output(turn_id, step_id, call.id(), &result);
                    states[next] = CallState::Finished(result);
                    if limit == Some(1) {
                        self.commit_batch_slot(
                            turn_id,
                            step_id,
                            call,
                            &mut states[next],
                            cancellation,
                            mcp_images,
                        )
                        .await?;
                    }
                    next += 1;
                    continue;
                }
                let approval_snapshot = self
                    .tool_executor
                    .approval_session()
                    .map(|session| session.broker().mode_snapshot());
                let authorization = self.tool_executor.prepare_authorization(
                    call.tool_name(),
                    call.arguments(),
                    &crate::tools::ToolCallContext {
                        identity: &self.identity,
                        turn_id,
                        step_id,
                        call_id: call.id(),
                        history: self.history.entries(),
                        legacy_tools,
                        turn_input: self.turn_input.clone(),
                        peer_dispatch_id,
                    },
                    cancellation.clone(),
                );
                let authorization = if let Some(future) = authorization {
                    let result = tokio::select! {
                        biased;
                        _ = cancellation.cancelled() => break,
                        result = future => result,
                    };
                    match result {
                        Ok(authorization) => Some(authorization),
                        Err(error) => {
                            if error == crate::approvals::ApprovalError::Abort {
                                cancellation.cancel();
                            }
                            let rejection =
                                self.tool_executor.approval_session().and_then(|session| {
                                    session.rejection_for(&crate::approvals::Identity {
                                        thread_id: self.identity.thread_id().as_str().to_owned(),
                                        session_id: self.identity.session_id().as_str().to_owned(),
                                        turn: turn_id.value(),
                                        step: step_id.value(),
                                        call_id: call.id().value(),
                                    })
                                });
                            let receipt = rejection
                                .as_ref()
                                .map(|rejection| rejection.receipt.clone())
                                .or_else(|| {
                                    approval_snapshot.map(|(mode, version)| {
                                        crate::approvals::Receipt::from_error(
                                            mode,
                                            version,
                                            error.clone(),
                                        )
                                    })
                                });
                            let mut result =
                                crate::tools::approval_failure_for_model(error, rejection.as_ref());
                            if let Some(receipt) = receipt {
                                result = result.with_approval(receipt);
                            }
                            self.record_trace(
                                turn_id,
                                Some(step_id),
                                TraceEvent::ToolRejected { call_id: call.id() },
                            );
                            self.observe_batch_output(turn_id, step_id, call.id(), &result);
                            states[next] = CallState::Finished(result.not_started());
                            if limit == Some(1) {
                                self.commit_batch_slot(
                                    turn_id,
                                    step_id,
                                    call,
                                    &mut states[next],
                                    cancellation,
                                    mcp_images,
                                )
                                .await?;
                            }
                            next += 1;
                            continue;
                        }
                    }
                } else {
                    None
                };
                let worker_span = tracing::info_span!(
                    "tool_worker",
                    thread_id = self.identity.thread_id.as_str(),
                    session_id = self.identity.session_id.as_str(),
                    turn_id = turn_id.value(),
                    step_id = step_id.value(),
                    call_id = call.id().value()
                );
                let admission = worker_span.in_scope(|| {
                    let context = crate::tools::ToolCallContext {
                        identity: &self.identity,
                        turn_id,
                        step_id,
                        call_id: call.id(),
                        history: self.history.entries(),
                        legacy_tools,
                        turn_input: self.turn_input.clone(),
                        peer_dispatch_id,
                    };
                    if kind == ToolExecutionKind::Coordination {
                        let future = self.tool_executor.prepare_coordination(
                            call.tool_name(),
                            call.arguments(),
                            context,
                            cancellation.clone(),
                        );
                        let guarded: ToolFuture = Box::pin(async move {
                            std::panic::AssertUnwindSafe(future)
                                .catch_unwind()
                                .await
                                .unwrap_or_else(|_| {
                                    ToolResult::failure("coordination tool panicked")
                                })
                        });
                        return Ok(guarded);
                    }
                    self.tool_runner
                        .start_authorized_in_context(
                            &mut self.tool_executor,
                            self.identity.thread_id().as_str(),
                            call.tool_name(),
                            call.arguments(),
                            capabilities[next],
                            cancellation.clone(),
                            Some(context),
                            authorization,
                        )
                        .map(worker_result)
                });
                match admission {
                    Ok(receiver) => {
                        if kind != ToolExecutionKind::Coordination {
                            ordinary_in_flight += 1;
                        }
                        states[next] = CallState::Running;
                        running.push(receive_result(next, receiver));
                        self.record_trace(
                            turn_id,
                            Some(step_id),
                            TraceEvent::ToolAdmitted {
                                call_id: call.id(),
                                batch_in_flight: running.len(),
                            },
                        );
                        self.record_trace(
                            turn_id,
                            Some(step_id),
                            TraceEvent::ToolStarted {
                                call_id: call.id(),
                                tool_name: call.tool_name().to_owned(),
                            },
                        );
                    }
                    Err(result) => {
                        self.record_trace(
                            turn_id,
                            Some(step_id),
                            TraceEvent::ToolRejected { call_id: call.id() },
                        );
                        self.observe_batch_output(turn_id, step_id, call.id(), &result);
                        states[next] = CallState::Finished(result.not_started());
                        if limit == Some(1) {
                            self.commit_batch_slot(
                                turn_id,
                                step_id,
                                call,
                                &mut states[next],
                                cancellation,
                                mcp_images,
                            )
                            .await?;
                        }
                    }
                }
                next += 1;
            }

            if cancellation.is_cancelled() {
                continue;
            }
            if running.is_empty() {
                debug_assert_eq!(next, calls.len());
                break;
            }
            let activity = self.command_activity_handle();
            let generation = activity.as_ref().map(|handle| handle.activity());
            self.reconcile_command_activity()?;
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => continue,
                completed = running.next() => {
                    let (index, result) = completed.expect("nonempty running batch");
                    if execution_kinds[index] != ToolExecutionKind::Coordination {
                        ordinary_in_flight -= 1;
                    }
                    self.accept_batch_result(turn_id, step_id, &calls[index], &result);
                    states[index] = CallState::Finished(result);
                    // Preserve the existing serial durable-prefix boundary.
                    if limit == Some(1) {
                        if let Some(payload) = self.commit_batch_slot(turn_id, step_id, &calls[index], &mut states[index], cancellation, mcp_images).await? {
                            post_error = self.post_tool_hook(turn_id, step_id, &calls[index], payload, cancellation).await.err();
                        }
                    }
                }
                _ = async {
                    if let (Some(handle), Some(generation)) = (activity.as_ref(), generation) {
                        handle.changed(generation).await
                    } else {
                        std::future::pending::<()>().await
                    }
                } => {}
            }
        }

        // Dropping coordination futures cancels them. Dropping worker receivers
        // isolates late results; actual workers retain supervised permits until join.
        drop(running);
        let mut post_hooks = Vec::new();
        for (call, state) in calls.iter().zip(&mut states) {
            if let Some(payload) = self
                .commit_batch_slot(turn_id, step_id, call, state, cancellation, mcp_images)
                .await?
            {
                post_hooks.push((call, payload));
            }
        }
        // Parallel siblings are all durable before a potentially long Hook or
        // human confirmation; no post decision can undo their execution.
        for (call, payload) in post_hooks {
            if cancellation.is_cancelled() || post_error.is_some() {
                break;
            }
            post_error = self
                .post_tool_hook(turn_id, step_id, call, payload, cancellation)
                .await
                .err();
        }
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        if let Some(error) = post_error {
            return Err(error);
        }
        self.reconcile_command_activity()?;
        Ok(())
    }

    async fn post_tool_hook(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        call: &FunctionCall,
        payload: serde_json::Value,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        let event = crate::hooks::HookEvent::PostToolUse;
        let outcome = self
            .run_hooks(event, Some(call.tool_name()), payload, cancellation)
            .await;
        let denied = outcome.decision == crate::hooks::HookDecision::Ask
            && !self
                .hook_confirmation(
                    event,
                    Some(call),
                    outcome.message(),
                    turn_id,
                    step_id,
                    cancellation,
                )
                .await;
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        if denied || outcome.decision == crate::hooks::HookDecision::Deny {
            let message = format!(
                "PostToolUse Hook blocked continuation: {}. The tool has already finished; inspect its committed result and adjust the next action.",
                outcome.message()
            );
            self.hook_feedback.push(message.clone());
            self.observe_run(RunObservation::HookNotice {
                notice: crate::hooks::HookNotice {
                    event: "PostToolUse".into(),
                    message,
                },
            });
        }
        Ok(())
    }

    fn accept_batch_result(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        call: &FunctionCall,
        result: &ToolResult,
    ) {
        self.record_trace(
            turn_id,
            Some(step_id),
            TraceEvent::ToolFinished {
                call_id: call.id(),
                outcome: if result.is_error() {
                    ToolOutcome::Failure
                } else {
                    ToolOutcome::Success
                },
            },
        );
        self.observe_batch_output(turn_id, step_id, call.id(), result);
    }

    fn observe_batch_output(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        call_id: CallId,
        result: &ToolResult,
    ) {
        self.observe_run(RunObservation::ToolOutput {
            turn_id,
            step_id,
            call_id,
            content: result.content().to_owned(),
            is_error: result.is_error(),
            approval: result.approval().cloned(),
        });
    }

    async fn commit_batch_slot(
        &mut self,
        turn_id: TurnId,
        step_id: StepId,
        call: &FunctionCall,
        state: &mut CallState,
        cancellation: &TurnCancellation,
        mcp_images: &mut McpTurnImages,
    ) -> Result<Option<serde_json::Value>, TurnError> {
        let result = match std::mem::replace(state, CallState::Recorded) {
            CallState::Finished(result) => result,
            CallState::Recorded => return Ok(None),
            CallState::Waiting | CallState::Running => {
                unreachable!("batch must be closed before commit")
            }
        };
        let output = if result.is_error() {
            let mut output = FunctionCallOutput::failure(call.id(), result.content());
            output.failed_execution = result.failed_execution;
            output
        } else {
            FunctionCallOutput::success(call.id(), result.content())
        };
        let output = match result.skill_use() {
            Some(usage) => output.with_skill_use(usage.clone()),
            None => output,
        };
        let output = match result.approval() {
            Some(receipt) => output.with_approval(receipt.clone()),
            None => output,
        };
        self.commit_tool_output(turn_id, step_id, output).await?;
        self.command_tool_output_committed(call.tool_name(), result.content());
        if !cancellation.is_cancelled() && !result.is_error() {
            mcp_images.admit_committed(call.id(), result.mcp_images());
        }
        Ok((self.hooks.is_some() && !cancellation.is_cancelled()
            && result.failed_execution != Some(crate::history::FailedExecution::NotStarted))
            .then(|| serde_json::json!({"tool_input":serde_json::from_str::<serde_json::Value>(call.arguments()).unwrap_or_else(|_| serde_json::json!(call.arguments())),"tool_response":result.content(),"is_error":result.is_error()})))
    }
}
