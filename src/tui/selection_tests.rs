use super::*;
use ratatui::backend::TestBackend;
use std::sync::mpsc;

fn state() -> TuiState {
    TuiState::new(super::super::tests::metadata())
}
fn render(state: &mut TuiState, width: u16) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, 40)).unwrap();
    terminal.draw(|frame| draw(frame, state)).unwrap();
    terminal.backend().buffer().clone()
}
fn mouse(state: &mut TuiState, kind: MouseEventKind, x: u16, y: u16) {
    assert!(matches!(
        state.handle_event(Event::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })),
        UiAction::Continue
    ));
}
fn key(state: &mut TuiState, code: KeyCode, modifiers: KeyModifiers) -> UiAction {
    state.handle_event(Event::Key(KeyEvent::new(code, modifiers)))
}
fn drag_input(state: &mut TuiState) {
    let body = state.input_body;
    let last = state.input.rows(body.width as usize).len() - 1;
    state.input.viewport_row = 0;
    mouse(
        state,
        MouseEventKind::Down(MouseButton::Left),
        body.x,
        body.y,
    );
    mouse(
        state,
        MouseEventKind::Drag(MouseButton::Left),
        body.right() - 1,
        body.y + last as u16,
    );
    mouse(
        state,
        MouseEventKind::Up(MouseButton::Left),
        body.right() - 1,
        body.y + last as u16,
    );
}
fn drain_copy(state: &mut TuiState, worker: &mut clipboard::ClipboardWorker) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while state.selection.pending.is_some() || state.selection.request.is_some() {
        state.service_clipboard(worker);
        assert!(Instant::now() < deadline, "copy did not settle");
        std::thread::yield_now();
    }
}
fn request_text(state: &TuiState) -> &str {
    match &state.selection.request.as_ref().expect("copy queued").0 {
        clipboard::Operation::Write(text) => text,
        clipboard::Operation::Read => panic!("expected copy request"),
    }
}

#[test]
fn folded_paste_click_expands_but_drag_copies_complete_body() {
    let text = "首行\n\t缩进\n末尾\n";
    let mut state = state();
    state.handle_event(Event::Paste(text.into()));
    let buffer = render(&mut state, 90);
    assert!(state.input.has_pastes());
    assert_eq!(state.input.expanded_text(), text);
    let display = buffer
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(display.contains("Alt+Enter"));
    let body = state.input_body;
    // Click near the right half of the label (hit-testing must not snap past it).
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        body.x + 12,
        body.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Up(MouseButton::Left),
        body.x + 12,
        body.y,
    );
    assert!(!state.input.has_pastes());
    assert_eq!(state.input.text, text);
    let buffer = render(&mut state, 90);
    let visible = buffer
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(visible.contains("    缩"), "{visible}");
    state.input = "\t中".to_owned().into();
    state.input.begin_selection(0, 1);
    state.input.extend_selection("\t中".len());
    let selected = render(&mut state, 90);
    let body = state.input_body;
    for x in 0..5 {
        assert_eq!(
            selected[(body.x + x, body.y)].bg,
            theme::SELECTION,
            "selected column {x}"
        );
    }

    state.input.clear();
    state.handle_event(Event::Paste(text.into()));
    render(&mut state, 90);
    drag_input(&mut state);
    assert!(state.input.has_pastes(), "drag selects rather than expands");
    key(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(request_text(&state), text);
    key(&mut state, KeyCode::Delete, KeyModifiers::NONE);
    assert!(state.input.text.is_empty());
    assert_eq!(state.input.expanded_text(), "");
}

#[test]
fn ctrl_v_queues_one_atomic_clipboard_paste_with_leading_newline() {
    let mut state = state();
    state.input = "draft:".to_owned().into();
    render(&mut state, 70);
    for _ in 0..2 {
        assert!(matches!(
            key(&mut state, KeyCode::Char('v'), KeyModifiers::CONTROL),
            UiAction::Continue
        ));
    }
    assert!(matches!(
        state.selection.request.as_ref().map(|request| &request.0),
        Some(clipboard::Operation::Read)
    ));
    let mut worker = clipboard::ClipboardWorker::with_operations_backend(|operation| {
        assert!(matches!(operation, clipboard::Operation::Read));
        Ok(Some("\r\n两部分都处理好了：\r\n第二行\n第三行".to_owned()))
    });
    drain_copy(&mut state, &mut worker);
    assert_eq!(
        state.input.expanded_text(),
        "draft:\n两部分都处理好了：\n第二行\n第三行"
    );
    assert!(state.submitted_draft.is_none());
}

#[test]
fn ctrl_v_replaces_selected_input_and_explicit_paste_invalidates_old_read() {
    let mut state = state();
    state.input = "replace me".to_owned().into();
    render(&mut state, 70);
    drag_input(&mut state);
    key(&mut state, KeyCode::Char('v'), KeyModifiers::CONTROL);
    let mut worker =
        clipboard::ClipboardWorker::with_operations_backend(|_| Ok(Some("新\n内容".into())));
    drain_copy(&mut state, &mut worker);
    assert_eq!(state.input.text, "新\n内容");
    key(&mut state, KeyCode::Char('v'), KeyModifiers::CONTROL);
    state.handle_event(Event::Paste("\n整段".into()));
    drain_copy(&mut state, &mut worker);
    assert_eq!(
        state.input.text, "新\n内容\n整段",
        "late clipboard must not duplicate a newer explicit paste"
    );
}

#[test]
fn ctrl_v_only_reads_for_real_shortcut_and_respects_modal_and_running_boundaries() {
    let mut state = state();
    render(&mut state, 70);
    state.handle_event(Event::Paste("v\n中文".into()));
    assert!(state.selection.request.is_none());
    state.running = true;
    key(&mut state, KeyCode::Char('v'), KeyModifiers::CONTROL);
    assert!(state.selection.request.is_none());
    state.delivery.steering_enabled = true;
    key(&mut state, KeyCode::Char('v'), KeyModifiers::CONTROL);
    assert!(state.selection.request.is_some());
    state.selection.request = None;
    state.open_sessions(Vec::new());
    key(&mut state, KeyCode::Char('v'), KeyModifiers::CONTROL);
    assert!(state.selection.request.is_none());
}

#[test]
fn input_mouse_selection_uses_drawn_geometry_and_copies_plain_multiline_text() {
    let mut state = state();
    let text = "\u{4e2d}\u{6587} alpha\nsecond \u{1f469}\u{200d}\u{1f4bb}";
    state.handle_event(Event::Paste(text.into()));
    render(&mut state, 70);
    assert!(state.input_body.height >= 2);
    drag_input(&mut state);
    assert_eq!(state.input.selected_text().as_deref(), Some(text));
    let buffer = render(&mut state, 70);
    assert_eq!(
        buffer[(state.input_body.x, state.input_body.y)].bg,
        theme::SELECTION
    );
    assert!(matches!(
        key(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL),
        UiAction::Continue
    ));
    assert_eq!(request_text(&state), text);
    let (sent, received) = mpsc::sync_channel(1);
    let mut worker = clipboard::ClipboardWorker::with_backend(move |text| {
        sent.send(text).unwrap();
        Ok(())
    });
    drain_copy(&mut state, &mut worker);
    assert_eq!(received.recv_timeout(Duration::from_secs(1)).unwrap(), text);
    assert_eq!(state.input.text, text);
    assert!(state.input.selection_range().is_none());
}

#[test]
fn right_click_copy_failure_preserves_draft_and_selection() {
    let mut state = state();
    state.handle_event(Event::Paste("draft text".into()));
    render(&mut state, 70);
    drag_input(&mut state);
    let range = state.input.selection_range();
    let body = state.input_body;
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Right),
        body.x,
        body.y,
    );
    assert_eq!(request_text(&state), "draft text");
    let mut worker =
        clipboard::ClipboardWorker::with_backend(|_| Err(clipboard::CopyError::Unavailable));
    drain_copy(&mut state, &mut worker);
    assert_eq!(state.input.text, "draft text");
    assert_eq!(state.input.selection_range(), range);
}

#[test]
fn delayed_copy_success_does_not_clear_a_new_input_selection() {
    let mut state = state();
    state.handle_event(Event::Paste("first second".into()));
    render(&mut state, 70);
    drag_input(&mut state);
    key(&mut state, KeyCode::Insert, KeyModifiers::CONTROL);
    let (started, observed) = mpsc::sync_channel(1);
    let (release, gate) = mpsc::sync_channel(1);
    let mut worker = clipboard::ClipboardWorker::with_backend(move |_| {
        started.send(()).unwrap();
        gate.recv().unwrap();
        Ok(())
    });
    state.service_clipboard(&mut worker);
    observed.recv_timeout(Duration::from_secs(1)).unwrap();
    let body = state.input_body;
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        body.x + 6,
        body.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        body.x + 12,
        body.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Up(MouseButton::Left),
        body.x + 12,
        body.y,
    );
    assert_eq!(state.input.selected_text().as_deref(), Some("second"));
    release.send(()).unwrap();
    drain_copy(&mut state, &mut worker);
    assert_eq!(state.input.selected_text().as_deref(), Some("second"));
}

#[test]
fn delayed_copy_success_does_not_clear_reselected_identical_input_range() {
    let mut state = state();
    state.handle_event(Event::Paste("first second".into()));
    render(&mut state, 70);
    drag_input(&mut state);
    key(&mut state, KeyCode::Insert, KeyModifiers::CONTROL);
    let (started, observed) = mpsc::sync_channel(1);
    let (release, gate) = mpsc::sync_channel(1);
    let mut worker = clipboard::ClipboardWorker::with_backend(move |_| {
        started.send(()).unwrap();
        gate.recv().unwrap();
        Ok(())
    });
    state.service_clipboard(&mut worker);
    observed.recv_timeout(Duration::from_secs(1)).unwrap();
    state.selection.last_click = None;
    drag_input(&mut state);
    assert_eq!(state.input.selected_text().as_deref(), Some("first second"));
    release.send(()).unwrap();
    drain_copy(&mut state, &mut worker);
    assert_eq!(state.input.selected_text().as_deref(), Some("first second"));
}

#[test]
fn ctrl_c_exit_and_running_escape_keep_existing_semantics_without_selection() {
    let mut state = state();
    assert!(matches!(
        key(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL),
        UiAction::Exit
    ));
    state.begin_turn("question".into());
    assert!(matches!(
        key(&mut state, KeyCode::Esc, KeyModifiers::NONE),
        UiAction::Continue
    ));
    assert!(matches!(
        key(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL),
        UiAction::Exit
    ));
    assert!(state.selection.request.is_none());
}

fn select_conversation_text(state: &mut TuiState) {
    let doc = CopyDocument::new(&state.conversation_layout.lines);
    let first = doc.rows.iter().position(|cells| !cells.is_empty()).unwrap();
    let last = doc
        .rows
        .iter()
        .rposition(|cells| !cells.is_empty())
        .unwrap();
    let area = state.regions.conversation_content();
    let x = area.x + doc.rows[first][0].0;
    let y = area.y + (first - state.conversation_scroll.offset) as u16;
    mouse(state, MouseEventKind::Down(MouseButton::Left), x, y);
    let y = area.y + (last - state.conversation_scroll.offset) as u16;
    mouse(
        state,
        MouseEventKind::Drag(MouseButton::Left),
        area.right() - 1,
        y,
    );
    mouse(
        state,
        MouseEventKind::Up(MouseButton::Left),
        area.right() - 1,
        y,
    );
}

#[test]
fn markdown_copy_omits_soft_wraps_and_freezes_streaming_text_across_resize() {
    let mut state = state();
    let plain = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
    let body = format!("**{plain}**");
    let id = state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        &body,
        DeliveryState::Delivered,
    );
    render(&mut state, 36);
    assert!(
        CopyDocument::new(&state.conversation_layout.lines)
            .rows
            .iter()
            .filter(|cells| !cells.is_empty())
            .count()
            > 1
    );
    select_conversation_text(&mut state);
    assert!(state.selection_snapshot.is_some());
    state
        .conversation
        .replace_body(id, "new streamed content", DeliveryState::Delivered);
    state.handle_event(Event::Resize(70, 40));
    render(&mut state, 70);
    key(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(request_text(&state), plain);
}

#[test]
fn tool_summary_drag_selects_but_stationary_click_toggles_disclosure() {
    let mut state = state();
    state.begin_turn("question".into());
    let id = state.active_group.unwrap();
    state.conversation.group_mut(id).unwrap().add_tool(1).status = ToolStatus::Success;
    state.conversation.tools.insert(
        (state.session_id.clone(), 1),
        ToolDetail {
            tool_name: "read_file".into(),
            arguments: Some("{\"path\":\"sample.rs\"}".into()),
            output: Some("contents".into()),
            approval: None,
            is_error: false,
            ..ToolDetail::default()
        },
    );
    render(&mut state, 80);
    let area = state.regions.conversation_content();
    let (row, line) = state
        .conversation_layout
        .lines
        .iter()
        .enumerate()
        .find(|(_, line)| {
            line.position.entry == id && line.position.part > 0 && line.position.field == 0
        })
        .unwrap();
    let target = (line.position.entry, line.position.part);
    let doc = CopyDocument::new(&state.conversation_layout.lines);
    let x = area.x + doc.rows[row][0].0;
    let y = area.y + (row - state.conversation_scroll.offset) as u16;
    assert!(!tool_expanded(&state, target));
    mouse(&mut state, MouseEventKind::Down(MouseButton::Left), x, y);
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        x + 5,
        y,
    );
    mouse(&mut state, MouseEventKind::Up(MouseButton::Left), x + 5, y);
    assert!(!tool_expanded(&state, target));
    state.selection.last_click = None;
    mouse(&mut state, MouseEventKind::Down(MouseButton::Left), x, y);
    mouse(&mut state, MouseEventKind::Up(MouseButton::Left), x, y);
    assert!(tool_expanded(&state, target));
    state.selection.last_click = None;
    mouse(&mut state, MouseEventKind::Down(MouseButton::Left), x, y);
    mouse(&mut state, MouseEventKind::ScrollDown, x, y);
    mouse(&mut state, MouseEventKind::Up(MouseButton::Left), x, y);
    assert!(
        tool_expanded(&state, target),
        "wheel gesture must not toggle tool"
    );
}

fn tool_expanded(state: &TuiState, target: (usize, usize)) -> bool {
    let node = state
        .conversation
        .group(target.0)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id + 1 == target.1)
        .unwrap();
    match &node.content {
        ActivityNode::Tool(tool) => tool.expanded,
        _ => panic!("expected tool"),
    }
}

#[test]
fn switching_from_readonly_to_conversation_copies_the_new_surface() {
    let mut state = state();
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "conversation text",
        DeliveryState::Delivered,
    );
    render(&mut state, 80);
    let area = Rect::new(0, 0, 20, 1);
    state.register_readonly_surface("test-detail", area, "other detail text", 0);
    mouse(&mut state, MouseEventKind::Down(MouseButton::Left), 0, 0);
    mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 10, 0);
    mouse(&mut state, MouseEventKind::Up(MouseButton::Left), 10, 0);
    assert!(state.selection.surface.is_some());
    select_conversation_text(&mut state);
    assert!(state.selection.surface.is_none());
    key(&mut state, KeyCode::Insert, KeyModifiers::CONTROL);
    assert_eq!(request_text(&state), "conversation text");
}

#[test]
fn focus_loss_cancels_empty_conversation_gesture_but_preserves_real_selection() {
    let mut state = state();
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "conversation text",
        DeliveryState::Delivered,
    );
    render(&mut state, 80);
    let area = state.regions.conversation_content();
    assert!(state.conversation_scroll.follow_tail);
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        area.x,
        area.y,
    );
    assert!(state.selection_snapshot.is_some());
    state.handle_event(Event::FocusLost);
    assert!(state.selection_snapshot.is_none());
    assert!(state.conversation_scroll.follow_tail);
    mouse(
        &mut state,
        MouseEventKind::Up(MouseButton::Left),
        area.x,
        area.y,
    );
    select_conversation_text(&mut state);
    state.handle_event(Event::FocusLost);
    assert!(state.selection_snapshot.is_some());
    assert!(state.has_copy_selection());
}

#[test]
fn accepted_input_paste_releases_read_selection_but_rejected_paste_does_not() {
    let mut state = state();
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "conversation text",
        DeliveryState::Delivered,
    );
    render(&mut state, 80);
    select_conversation_text(&mut state);
    state.running = true;
    state.delivery.steering_enabled = false;
    state.handle_event(Event::Paste("rejected".into()));
    assert!(state.selection_snapshot.is_some());
    assert!(state.input.text.is_empty());
    state.running = false;
    let generation = state.selection.generation;
    state.handle_event(Event::Paste("draft".into()));
    assert_eq!(state.input.text, "draft");
    assert!(state.selection_snapshot.is_none());
    assert!(!state.has_copy_selection());
    assert_ne!(state.selection.generation, generation);
}

#[test]
fn unchanged_draw_reuses_copy_document_and_resize_preserves_copy() {
    let mut state = state();
    let text = "alpha beta gamma delta epsilon zeta eta theta";
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        text,
        DeliveryState::Delivered,
    );
    render(&mut state, 80);
    let cached = state.conversation_layout.copy_document.text.as_ptr();
    render(&mut state, 80);
    assert_eq!(
        cached,
        state.conversation_layout.copy_document.text.as_ptr()
    );
    select_conversation_text(&mut state);
    render(&mut state, 30);
    key(&mut state, KeyCode::Insert, KeyModifiers::CONTROL);
    assert_eq!(request_text(&state), text);
}

#[test]
fn restoring_saved_view_discards_copy_owner_but_keeps_draft() {
    let mut old = state();
    old.handle_event(Event::Paste("draft".into()));
    render(&mut old, 80);
    drag_input(&mut old);
    key(&mut old, KeyCode::Insert, KeyModifiers::CONTROL);
    let (_, owner) = old.selection.request.take().unwrap();
    old.selection.pending = Some((42, owner));
    let mut preferences = TuiPreferences::default();
    preferences.model_switch_view = Some(Box::new(old));
    let restored = TuiState::with_preferences(super::super::tests::metadata(), &mut preferences);
    assert_eq!(restored.input.text, "draft");
    assert!(restored.selection.pending.is_none());
    assert!(restored.selection.request.is_none());
    assert!(restored.input.selection_range().is_none());
}

#[test]
fn stationary_edge_drag_scrolls_conversation_and_stops_on_release() {
    let mut state = state();
    let text = (0..150)
        .map(|n| format!("line {n}\n\n"))
        .collect::<String>();
    state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        &text,
        DeliveryState::Delivered,
    );
    render(&mut state, 80);
    state.conversation_scroll.jump_to_start();
    render(&mut state, 80);
    let area = state.regions.conversation_content();
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        area.x + 3,
        area.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        area.x + 8,
        area.bottom(),
    );
    let before = state.conversation_scroll.offset;
    for _ in 0..4 {
        assert!(state.advance_selection_scroll());
        render(&mut state, 80);
    }
    assert_eq!(state.conversation_scroll.offset, before + 4);
    assert!(state.has_copy_selection());
    mouse(
        &mut state,
        MouseEventKind::Up(MouseButton::Left),
        area.x + 8,
        area.bottom(),
    );
    assert!(!state.selection_autoscroll_active());
    assert!(!state.advance_selection_scroll());
}

#[test]
fn stationary_edge_drag_scrolls_input_without_changing_draft() {
    let mut state = state();
    let text = (0..30).map(|n| format!("line {n}\n")).collect::<String>();
    state.input.insert(&text);
    state.input.cursor_byte = 0;
    render(&mut state, 80);
    let area = state.input_body;
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        area.x,
        area.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        area.x + 6,
        area.bottom(),
    );
    render(&mut state, 80);
    let before = state.input.viewport_row;
    for _ in 0..4 {
        assert!(state.advance_selection_scroll());
        render(&mut state, 80);
    }
    assert!(state.input.viewport_row > before);
    assert_eq!(state.input.text, text);
    state.handle_event(Event::FocusLost);
    assert!(!state.selection_autoscroll_active());
}

fn right_click(state: &mut TuiState) {
    let body = state.input_body;
    mouse(
        state,
        MouseEventKind::Down(MouseButton::Right),
        body.x,
        body.y,
    );
}

#[test]
fn right_click_pastes_at_existing_cursor_using_normal_paste_without_submit() {
    let mut state = state();
    state.input.insert("before after");
    state.input.cursor_byte = 7;
    render(&mut state, 80);
    right_click(&mut state);
    right_click(&mut state);
    assert!(matches!(
        state.selection.request.as_ref().unwrap().0,
        clipboard::Operation::Read
    ));
    let mut worker = clipboard::ClipboardWorker::with_operations_backend(|operation| {
        assert!(matches!(operation, clipboard::Operation::Read));
        Ok(Some(
            "\u{4e2d}\u{1f469}\u{200d}\u{1f4bb}\r\n\tnew\u{1b}".into(),
        ))
    });
    drain_copy(&mut state, &mut worker);
    assert_eq!(
        state.input.text,
        "before \u{4e2d}\u{1f469}\u{200d}\u{1f4bb}\n\tnewafter"
    );
    assert!(!state.running);
    assert!(state.conversation.messages.is_empty());
    assert!(state.public_feedback().is_empty());
}

#[test]
fn right_click_read_failure_or_empty_clipboard_preserves_draft() {
    for result in [
        Err(clipboard::CopyError::Unavailable),
        Ok(Some(String::new())),
    ] {
        let mut state = state();
        state.input.insert("draft");
        render(&mut state, 80);
        right_click(&mut state);
        let mut worker =
            clipboard::ClipboardWorker::with_operations_backend(move |_| result.clone());
        drain_copy(&mut state, &mut worker);
        assert_eq!(state.input.text, "draft");
        assert!(state.public_feedback().is_empty());
    }
}

#[test]
fn delayed_right_click_paste_is_discarded_after_edit_cursor_roundtrip_or_focus_loss() {
    for change in 0..3 {
        let mut state = state();
        state.input.insert("draft");
        render(&mut state, 80);
        right_click(&mut state);
        let (started, observed) = mpsc::sync_channel(1);
        let (release, gate) = mpsc::sync_channel(1);
        let mut worker = clipboard::ClipboardWorker::with_operations_backend(move |_| {
            started.send(()).unwrap();
            gate.recv().unwrap();
            Ok(Some("late".into()))
        });
        state.service_clipboard(&mut worker);
        observed.recv_timeout(Duration::from_secs(2)).unwrap();
        match change {
            0 => {
                key(&mut state, KeyCode::Char('x'), KeyModifiers::NONE);
                key(&mut state, KeyCode::Backspace, KeyModifiers::NONE);
            }
            1 => {
                key(&mut state, KeyCode::Left, KeyModifiers::NONE);
                key(&mut state, KeyCode::Right, KeyModifiers::NONE);
            }
            _ => {
                state.handle_event(Event::FocusLost);
            }
        }
        release.send(()).unwrap();
        drain_copy(&mut state, &mut worker);
        assert_eq!(state.input.text, "draft");
    }
}

#[test]
fn right_click_paste_respects_running_composer_and_modal_boundaries() {
    let mut state = state();
    render(&mut state, 80);
    state.running = true;
    state.delivery.steering_enabled = false;
    right_click(&mut state);
    assert!(state.selection.request.is_none());
    state.delivery.steering_enabled = true;
    right_click(&mut state);
    assert!(state.selection.request.is_some());
    state.reset_selection_for_view();
    state.running = false;
    state.open_model_popup(None);
    right_click(&mut state);
    assert!(state.selection.request.is_none());
}

#[path = "../../tests/fixtures/mcp/http.rs"]
#[allow(dead_code)]
mod image_wire_peer;

fn clipboard_image() -> clew::user_image::PreparedUserImage {
    clew::user_image::PreparedUserImage::prepare_rgba(3, 2, [0u8, 55, 210, 255].repeat(6)).unwrap()
}

fn paste_fixture_image(state: &mut TuiState) {
    render(state, 70);
    let mut worker = clipboard::ClipboardWorker::with_content_backend(|operation| {
        assert_eq!(operation, clipboard::Operation::Read);
        Ok(Some(clipboard::ClipboardContent::Image(clipboard_image())))
    });
    key(state, KeyCode::Char('v'), KeyModifiers::CONTROL);
    drain_copy(state, &mut worker);
}

#[tokio::test]
async fn ctrl_v_image_compose_and_send_through_real_responses_wire() {
    use clew::{
        Agent, AgentLimits, ConfiguredModel, ConfiguredModelConfig, ImageInputFormats,
        JsonlThreadStore, ModelAuth, ModelProtocol, RepositoryBinding, SessionIdentity,
        ToolRegistry, TurnCancellation,
    };
    use serde_json::json;

    let mut state = state();
    state.user_images_supported = Some(true);
    state.input = "看这个".to_owned().into();
    paste_fixture_image(&mut state);
    let visible = render(&mut state, 70)
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(visible.replace(' ', "").contains("图片3×2"), "{visible}");
    assert_eq!(state.input.expanded_text(), "看这个");
    // Atomic navigation/backspace removes the attached preview, not text.
    key(&mut state, KeyCode::Backspace, KeyModifiers::NONE);
    assert!(!state.input.has_images());
    assert_eq!(state.input.expanded_text(), "看这个");
    paste_fixture_image(&mut state);

    let UiAction::Submit(question) = key(&mut state, KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("valid input not submitted")
    };
    let input = state.new_submitted_input(question).unwrap();
    assert_eq!(input.content(), "看这个");
    assert_eq!(input.images()[0], clipboard_image());

    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let repository = RepositoryBinding::new(repo).unwrap();
    let peer = image_wire_peer::Server::listen(|_| {
        image_wire_peer::Reply::sse(format!(
            "data: {}\n\n",
            json!({"type":"response.completed","response":{"id":"fixture","status":"completed",
                "output":[{"type":"message","id":"item","role":"assistant","status":"completed",
                    "content":[{"type":"output_text","text":"Fixture accepted.","annotations":[]}]}]
            }})
        ))
    })
    .await;
    let transport = ConfiguredModelConfig::new(
        "synthetic-image",
        peer.url("/v1"),
        ModelAuth::None,
        Duration::from_secs(3),
        Duration::from_secs(3),
        128,
        json!({}),
    )
    .unwrap()
    .with_protocol(ModelProtocol::Responses)
    .with_image_input(Some(ImageInputFormats {
        png: true,
        jpeg: true,
    }));
    let log = temp.path().join("thread.jsonl");
    let mut agent = Agent::with_tool_executor(
        ConfiguredModel::new(transport),
        ToolRegistry::new(repository.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("image-fixture", "writer").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::create(&log, "image-fixture", &repository).unwrap())
    .unwrap();
    agent
        .run_turn_with_steering(input, &TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(peer.requests().len(), 1);
    let request = peer.requests().remove(0);
    let user = request.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["role"] == "user")
        .unwrap();
    let content = user["content"].as_array().unwrap();
    assert_eq!(content[0]["text"], "看这个");
    assert_eq!(content[1]["type"], "input_image");
    assert!(
        content[1]["image_url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    drop(agent);
    let reopened = JsonlThreadStore::open(&log).unwrap();
    assert_eq!(reopened.thread_id(), "image-fixture");
    let image = JsonlThreadStore::read_image_attachment(
        &log,
        &repository,
        "image-fixture",
        &clipboard_image().reference().id,
    )
    .unwrap();
    assert_eq!(image.reference(), clipboard_image().reference());
}

#[test]
fn clipboard_image_rechecks_model_and_late_reads_and_accepts_pure_image() {
    let mut state = state();
    state.user_images_supported = Some(false);
    state.input = "keep this text".to_owned().into();
    paste_fixture_image(&mut state);
    assert_eq!(state.input.expanded_text(), "keep this text");
    assert!(!state.input.has_images());
    let frame = render(&mut state, 70)
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(
        frame.replace(' ', "").contains("当前模型不接收图片"),
        "{frame}"
    );
    state.input.clear();
    state.user_images_supported = Some(true);
    let mut worker = clipboard::ClipboardWorker::with_content_backend(|_| {
        Ok(Some(clipboard::ClipboardContent::Image(clipboard_image())))
    });
    key(&mut state, KeyCode::Char('v'), KeyModifiers::CONTROL);
    state.service_clipboard(&mut worker);
    state.handle_event(Event::FocusLost);
    drain_copy(&mut state, &mut worker);
    assert!(!state.input.has_images());
    paste_fixture_image(&mut state);
    let UiAction::Submit(text) = key(&mut state, KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("pure image not submitted")
    };
    let input = state.new_submitted_input(text).unwrap();
    assert_eq!(input.content(), "");
    assert_eq!(input.images().len(), 1);
    state.restore_submitted_draft(String::new());
    assert_eq!(state.input.images().len(), 1);
    state.user_images_supported = Some(false);
    assert!(matches!(
        key(&mut state, KeyCode::Enter, KeyModifiers::NONE),
        UiAction::Continue
    ));
    assert_eq!(
        state.input.images().len(),
        1,
        "send cannot silently strip an already-attached image"
    );
}

#[test]
fn pure_image_queue_and_failed_delivery_recover_without_using_text_as_presence() {
    let mut state = state();
    state.running = true;
    state.delivery.steering_enabled = true;
    paste_fixture_image(&mut state);
    assert!(matches!(
        key(&mut state, KeyCode::Tab, KeyModifiers::NONE),
        UiAction::Continue
    ));
    let queued = state
        .delivery
        .pending_inputs
        .queued()
        .front()
        .unwrap()
        .input()
        .unwrap();
    assert_eq!(queued.content(), "");
    assert_eq!(queued.images()[0], clipboard_image());
    assert!(!state.input.has_images());
    state.restore_queue_draft();
    assert_eq!(state.input.images()[0], clipboard_image());
    assert!(state.delivery.pending_inputs.queued().is_empty());
}

#[test]
fn cancelled_image_steers_never_strip_or_overflow_attachments() {
    for counts in [[1, 2], [4, 1]] {
        let mut state = state();
        state.begin_turn("active".into());
        state.delivery.steering_enabled = true;
        let image = clipboard_image();
        for count in counts {
            let input = state
                .delivery
                .pending_inputs
                .create_attached(String::new(), vec![image.clone(); count])
                .unwrap();
            state
                .delivery
                .pending_inputs
                .register_pending(input.clone(), 1);
            state.delivery.pending_inputs.mark_steer(input.id());
        }
        state.finish_input_delivery(&Err(TurnError::Cancelled));
        if counts == [1, 2] {
            let merged = state.delivery.scheduled_starts.front().unwrap();
            assert_eq!(merged.images(), vec![image; 3]);
            assert_eq!(merged.content().trim(), "");
        } else {
            assert!(state.delivery.scheduled_starts.is_empty());
            state.recover_rejected_draft();
            assert_eq!(state.input.images(), vec![image; 5]);
            assert!(matches!(
                key(&mut state, KeyCode::Enter, KeyModifiers::NONE),
                UiAction::Continue
            ));
            assert_eq!(state.input.images().len(), 5);
        }
    }
}

#[test]
#[ignore = "offline cross-screen full-history copy regression; run release explicitly"]
fn large_history_cross_screen_selection_copies_entire_history() {
    for turns in [500, 5_000, 10_000] {
        let mut state = TuiState::new(super::super::performance_tests::restored_metadata(turns));
        render(&mut state, 120);
        state.conversation_scroll.jump_to_start();
        render(&mut state, 120);
        let doc = &state.conversation_layout.copy_document;
        // Use the actual top viewport: source-anchor resolution may start at a
        // recovery notice's body rather than its decorative role heading.
        let first = doc
            .rows
            .iter()
            .enumerate()
            .skip(state.conversation_scroll.offset)
            .find_map(|(index, row)| (!row.is_empty()).then_some(index))
            .unwrap();
        let last = doc.rows.iter().rposition(|row| !row.is_empty()).unwrap();
        let expected =
            doc.text[doc.rows[first][0].1.start..doc.rows[last].last().unwrap().1.end].to_owned();
        let area = state.regions.conversation_content();
        let x = area.x + doc.rows[first][0].0;
        let y = area.y + (first - state.conversation_scroll.offset) as u16;
        mouse(&mut state, MouseEventKind::Down(MouseButton::Left), x, y);
        assert!(state.selection_snapshot.is_some());
        state.conversation_scroll.jump_to_end();
        render(&mut state, 120);
        let area = state.regions.conversation_content();
        let row = area.y + (last - state.conversation_scroll.offset) as u16;
        mouse(
            &mut state,
            MouseEventKind::Drag(MouseButton::Left),
            area.right() - 1,
            row,
        );
        mouse(
            &mut state,
            MouseEventKind::Up(MouseButton::Left),
            area.right() - 1,
            row,
        );
        assert!(state.has_copy_selection());
        // Selection is a source-byte range, not a viewport or row-count limit.
        for width in [80, 160, 120] {
            render(&mut state, width);
            state.selection.request = None;
            key(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL);
            assert_eq!(request_text(&state), expected);
        }
        assert!(expected.contains("研究问题 0"));
        assert!(expected.contains(&format!("ENDMARKER{}", turns - 1)));
        println!("cross-screen full copy + resize: {turns} turns");
    }
}
