//! UI delivery policy; the Agent remains the sole owner of conversation facts.
use super::*;
use crate::application_host::SteerPort;
use clew::{SteerError, StepId, TurnId, TurnInput};
use pending_inputs::{PendingStatus, RetryInput};

/// Client delivery bookkeeping. These identities are receipts and pending copies,
/// never a second History or an independently running Turn.
#[derive(Default)]
pub(super) struct InputDelivery {
    pub(super) steering_enabled: bool,
    pub(super) compacting: bool,
    pub(super) pending_inputs: pending_inputs::PendingInputs,
    /// Only the existing cancellation remedy for unrecorded Steer inputs.
    /// Ordinary closing-window Start retries belong in the shared FIFO instead.
    pub(super) scheduled_starts: std::collections::VecDeque<TurnInput>,
    pub(super) queue_ready: bool,
    pub(super) recorded_inputs: std::collections::HashSet<String>,
    pub(super) committed_answers: std::collections::HashSet<(u64, u64)>,
    pub(super) active_turn_id: Option<TurnId>,
    pub(super) drafts: std::collections::HashMap<String, InputEditor>,
}

impl InputDelivery {
    pub(super) fn begin_turn(&mut self) {
        self.active_turn_id = None;
        self.queue_ready = false;
    }

    pub(super) fn accepts_receipt(&self, thread_matches: bool, turn: TurnId) -> bool {
        thread_matches && self.active_turn_id.is_none_or(|active| active == turn)
    }

    /// The caller supplies the UI's readiness; only the outer loop starts futures.
    pub(super) fn next_request(&mut self, ready: bool) -> Option<pending_inputs::QueuedRequest> {
        if !self.steering_enabled || !self.queue_ready || !ready {
            return None;
        }
        if let Some(input) = self.scheduled_starts.pop_front() {
            self.pending_inputs.mark_start(input.id());
            return Some(pending_inputs::QueuedRequest::Input(input));
        }
        if self.pending_inputs.has_unqueued_pending() {
            return None;
        }
        let request = self.pending_inputs.pop_request()?;
        if let pending_inputs::QueuedRequest::Input(input) = &request {
            self.pending_inputs.mark_start(input.id());
        }
        Some(request)
    }

    #[cfg(test)]
    pub(super) fn next_start(&mut self, ready: bool) -> Option<TurnInput> {
        match self.next_request(ready) {
            Some(pending_inputs::QueuedRequest::Input(input)) => Some(input),
            Some(pending_inputs::QueuedRequest::Compact) => {
                panic!("input-only test helper encountered a local action")
            }
            None => None,
        }
    }
}

impl TuiState {
    pub(super) fn remember_submitted_input(&mut self, input: &TurnInput) {
        if let Some(draft) = self.submitted_draft.take() {
            self.delivery.drafts.insert(input.id().to_owned(), draft);
        }
        self.submitted_skill_choices.clear();
    }

    fn take_input_draft(&mut self, input: &TurnInput) -> InputEditor {
        self.delivery.drafts.remove(input.id()).unwrap_or_else(|| {
            let mut draft: InputEditor = input.content().to_owned().into();
            draft.restore_skills(input.skills());
            for image in input.images() {
                draft.insert_image(image.clone(), self.clipboard_image_label(image));
            }
            draft
        })
    }

    fn take_combined_drafts(&mut self, inputs: &[TurnInput]) -> InputEditor {
        let mut combined = InputEditor::default();
        for input in inputs.iter().rev() {
            combined.prepend_editor(self.take_input_draft(input));
        }
        combined
    }

    pub(super) fn capture_submitted_draft(&mut self) {
        self.submitted_skill_choices = self.input.skill_selections();
        self.submitted_draft = Some(std::mem::take(&mut self.input));
    }

    pub(super) fn new_submitted_input(
        &mut self,
        content: String,
    ) -> Result<TurnInput, clew::TurnInputError> {
        let images = self
            .submitted_draft
            .as_ref()
            .map_or_else(Vec::new, InputEditor::images);
        if images.is_empty() {
            self.delivery.pending_inputs.create(content)
        } else {
            self.delivery
                .pending_inputs
                .create_attached(content, images)
        }
    }

    pub(super) fn clear_submitted_draft(&mut self) {
        self.submitted_skill_choices.clear();
        self.submitted_draft = None;
    }

    pub(super) fn restore_submitted_draft(&mut self, content: String) {
        let selections = std::mem::take(&mut self.submitted_skill_choices);
        if let Some(draft) = self.submitted_draft.take() {
            self.input = draft;
            return;
        }
        self.input = content.into();
        self.input.restore_skills(&selections);
    }

    /// Called after local prechecks, before the execution future is polled.
    pub(super) fn begin_input_turn(&mut self, input: &TurnInput) {
        self.remember_submitted_input(input);
        self.delivery
            .pending_inputs
            .register_pending(input.clone(), 0);
        self.delivery.pending_inputs.mark_start(input.id());
        self.begin_turn(input.content().to_owned());
        if self
            .delivery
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
            &display_user_input(input.content().to_owned(), input.images().len()),
            DeliveryState::Submitting,
        );
        self.delivery
            .pending_inputs
            .display_start(input.id(), message);
        self.conversation
            .set_submission_delivery(message, DeliveryState::Submitting);
    }

    fn accepts_receipt(&self, thread: &str, session: &str, turn: TurnId) -> bool {
        self.delivery.accepts_receipt(
            self.running
                && !self.delivery.compacting
                && thread == self.thread_id
                && session == self.session_id,
            turn,
        )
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
            .delivery
            .pending_inputs
            .starting_input()
            .is_some_and(|input| input.id() != id)
        {
            return;
        }
        if !self.accepts_receipt(thread, session, turn)
            || !self.delivery.recorded_inputs.insert(id.clone())
        {
            return;
        }
        let displayed = self
            .delivery
            .pending_inputs
            .pending()
            .iter()
            .find(|item| item.input.id() == id)
            .and_then(|item| item.display_message);
        if let Some(item) = self
            .delivery
            .pending_inputs
            .pending()
            .iter()
            .find(|item| item.input.id() == id)
        {
            for source in &item.source_input_ids {
                self.delivery.drafts.remove(source);
            }
        }
        self.delivery.drafts.remove(&id);
        self.delivery.pending_inputs.acknowledge(&id);
        self.delivery.active_turn_id = Some(turn);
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
            || !self
                .delivery
                .committed_answers
                .insert((turn.value(), step.value()))
        {
            return;
        }
        self.delivery.active_turn_id = Some(turn);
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
        self.flush_local_notices();
    }

    pub(super) fn submit_steer(&mut self, handle: &SteerPort, content: String) {
        let selections = match self.preflight_skills(&content, &[]) {
            Ok(selections) => selections,
            Err(error) => {
                self.restore_submitted_draft(content);
                self.report_input_feedback(ComposerFeedback::Submission(error));
                return;
            }
        };
        let Ok(input) = self.new_submitted_input(content.clone()) else {
            self.restore_submitted_draft(content);
            self.report_input_feedback(ComposerFeedback::Submission(
                messages::tui_paste_image_limit().into(),
            ));
            return;
        };
        let input = input.with_skills(selections);
        self.remember_submitted_input(&input);
        let expected = self
            .delivery
            .active_turn_id
            .or_else(|| handle.active_turn_id());
        self.delivery
            .pending_inputs
            .register_pending(input.clone(), expected.map_or(0, TurnId::value));
        self.delivery.pending_inputs.mark_steer(input.id());
        let result = expected.map_or(Err(SteerError::NoActiveTurn), |turn| {
            handle.steer(turn, input.clone())
        });
        if let Err(error) = result {
            self.resolve_steer_rejection(handle, &input, error);
        }
    }

    pub(super) fn resolve_steer_rejection(
        &mut self,
        handle: &SteerPort,
        input: &TurnInput,
        error: SteerError,
    ) {
        if matches!(
            error,
            SteerError::ActiveTurnNotSteerable {
                task_kind: clew::TaskKind::Compact
            }
        ) {
            // Retire the rejected pending copy before placing the same identity in Queue.
            if self.delivery.pending_inputs.defer_to_queue(input.id()) {
                self.delivery.pending_inputs.enqueue_input(input.clone());
            }
            return;
        }
        match self.delivery.pending_inputs.retry(input.id(), &error) {
            Some(RetryInput::Start(input)) => {
                // The outer loop starts this only after the old future has finished.
                self.delivery.pending_inputs.mark_start(input.id());
                self.delivery.pending_inputs.enqueue_input(input);
            }
            Some(RetryInput::Steer { target, input }) => {
                if let Err(error) = handle.steer(target, input.clone()) {
                    self.delivery
                        .pending_inputs
                        .reject(input.id(), steer_error_text(&error));
                }
            }
            None => {
                self.delivery
                    .pending_inputs
                    .reject(input.id(), steer_error_text(&error));
            }
        }
    }

    pub(super) fn next_queued_request(&mut self) -> Option<pending_inputs::QueuedRequest> {
        self.delivery.next_request(
            !self.running
                && !self.skill_initialization_pending()
                && self.submission_blocked.is_none()
                && self.management.is_none()
                && self.models.is_none()
                && self.sessions.is_none()
                && self.edit_input.is_none(),
        )
    }

    #[cfg(test)]
    pub(super) fn next_queued_start(&mut self) -> Option<TurnInput> {
        self.delivery.next_start(
            !self.running
                && !self.skill_initialization_pending()
                && self.submission_blocked.is_none()
                && self.management.is_none()
                && self.models.is_none()
                && self.sessions.is_none()
                && self.edit_input.is_none(),
        )
    }

    pub(super) fn finish_input_delivery(&mut self, result: &Result<clew::FinalAnswer, TurnError>) {
        if result.is_err() {
            for item in self.delivery.pending_inputs.pending() {
                if let Some(message) = item.display_message {
                    self.conversation
                        .set_submission_delivery(message, DeliveryState::SubmissionFailed);
                }
            }
        }
        if self
            .edit_input
            .as_ref()
            .is_some_and(edit_input::Draft::stopping)
        {
            // Edit confirmation authorizes a replacement, not an automatic
            // retry of other inputs. All old receipts have been drained; the
            // undelivered copies remain recoverable and the FIFO stays intact.
            if result.is_err() || self.activity.cancellation_requested {
                self.delivery
                    .pending_inputs
                    .reject_unrecorded(messages::pending_stopped_unrecorded());
            }
            return;
        }
        if matches!(result, Err(TurnError::Cancelled)) {
            // Receipts have already been drained. Never freeze the list at Esc time.
            let merged_inputs = self
                .delivery
                .pending_inputs
                .pending()
                .iter()
                .filter(|item| item.is_steer && item.status == PendingStatus::AwaitingRecord)
                .map(|item| item.input.clone())
                .collect::<Vec<_>>();
            self.delivery.scheduled_starts = self
                .delivery
                .pending_inputs
                .merge_cancelled_steers()
                .into_iter()
                .collect();
            if let Some(id) = self
                .delivery
                .scheduled_starts
                .front()
                .map(|input| input.id().to_owned())
            {
                let merged_draft = self.take_combined_drafts(&merged_inputs);
                self.delivery.drafts.insert(id, merged_draft);
            }
            if !self.delivery.scheduled_starts.is_empty() {
                self.delivery.queue_ready = true;
                return;
            }
        }
        if result.is_err() || self.activity.cancellation_requested {
            self.restore_queue_draft();
            self.delivery.scheduled_starts.clear();
            self.delivery
                .pending_inputs
                .reject_unrecorded(messages::pending_stopped_unrecorded());
        }
    }

    pub(super) fn fail_start_submission(&mut self, reason: impl Into<clew::i18n::Text>) {
        for item in self.delivery.pending_inputs.pending() {
            if let Some(message) = item.display_message {
                self.conversation
                    .set_submission_delivery(message, DeliveryState::SubmissionFailed);
            }
        }
        self.delivery.pending_inputs.reject_unrecorded(reason);
        self.restore_queue_draft();
        self.running = false;
    }

    pub(super) fn recover_rejected_draft(&mut self) {
        let inputs = self
            .delivery
            .pending_inputs
            .pending()
            .iter()
            .filter(|item| matches!(item.status, PendingStatus::Rejected(_)))
            .map(|item| item.input.clone())
            .collect::<Vec<_>>();
        let draft = self.take_combined_drafts(&inputs);
        self.delivery.pending_inputs.take_rejected_text();
        if !inputs.is_empty() {
            self.input.prepend_editor(draft);
            self.delivery.queue_ready = false;
        }
    }

    pub(super) fn restore_queue_draft(&mut self) {
        let inputs = self
            .delivery
            .pending_inputs
            .queued()
            .iter()
            .filter_map(pending_inputs::QueuedRequest::input)
            .cloned()
            .collect::<Vec<_>>();
        let draft = self.take_combined_drafts(&inputs);
        for input in &inputs {
            self.delivery.pending_inputs.defer_to_queue(input.id());
        }
        self.delivery.pending_inputs.drain_queue_to_draft();
        if !inputs.is_empty() {
            edit_input::Draft::recovered_ordinary(self).prepend_editor(draft);
        }
        self.delivery.queue_ready = false;
    }

    pub(super) fn pending_lines(&self, width: u16) -> Vec<String> {
        if !self.delivery.steering_enabled {
            return Vec::new();
        }
        let mut lines = self
            .delivery
            .pending_inputs
            .pending()
            .iter()
            .filter(|item| item.display_message.is_none())
            .map(|item| {
                let status = match &item.status {
                    PendingStatus::AwaitingRecord => {
                        self.locale.format(&messages::pending_awaiting())
                    }
                    PendingStatus::Rejected(_) => self.locale.format(&messages::pending_rejected()),
                };
                let reason = match &item.status {
                    PendingStatus::Rejected(reason) => {
                        self.locale.format(&messages::pending_reason(reason))
                    }
                    _ => String::new(),
                };
                truncate_columns(
                    &self.locale.format(&messages::pending_input(
                        display_user_input(
                            item.input.content().to_owned(),
                            item.input.images().len(),
                        )
                        .replace('\n', " ↵ "),
                        reason,
                        status,
                    )),
                    width,
                )
            })
            .chain(
                self.delivery
                    .pending_inputs
                    .queued()
                    .iter()
                    .enumerate()
                    .map(|(index, input)| {
                        truncate_columns(
                            &self.locale.format(&messages::pending_queued(
                                match input {
                                    pending_inputs::QueuedRequest::Input(input) => {
                                        display_user_input(
                                            input.content().to_owned(),
                                            input.images().len(),
                                        )
                                    }
                                    pending_inputs::QueuedRequest::Compact => {
                                        input.content().to_owned()
                                    }
                                }
                                .replace('\n', " ↵ "),
                                (index + 1) as u64,
                            )),
                            width,
                        )
                    }),
            )
            .collect::<Vec<_>>();
        if lines.len() > 3 {
            let remaining = lines.len() - 2;
            lines.truncate(2);
            lines.push(truncate_columns(
                &self
                    .locale
                    .format(&messages::pending_more(remaining as u64)),
                width,
            ));
        }
        lines
    }
}

fn steer_error_text(error: &SteerError) -> clew::i18n::Message {
    match error {
        SteerError::NoActiveTurn => messages::pending_no_active_turn(),
        SteerError::ExpectedTurnMismatch { expected, actual } => {
            messages::pending_turn_mismatch(actual.value(), expected.value())
        }
        SteerError::ActiveTurnNotSteerable { .. }
        | SteerError::ImagesUnsupported
        | SteerError::TurnImageBudgetExceeded => messages::pending_not_steerable(),
        SteerError::DuplicateInput => messages::pending_duplicate(),
    }
}

#[cfg(test)]
mod localization_tests {
    use super::*;

    #[test]
    fn pending_rejection_is_localized_late_and_input_is_preserved() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.delivery.steering_enabled = true;
        let input = state
            .delivery
            .pending_inputs
            .create("my input 原文".to_owned())
            .unwrap();
        state
            .delivery
            .pending_inputs
            .register_pending(input.clone(), 1);
        state
            .delivery
            .pending_inputs
            .reject(input.id(), messages::pending_not_steerable());
        for (language, expected) in [
            ("en", "cannot accept"),
            ("zh-Hans", "暂不接受"),
            ("zh-Hant", "暫不接受"),
        ] {
            state.locale = LocaleSnapshot::new(language).unwrap();
            let text = state.pending_lines(200).join("\n");
            assert!(text.contains(expected), "{language}: {text}");
            assert!(text.contains("my input 原文"));
            assert_eq!(
                state.delivery.pending_inputs.pending()[0].input.content(),
                "my input 原文"
            );
        }
    }
}
