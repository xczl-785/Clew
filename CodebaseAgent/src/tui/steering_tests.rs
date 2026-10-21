use super::*;

fn state() -> TuiState {
    let mut state = TuiState::new(super::tests::metadata());
    state.delivery.steering_enabled = true;
    state
}

#[test]
fn starting_inputs_queue_and_failure_keeps_one_recoverable_user_message() {
    let mut ui = state();
    let first = ui.delivery.pending_inputs.create("first".into()).unwrap();
    ui.begin_input_turn(&first);
    assert!(ui.pending_lines(100).is_empty());
    for (text, code) in [("second", KeyCode::Enter), ("third", KeyCode::F(7))] {
        ui.input = text.to_owned().into();
        assert!(matches!(
            ui.handle_key(KeyEvent::new(code, KeyModifiers::NONE)),
            UiAction::Continue
        ));
    }
    assert_eq!(ui.delivery.pending_inputs.queued().len(), 2);
    assert_eq!(ui.conversation.messages.len(), 1);
    ui.finish_turn(Err(TurnError::Cancelled));
    assert_eq!(
        ui.conversation.messages[0].delivery,
        DeliveryState::SubmissionFailed
    );
    assert!(ui.pending_lines(100).is_empty());
    assert_eq!(ui.input.text, "second\nthird");
    assert!(ui.next_queued_start().is_none());
    ui.recover_rejected_draft();
    assert_eq!(ui.input.text, "first\nsecond\nthird");
}

#[test]
fn idle_queue_and_managed_handoff_use_the_same_start_identity() {
    let mut ui = state();
    ui.input = "first".to_owned().into();
    let UiAction::Submit(content) = ui.handle_key(KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE))
    else {
        panic!("idle Queue starts immediately");
    };
    let input = ui.delivery.pending_inputs.create(content).unwrap();
    ui.begin_input_turn(&input);
    let message = ui.conversation.messages[0].id;
    let mut preferences = TuiPreferences {
        model_switch_view: Some(Box::new(ui)),
        ..Default::default()
    };
    let mut resumed = TuiState::with_preferences(super::tests::metadata(), &mut preferences);
    assert_eq!(
        resumed.delivery.pending_inputs.starting_input(),
        Some(&input)
    );
    resumed.begin_input_turn(&input);
    assert_eq!(resumed.conversation.messages.len(), 1);
    assert_eq!(resumed.conversation.messages[0].id, message);
    assert!(resumed.pending_lines(100).is_empty());
    preferences.model_switch_view = Some(Box::new(resumed));
    preferences.submission_failed(input.content().into(), "session creation failed".into());
    let mut failed = TuiState::with_preferences(super::tests::metadata(), &mut preferences);
    assert_eq!(
        failed.conversation.messages[0].delivery,
        DeliveryState::SubmissionFailed
    );
    assert!(failed.input.text.is_empty());
    assert!(failed.pending_lines(100).is_empty());
    failed.recover_rejected_draft();
    assert_eq!(failed.input.text, "first");
}

#[test]
fn running_composer_keeps_steer_queue_and_draft_separate() {
    let mut ui = state();
    ui.begin_turn("first".into());
    ui.handle_event(Event::Paste("supplement".into()));
    assert!(
        matches!(ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        UiAction::Submit(text) if text == "supplement")
    );
    ui.handle_event(Event::Paste("next".into()));
    assert!(matches!(
        ui.handle_key(KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE)),
        UiAction::Continue
    ));
    assert_eq!(ui.delivery.pending_inputs.queued()[0].content(), "next");
    assert!(ui.conversation.messages.is_empty());
    ui.handle_event(Event::Paste("draft".into()));
    ui.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(ui.input.text, "draft");
}

#[test]
fn ordinary_cancel_restores_queue_before_existing_draft_without_sending() {
    let mut ui = state();
    ui.begin_turn("first".into());
    ui.delivery.pending_inputs.enqueue("one".into()).unwrap();
    ui.delivery.pending_inputs.enqueue("two".into()).unwrap();
    ui.input = "draft".to_owned().into();
    ui.finish_turn(Err(TurnError::Cancelled));
    assert_eq!(ui.input.text, "one\ntwo\ndraft");
    assert!(ui.next_queued_start().is_none());
    assert!(
        matches!(ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        UiAction::Submit(text) if text == "one\ntwo\ndraft")
    );
}

#[test]
fn cancelled_initial_submission_does_not_restart_and_rejected_text_can_be_recovered() {
    let mut ui = state();
    let initial = ui.delivery.pending_inputs.create("initial".into()).unwrap();
    ui.delivery
        .pending_inputs
        .register_pending(initial.clone(), 0);
    ui.begin_turn(initial.content().into());
    ui.input = "draft".to_owned().into();
    ui.finish_turn(Err(TurnError::Cancelled));
    assert!(ui.next_queued_start().is_none());
    assert_eq!(ui.delivery.pending_inputs.pending().len(), 1);
    ui.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    assert_eq!(ui.input.text, "initial\ndraft");
    assert!(ui.delivery.pending_inputs.pending().is_empty());
    assert!(!ui.delivery.queue_ready);
}

#[test]
fn queue_does_not_start_during_run_or_while_submission_is_blocked() {
    let mut ui = state();
    ui.delivery.pending_inputs.enqueue("next".into()).unwrap();
    ui.delivery.queue_ready = true;
    ui.running = true;
    assert!(ui.next_queued_start().is_none());
    ui.running = false;
    ui.submission_blocked = Some("unavailable".into());
    assert!(ui.next_queued_start().is_none());
    ui.submission_blocked = None;
    ui.open_sessions(Vec::new());
    assert!(ui.next_queued_start().is_none());
    ui.sessions = None;
    ui.open_model_popup(None);
    assert!(ui.next_queued_start().is_none());
    ui.models = None;
    let pending = ui
        .delivery
        .pending_inputs
        .create("unresolved".into())
        .unwrap();
    ui.delivery
        .pending_inputs
        .register_pending(pending.clone(), 1);
    assert!(ui.next_queued_start().is_none());
    ui.delivery.pending_inputs.acknowledge(pending.id());
    assert_eq!(ui.next_queued_start().unwrap().content(), "next");
}

#[test]
fn merged_steer_start_failure_or_second_cancel_preserves_text_without_restarting() {
    for fail_start in [false, true] {
        let mut ui = state();
        ui.begin_turn("first".into());
        for content in ["one", "two"] {
            let input = ui.delivery.pending_inputs.create(content.into()).unwrap();
            ui.delivery
                .pending_inputs
                .register_pending(input.clone(), 1);
            ui.delivery.pending_inputs.mark_steer(input.id());
        }
        ui.delivery.pending_inputs.enqueue("queued".into()).unwrap();
        ui.finish_turn(Err(TurnError::Cancelled));
        let merged = ui.next_queued_start().unwrap();
        assert_eq!(merged.content(), "one\ntwo");
        assert_eq!(ui.delivery.pending_inputs.pending().len(), 1);
        assert_eq!(
            ui.delivery.pending_inputs.pending()[0]
                .source_input_ids
                .len(),
            3
        );
        ui.begin_input_turn(&merged);
        if fail_start {
            ui.fail_start_submission("unavailable");
        } else {
            ui.finish_turn(Err(TurnError::Cancelled));
        }
        assert!(ui.next_queued_start().is_none());
        ui.recover_rejected_draft();
        assert_eq!(ui.input.text, "one\ntwo\nqueued");
        assert!(ui.delivery.pending_inputs.pending().is_empty());
    }
}

#[test]
fn recovered_multi_message_turn_has_one_completed_activity_group() {
    let mut metadata = super::tests::metadata();
    metadata.restored_session = Some(RestoredSessionView {
        history_entries: 4,
        context: None,
        conversation: vec![
            RestoredConversationEntry::TurnStarted {
                session_id: "old".into(),
                turn_id: 7,
            },
            RestoredConversationEntry::UserMessage("first".into()),
            RestoredConversationEntry::AssistantMessage {
                content: "reply one".into(),
                delivered: true,
            },
            RestoredConversationEntry::UserMessage("supplement".into()),
            RestoredConversationEntry::AssistantMessage {
                content: "reply two".into(),
                delivered: true,
            },
            RestoredConversationEntry::TurnCompleted { elapsed_ms: None },
        ],
    });
    let ui = TuiState::new(metadata);
    let groups = ui
        .conversation
        .messages
        .iter()
        .filter_map(|m| ui.conversation.group(m.id))
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].turn_id, Some(7));
    assert_eq!(groups[0].outcome, GroupOutcome::Completed);
    let bodies = ui
        .conversation
        .messages
        .iter()
        .filter(|m| {
            matches!(
                m.presentation,
                MessagePresentation::User | MessagePresentation::Agent
            )
        })
        .map(|m| &m.source[m.body_start..])
        .collect::<Vec<_>>();
    assert_eq!(bodies, ["first", "reply one", "supplement", "reply two"]);
}

#[test]
fn queue_growth_keeps_model_anchored_to_composer_in_wide_and_narrow_layouts() {
    for width in [100, 40] {
        let mut ui = state();
        ui.begin_turn("first".into());
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(width, 30)).unwrap();
        let mut original = None;
        for count in 0..5 {
            if count > 0 {
                ui.delivery
                    .pending_inputs
                    .enqueue(format!("queued-{count}"))
                    .unwrap();
            }
            terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
            let rows = terminal
                .backend()
                .buffer()
                .content
                .chunks(width as usize)
                .map(|cells| cells.iter().map(|cell| cell.symbol()).collect::<String>())
                .collect::<Vec<_>>();
            let model_row = rows
                .iter()
                .position(|line| line.contains("test-model"))
                .unwrap();
            assert_eq!(model_row + 1, usize::from(ui.input_region.y));
            let position = (model_row, ui.input_region.y);
            assert_eq!(*original.get_or_insert(position), position);
            if count > 0 {
                let queue_row = rows
                    .iter()
                    .position(|line| line.contains("queued-1"))
                    .unwrap();
                assert!(queue_row <= model_row);
                if width == 40 {
                    assert!(queue_row < model_row);
                }
                if width == 100 && count == 1 {
                    assert_eq!(queue_row, model_row);
                }
            }
        }
    }
}

#[test]
fn pending_content_renders_by_composer_without_becoming_conversation() {
    let mut ui = state();
    ui.begin_turn("first".into());
    let input = ui
        .delivery
        .pending_inputs
        .create("steer body".into())
        .unwrap();
    ui.delivery
        .pending_inputs
        .register_pending(input.clone(), 1);
    ui.delivery
        .pending_inputs
        .enqueue("queue body".into())
        .unwrap();
    ui.input = "still editing".to_owned().into();
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
    let text = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(text.replace(' ', "").contains("待确认·steerbody"));
    assert!(text.replace(' ', "").contains("排队1·queuebody"));
    assert!(text.contains("still editing"));
    let rows = terminal
        .backend()
        .buffer()
        .content
        .chunks(100)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>();
    for content in ["steer body", "queue body"] {
        let row = rows.iter().position(|line| line.contains(content)).unwrap();
        assert!(
            row < usize::from(ui.input_region.y),
            "pending content must be above the composer"
        );
    }
    assert!(ui.conversation.messages.is_empty());
    ui.delivery
        .pending_inputs
        .reject(input.id(), "task not steerable");
    assert!(ui.pending_lines(100)[0].contains("未发送"));
    for (width, height) in [(12, 9), (30, 12), (60, 16)] {
        let mut terminal =
            Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
    }
    assert_eq!(ui.input.text, "still editing");
}
