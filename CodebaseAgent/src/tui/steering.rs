//! UI delivery policy; the Agent remains the sole owner of conversation facts.
use super::*;
use codebase_agent::{SteerError, StepId, TurnId, TurnInput, TurnInputHandle};
use pending_inputs::{PendingStatus, RetryInput};

impl TuiState {
    /// Called after local prechecks, before the execution future is polled.
    pub(super) fn begin_input_turn(&mut self, input: &TurnInput) {
        self.pending_inputs.register_pending(input.clone(), 0);
        self.pending_inputs.mark_start(input.id());
        self.begin_turn(input.content().to_owned());
        if self
            .pending_inputs
            .pending()
            .iter()
            .any(|item| item.input.id() == input.id() && item.display_message.is_some())
        {
            return;
        }
        let message = self.conversation.push_message(
            MessagePresentation::User,
            "You",
            input.content(),
            DeliveryState::Submitting,
        );
        self.pending_inputs.display_start(input.id(), message);
        self.conversation
            .set_submission_delivery(message, DeliveryState::Submitting);
    }

    fn accepts_receipt(&self, thread: &str, session: &str, turn: TurnId) -> bool {
        self.running
            && thread == self.thread_id
            && session == self.session_id
            && self.active_turn_id.is_none_or(|active| active == turn)
    }

    pub(super) fn record_user_message(
        &mut self,
        thread: &str,
        session: &str,
        turn: TurnId,
        id: String,
        content: String,
    ) {
        if self
            .pending_inputs
            .starting_input()
            .is_some_and(|input| input.id() != id)
        {
            return;
        }
        if !self.accepts_receipt(thread, session, turn) || !self.recorded_inputs.insert(id.clone())
        {
            return;
        }
        let displayed = self
            .pending_inputs
            .pending()
            .iter()
            .find(|item| item.input.id() == id)
            .and_then(|item| item.display_message);
        self.pending_inputs.acknowledge(&id);
        self.active_turn_id = Some(turn);
        if let Some(message) = displayed {
            self.conversation
                .replace_body(message, &content, DeliveryState::Delivered);
            self.conversation
                .set_submission_delivery(message, DeliveryState::Delivered);
        } else {
            self.conversation.push_message(
                MessagePresentation::User,
                "You",
                &content,
                DeliveryState::Delivered,
            );
        }
        if self.active_group.is_none() {
            self.active_group = Some(
                self.conversation
                    .push_activity(ActivityGroup::new(session.to_owned(), Some(turn.value()))),
            );
        }
    }

    pub(super) fn commit_answer(
        &mut self,
        thread: &str,
        session: &str,
        turn: TurnId,
        step: StepId,
        content: String,
    ) {
        if !self.accepts_receipt(thread, session, turn)
            || !self.committed_answers.insert((turn.value(), step.value()))
        {
            return;
        }
        self.active_turn_id = Some(turn);
        self.content_scope = None;
        if !self.active_answer.take().is_some_and(|id| {
            self.conversation
                .replace_body(id, &content, DeliveryState::Delivered)
        }) {
            self.conversation.push_message(
                MessagePresentation::Agent,
                "Agent",
                &content,
                DeliveryState::Delivered,
            );
        }
    }

    pub(super) fn submit_steer(&mut self, handle: &TurnInputHandle, content: String) {
        let Ok(input) = self.pending_inputs.create(content) else {
            return;
        };
        let expected = self.active_turn_id.or_else(|| handle.active_turn_id());
        self.pending_inputs
            .register_pending(input.clone(), expected.map_or(0, TurnId::value));
        self.pending_inputs.mark_steer(input.id());
        let result = expected.map_or(Err(SteerError::NoActiveTurn), |turn| {
            handle.steer(turn, input.clone())
        });
        if let Err(error) = result {
            self.resolve_steer_rejection(handle, &input, error);
        }
    }

    pub(super) fn resolve_steer_rejection(
        &mut self,
        handle: &TurnInputHandle,
        input: &TurnInput,
        error: SteerError,
    ) {
        match self.pending_inputs.retry(input.id(), &error) {
            Some(RetryInput::Start(input)) => {
                // The outer loop starts this only after the old future has finished.
                self.scheduled_starts.push_back(input);
            }
            Some(RetryInput::Steer { target, input }) => {
                if let Err(error) = handle.steer(target, input.clone()) {
                    self.pending_inputs.reject(input.id(), format!("{error:?}"));
                }
            }
            None => {
                self.pending_inputs.reject(input.id(), format!("{error:?}"));
            }
        }
    }

    pub(super) fn next_queued_start(&mut self) -> Option<TurnInput> {
        if !self.steering_enabled
            || self.running
            || !self.queue_ready
            || self.submission_blocked.is_some()
            || self.management.is_some()
            || self.models.is_some()
            || self.sessions.is_some()
        {
            return None;
        }
        if let Some(input) = self.scheduled_starts.pop_front() {
            self.pending_inputs.mark_start(input.id());
            return Some(input);
        }
        if !self.pending_inputs.pending().is_empty() {
            return None;
        }
        self.pending_inputs.pop_queue()
    }

    pub(super) fn finish_input_delivery(
        &mut self,
        result: &Result<codebase_agent::FinalAnswer, TurnError>,
    ) {
        if result.is_err() {
            for item in self.pending_inputs.pending() {
                if let Some(message) = item.display_message {
                    self.conversation
                        .set_submission_delivery(message, DeliveryState::SubmissionFailed);
                }
            }
        }
        if matches!(result, Err(TurnError::Cancelled)) {
            // Receipts have already been drained. Never freeze the list at Esc time.
            self.scheduled_starts = self
                .pending_inputs
                .pending()
                .iter()
                .filter(|item| item.is_steer && item.status == PendingStatus::AwaitingRecord)
                .map(|item| item.input.clone())
                .collect();
            if !self.scheduled_starts.is_empty() {
                self.queue_ready = true;
                return;
            }
        }
        if result.is_err() || self.activity.cancellation_requested {
            self.restore_queue_draft();
            self.scheduled_starts.clear();
            self.pending_inputs
                .reject_unrecorded("本轮已停止；输入尚未确认记录");
        }
    }

    pub(super) fn fail_start_submission(&mut self, reason: &str) {
        for item in self.pending_inputs.pending() {
            if let Some(message) = item.display_message {
                self.conversation
                    .set_submission_delivery(message, DeliveryState::SubmissionFailed);
            }
        }
        self.pending_inputs.reject_unrecorded(reason);
        self.restore_queue_draft();
        self.running = false;
    }

    pub(super) fn recover_rejected_draft(&mut self) {
        let text = self.pending_inputs.take_rejected_text();
        if !text.is_empty() {
            self.input = if self.input.text.is_empty() {
                text
            } else {
                format!("{text}\n{}", self.input.text)
            }
            .into();
            self.queue_ready = false;
        }
    }

    pub(super) fn restore_queue_draft(&mut self) {
        let queued = self.pending_inputs.drain_queue_to_draft();
        if !queued.is_empty() {
            self.input = if self.input.text.is_empty() {
                queued
            } else {
                format!("{queued}\n{}", self.input.text)
            }
            .into();
        }
        self.queue_ready = false;
    }

    pub(super) fn pending_lines(&self, width: u16) -> Vec<String> {
        if !self.steering_enabled {
            return Vec::new();
        }
        let mut lines = self
            .pending_inputs
            .pending()
            .iter()
            .filter(|item| item.display_message.is_none())
            .map(|item| {
                let status = match &item.status {
                    PendingStatus::AwaitingRecord => "待确认",
                    PendingStatus::Rejected(_) => "未发送（空闲时 Ctrl+U 取回）",
                };
                let reason = match &item.status {
                    PendingStatus::Rejected(reason) => format!(" · {reason}"),
                    _ => String::new(),
                };
                truncate_columns(
                    &format!(
                        "{status} · {}{reason}",
                        item.input.content().replace('\n', " ↵ ")
                    ),
                    width,
                )
            })
            .chain(
                self.pending_inputs
                    .queued()
                    .iter()
                    .enumerate()
                    .map(|(index, input)| {
                        truncate_columns(
                            &format!(
                                "排队 {} · {}",
                                index + 1,
                                input.content().replace('\n', " ↵ ")
                            ),
                            width,
                        )
                    }),
            )
            .collect::<Vec<_>>();
        if lines.len() > 3 {
            let remaining = lines.len() - 2;
            lines.truncate(2);
            lines.push(truncate_columns(
                &format!("另有 {remaining} 条待发输入"),
                width,
            ));
        }
        lines
    }
}
