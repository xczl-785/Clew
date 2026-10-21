//! Successful Turn metadata, kept separate from model-authored Markdown.
use super::*;

fn label(elapsed_ms: u64) -> String {
    let seconds = elapsed_ms / 1_000;
    match seconds {
        0 => "耗时不足 1 秒".to_owned(),
        1..60 => format!("耗时 {seconds} 秒"),
        _ => format!("耗时 {} 分 {} 秒", seconds / 60, seconds % 60),
    }
}

pub(super) fn append_footer(
    lines: &mut Vec<ConversationLine>,
    message: &DisplayMessage,
    width: u16,
    elapsed_ms: u64,
) {
    let footer = DisplayMessage {
        activity: None,
        id: message.id,
        revision: message.revision,
        source: label(elapsed_ms),
        presentation: MessagePresentation::Plain,
        body_start: 0,
        delivery: DeliveryState::Delivered,
        format: ContentFormat::Plain,
        elapsed_ms: None,
    };
    let position = ConversationPosition {
        part: 0,
        field: 1,
        entry: message.id,
        byte: message.source.len(),
    };
    lines.push(ConversationLine {
        text: String::new(),
        spans: Vec::new(),
        position,
        presentation: MessagePresentation::Plain,
    });
    for mut line in message_lines(&footer, width) {
        line.spans = vec![Span::styled(
            line.text.clone(),
            Style::default().fg(theme::MUTED),
        )];
        line.position.entry = message.id;
        line.position.field = 1;
        line.position.byte += message.source.len();
        lines.push(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_footer_is_muted_metadata_and_invalidates_layout() {
        let mut conversation = Conversation::default();
        let id = conversation.push_message(
            MessagePresentation::Agent,
            "Agent",
            "**answer**",
            DeliveryState::Delivered,
        );
        conversation.set_elapsed(id, 133_000);
        let message = &conversation.messages[0];
        assert_eq!(message.source, "Agent\n**answer**");
        assert_eq!(message.revision, 1);
        let lines = message_lines(message, 80);
        let footer = lines.last().unwrap();
        assert_eq!(footer.text, "耗时 2 分 13 秒");
        assert_eq!(footer.spans[0].style.fg, Some(theme::MUTED));
        assert_eq!(label(0), "耗时不足 1 秒");
        assert_eq!(label(999), "耗时不足 1 秒");
        assert_eq!(label(59_999), "耗时 59 秒");
        assert_eq!(label(60_000), "耗时 1 分 0 秒");
    }

    #[test]
    fn recovered_elapsed_belongs_only_to_last_successful_answer_and_missing_stays_absent() {
        for elapsed_ms in [None, Some(0), Some(133_000)] {
            let mut metadata = super::super::tests::metadata();
            metadata.restored_session = Some(RestoredSessionView {
                history_entries: 4,
                context: None,
                conversation: vec![
                    RestoredConversationEntry::TurnStarted {
                        session_id: "old".into(),
                        turn_id: 1,
                    },
                    RestoredConversationEntry::UserMessage("question".into()),
                    RestoredConversationEntry::AssistantMessage {
                        content: "first".into(),
                        delivered: true,
                    },
                    RestoredConversationEntry::AssistantMessage {
                        content: "last".into(),
                        delivered: true,
                    },
                    RestoredConversationEntry::TurnCompleted { elapsed_ms },
                ],
            });
            let ui = TuiState::new(metadata);
            let answers = ui
                .conversation
                .messages
                .iter()
                .filter(|message| matches!(message.presentation, MessagePresentation::Agent))
                .collect::<Vec<_>>();
            assert_eq!(answers.len(), 2);
            assert_eq!(answers[0].elapsed_ms, None);
            assert_eq!(answers[1].elapsed_ms, elapsed_ms);
        }
    }

    struct Reply;
    impl Model for Reply {
        async fn sample(
            &mut self,
            _: codebase_agent::ModelRequest,
        ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
            Ok(codebase_agent::ModelResponse::final_text("last"))
        }
    }

    #[tokio::test]
    async fn live_success_attaches_once_and_cancellation_never_marks_committed_answers() {
        for outcome in 0..3 {
            let mut ui = TuiState::new(super::super::tests::metadata());
            ui.delivery.steering_enabled = true;
            ui.begin_turn("question".into());
            let mut agent = Agent::new(
                Reply,
                codebase_agent::AgentLimits::new(1, 1_000_000).unwrap(),
                codebase_agent::SessionIdentity::new("thread", "session").unwrap(),
            );
            let result = agent.run_turn("question").await;
            let turn = agent.trace_records()[0].turn_id();
            ui.delivery.active_turn_id = Some(turn);
            ui.delivery.committed_answers.insert((turn.value(), 1));
            ui.delivery.committed_answers.insert((turn.value(), 2));
            for body in ["first", "last"] {
                ui.conversation.push_message(
                    MessagePresentation::Agent,
                    "Agent",
                    body,
                    DeliveryState::Delivered,
                );
            }
            match outcome {
                0 => ui.finish_turn(result),
                1 => ui.finish_turn(Err(TurnError::Cancelled)),
                _ => ui.finish_turn(Err(TurnError::SessionUnavailableAfterPersistenceFailure)),
            }
            let answers = ui
                .conversation
                .messages
                .iter()
                .filter(|message| matches!(message.presentation, MessagePresentation::Agent))
                .collect::<Vec<_>>();
            assert_eq!(answers.len(), 2);
            assert_eq!(answers[0].elapsed_ms, None);
            assert_eq!(answers[1].elapsed_ms.is_some(), outcome == 0);
        }
    }
}
