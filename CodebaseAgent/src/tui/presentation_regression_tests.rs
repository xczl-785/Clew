//! Message spacing regressions derived from real-terminal presentation feedback.
use super::*;
use ratatui::backend::TestBackend;

#[test]
fn elapsed_followed_by_another_turn_keeps_ordered_positions_and_reading_anchor() {
    let mut state = TuiState::new(tests::metadata());
    state.observation_mode = ObservationMode::Hidden;
    let answer = state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "first answer",
        DeliveryState::Delivered,
    );
    state.conversation.set_elapsed(answer, 133_000);
    state.conversation.push_message(
        MessagePresentation::User,
        "You",
        "next question",
        DeliveryState::Delivered,
    );
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        &"additional answer\n".repeat(40),
        DeliveryState::Delivered,
    );
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    terminal.draw(|frame| draw(frame, &mut state)).unwrap();
    let lines = &state.conversation_layout.lines;
    assert!(
        lines
            .windows(2)
            .all(|pair| pair[0].position <= pair[1].position),
        "visible block separators must sort after elapsed metadata"
    );
    let footer = lines
        .iter()
        .position(|line| line.position.entry == answer && line.position.field == 1)
        .unwrap();
    let expected = lines[footer].position;
    state.conversation_scroll.follow_tail = false;
    state.conversation_scroll.offset = footer;
    for width in [80, 28, 80] {
        let mut terminal = Terminal::new(TestBackend::new(width, 20)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        assert_eq!(state.conversation_layout.anchor, Some(expected));
        let line = &state.conversation_layout.lines[state.conversation_scroll.offset];
        assert_eq!(line.position, expected);
        assert_eq!(line.position.field, 1);
        assert!(!line.text.is_empty());
    }
    let offset = state.conversation_scroll.offset;
    state.conversation.push_message(
        MessagePresentation::User,
        "You",
        "appended while reading elapsed metadata",
        DeliveryState::Delivered,
    );
    terminal.draw(|frame| draw(frame, &mut state)).unwrap();
    assert!(!state.conversation_scroll.follow_tail);
    assert_eq!(state.conversation_layout.anchor, Some(expected));
    assert_eq!(state.conversation_scroll.offset, offset);
    let line = &state.conversation_layout.lines[state.conversation_scroll.offset];
    assert_eq!(line.position, expected);
    assert_eq!(line.position.field, 1);
    assert!(!line.text.is_empty());
}

#[test]
fn configuration_poll_requests_redraw_only_on_a_change() {
    let root = std::env::temp_dir().join(crate::new_runtime_id("redraw-poll"));
    std::fs::create_dir_all(root.join("repository")).unwrap();
    let path = root.join("config.json");
    let contents = include_str!("../../config.example.json");
    std::fs::write(&path, contents).unwrap();
    let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
    let snapshot = store.load().unwrap();
    let repository = codebase_agent::RepositoryBinding::new(root.join("repository")).unwrap();
    let managed = ManagedTuiContext {
        catalog: ConversationCatalog::at(root.join("data"), repository).unwrap(),
        current_path: None,
        model_management: Some(Arc::new(Mutex::new(
            crate::model_management::ModelManagement::new(store, snapshot),
        ))),
    };
    let mut state = TuiState::new(tests::metadata());
    assert!(refresh_configuration(&mut state, Some(&managed), false));
    for _ in 0..4 {
        assert!(!refresh_configuration(&mut state, Some(&managed), true));
    }
    std::fs::write(&path, "invalid configuration").unwrap();
    assert!(refresh_configuration(&mut state, Some(&managed), true));
    assert!(!refresh_configuration(&mut state, Some(&managed), true));
    std::fs::write(&path, contents).unwrap();
    assert!(refresh_configuration(&mut state, Some(&managed), true));
    assert!(!refresh_configuration(&mut state, Some(&managed), true));
    // Submission admission can consume the poll result before the timed path.
    // Its explicit refresh must still publish the new configuration to the UI.
    let healthy = state.configuration_details.clone();
    std::fs::write(&path, "invalid configuration").unwrap();
    assert!(
        managed
            .model_management
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .poll()
    );
    assert!(refresh_configuration(&mut state, Some(&managed), false));
    assert_ne!(state.configuration_details, healthy);
    assert!(!refresh_configuration(&mut state, Some(&managed), true));
    assert!(!refresh_configuration(&mut state, None, true));
    drop(managed);
    std::fs::remove_dir_all(root).unwrap();
}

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
        assert_eq!(separator.position.field, u8::MAX);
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
