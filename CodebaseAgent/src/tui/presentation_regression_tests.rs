//! Message spacing regressions derived from real-terminal presentation feedback.
use super::*;
use ratatui::backend::TestBackend;

#[tokio::test]
async fn completed_empty_group_does_not_add_message_spacing() {
    struct Answer;
    impl Model for Answer {
        async fn sample(
            &mut self,
            _: codebase_agent::ModelRequest,
        ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
            Ok(codebase_agent::ModelResponse::final_text("answer"))
        }
    }
    let mut real = TuiState::new(tests::metadata());
    real.begin_turn("question".into());
    let group = real.active_group.unwrap();
    let mut agent = Agent::new(
        Answer,
        codebase_agent::AgentLimits::new(1, 1_000_000).unwrap(),
        codebase_agent::SessionIdentity::new("thread", "session").unwrap(),
    );
    real.finish_turn(agent.run_turn("question").await);
    assert!(real.conversation.group(group).unwrap().nodes.is_empty());
    let mut direct = TuiState::new(tests::metadata());
    direct.conversation.push_message(
        MessagePresentation::User,
        "You",
        "question",
        DeliveryState::Delivered,
    );
    direct.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "answer",
        DeliveryState::Delivered,
    );
    for (name, state) in [
        ("begin_finish", &mut real),
        ("direct_messages", &mut direct),
    ] {
        state.observation_mode = ObservationMode::Hidden;
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
        let lines = &state.conversation_layout.lines;
        let question = lines
            .iter()
            .position(|line| line.text == "question")
            .unwrap();
        let answer = lines.iter().position(|line| line.text == "answer").unwrap();
        assert_eq!(answer - question, 3, "{name}: padding plus one separator");
        assert!(lines[question + 1].decoration.background);
        let separator = &lines[question + 2];
        assert!(!separator.decoration.background);
        assert_eq!(separator.position.entry, lines[question].position.entry);
        assert_eq!(separator.position.field, 0);
    }
}

#[test]
fn invisible_entries_do_not_create_leading_trailing_or_duplicate_separators() {
    let mut state = TuiState::new(tests::metadata());
    let empty = |state: &mut TuiState| {
        let mut group = activity::ActivityGroup::new("session".into(), Some(1));
        group.finish(activity::GroupOutcome::Completed, false);
        state.conversation.push_activity(group);
    };
    empty(&mut state);
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "first",
        DeliveryState::Delivered,
    );
    empty(&mut state);
    empty(&mut state);
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "last",
        DeliveryState::Delivered,
    );
    empty(&mut state);
    state.observation_mode = ObservationMode::Hidden;
    // Include a cache hit and a reflow; invisible entries still retain cache slots.
    for width in [80, 80, 36] {
        let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let lines = &state.conversation_layout.lines;
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["first", "", "last"]
        );
        assert_eq!(state.conversation_layout.messages.len(), 6);
        assert_eq!(lines[1].position.entry, lines[0].position.entry);
    }
}
