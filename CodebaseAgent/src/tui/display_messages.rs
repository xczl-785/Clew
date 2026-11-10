//! View-local operation feedback. These entries never enter Agent History or persistence.
use super::*;

/// Producers choose delivery semantics; conversation projection owns their appearance.
pub(super) enum LocalNotice {
    Notice(Text),
    UrgentError(Text),
}

/// A replaceable, withdrawable UI status slot. It never adds conversation history.
#[derive(Clone, Default)]
pub(super) struct TransientStatus {
    text: Option<Text>,
    animated: bool,
}
impl TransientStatus {
    pub fn replace(&mut self, text: impl Into<Text>, animated: bool) {
        self.text = Some(text.into());
        self.animated = animated;
    }
    pub fn withdraw(&mut self) {
        self.text = None;
        self.animated = false;
    }
    pub fn text(&self, locale: &LocaleSnapshot) -> Option<String> {
        self.text.as_ref().map(|text| locale.text(text))
    }
    pub fn animated(&self) -> bool {
        self.text.is_some() && self.animated
    }
}
/// Fixed source identity, independent of the group's growing node collection.
pub(super) const STATUS_PART: usize = usize::MAX;

#[derive(Clone)]
pub(super) struct OperationHandle {
    view: std::sync::Weak<()>,
    index: usize,
}
// Terminal producer API is exercised by fixtures until a real local long operation is adopted.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OperationOutcome {
    Success,
    Failure,
    Cancelled,
}
struct Operation {
    text: Text,
    outcome: Option<OperationOutcome>,
    entry: Option<usize>,
}
pub(super) enum PendingMessage {
    Notice(Text),
    Operation(usize),
}
#[derive(Default)]
pub(super) struct LocalOperations {
    view: std::sync::Arc<()>,
    operations: Vec<Operation>,
}
impl LocalOperations {
    fn operation_mut(&mut self, handle: &OperationHandle) -> Option<&mut Operation> {
        if !std::sync::Weak::ptr_eq(&handle.view, &std::sync::Arc::downgrade(&self.view)) {
            return None;
        }
        self.operations.get_mut(handle.index)
    }
    pub fn animated(&self, entry: usize) -> bool {
        self.operations
            .iter()
            .any(|operation| operation.entry == Some(entry) && operation.outcome.is_none())
    }
}

impl TuiState {
    pub(super) fn report_input_feedback(&mut self, feedback: ComposerFeedback) {
        let text: Text = match &feedback {
            ComposerFeedback::Submission(error) => messages::ui_submission(error.clone()).into(),
            ComposerFeedback::UnknownCommand(command) => {
                messages::ui_unknown_command(command.clone()).into()
            }
            ComposerFeedback::CommandWhileRunning(command) => {
                messages::ui_command_running(command.clone()).into()
            }
            ComposerFeedback::ExitWhileRunning => messages::ui_exit_running().into(),
        };
        let presentation = if matches!(feedback, ComposerFeedback::ExitWhileRunning) {
            MessagePresentation::LocalNotice
        } else {
            MessagePresentation::LocalError
        };
        // A rejected local operation needs immediate feedback, even during a Turn.
        self.conversation.push_product(presentation, text);
    }

    #[cfg(test)]
    pub(super) fn public_feedback(&self) -> String {
        self.conversation
            .messages
            .iter()
            .filter(|message| {
                matches!(
                    message.presentation,
                    MessagePresentation::LocalError | MessagePresentation::LocalNotice
                )
            })
            .filter_map(|message| message.product.as_ref())
            .map(|text| self.locale.text(text))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn notify_local(&mut self, notice: LocalNotice) {
        match notice {
            LocalNotice::Notice(text) if self.running => {
                self.pending_notices.push(PendingMessage::Notice(text))
            }
            LocalNotice::Notice(text) => {
                self.conversation
                    .push_product(MessagePresentation::LocalNotice, text);
            }
            LocalNotice::UrgentError(text) => {
                self.conversation
                    .push_product(MessagePresentation::LocalError, text);
            }
        }
    }

    /// Called only after a durable assistant message/sample boundary or Turn termination.
    /// It deliberately leaves preview identity and input delivery bookkeeping untouched.
    pub(super) fn flush_local_notices(&mut self) {
        for pending in std::mem::take(&mut self.pending_notices) {
            match pending {
                PendingMessage::Notice(text) => {
                    self.conversation
                        .push_product(MessagePresentation::LocalNotice, text);
                }
                PendingMessage::Operation(index) => {
                    let operation = &mut self.local_operations.operations[index];
                    operation.entry = Some(self.conversation.push_product(
                        operation_presentation(operation.outcome),
                        operation.text.clone(),
                    ));
                }
            }
        }
    }
}

fn operation_presentation(outcome: Option<OperationOutcome>) -> MessagePresentation {
    if outcome == Some(OperationOutcome::Failure) {
        MessagePresentation::LocalError
    } else {
        MessagePresentation::LocalNotice
    }
}

// These producer APIs are intentionally ready for local operations; this slice adds no scheduler.
#[allow(dead_code)]
impl TuiState {
    pub(super) fn start_local_operation(&mut self, text: impl Into<Text>) -> OperationHandle {
        let index = self.local_operations.operations.len();
        let text = text.into();
        let entry = if self.running {
            self.pending_notices.push(PendingMessage::Operation(index));
            None
        } else {
            Some(
                self.conversation
                    .push_product(MessagePresentation::LocalNotice, text.clone()),
            )
        };
        self.local_operations.operations.push(Operation {
            text,
            outcome: None,
            entry,
        });
        OperationHandle {
            view: std::sync::Arc::downgrade(&self.local_operations.view),
            index,
        }
    }
    pub(super) fn update_local_operation(
        &mut self,
        handle: &OperationHandle,
        text: impl Into<Text>,
    ) -> bool {
        self.change_local_operation(handle, text.into(), None)
    }
    pub(super) fn finish_local_operation(
        &mut self,
        handle: &OperationHandle,
        outcome: OperationOutcome,
        text: impl Into<Text>,
    ) -> bool {
        self.change_local_operation(handle, text.into(), Some(outcome))
    }
    fn change_local_operation(
        &mut self,
        handle: &OperationHandle,
        text: Text,
        outcome: Option<OperationOutcome>,
    ) -> bool {
        let Some(operation) = self.local_operations.operation_mut(handle) else {
            return false;
        };
        if operation.outcome.is_some() {
            return false;
        }
        operation.text = text;
        operation.outcome = outcome;
        if let Some(entry) = operation.entry {
            self.conversation.replace_product(
                entry,
                operation_presentation(outcome),
                operation.text.clone(),
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebase_agent::{AgentLimits, ModelError, ModelRequest, ModelResponse, SessionIdentity};

    struct FinalModel(bool);
    impl Model for FinalModel {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            if self.0 {
                self.0 = false;
                return Ok(ModelResponse::tool_call(
                    codebase_agent::ToolCallIntent::new(
                        codebase_agent::ProviderCallId::new("call"),
                        "read_file",
                        "{}",
                    ),
                ));
            }
            Ok(ModelResponse::final_text("answer"))
        }
    }
    async fn receipts(tools: bool) -> (Vec<RunObservation>, codebase_agent::FinalAnswer) {
        let (observer, mut events) = observation_channel();
        let mut agent = Agent::with_tool_executor(
            FinalModel(tools),
            codebase_agent::ScriptedTool::from_results([codebase_agent::ToolResult::success(
                "result",
            )]),
            AgentLimits::new(2, 1_000_000).unwrap(),
            SessionIdentity::new("thread", "session").unwrap(),
        )
        .with_run_observer(observer);
        let answer = agent
            .run_turn_with_steering(
                codebase_agent::TurnInput::new("notice-input", "question").unwrap(),
                &TurnCancellation::new(),
            )
            .await
            .unwrap();
        let mut captured = Vec::new();
        while let Some(Some(event)) = events.next().now_or_never() {
            captured.push(event);
        }
        (captured, answer)
    }

    fn state() -> TuiState {
        TuiState::new(super::super::tests::metadata())
    }
    fn products(state: &TuiState) -> Vec<String> {
        state
            .conversation
            .messages
            .iter()
            .filter_map(|message| message.product.as_ref())
            .map(|text| state.locale.text(text))
            .collect()
    }

    #[test]
    fn operations_keep_identity_and_terminal_states_absorb_late_updates() {
        for outcome in [
            OperationOutcome::Success,
            OperationOutcome::Failure,
            OperationOutcome::Cancelled,
        ] {
            let mut state = state();
            let handle = state.start_local_operation("starting");
            let id = state.conversation.messages[0].id;
            assert!(state.update_local_operation(&handle, "working"));
            let revision = state.conversation.messages[0].revision;
            assert!(state.update_local_operation(&handle, "working"));
            assert_eq!(state.conversation.messages[0].revision, revision);
            assert!(state.finish_local_operation(&handle, outcome, "done"));
            assert!(!state.update_local_operation(&handle, "late"));
            assert!(!state.finish_local_operation(&handle, OperationOutcome::Failure, "late fail"));
            assert_eq!(state.conversation.messages.len(), 1);
            assert_eq!(state.conversation.messages[0].id, id);
            assert_eq!(products(&state), ["done"]);
            assert!(!state.local_operations.animated(id));
            assert_eq!(
                matches!(
                    state.conversation.messages[0].presentation,
                    MessagePresentation::LocalError
                ),
                outcome == OperationOutcome::Failure
            );
        }
    }

    #[test]
    fn rejected_input_is_a_public_message_and_preserves_the_draft() {
        let mut state = state();
        state.managed_commands = true;
        state.input.insert("/not-a-command");
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(state.input.text, "/not-a-command");
        let displayed = products(&state);
        assert_eq!(displayed.len(), 1);
        assert!(displayed[0].contains("/not-a-command"));
        assert!(matches!(
            state.conversation.messages[0].presentation,
            MessagePresentation::LocalError
        ));
        assert!(state.pending_notices.is_empty());
    }

    #[test]
    fn operations_reject_handles_from_other_views_even_with_same_entry_id() {
        let mut old = state();
        let handle = old.start_local_operation("old");
        let mut fresh = state();
        fresh.start_local_operation("new");
        assert!(!fresh.update_local_operation(&handle, "cross-view"));
        drop(old);
        assert!(!fresh.finish_local_operation(&handle, OperationOutcome::Success, "stale"));
        assert_eq!(products(&fresh), ["new"]);
    }

    #[test]
    fn pending_operation_coalesces_and_preserves_notice_order() {
        let mut state = state();
        state.running = true;
        state.notify_local(LocalNotice::Notice("before".into()));
        let handle = state.start_local_operation("starting");
        state.notify_local(LocalNotice::Notice("after".into()));
        state.update_local_operation(&handle, "intermediate");
        state.finish_local_operation(&handle, OperationOutcome::Success, "finished");
        assert!(products(&state).is_empty());
        state.flush_local_notices();
        state.flush_local_notices();
        assert_eq!(products(&state), ["before", "finished", "after"]);
        assert_eq!(state.conversation.messages[1].revision, 0);
    }

    #[test]
    fn operation_product_updates_relocalize_and_copy_the_current_text() {
        let mut state = state();
        let handle = state.start_local_operation(messages::activity_thinking());
        state.finish_local_operation(
            &handle,
            OperationOutcome::Success,
            messages::activity_completed(),
        );
        let message = &state.conversation.messages[0];
        assert!(message.source.is_empty());
        for language in ["zh-Hans", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let lines = rendering::message_lines_localized(message, 120, &locale);
            assert_eq!(
                selection::CopyDocument::new(&lines).text,
                locale.format(&messages::activity_completed())
            );
        }
    }

    #[test]
    fn transient_status_replaces_withdraws_and_adapts_agent_facts() {
        let locale = LocaleSnapshot::new("en").unwrap();
        let mut status = TransientStatus::default();
        status.replace(messages::activity_thinking(), true);
        assert!(status.animated());
        status.replace(messages::activity_retry(), false);
        assert_eq!(
            status.text(&locale).unwrap(),
            locale.format(&messages::activity_retry())
        );
        assert!(!status.animated());
        status.withdraw();
        assert!(status.text(&locale).is_none());
        let mut activity = RunActivity::default();
        activity.observe(&TraceEvent::ModelRequested { history_len: 1 });
        assert!(activity.transient_status(false).animated());
        assert!(activity.transient_status(true).text(&locale).is_none());
        for event in [
            TraceEvent::TurnStarted {
                task_kind: codebase_agent::TaskKind::Compact,
            },
            TraceEvent::CompactionStarted {
                history_entries: 2,
                before_tokens: None,
                before_bytes: 100,
            },
        ] {
            activity.observe(&event);
            let status = activity.transient_status(false);
            assert!(status.animated());
            assert_eq!(
                status.text(&locale).unwrap(),
                locale.format(&messages::activity_compacting())
            );
        }
        activity.finish(RunPhase::Completed);
        assert!(activity.transient_status(false).text(&locale).is_none());
    }

    #[test]
    fn transient_group_slot_keeps_source_identity_as_nodes_grow() {
        let mut group = ActivityGroup::new("status-fixture".into(), Some(1));
        let mut activity = RunActivity::default();
        activity.observe(&TraceEvent::ModelRequested { history_len: 1 });
        let before = group.lines(
            0,
            80,
            &std::collections::BTreeMap::new(),
            Some(&activity),
            false,
        );
        assert_eq!(before[0].position.part, STATUS_PART);
        group.add_tool(1).status = ToolStatus::Success;
        let after = group.lines(
            0,
            80,
            &std::collections::BTreeMap::new(),
            Some(&activity),
            false,
        );
        let slot = after
            .iter()
            .find(|line| line.position.part == STATUS_PART)
            .unwrap();
        assert_eq!(before[0].position, slot.position);
        assert!(
            group
                .lines(
                    0,
                    80,
                    &std::collections::BTreeMap::new(),
                    Some(&activity),
                    true
                )
                .iter()
                .all(|line| line.position.part != STATUS_PART)
        );
    }

    #[test]
    fn idle_operation_animation_is_visible_only_and_never_changes_content() {
        let mut state = state();
        let handle = state.start_local_operation("working");
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| rendering::draw(frame, &mut state))
            .unwrap();
        assert!(!state.running);
        assert!(state.activity_animation_visible());
        let revision = state.conversation.messages[0].revision;
        let source = state.conversation.messages[0].source.clone();
        let unread = state.conversation_unread;
        for elapsed in [Duration::ZERO, Duration::from_millis(1400)] {
            state.activity_clock = Instant::now() - elapsed;
            terminal
                .draw(|frame| rendering::draw(frame, &mut state))
                .unwrap();
        }
        assert_eq!(state.conversation.messages[0].revision, revision);
        assert_eq!(state.conversation.messages[0].source, source);
        assert_eq!(state.conversation_unread, unread);
        state.skill_management_open = true;
        assert!(!state.activity_animation_visible());
        state.skill_management_open = false;
        state.conversation_layout.lines.clear();
        assert!(!state.activity_animation_visible());
        terminal
            .draw(|frame| rendering::draw(frame, &mut state))
            .unwrap();
        state.finish_local_operation(&handle, OperationOutcome::Success, "done");
        assert!(!state.activity_animation_visible());
    }

    #[test]
    fn local_notice_is_immediate_when_idle_and_never_changes_the_composer() {
        let mut state = state();
        state.input.insert("unfinished draft");
        state.report_input_feedback(ComposerFeedback::UnknownCommand("/missing".into()));
        state.notify_local(LocalNotice::Notice("saved".into()));
        assert_eq!(state.input.text, "unfinished draft");
        assert!(state.public_feedback().contains("/missing"));
        assert_eq!(products(&state).last().unwrap(), "saved");
        assert!(state.pending_notices.is_empty());
    }

    #[tokio::test]
    async fn local_notice_waits_for_committed_answer_without_duplicate_final_or_preview_loss() {
        let (events, answer) = receipts(false).await;
        let receipt = events
            .into_iter()
            .find(|event| matches!(event, RunObservation::AssistantMessageCommitted { .. }))
            .unwrap();
        let mut state = state();
        state.running = true;
        state.show_answer_preview("partial");
        let preview = state.active_answer.unwrap();
        state.notify_local(LocalNotice::Notice("first".into()));
        state.notify_local(LocalNotice::Notice("second".into()));
        state.notify_local(LocalNotice::UrgentError("failed".into()));
        assert_eq!(state.active_answer, Some(preview));
        assert_eq!(products(&state), ["failed"]);
        state.observe(receipt.clone());
        assert_eq!(products(&state), ["failed", "first", "second"]);
        assert!(state.pending_notices.is_empty());
        state.observe(receipt);
        state.finish_turn(Ok(answer));
        assert_eq!(products(&state), ["failed", "first", "second"]);
        assert_eq!(
            state
                .conversation
                .messages
                .iter()
                .filter(|message| matches!(message.presentation, MessagePresentation::Agent))
                .count(),
            1
        );
        assert_eq!(
            state
                .conversation
                .messages
                .iter()
                .find(|message| message.id == preview)
                .unwrap()
                .source,
            "Agent\nanswer"
        );
    }

    #[tokio::test]
    async fn local_notice_waits_for_sample_acceptance_then_flushes_before_tool_execution() {
        let (events, _) = receipts(true).await;
        let mut state = state();
        state.begin_turn("question".into());
        let mut queued = false;
        let mut saw_tools = false;
        for event in events {
            if matches!(event, RunObservation::ContentStarted(_)) && !queued {
                state.observe(event);
                state.notify_local(LocalNotice::Notice("after sample".into()));
                queued = true;
                assert!(products(&state).is_empty());
                continue;
            }
            let tool = matches!(event, RunObservation::ToolInvocation { .. });
            state.observe(event);
            if tool {
                saw_tools = true;
                assert!(state.pending_notices.is_empty());
                assert_eq!(products(&state), ["after sample"]);
                break;
            }
        }
        assert!(queued && saw_tools);
    }

    #[test]
    fn local_notice_flushes_after_failure_and_cancellation() {
        for error in [
            TurnError::Cancelled,
            TurnError::ContextLimitExceeded {
                limit_bytes: 1,
                actual_bytes: 2,
            },
        ] {
            let mut state = state();
            state.running = true;
            state.show_answer_preview("partial");
            state.notify_local(LocalNotice::Notice("queued".into()));
            state.finish_turn(Err(error));
            assert_eq!(products(&state).last().unwrap(), "queued");
            assert!(state.pending_notices.is_empty());
            assert!(state.active_answer.is_none());
        }
    }

    #[test]
    fn local_notice_is_compact_localized_copyable_and_redraw_stable() {
        let mut state = state();
        state.notify_local(LocalNotice::Notice(messages::skills_cleared().into()));
        let message = state.conversation.messages.last().unwrap();
        for language in ["zh-Hans", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let expected = locale.text(message.product.as_ref().unwrap());
            let lines = rendering::message_lines_localized(message, 120, &locale);
            assert!(!lines.iter().any(|line| line.is_header));
            assert_eq!(selection::CopyDocument::new(&lines).text, expected);
            assert_eq!(lines[0].decoration.marker, Some("\u{2022} "));
        }
        for (width, height) in [(120, 24), (30, 8), (3, 3)] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| rendering::draw(frame, &mut state))
                .unwrap();
            terminal
                .draw(|frame| rendering::draw(frame, &mut state))
                .unwrap();
            assert_eq!(state.conversation.messages.len(), 1);
        }
    }

    #[test]
    fn local_notice_does_not_reappear_in_a_rebuilt_view() {
        let mut old = state();
        old.notify_local(LocalNotice::Notice("old notice".into()));
        old.running = true;
        old.notify_local(LocalNotice::Notice("old pending".into()));
        let fresh = state();
        assert!(fresh.pending_notices.is_empty());
        assert!(fresh.conversation.messages.is_empty());
    }
}
