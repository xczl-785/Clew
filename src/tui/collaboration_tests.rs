use super::*;
use clew::{RepositoryBinding, ThreadDisplayEntry as E, ThreadDisplaySnapshot, ThreadToolCall};
use ratatui::backend::TestBackend;

fn state() -> TuiState {
    TuiState::new(super::super::tests::metadata())
}

#[test]
fn collaboration_summary_reclaims_space_only_when_no_listed_children_remain() {
    let mut state = state();
    render(&mut state, 80, 24);
    let empty_height = state.body_area.height;
    assert_eq!(state.collaboration.summary_area, Rect::default());
    for status in [
        ChildViewState::Running,
        ChildViewState::Idle,
        ChildViewState::Unloaded,
    ] {
        state.collaboration.entries = vec![entry("a", status)];
        render(&mut state, 80, 24);
        assert_eq!(state.collaboration.summary_area.height, 1);
        assert_eq!(state.body_area.height, empty_height - 1);
    }
    state.collaboration.entries = vec![entry("a", ChildViewState::Closed)];
    render(&mut state, 80, 24);
    assert_eq!(state.collaboration.summary_area, Rect::default());
    assert_eq!(state.body_area.height, empty_height);
}

#[test]
fn collaboration_command_opens_empty_list_locally_during_a_running_turn() {
    let mut state = state();
    state.running = true;
    state.delivery.steering_enabled = true;
    state.input = "/agents".to_owned().into();
    assert!(matches!(
        key(&mut state, KeyCode::Enter, KeyModifiers::NONE),
        UiAction::Continue
    ));
    assert!(state.collaboration.route == Route::List);
    assert!(state.input.text.is_empty());
    assert_eq!(state.collaboration.child_count(), 0);
}

fn entry(id: &str, state: ChildViewState) -> ChildViewEntry {
    ChildViewEntry {
        id: id.into(),
        name: format!("worker-{id}"),
        state,
        task: Some("Inspect persisted tool results and report the actual source.".into()),
        model: Some("fixture-model".into()),
        reason: None,
    }
}
fn snapshot(id: &str) -> ChildViewSnapshot {
    ChildViewSnapshot {
        child: entry(id, ChildViewState::Running),
        history: ThreadDisplaySnapshot {
            working_model_selection: None,
            working_model_selection_invalid: false,
            last_sampled_model_identity: None,
            fork_origin: None,
            fork_source_repository: None,
            entry_sequences: Vec::new(),
            actions: Vec::new(),
            thread_id: id.into(),
            repository: RepositoryBinding::new(std::env::current_dir().unwrap()).unwrap(),
            subagent_origin: None,
            sequence: 10,
            usage: Default::default(),
            active_turn: true,
            partial_tail: false,
            compatibility_warning: false,
            initial_task: Some(
                "Inspect persisted tool results and report the actual source.".into(),
            ),
            entries: vec![
                E::TurnStarted {
                    session_id: "child-session".into(),
                    turn_id: 1,
                    task_kind: TaskKind::Regular,
                },
                E::CollaborationMessage(clew::collaboration_input::CollaborationMessage {
                    id: "initial".into(),
                    source: clew::collaboration_input::CollaborationSource {
                        thread_id: "parent-source".into(),
                        session_id: "parent-session".into(),
                        turn_id: Some(1),
                    },
                    kind: clew::collaboration_input::CollaborationKind::Trigger,
                    content: "Inspect committed records.".into(),
                    trigger_ids: vec![],
                }),
                E::AssistantProcessMessage {
                    session_id: "child-session".into(),
                    turn_id: 1,
                    message_id: "process".into(),
                    content: "Checking the persisted tool record.".into(),
                },
                E::ToolCall(ThreadToolCall {
                    sequence: 9,
                    session_id: "child-session".into(),
                    turn_id: 1,
                    step_id: Some(1),
                    call_id: 1,
                    tool_name: "read_file".into(),
                    arguments: "{\"path\":\"src/main.rs\"}".into(),
                    output: None,
                    is_error: false,
                    outcome_unknown: false,
                    approval: None,
                }),
            ],
        },
    }
}
fn show(state: &mut TuiState, id: &str) {
    state.collaboration.parent = state.thread_id.clone();
    state.collaboration.navigate(Route::Child(id.into()));
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: id.into(),
        generation: state.collaboration.generation,
        result: Ok(snapshot(id)),
    };
    assert!(
        state
            .collaboration
            .accept_read(result, &state.locale, &state.access_context)
    );
}
fn key(state: &mut TuiState, code: KeyCode, modifiers: KeyModifiers) -> UiAction {
    state.handle_event(Event::Key(KeyEvent::new(code, modifiers)))
}
fn render(state: &mut TuiState, width: u16, height: u16) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| draw_with_permissions(frame, state))
        .unwrap();
    terminal.backend().buffer().clone()
}
fn text(buffer: &ratatui::buffer::Buffer) -> String {
    let mut text = String::new();
    for y in buffer.area.y..buffer.area.bottom() {
        let mut x = buffer.area.x;
        while x < buffer.area.right() {
            let symbol = buffer[(x, y)].symbol();
            text.push_str(symbol);
            x += symbol.width().max(1) as u16;
        }
        text.push('\n');
    }
    text
}

#[test]
fn collaboration_navigation_preserves_parent_and_is_readonly() {
    let mut state = state();
    state.input = "parent draft with @src/main.rs".to_owned().into();
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "parent answer",
        DeliveryState::Delivered,
    );
    render(&mut state, 80, 24);
    state.conversation_scroll.jump_to_start();
    let parent_scroll = state.conversation_scroll;
    let parent_count = state.conversation.messages.len();
    key(&mut state, KeyCode::Char('g'), KeyModifiers::CONTROL);
    assert!(state.collaboration.is_open());
    assert!(!state.escape_cancels_turn());
    show(&mut state, "a");
    assert!(matches!(
        key(&mut state, KeyCode::Enter, KeyModifiers::NONE),
        UiAction::Continue
    ));
    state.handle_event(Event::Paste("not a child input".into()));
    assert!(state.collaboration.details["a"].ui.input.text.is_empty());
    key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.collaboration.route == Route::List);
    key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.collaboration.is_open());
    assert_eq!(state.input.text, "parent draft with @src/main.rs");
    assert_eq!(state.conversation.messages.len(), parent_count);
    assert_eq!(state.conversation_scroll.offset, parent_scroll.offset);
    assert_eq!(
        state.conversation_scroll.follow_tail,
        parent_scroll.follow_tail
    );
}

#[test]
fn collaboration_committed_snapshot_has_source_and_no_synthetic_recovery_or_running_tool() {
    let mut state = state();
    show(&mut state, "a");
    let detail = &state.collaboration.details["a"];
    let messages = detail
        .ui
        .conversation
        .messages
        .iter()
        .map(|message| {
            message.product.as_ref().map_or_else(
                || message.source.clone(),
                |text| detail.ui.locale.text(text),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(messages.contains("parent-source"));
    assert!(messages.contains("parent-session"));
    assert!(messages.contains("Inspect committed records."));
    assert!(!messages.contains("You"));
    assert!(!messages.contains("recovered"));
    assert!(!messages.contains("Current session"));
    let group = detail
        .ui
        .conversation
        .messages
        .iter()
        .find_map(|message| detail.ui.conversation.group(message.id))
        .unwrap();
    assert_eq!(group.outcome, GroupOutcome::RecordedOpen);
    let tool = group
        .nodes
        .iter()
        .find_map(|node| match &node.content {
            ActivityNode::Tool(tool) => Some(tool),
            _ => None,
        })
        .unwrap();
    assert_eq!(tool.status, ToolStatus::Unrecorded);
    assert_eq!(
        detail.ui.conversation.tools.values().next().unwrap().output,
        None
    );
    let mut recorded_unknown = snapshot("a");
    recorded_unknown.history.sequence = 11;
    for entry in &mut recorded_unknown.history.entries {
        if let E::ToolCall(tool) = entry {
            tool.outcome_unknown = true;
        }
    }
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: "a".into(),
        generation: state.collaboration.generation,
        result: Ok(recorded_unknown),
    };
    state
        .collaboration
        .accept_read(result, &state.locale, &state.access_context);
    let detail = &state.collaboration.details["a"];
    let tool = detail
        .ui
        .conversation
        .messages
        .iter()
        .filter_map(|message| detail.ui.conversation.group(message.id))
        .flat_map(|group| group.nodes.iter())
        .find_map(|node| match &node.content {
            ActivityNode::Tool(tool) => Some(tool),
            _ => None,
        })
        .unwrap();
    assert_eq!(tool.status, ToolStatus::Unknown);
}

#[test]
fn collaboration_information_and_diagnostics_are_reachable_and_return_to_reading_position() {
    let mut state = state();
    let mut content = snapshot("a");
    content.history.entries.push(E::AssistantMessage {
        content: (0..80)
            .map(|row| format!("Long answer line {row}\n"))
            .collect(),
        delivered: true,
    });
    state.collaboration.parent = state.thread_id.clone();
    state.collaboration.navigate(Route::Child("a".into()));
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: "a".into(),
        generation: state.collaboration.generation,
        result: Ok(content),
    };
    state
        .collaboration
        .accept_read(result, &state.locale, &state.access_context);
    render(&mut state, 60, 24);
    let scroll = state.collaboration.details["a"].ui.conversation_scroll;
    key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
    let opened = render(&mut state, 60, 24);
    assert!(text(&opened).contains("fixture-model"));
    assert_eq!(state.collaboration.details["a"].ui.conversation_unread, 0);
    key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
    render(&mut state, 60, 24);
    let detail = &state.collaboration.details["a"];
    assert_eq!(detail.ui.conversation_scroll.offset, scroll.offset);
    assert_eq!(detail.ui.conversation_unread, 0);
    assert_eq!(
        detail.ui.conversation_scroll.follow_tail,
        scroll.follow_tail
    );
    state.collaboration.read_error = Some("diagnostic first line\ndiagnostic full tail".into());
    let folded = render(&mut state, 60, 24);
    assert!(!text(&folded).contains("diagnostic first line"));
    key(&mut state, KeyCode::Char('e'), KeyModifiers::NONE);
    let opened = render(&mut state, 60, 24);
    assert!(text(&opened).contains("diagnostic full tail"));
    assert_eq!(state.collaboration.details["a"].ui.conversation_unread, 0);
    key(&mut state, KeyCode::Char('e'), KeyModifiers::NONE);
    render(&mut state, 60, 24);
    assert_eq!(state.collaboration.details["a"].ui.conversation_unread, 0);
}

#[test]
fn collaboration_unread_records_use_committed_watermark_instead_of_display_changes() {
    let mut initial = state();
    show(&mut initial, "a");
    initial
        .collaboration
        .details
        .get_mut("a")
        .unwrap()
        .information = true;
    render(&mut initial, 40, 24);
    assert_eq!(
        initial.collaboration.details["a"].ui.conversation_unread, 0,
        "information opened before first draw adds no durable records"
    );
    let mut state = state();
    state.locale = LocaleSnapshot::new("en").unwrap();
    state.collaboration.entries = vec![entry("a", ChildViewState::Running)];
    state.collaboration.parent = state.thread_id.clone();
    state.collaboration.navigate(Route::Child("a".into()));
    render(&mut state, 60, 24);
    assert!(!state.collaboration.details["a"].has_history);
    key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
    render(&mut state, 60, 24);
    let mut content = snapshot("a");
    content.history.entries.push(E::AssistantMessage {
        content: (0..80)
            .map(|line| format!("Earlier answer line {line}\n"))
            .collect(),
        delivered: true,
    });
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: "a".into(),
        generation: state.collaboration.generation,
        result: Ok(content.clone()),
    };
    state
        .collaboration
        .accept_read(result, &state.locale, &state.access_context);
    render(&mut state, 60, 24);
    assert_eq!(
        state.collaboration.details["a"].ui.conversation_unread, 0,
        "placeholder to first durable snapshot establishes the baseline"
    );
    key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
    render(&mut state, 60, 24);
    key(&mut state, KeyCode::PageUp, KeyModifiers::NONE);
    render(&mut state, 60, 24);
    assert!(
        !state.collaboration.details["a"]
            .ui
            .conversation_scroll
            .follow_tail
    );
    content.history.sequence += 1;
    content.history.entries.push(E::AssistantMessage {
        content: "Actually committed new answer".into(),
        delivered: true,
    });
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: "a".into(),
        generation: state.collaboration.generation,
        result: Ok(content),
    };
    state
        .collaboration
        .accept_read(result, &state.locale, &state.access_context);
    let buffer = render(&mut state, 60, 24);
    assert_eq!(state.collaboration.details["a"].ui.conversation_unread, 1);
    assert!(text(&buffer).contains("1 new records"));
    for _ in 0..2 {
        key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
        render(&mut state, 60, 24);
        assert_eq!(state.collaboration.details["a"].ui.conversation_unread, 1);
    }
    state.collaboration.read_error = Some("Diagnostic only".into());
    for _ in 0..2 {
        key(&mut state, KeyCode::Char('e'), KeyModifiers::NONE);
        render(&mut state, 60, 24);
        assert_eq!(state.collaboration.details["a"].ui.conversation_unread, 1);
    }
    render(&mut state, 40, 20);
    assert_eq!(
        state.collaboration.details["a"].ui.conversation_unread, 1,
        "reflow preserves the real unread baseline"
    );
    key(&mut state, KeyCode::End, KeyModifiers::NONE);
    render(&mut state, 60, 24);
    assert_eq!(state.collaboration.details["a"].ui.conversation_unread, 0);
}

#[tokio::test]
async fn collaboration_navigation_retains_the_single_inflight_read_until_completion() {
    let mut state = state();
    show(&mut state, "a");
    let generation = state.collaboration.generation;
    let (release, wait) = tokio::sync::oneshot::channel::<()>();
    state.collaboration.read_task = Some(tokio::spawn(async move {
        wait.await.unwrap();
        ReadResult {
            parent: "thread".into(),
            id: "a".into(),
            generation,
            result: Ok(snapshot("a")),
        }
    }));
    for id in ["b", "a", "b"] {
        state.collaboration.navigate(Route::Child(id.into()));
        state.service_collaboration();
        assert!(state.collaboration.read_task.is_some());
        assert!(state.collaboration.list_task.is_none());
        assert!(
            !state
                .collaboration
                .read_task
                .as_ref()
                .unwrap()
                .is_finished()
        );
    }
    release.send(()).unwrap();
    tokio::task::yield_now().await;
    state.service_collaboration();
    assert!(state.collaboration.read_task.is_none());
    assert!(state.collaboration.route == Route::Child("b".into()));
    assert!(!state.collaboration.details.contains_key("b"));
}

#[tokio::test]
async fn collaboration_absent_entry_is_unavailable_and_only_durable_closed_snapshot_closes_it() {
    let mut state = state();
    show(&mut state, "a");
    state.collaboration.list_task = Some(tokio::spawn(async { Ok(Vec::new()) }));
    tokio::task::yield_now().await;
    state.service_collaboration();
    assert_eq!(
        state.collaboration.details["a"].child.state,
        ChildViewState::Unavailable
    );
    assert!(state.collaboration.details["a"].child.reason.is_some());
    let mut closed = snapshot("a");
    closed.child.state = ChildViewState::Closed;
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: "a".into(),
        generation: state.collaboration.generation,
        result: Ok(closed),
    };
    state
        .collaboration
        .accept_read(result, &state.locale, &state.access_context);
    state.collaboration.list_task = Some(tokio::spawn(async { Ok(Vec::new()) }));
    tokio::task::yield_now().await;
    state.service_collaboration();
    assert_eq!(
        state.collaboration.details["a"].child.state,
        ChildViewState::Closed
    );
    assert_eq!(state.collaboration.details["a"].sequence, 10);
}

#[test]
fn collaboration_parent_changes_have_a_source_without_overwriting_child_activity() {
    let mut state = state();
    state.service_collaboration();
    show(&mut state, "a");
    state.running = true;
    state.service_collaboration();
    assert!(
        state
            .collaboration
            .parent_label(&state.locale)
            .contains(&state.locale.format(&messages::agents_parent_running()))
    );
    let count = state.collaboration.details["a"].ui.conversation.len();
    state.running = false;
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "Parent final answer",
        DeliveryState::Delivered,
    );
    state.service_collaboration();
    assert!(
        state
            .collaboration
            .parent_label(&state.locale)
            .contains(&state.locale.format(&messages::agents_parent_updated()))
    );
    assert_eq!(
        state.collaboration.details["a"].ui.conversation.len(),
        count
    );
    assert_eq!(
        state.collaboration.details["a"].child.state,
        ChildViewState::Running
    );
}

#[test]
fn collaboration_late_reads_cannot_replace_another_child_or_parent() {
    let mut state = state();
    show(&mut state, "a");
    let generation = state.collaboration.generation;
    let stale = |parent: &str| ReadResult {
        parent: parent.into(),
        id: "a".into(),
        generation,
        result: Ok(snapshot("a")),
    };
    state.collaboration.navigate(Route::Child("b".into()));
    assert!(!state.collaboration.accept_read(
        stale(&state.thread_id),
        &state.locale,
        &state.access_context
    ));
    state.collaboration.navigate(Route::Child("a".into()));
    assert!(!state.collaboration.accept_read(
        stale(&state.thread_id),
        &state.locale,
        &state.access_context
    ));
    let current_generation = state.collaboration.generation;
    let wrong_parent = ReadResult {
        generation: current_generation,
        ..stale("another-parent")
    };
    assert!(
        !state
            .collaboration
            .accept_read(wrong_parent, &state.locale, &state.access_context)
    );
    state.collaboration.navigate(Route::Parent);
    assert!(!state.collaboration.accept_read(
        stale(&state.thread_id),
        &state.locale,
        &state.access_context
    ));
    assert!(!state.collaboration.details.contains_key("b"));
}

#[test]
fn collaboration_refresh_preserves_per_child_scroll_and_tool_disclosure_and_errors_keep_content() {
    let mut state = state();
    show(&mut state, "a");
    let detail = state.collaboration.details.get_mut("a").unwrap();
    detail.ui.conversation_scroll.follow_tail = false;
    detail.ui.conversation_scroll.offset = 3;
    let group_id = detail
        .ui
        .conversation
        .messages
        .iter()
        .find_map(|message| detail.ui.conversation.group(message.id).map(|_| message.id))
        .unwrap();
    detail.ui.toggle_activity((group_id, 0));
    let expanded = detail.ui.conversation.group(group_id).unwrap().expanded;
    show(&mut state, "b");
    state.collaboration.navigate(Route::Child("a".into()));
    let mut fresh = snapshot("a");
    fresh.history.sequence = 11;
    fresh.history.entries.push(E::AssistantMessage {
        content: "Newly committed answer".into(),
        delivered: true,
    });
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: "a".into(),
        generation: state.collaboration.generation,
        result: Ok(fresh),
    };
    assert!(
        state
            .collaboration
            .accept_read(result, &state.locale, &state.access_context)
    );
    let detail = &state.collaboration.details["a"];
    assert_eq!(detail.ui.conversation_scroll.offset, 3);
    assert!(!detail.ui.conversation_scroll.follow_tail);
    assert_eq!(
        detail.ui.conversation.group(group_id).unwrap().expanded,
        expanded
    );
    assert_eq!(detail.sequence, 11);
    let result = ReadResult {
        parent: state.thread_id.clone(),
        id: "a".into(),
        generation: state.collaboration.generation,
        result: Err("fixture read failure".into()),
    };
    state
        .collaboration
        .accept_read(result, &state.locale, &state.access_context);
    assert_eq!(state.collaboration.details["a"].sequence, 11);
    assert_eq!(
        state.collaboration.read_error.as_deref(),
        Some("fixture read failure")
    );
}

#[tokio::test]
async fn collaboration_escape_navigation_does_not_cancel_parent_then_parent_escape_does() {
    let mut state = state();
    state.running = true;
    show(&mut state, "a");
    let cancellation = TurnCancellation::new();
    let active = Arc::new(Mutex::new(Some(cancellation.clone())));
    let (sender, events) = unbounded();
    let mut reader = EventReader::from_stream(events, active);
    reader.update_cancel_route(state.escape_cancels_turn());
    for _ in 0..2 {
        sender
            .unbounded_send(Ok(Event::Key(KeyEvent::new(
                KeyCode::Esc,
                KeyModifiers::NONE,
            ))))
            .unwrap();
        let event = reader.events.next().await.unwrap().unwrap();
        assert!(!cancellation.is_cancelled());
        state.handle_event(event);
        reader.acknowledge(state.escape_cancels_turn());
    }
    assert!(!state.collaboration.is_open());
    sender
        .unbounded_send(Ok(Event::Key(KeyEvent::new(
            KeyCode::Esc,
            KeyModifiers::NONE,
        ))))
        .unwrap();
    reader.events.next().await.unwrap().unwrap();
    assert!(cancellation.is_cancelled());
}

#[test]
fn collaboration_three_locales_and_small_windows_render_list_detail_and_information() {
    for locale in ["en", "zh-Hans", "zh-Hant"] {
        for (width, height) in [(12, 9), (24, 12), (40, 24), (100, 34), (150, 44)] {
            let mut state = state();
            state.locale = LocaleSnapshot::new(locale).unwrap();
            state.collaboration.loaded = true;
            state.collaboration.entries = vec![
                entry("a", ChildViewState::Running),
                entry("b", ChildViewState::Unloaded),
            ];
            state.collaboration.open();
            render(&mut state, width, height);
            show(&mut state, "a");
            render(&mut state, width, height);
            key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
            let buffer = render(&mut state, width, height);
            if width >= 40 {
                assert!(text(&buffer).contains(&state.locale.format(&messages::agents_readonly())));
            }
            assert!(state.collaboration.details["a"].information);
            let detail = &state.collaboration.details["a"];
            assert!(
                detail.ui.conversation.messages[0]
                    .source
                    .contains("fixture-model")
            );
        }
    }
}

#[test]
fn collaboration_search_and_click_target_are_real_ids_and_closed_entries_are_omitted() {
    let mut state = state();
    state.collaboration.loaded = true;
    state.collaboration.entries = vec![
        entry("a", ChildViewState::Idle),
        entry("b", ChildViewState::Unloaded),
        entry("c", ChildViewState::Closed),
    ];
    state.collaboration.open();
    assert_eq!(state.collaboration.filtered().len(), 2);
    state.handle_event(Event::Paste("worker-b".into()));
    render(&mut state, 80, 24);
    assert_eq!(state.collaboration.filtered().len(), 1);
    let area = state.collaboration.rows[0].0;
    state.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: area.x + area.width - 1,
        row: area.y + 1,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(state.collaboration.route == Route::Child("b".into()));
    assert_eq!(state.collaboration.selected_id().as_deref(), Some("b"));
}

#[test]
fn collaboration_keyboard_disclosure_and_back_routes_match_the_visible_controls() {
    let mut state = state();
    show(&mut state, "a");
    render(&mut state, 80, 24);
    key(&mut state, KeyCode::Tab, KeyModifiers::NONE);
    let focus = state.collaboration.details["a"].disclosure_focus.unwrap();
    assert_eq!(focus.1, 0);
    let expanded = state.collaboration.details["a"]
        .ui
        .conversation
        .group(focus.0)
        .unwrap()
        .expanded;
    key(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        state.collaboration.details["a"]
            .ui
            .conversation
            .group(focus.0)
            .unwrap()
            .expanded,
        !expanded
    );
    key(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    key(&mut state, KeyCode::Tab, KeyModifiers::NONE);
    let tool_focus = state.collaboration.details["a"].disclosure_focus.unwrap();
    assert!(tool_focus.1 > 0);
    key(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    let buffer = render(&mut state, 80, 24);
    assert!(text(&buffer).contains("src/main.rs"));
    key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
    render(&mut state, 80, 24);
    key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
    let buffer = render(&mut state, 80, 24);
    assert!(text(&buffer).contains("src/main.rs"));
    let area = state.collaboration.header_back_area;
    state.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: area.x,
        row: area.y,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(state.collaboration.route == Route::List);
    state.collaboration.navigate(Route::Child("a".into()));
    render(&mut state, 80, 24);
    let area = state.collaboration.back_area;
    state.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: area.x,
        row: area.y,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(!state.collaboration.is_open());
}

#[test]
fn collaboration_search_escape_clears_before_leaving_and_list_uses_existing_modal_geometry() {
    let mut state = state();
    state.collaboration.open();
    state.handle_event(Event::Paste("missing".into()));
    render(&mut state, 100, 40);
    assert_eq!(
        state.collaboration.list_area,
        centered_rect(80, 75, Rect::new(0, 0, 100, 40))
    );
    key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.collaboration.route == Route::List);
    assert!(state.collaboration.query.is_empty());
    key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.collaboration.is_open());
}

#[test]
fn collaboration_read_failure_retains_known_identity_and_metadata_without_inventing_history() {
    let mut state = state();
    state.locale = LocaleSnapshot::new("en").unwrap();
    state.collaboration.entries = vec![entry("unread", ChildViewState::Creating)];
    state.collaboration.navigate(Route::Child("unread".into()));
    state.collaboration.read_error = Some("fixture inaccessible log".into());
    let buffer = render(&mut state, 100, 30);
    let visible = text(&buffer);
    assert!(visible.contains("worker-unread"));
    assert!(visible.contains("Creating"));
    assert!(visible.contains("Read only"));
    assert!(!state.collaboration.details["unread"].has_history);
    assert!(
        state.collaboration.details["unread"]
            .ui
            .conversation
            .messages
            .is_empty()
    );
    key(&mut state, KeyCode::Char('i'), KeyModifiers::NONE);
    let buffer = render(&mut state, 100, 30);
    let visible = text(&buffer);
    assert!(visible.contains("fixture-model"));
    assert!(visible.contains("unread"));
    assert!(!state.collaboration.details["unread"].has_history);
}

#[test]
fn collaboration_child_copy_selection_prevents_running_and_terminal_drain_exit_guards() {
    let mut state = state();
    state.running = true;
    show(&mut state, "a");
    render(&mut state, 100, 30);
    let content = state.collaboration.details["a"]
        .ui
        .regions
        .conversation_content();
    for (kind, column) in [
        (MouseEventKind::Down(MouseButton::Left), content.x),
        (MouseEventKind::Drag(MouseButton::Left), content.x + 10),
        (MouseEventKind::Up(MouseButton::Left), content.x + 10),
    ] {
        state.handle_event(Event::Mouse(MouseEvent {
            kind,
            column,
            row: content.y,
            modifiers: KeyModifiers::NONE,
        }));
    }
    assert!(state.collaboration.details["a"].ui.has_copy_selection());
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    // Both outer guards run before foreground dispatch: the running select and its terminal drain.
    for _ in 0..2 {
        assert!(!(is_exit_key(ctrl_c) && !state.has_copy_selection()));
    }
    assert!(matches!(
        state.handle_event(Event::Key(ctrl_c)),
        UiAction::Continue
    ));
    assert!(state.collaboration.details["a"].ui.clipboard_owned());
    assert!(state.collaboration.child_open());
}

#[test]
#[ignore = "exports production TestBackend collaboration cells for independent visual review"]
fn export_collaboration_buffers() {
    let directory = std::path::Path::new(".scratch/collaboration-ui");
    std::fs::create_dir_all(directory).unwrap();
    for locale in ["en", "zh-Hans", "zh-Hant"] {
        for (width, height) in [(40, 24), (100, 34)] {
            for kind in ["list", "detail", "information", "error", "empty"] {
                let mut state = state();
                state.locale = LocaleSnapshot::new(locale).unwrap();
                state.input = "Preserved parent draft @src/main.rs".to_owned().into();
                state.collaboration.loaded = true;
                state.collaboration.entries = vec![
                    entry("a", ChildViewState::Running),
                    entry("b", ChildViewState::Idle),
                    entry("c", ChildViewState::Unloaded),
                    entry("d", ChildViewState::Unavailable),
                ];
                state.collaboration.open();
                if kind == "empty" {
                    state.collaboration.entries.clear();
                }
                if kind == "error" {
                    state.collaboration.error = Some("fixture permission denied".into());
                }
                if kind == "detail" || kind == "information" {
                    show(&mut state, "a");
                    state
                        .collaboration
                        .details
                        .get_mut("a")
                        .unwrap()
                        .information = kind == "information";
                }
                let buffer = render(&mut state, width, height);
                let name = format!("{kind}-{locale}-{width}");
                std::fs::write(
                    directory.join(format!("{name}.txt")),
                    (0..height)
                        .map(|y| {
                            (0..width)
                                .map(|x| buffer[(x, y)].symbol())
                                .collect::<String>()
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
                .unwrap();
                let rgb = |color: ratatui::style::Color, fallback: &str| match color {
                    ratatui::style::Color::Rgb(r, g, b) => format!("rgb({r},{g},{b})"),
                    _ => fallback.into(),
                };
                let mut svg = format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\"><rect width=\"100%\" height=\"100%\" fill=\"#0c0c0c\"/>",
                    width * 10,
                    height * 20
                );
                for y in 0..height {
                    for x in 0..width {
                        let cell = &buffer[(x, y)];
                        svg.push_str(&format!(
                            "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"20\" fill=\"{}\"/>",
                            x * 10,
                            y * 20,
                            rgb(cell.bg, "#0c0c0c")
                        ));
                    }
                }
                for y in 0..height {
                    let mut x = 0;
                    while x < width {
                        let cell = &buffer[(x, y)];
                        let columns = cell.symbol().width().max(1) as u16;
                        if !cell.symbol().trim().is_empty() {
                            svg.push_str(&format!("<text x=\"{}\" y=\"{}\" textLength=\"{}\" lengthAdjust=\"spacingAndGlyphs\" font-family=\"Consolas,Microsoft YaHei,monospace\" font-size=\"16\" fill=\"{}\">{}</text>",x*10,y*20+16,columns*10,rgb(cell.fg,"#d6dfe7"),cell.symbol().replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;")));
                        }
                        x += columns;
                    }
                }
                svg.push_str("</svg>");
                std::fs::write(directory.join(format!("{name}.svg")), svg).unwrap();
            }
        }
    }
}
