use super::*;
use crate::tools::{ToolCallContext, ToolConcurrency, ToolResult};
use crate::verification::{ReviewDecision, Verification};
use serde_json::json;
#[derive(Default)]
pub(super) struct GateTurn {
    pub(super) potential_write: bool,
    checks: usize,
    reviews: usize,
    attempt: usize,
    terminal_summary: Option<String>,
    goal: Option<String>,
}
impl GateTurn {
    pub(super) fn new(history: &[HistoryEntry]) -> Self {
        Self {
            goal: history.iter().rev().find_map(|e| match e {
                HistoryEntry::UserMessage(t)
                | HistoryEntry::UserMessageWithImages { content: t, .. } => Some(t.clone()),
                _ => None,
            }),
            ..Self::default()
        }
    }
}
impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    pub fn with_verification(mut self, verification: Verification) -> Self {
        self.verification = Some(verification);
        self
    }
    fn verify_notice(&mut self, message: String) {
        self.observe_run(RunObservation::HookNotice {
            notice: crate::hooks::HookNotice {
                event: "Verification".into(),
                message,
            },
        });
    }
    async fn verification_command(
        &mut self,
        command: &crate::verification::CheckCommand,
        turn_id: TurnId,
        step_id: StepId,
        cancel: &TurnCancellation,
    ) -> ToolResult {
        let call_id = self.allocate_call_id();
        let arguments=json!({"command":command.command,"timeout":command.timeout,"cwd":self.tool_executor.repository_binding().map(|b|b.root())}).to_string();
        let context = ToolCallContext {
            identity: &self.identity,
            turn_id,
            step_id,
            call_id,
            history: self.history.entries(),
            legacy_tools: None,
            turn_input: self.turn_input.clone(),
            peer_dispatch_id: None,
        };
        let auth = self.tool_executor.prepare_authorization(
            "run_command",
            &arguments,
            &context,
            cancel.clone(),
        );
        let authorization = match auth {
            Some(auth) => match auth.await {
                Ok(a) => Some(a),
                Err(e) => {
                    return ToolResult::failure(format!("Verification command not started: {e:?}"));
                }
            },
            None => None,
        };
        if cancel.is_cancelled() {
            return ToolResult::failure("Verification cancelled before execution");
        }
        let context = ToolCallContext {
            identity: &self.identity,
            turn_id,
            step_id,
            call_id,
            history: self.history.entries(),
            legacy_tools: None,
            turn_input: self.turn_input.clone(),
            peer_dispatch_id: None,
        };
        match self.tool_runner.start_authorized_in_context(
            &mut self.tool_executor,
            self.identity.thread_id().as_str(),
            "run_command",
            &arguments,
            ToolConcurrency::Exclusive,
            cancel.clone(),
            Some(context),
            authorization,
        ) {
            Ok(rx) => rx.await.unwrap_or_else(|_| {
                ToolResult::failure("Verification worker ended without a result")
            }),
            Err(result) => result,
        }
    }
    pub(super) async fn verify_candidate(
        &mut self,
        turn: TurnId,
        step: StepId,
        cancel: &TurnCancellation,
        state: &mut GateTurn,
        content: &mut String,
    ) -> Result<bool, TurnError> {
        let Some(manager) = self.verification.clone() else {
            return Ok(false);
        };
        if let Some(summary) = &state.terminal_summary {
            content.push_str(&format!("\n\n{summary}"));
            return Ok(false);
        }
        if !state.potential_write {
            return Ok(false);
        }
        let config = manager.config();
        if !config.enabled || (config.commands.is_empty() && !config.review) {
            return Ok(false);
        }
        let thread = self.identity.thread_id().as_str().to_string();
        let session = self.identity.session_id().as_str().to_string();
        let preview = tokio::task::spawn_blocking(move || {
            crate::rewind::current_diff(&thread, &session, turn.value())
        })
        .await;
        let mut diff = match preview {
            Ok(Ok(p)) => {
                if p.files.is_empty() {
                    return Ok(false);
                }
                p.diff
            }
            _ => {
                content.push_str("\n\nVerification could not inspect the current changes; checks were not claimed as passed.");
                return Ok(false);
            }
        };
        let goal = state
            .goal
            .get_or_insert_with(|| {
                self.history
                    .entries()
                    .iter()
                    .rev()
                    .find_map(|e| match e {
                        HistoryEntry::UserMessage(t)
                        | HistoryEntry::UserMessageWithImages { content: t, .. } => Some(t.clone()),
                        _ => None,
                    })
                    .unwrap_or_default()
            })
            .clone();
        state.attempt += 1;
        self.verify_notice(format!("Running delivery verification (attempt {}). Stop cancels checks; workspace changes are preserved.",state.attempt));
        let mut results = Vec::new();
        let mut failure = Vec::new();
        for command in &config.commands {
            if cancel.is_cancelled() {
                return Err(TurnError::Cancelled);
            }
            let files = match manager.output_files() {
                Ok(files) => files,
                Err(error) => {
                    let summary = format!(
                        "Verification did not start: unable to create local evidence: {error}. Changes are preserved."
                    );
                    self.verify_notice(summary.clone());
                    content.push_str(&format!("\n\n{summary}"));
                    state.terminal_summary = Some(summary);
                    return Ok(false);
                }
            };
            let captured = self
                .tool_executor
                .set_verification_output(Some(files.clone()));
            let result = self.verification_command(command, turn, step, cancel).await;
            self.tool_executor.set_verification_output(None);
            let value = serde_json::from_str::<serde_json::Value>(result.content())
                .unwrap_or_else(|_| json!({"diagnostic":result.content()}));
            let passed =
                !result.is_error() && value.get("exit_code").and_then(|v| v.as_i64()) == Some(0);
            if !passed {
                failure.push(format!("{}: {}", command.command, result.content()));
            }
            results.push(json!({"command":command.command,"timeout":command.timeout,"passed":passed,"result":value,"outputFiles":if captured{Some(json!({"stdout":files.0,"stderr":files.1}))}else{None}}));
        }
        if cancel.is_cancelled() {
            let _ = manager.save_evidence(
                turn.value(),
                state.attempt,
                &json!({
                    "turn":turn.value(), "attempt":state.attempt, "commands":results,
                    "cancelled":true, "passed":false
                }),
            );
            return Err(TurnError::Cancelled);
        }
        let mut review = None;
        let mut review_failed = false;
        let mut review_unavailable = false;
        if failure.is_empty() && config.review {
            // Checks may legitimately format files. Review the resulting net diff,
            // not the earlier pre-check snapshot.
            let thread = self.identity.thread_id().as_str().to_string();
            let session = self.identity.session_id().as_str().to_string();
            match tokio::task::spawn_blocking(move || {
                crate::rewind::current_diff(&thread, &session, turn.value())
            })
            .await
            {
                Ok(Ok(preview)) => diff = preview.diff,
                _ => {
                    failure.push("Could not refresh changes for independent review".into());
                    review_unavailable = true;
                }
            }
        }
        if failure.is_empty() && config.review {
            match &manager.reviewer {
                Some(reviewer) => match reviewer.review(&goal, &diff, cancel).await {
                    Ok(decision) => {
                        if let ReviewDecision::BlockingDefect { reason } = &decision {
                            failure.push(reason.clone());
                            review_failed = true;
                        }
                        review = Some(json!(decision));
                    }
                    Err(e) => {
                        failure.push(e.clone());
                        review_unavailable = true;
                        review = Some(json!({"unavailable":e}));
                    }
                },
                None => {
                    failure.push("Independent read-only reviewer unavailable".into());
                    review_unavailable = true;
                }
            }
        }
        if cancel.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        let report = json!({"turn":turn.value(),"attempt":state.attempt,"commands":results,"review":review,"passed":failure.is_empty(),"checkRetriesUsed":state.checks,"reviewRetriesUsed":state.reviews});
        let evidence = manager.save_evidence(turn.value(), state.attempt, &report);
        let evidence = match evidence {
            Ok(p) => p.display().to_string(),
            Err(e) => {
                failure.push(format!("Could not save verification evidence: {e}"));
                review_unavailable = true;
                "evidence not saved".into()
            }
        };
        if failure.is_empty() {
            let summary = format!(
                "Verification passed: {} command(s){}; evidence: {evidence}",
                config.commands.len(),
                if config.review {
                    " + independent read-only review"
                } else {
                    ""
                }
            );
            self.verify_notice(summary.clone());
            content.push_str(&format!("\n\n{summary}"));
            return Ok(false);
        }
        let retry = !review_unavailable
            && if review_failed {
                state.reviews < config.review_max_retries
            } else {
                state.checks < config.max_retries
            };
        if retry {
            if review_failed {
                state.reviews += 1
            } else {
                state.checks += 1
            };
            let message = format!(
                "Delivery verification requires correction. {}\nEvidence: {evidence}\nPreserve existing work. Fix concrete defects only, then present a new final answer.",
                bounded_feedback(&failure.join("\n"))
            );
            self.hook_feedback.push(message.clone());
            self.verify_notice(message);
            return Ok(true);
        }
        let summary = format!(
            "Verification did not pass; automatic correction stopped (checks {}/{}, review {}/{}). Changes are preserved. {}\nEvidence: {evidence}",
            state.checks,
            config.max_retries,
            state.reviews,
            config.review_max_retries,
            bounded_feedback(&failure.join("\n"))
        );
        state.terminal_summary = Some(summary.clone());
        self.verify_notice(summary.clone());
        content.push_str(&format!("\n\n{summary}"));
        Ok(false)
    }
}
fn bounded_feedback(text: &str) -> String {
    const HALF: usize = 8 * 1024;
    if text.len() <= HALF * 2 {
        return text.into();
    }
    let mut head = HALF;
    let mut tail = text.len() - HALF;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!(
        "{}\n[Feedback middle truncated; see saved evidence]\n{}",
        &text[..head],
        &text[tail..]
    )
}

#[test]
fn feedback_keeps_both_ends_and_utf8() {
    let s = format!("HEAD{}TAIL", "中".repeat(9000));
    let result = bounded_feedback(&s);
    assert!(result.starts_with("HEAD"));
    assert!(result.ends_with("TAIL"));
    assert!(result.len() < 17 * 1024);
}
