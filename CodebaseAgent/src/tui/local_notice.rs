//! View-local operation feedback. These entries never enter Agent History or persistence.
use super::*;

/// Producers choose delivery semantics; conversation projection owns their appearance.
pub(super) enum LocalNotice {
    Notice(Text),
    UrgentError(Text),
}

impl TuiState {
    pub(super) fn notify_local(&mut self, notice: LocalNotice) {
        match notice {
            LocalNotice::Notice(text) if self.running => self.pending_notices.push(text),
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
        for text in self.pending_notices.drain(..) {
            self.conversation
                .push_product(MessagePresentation::LocalNotice, text);
        }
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
    fn local_notice_is_immediate_when_idle_and_never_changes_the_composer() {
        let mut state = state();
        state.input.insert("unfinished draft");
        state.input_feedback = Some(ComposerFeedback::UnknownCommand("/missing".into()));
        state.notify_local(LocalNotice::Notice("saved".into()));
        assert_eq!(state.input.text, "unfinished draft");
        assert!(matches!(
            state.input_feedback,
            Some(ComposerFeedback::UnknownCommand(_))
        ));
        assert_eq!(products(&state), ["saved"]);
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
