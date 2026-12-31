use super::*;
use crate::hooks::{HookEvent, HookManager, HookOutcome};
use serde_json::{Value, json};

impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    pub fn with_hooks(mut self, hooks: HookManager) -> Self {
        self.hooks = Some(hooks);
        self
    }
    pub fn hook_manager(&self) -> Option<HookManager> {
        self.hooks.clone()
    }
    pub(super) fn flush_hook_notices(&mut self) {
        if let Some(hooks) = self.hooks.clone() {
            for notice in hooks.drain_notices() {
                self.observe_run(RunObservation::HookNotice { notice });
            }
        }
    }
    pub(super) async fn run_hooks(
        &mut self,
        event: HookEvent,
        tool: Option<&str>,
        payload: Value,
        cancellation: &TurnCancellation,
    ) -> HookOutcome {
        let Some(hooks) = self.hooks.clone() else {
            return HookOutcome::default();
        };
        let outcome = hooks.run(event, tool, payload, cancellation).await;
        self.flush_hook_notices();
        if !outcome.feedback.is_empty() {
            self.hook_feedback
                .push(format!("{}: {}", event.name(), outcome.message()));
            // Keep recent feedback across the corrective loop, but not future turns.
            while self.hook_feedback.len() > 16 {
                self.hook_feedback.remove(0);
            }
        }
        outcome
    }
    pub(super) async fn hook_confirmation(
        &mut self,
        event: HookEvent,
        tool: Option<&FunctionCall>,
        reason: String,
        turn: TurnId,
        step: StepId,
        cancellation: &TurnCancellation,
    ) -> bool {
        let Some(session) = self.tool_executor.approval_session().cloned() else {
            return false;
        };
        let identity = crate::approvals::Identity {
            thread_id: self.identity.thread_id().as_str().into(),
            session_id: self.identity.session_id().as_str().into(),
            turn: turn.value(),
            step: step.value(),
            call_id: tool.map_or(0, |t| t.id().value()),
        };
        let action = crate::approvals::Action::new(
            "hook_confirmation",
            json!({"event":event.name(), "tool":tool.map(|t|t.tool_name()), "arguments":tool.map(|t|t.arguments())}),
            Some(reason),
            false,
        );
        // This acknowledgement is deliberately discarded: it cannot become a
        // command authorization or bypass its normal policy / sandbox checks.
        match session
            .authorize(
                identity,
                action,
                crate::approvals::AdmissionDecision::HumanConfirmation,
                cancellation,
            )
            .await
        {
            Ok(_) => true,
            Err(crate::approvals::ApprovalError::Abort) => {
                cancellation.abort_hook();
                false
            }
            Err(_) => false,
        }
    }
    pub(super) async fn check_user_prompt_hook(
        &mut self,
        prompt: &str,
        turn_id: TurnId,
        step: StepId,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        let event = HookEvent::UserPromptSubmit;
        let outcome = self
            .run_hooks(event, None, json!({"prompt":prompt}), cancellation)
            .await;
        let blocked = outcome.decision == crate::hooks::HookDecision::Deny
            || (outcome.decision == crate::hooks::HookDecision::Ask
                && !self
                    .hook_confirmation(event, None, outcome.message(), turn_id, step, cancellation)
                    .await);
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        if blocked {
            // Close and discard unchecked late supplements. Their original
            // client copies remain unacknowledged/recoverable, not model history.
            self.turn_input.close();
            return Err(TurnError::Model {
                kind: ModelErrorKind::RequestRejected,
                reason: None,
                diagnostic: format!("UserPromptSubmit Hook blocked: {}", outcome.message()),
                facts: None,
            });
        }
        Ok(())
    }
}
