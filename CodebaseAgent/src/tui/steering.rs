//! UI delivery policy; the Agent remains the sole owner of conversation facts.
use super::*;
use codebase_agent::{SteerError, StepId, TurnId, TurnInput, TurnInputHandle};
use pending_inputs::{PendingStatus, RetryInput};

impl TuiState {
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
        if !self.accepts_receipt(thread, session, turn) || !self.recorded_inputs.insert(id.clone())
        {
            return;
        }
        self.pending_inputs.acknowledge(&id);
        self.active_turn_id = Some(turn);
        self.conversation.push_message(
            MessagePresentation::User,
            "You",
            &content,
            DeliveryState::Delivered,
        );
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
            return Some(input);
        }
        if !self.pending_inputs.pending().is_empty() {
            return None;
        }
        self.pending_inputs.pop_queue()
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
            .map(|item| {
                let status = match &item.status {
                    PendingStatus::AwaitingRecord => "待确认",
                    PendingStatus::Rejected(_) => "未发送",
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
