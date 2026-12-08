use super::*;

fn state() -> TuiState {
    let mut state = TuiState::new(super::tests::metadata());
    state.delivery.steering_enabled = true;
    state
}

#[test]
fn compact_command_enter_rejects_busy_but_tab_queues_local_action() {
    let mut ui = state();
    ui.running = true;
    ui.input = "/compact".to_owned().into();
    assert!(matches!(
        ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        UiAction::Continue
    ));
    assert!(ui.delivery.pending_inputs.queued().is_empty());
    assert_eq!(ui.input.text, "/compact");
    assert!(matches!(
        ui.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
        UiAction::Continue
    ));
    assert!(matches!(
        ui.delivery.pending_inputs.queued().front(),
        Some(pending_inputs::QueuedRequest::Compact)
    ));
    assert!(ui.input.text.is_empty());
}

#[test]
fn closed_turn_retry_cannot_overtake_an_earlier_queued_compact() {
    let mut ui = state();
    ui.begin_turn("first".into());
    ui.delivery.pending_inputs.enqueue_compact();
    let handle = codebase_agent::TurnInputHandle::default();
    ui.submit_steer(&handle.clone().into(), "closing input".into());
    let pending = ui.delivery.pending_inputs.pending()[0].input.clone();
    assert!(ui.next_queued_request().is_none());
    ui.running = false;
    ui.delivery.queue_ready = true;
    assert!(matches!(
        ui.next_queued_request(),
        Some(pending_inputs::QueuedRequest::Compact)
    ));
    assert!(
        matches!(ui.next_queued_request(), Some(pending_inputs::QueuedRequest::Input(input)) if input == pending)
    );
}

#[test]
fn compact_and_regular_requests_share_fifo_without_user_message() {
    let mut ui = state();
    ui.delivery.pending_inputs.enqueue("first".into()).unwrap();
    ui.delivery.pending_inputs.enqueue_compact();
    ui.delivery.pending_inputs.enqueue("last".into()).unwrap();
    ui.delivery.queue_ready = true;
    assert!(
        matches!(ui.next_queued_request(), Some(pending_inputs::QueuedRequest::Input(input)) if input.content() == "first")
    );
    assert!(matches!(
        ui.next_queued_request(),
        Some(pending_inputs::QueuedRequest::Compact)
    ));
    assert!(
        matches!(ui.next_queued_request(), Some(pending_inputs::QueuedRequest::Input(input)) if input.content() == "last")
    );
    ui.begin_compaction();
    assert!(ui.running);
    assert!(!ui.conversation.messages.iter().any(|message| matches!(
        message.presentation,
        MessagePresentation::User | MessagePresentation::Agent
    )));
    ui.input = "later".to_owned().into();
    assert!(matches!(
        ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        UiAction::Continue
    ));
    assert_eq!(ui.delivery.pending_inputs.queued()[0].content(), "later");
}

#[test]
fn compact_success_continues_queue_failure_preserves_it_and_cancel_restores_draft() {
    for outcome in [0, 1, 2] {
        let mut ui = state();
        ui.begin_compaction();
        assert_eq!(ui.title_activity(), window_title::Activity::Working);
        ui.delivery.pending_inputs.enqueue("later".into()).unwrap();
        ui.input = "draft".to_owned().into();
        match outcome {
            0 => ui.finish_compaction(Ok(codebase_agent::CompactionOutcome::NothingToCompact)),
            1 => ui.finish_compaction(Err(TurnError::Cancelled)),
            _ => ui.finish_compaction(Err(TurnError::SessionUnavailableAfterPersistenceFailure)),
        }
        assert!(!ui.running);
        assert_eq!(ui.title_activity(), window_title::Activity::Idle);
        assert!(!ui.conversation.messages.iter().any(|message| matches!(
            message.presentation,
            MessagePresentation::User | MessagePresentation::Agent
        )));
        match outcome {
            0 => assert!(ui.next_queued_request().is_some()),
            1 => {
                assert_eq!(ui.input.text, "later\ndraft");
                assert!(ui.next_queued_request().is_none());
            }
            _ => {
                assert_eq!(ui.delivery.pending_inputs.queued().len(), 1);
                assert!(ui.next_queued_request().is_none());
            }
        }
    }
}

#[test]
fn compact_rejection_preserves_identity_editor_and_does_not_repeat_late_rejection() {
    let mut ui = state();
    let input = ui.delivery.pending_inputs.create("later".into()).unwrap();
    ui.delivery
        .pending_inputs
        .register_pending(input.clone(), 1);
    ui.delivery.pending_inputs.mark_steer(input.id());
    ui.delivery
        .drafts
        .insert(input.id().to_owned(), "editor copy".to_owned().into());
    let handle = codebase_agent::TurnInputHandle::default();
    for _ in 0..2 {
        ui.resolve_steer_rejection(
            &handle.clone().into(),
            &input,
            codebase_agent::SteerError::ActiveTurnNotSteerable {
                task_kind: TaskKind::Compact,
            },
        );
    }
    assert!(ui.delivery.pending_inputs.pending().is_empty());
    assert_eq!(ui.delivery.pending_inputs.queued().len(), 1);
    assert_eq!(ui.delivery.pending_inputs.queued()[0].input(), Some(&input));
    assert!(ui.delivery.drafts.contains_key(input.id()));
    ui.restore_queue_draft();
    assert_eq!(ui.input.text, "editor copy");
}

#[test]
fn compact_cancel_restores_bound_editors_and_keeps_local_actions_paused() {
    let mut ui = state();
    ui.begin_compaction();
    let skill = selected_skill("selected/SKILL.md");
    ui.input.insert_skill(0..0, skill.clone());
    ui.input.insert(" later");
    ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    ui.delivery.pending_inputs.enqueue_compact();
    ui.input = "draft".to_owned().into();
    ui.finish_compaction(Err(TurnError::Cancelled));
    assert_eq!(ui.input.text, "$chosen later\ndraft");
    assert_eq!(ui.input.skill_selections(), [skill]);
    assert!(matches!(
        ui.delivery.pending_inputs.queued().front(),
        Some(pending_inputs::QueuedRequest::Compact)
    ));
    assert!(ui.next_queued_request().is_none());
}

#[test]
fn restored_compact_without_human_or_assistant_messages_keeps_activity_and_terminal() {
    for terminal in [
        RestoredConversationEntry::TurnCompleted { elapsed_ms: None },
        RestoredConversationEntry::TurnCancelled,
        RestoredConversationEntry::TurnFailed("compaction".into()),
        RestoredConversationEntry::Interrupted,
    ] {
        let completed = matches!(terminal, RestoredConversationEntry::TurnCompleted { .. });
        let mut metadata = super::tests::metadata();
        metadata.restored_session = Some(RestoredSessionView {
            usage: Default::default(),
            history_entries: 0,
            context: None,
            conversation: vec![
                RestoredConversationEntry::TurnStarted {
                    task_kind: TaskKind::Compact,
                    session_id: "old".into(),
                    turn_id: 1,
                },
                RestoredConversationEntry::CompactionBoundary { sequence: Some(2) },
                terminal,
            ],
        });
        let ui = TuiState::new(metadata);
        assert!(!ui.conversation.messages.iter().any(|message| matches!(
            message.presentation,
            MessagePresentation::User | MessagePresentation::Agent
        )));
        let groups = ui
            .conversation
            .messages
            .iter()
            .filter_map(|message| ui.conversation.group(message.id))
            .collect::<Vec<_>>();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].nodes.len(), 2);
        assert_eq!(groups[0].expanded, !completed);
    }
}

#[tokio::test]
async fn compact_entry_rejects_late_ordinary_receipts_without_fabricating_messages() {
    struct Reply;
    impl codebase_agent::Model for Reply {
        async fn sample(
            &mut self,
            _: codebase_agent::ModelRequest,
        ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
            Ok(codebase_agent::ModelResponse::final_text("answer"))
        }
    }
    let mut agent = Agent::new(
        Reply,
        codebase_agent::AgentLimits::new(1, 100_000).unwrap(),
        codebase_agent::SessionIdentity::new("thread", "session").unwrap(),
    );
    agent.run_turn("question").await.unwrap();
    let step_record = agent
        .trace_records()
        .iter()
        .find(|record| record.step_id().is_some())
        .unwrap();
    let turn = step_record.turn_id();
    let step = step_record.step_id().unwrap();
    let mut ui = state();
    ui.begin_compaction();
    ui.record_user_message(
        &ui.thread_id.clone(),
        &ui.session_id.clone(),
        turn,
        "late".into(),
        "old input".into(),
    );
    ui.commit_answer(
        &ui.thread_id.clone(),
        &ui.session_id.clone(),
        turn,
        step,
        "old answer".into(),
    );
    assert!(!ui.conversation.messages.iter().any(|message| matches!(
        message.presentation,
        MessagePresentation::User | MessagePresentation::Agent
    )));
}

#[test]
fn tab_only_queues_running_drafts_and_f7_is_retired() {
    let mut ui = state();
    ui.input = "draft".to_owned().into();
    for code in [KeyCode::Tab, KeyCode::F(7)] {
        assert!(matches!(
            ui.handle_key(KeyEvent::new(code, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert_eq!(ui.input.text, "draft");
        assert!(ui.delivery.pending_inputs.queued().is_empty());
    }
    ui.running = true;
    ui.handle_key(KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE));
    assert_eq!(ui.input.text, "draft");
    ui.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(ui.delivery.pending_inputs.queued()[0].content(), "draft");
    assert!(ui.input.text.is_empty());
}

#[test]
fn busy_local_commands_never_become_steer_or_queue() {
    for code in [KeyCode::Enter, KeyCode::Tab] {
        for command in [
            "/models",
            "/model",
            "/configure",
            "/sessions",
            "/list",
            "/new",
            "/clear",
            "/unknown",
        ] {
            let mut ui = state();
            ui.managed_commands = true;
            ui.running = true;
            ui.input = command.to_owned().into();
            assert!(matches!(
                ui.handle_key(KeyEvent::new(code, KeyModifiers::NONE)),
                UiAction::Continue
            ));
            assert_eq!(ui.input.text, command);
            assert!(ui.delivery.pending_inputs.queued().is_empty());
            assert!(!ui.public_feedback().is_empty());
        }
    }
}

#[test]
fn busy_literal_inputs_still_submit_and_safe_commands_stay_local() {
    for text in [" /models", "/tmp/code", "/models\nexplain this"] {
        let mut ui = state();
        ui.managed_commands = true;
        ui.running = true;
        ui.input = text.to_owned().into();
        assert!(
            matches!(ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::Submit(value) if value == text)
        );
    }
    for text in ["/settings", "/language", "/skills"] {
        let mut ui = state();
        ui.managed_commands = true;
        ui.running = true;
        ui.input = text.to_owned().into();
        let action = ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        if text == "/skills" {
            assert!(matches!(action, UiAction::Skills(_)));
        } else {
            assert!(ui.app_settings.is_some());
        }
        assert!(ui.input.text.is_empty());
        assert!(ui.delivery.pending_inputs.queued().is_empty());
    }
}

fn selected_skill(path: &str) -> codebase_agent::skills::SkillSelection {
    codebase_agent::skills::SkillSelection {
        id: std::path::PathBuf::from(path),
        name: "chosen".into(),
        description: "method".into(),
        allow_implicit_invocation: false,
    }
}

#[test]
fn submitting_composer_keeps_identity_until_admission_or_restoration() {
    let mut ui = state();
    let skill = selected_skill("selected/SKILL.md");
    ui.input.insert_skill(0..0, skill.clone());
    let UiAction::Submit(content) =
        ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
    else {
        panic!("input should submit");
    };
    assert!(ui.input.text.is_empty());
    assert!(ui.input.skill_selections().is_empty());
    assert_eq!(ui.submitted_skill_choices, [skill.clone()]);
    ui.restore_submitted_draft(content);
    assert_eq!(ui.input.text, "$chosen");
    assert_eq!(ui.input.skill_selections(), [skill]);
    assert!(ui.submitted_skill_choices.is_empty());
}

#[test]
fn failed_submission_restores_exact_mention_binding_and_editor_position() {
    let mut ui = state();
    ui.input.insert("$chosen plain ");
    let start = ui.input.text.len();
    let skill = selected_skill("selected/SKILL.md");
    ui.input.insert_skill(start..start, skill.clone());
    ui.input.cursor_byte = 0;
    let UiAction::Submit(content) =
        ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
    else {
        panic!("input should submit");
    };
    ui.restore_submitted_draft(content);
    assert_eq!(ui.input.mention_ranges(), [start..start + "$chosen".len()]);
    assert_eq!(ui.input.skill_selections(), [skill]);
    assert_eq!(ui.input.cursor_byte, 0);
}

#[test]
fn queue_recovery_preserves_same_name_identities_in_unrelated_draft() {
    let mut ui = state();
    let queued_skill = selected_skill("queued/SKILL.md");
    let draft_skill = selected_skill("draft/SKILL.md");
    let input = ui
        .delivery
        .pending_inputs
        .create("$chosen queued".into())
        .unwrap()
        .with_skills(vec![queued_skill.clone()]);
    ui.delivery.pending_inputs.enqueue_input(input);
    ui.input.insert_skill(0..0, draft_skill.clone());
    ui.input.insert(" draft");
    ui.restore_queue_draft();
    assert_eq!(ui.input.text, "$chosen queued\n$chosen draft");
    assert_eq!(ui.input.skill_selections(), [queued_skill, draft_skill]);
    assert!(ui.submitted_skill_choices.is_empty());
}

#[test]
fn queue_and_rejected_recovery_keep_original_bound_occurrence_and_retire_snapshots() {
    for queued in [true, false] {
        let mut ui = state();
        ui.input.insert("$chosen plain ");
        let start = ui.input.text.len();
        ui.input
            .insert_skill(start..start, selected_skill("selected/SKILL.md"));
        let input = ui
            .delivery
            .pending_inputs
            .create(ui.input.text.clone())
            .unwrap()
            .with_skills(ui.input.skill_selections());
        ui.capture_submitted_draft();
        ui.remember_submitted_input(&input);
        if queued {
            ui.delivery.pending_inputs.enqueue_input(input);
            ui.restore_queue_draft();
        } else {
            ui.delivery
                .pending_inputs
                .register_pending(input.clone(), 1);
            ui.delivery.pending_inputs.reject(input.id(), "rejected");
            ui.recover_rejected_draft();
        }
        assert_eq!(ui.input.mention_ranges(), [start..start + "$chosen".len()]);
        assert!(ui.delivery.drafts.is_empty());
    }
}

#[test]
fn cancelled_steer_merge_preserves_each_structural_draft_until_recovery() {
    let mut ui = state();
    let mut ranges = Vec::new();
    let mut offset = 0;
    for path in ["one/SKILL.md", "two/SKILL.md"] {
        ui.input.insert("$chosen plain ");
        let start = ui.input.text.len();
        ui.input.insert_skill(start..start, selected_skill(path));
        ranges.push(offset + start..offset + start + "$chosen".len());
        offset += ui.input.text.len() + 1;
        let input = ui
            .delivery
            .pending_inputs
            .create(ui.input.text.clone())
            .unwrap()
            .with_skills(ui.input.skill_selections());
        ui.capture_submitted_draft();
        ui.remember_submitted_input(&input);
        ui.delivery
            .pending_inputs
            .register_pending(input.clone(), 1);
        ui.delivery.pending_inputs.mark_steer(input.id());
    }
    ui.finish_input_delivery(&Err(TurnError::Cancelled));
    assert_eq!(ui.delivery.drafts.len(), 1);
    ui.fail_start_submission("failed");
    ui.recover_rejected_draft();
    assert_eq!(ui.input.mention_ranges(), ranges);
    assert_eq!(
        ui.input.skill_selections(),
        [
            selected_skill("one/SKILL.md"),
            selected_skill("two/SKILL.md")
        ]
    );
    assert!(ui.delivery.drafts.is_empty());
}

#[test]
fn starting_inputs_queue_and_failure_keeps_one_recoverable_user_message() {
    let mut ui = state();
    let first = ui.delivery.pending_inputs.create("first".into()).unwrap();
    ui.begin_input_turn(&first);
    assert!(ui.pending_lines(100).is_empty());
    for (text, code) in [("second", KeyCode::Enter), ("third", KeyCode::Tab)] {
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
fn idle_submit_and_managed_handoff_use_the_same_start_identity() {
    let mut ui = state();
    assert_eq!(ui.title_activity(), window_title::Activity::Idle);
    ui.input = "first".to_owned().into();
    let UiAction::Submit(content) =
        ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
    else {
        panic!("idle Enter starts immediately");
    };
    let input = ui.delivery.pending_inputs.create(content).unwrap();
    ui.begin_input_turn(&input);
    let message = ui.conversation.messages[0].id;
    let mut preferences = TuiPreferences {
        model_switch_view: Some(Box::new(ui)),
        ..Default::default()
    };
    let mut resumed = TuiState::with_preferences(super::tests::metadata(), &mut preferences);
    assert!(!resumed.running);
    assert_eq!(resumed.title_activity(), window_title::Activity::Working);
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
    assert_eq!(failed.title_activity(), window_title::Activity::Idle);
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
        ui.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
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
    let cancellation = TurnCancellation::new();
    cancellation.cancel();
    ui.observe_cancellation(&cancellation);
    assert_eq!(ui.title_activity(), window_title::Activity::Working);
    ui.delivery.pending_inputs.enqueue("one".into()).unwrap();
    ui.delivery.pending_inputs.enqueue("two".into()).unwrap();
    ui.input = "draft".to_owned().into();
    ui.finish_turn(Err(TurnError::Cancelled));
    assert_eq!(ui.title_activity(), window_title::Activity::Idle);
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
        usage: Default::default(),
        history_entries: 4,
        context: None,
        conversation: vec![
            RestoredConversationEntry::TurnStarted {
                task_kind: codebase_agent::TaskKind::Regular,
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
                assert!(queue_row < model_row);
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
