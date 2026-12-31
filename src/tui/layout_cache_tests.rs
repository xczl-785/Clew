//! Same display facts must survive incremental updates and forced full reflow.
use super::*;
use ratatui::backend::TestBackend;

fn draw_at(state: &mut TuiState, width: u16) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
    terminal.draw(|frame| draw(frame, state)).unwrap();
    terminal.backend().buffer().clone()
}

pub(super) fn assert_full_reflow_equivalent(state: &mut TuiState, width: u16) {
    let buffer = draw_at(state, width);
    let lines = state.conversation_layout.lines.clone();
    let text = state.conversation_layout.copy_document.text.clone();
    let rows = state.conversation_layout.copy_document.rows.clone();
    let bounds = state.conversation_layout.copy_document.bounds.clone();
    let animation = state.conversation_layout.animation_rows.clone();
    let messages = state
        .conversation_layout
        .messages
        .iter()
        .map(|m| (m.id, m.revision, m.start_row, m.end_row))
        .collect::<Vec<_>>();
    let anchor = state.conversation_layout.anchor;
    let offset = state.conversation_scroll.offset;
    let unread = state.conversation_unread;
    state.conversation_layout.width = 0;
    assert_eq!(draw_at(state, width), buffer);
    assert_eq!(state.conversation_layout.copy_document.text, text);
    assert_eq!(state.conversation_layout.copy_document.rows, rows);
    assert_eq!(state.conversation_layout.copy_document.bounds, bounds);
    assert_eq!(state.conversation_layout.animation_rows, animation);
    assert_eq!(
        state
            .conversation_layout
            .messages
            .iter()
            .map(|m| (m.id, m.revision, m.start_row, m.end_row))
            .collect::<Vec<_>>(),
        messages
    );
    assert_eq!(state.conversation_layout.anchor, anchor);
    assert_eq!(state.conversation_scroll.offset, offset);
    assert_eq!(state.conversation_unread, unread);
    assert_eq!(state.conversation_layout.lines.len(), lines.len());
    for (actual, expected) in state.conversation_layout.lines.iter().zip(&lines) {
        assert_eq!(actual.position, expected.position);
        assert_eq!(actual.text, expected.text);
        assert_eq!(actual.spans, expected.spans);
        assert_eq!(actual.copy.text, expected.copy.text);
        assert_eq!(actual.copy.cells, expected.copy.cells);
        assert_eq!(actual.copy.joined, expected.copy.joined);
        assert_eq!(actual.copy.present, expected.copy.present);
        assert_eq!(
            actual.copy.table.as_ref().map(|t| (&t.row, &t.columns)),
            expected.copy.table.as_ref().map(|t| (&t.row, &t.columns)),
        );
        assert_eq!(actual.decoration.inset, expected.decoration.inset);
        assert_eq!(actual.decoration.marker, expected.decoration.marker);
        assert_eq!(actual.decoration.background, expected.decoration.background);
        assert!(actual.presentation == expected.presentation);
        assert_eq!(actual.is_header, expected.is_header);
    }
}

#[test]
fn appending_and_streaming_keep_unchanged_prefix_layout_allocations() {
    let mut state = TuiState::new(super::tests::metadata());
    state
        .conversation
        .push("Agent\nunchanged 中文 e\u{301} 👩‍💻".into());
    draw_at(&mut state, 80);
    let prefix = state.conversation_layout.lines[state.conversation_layout.messages[0].start_row]
        .text
        .as_ptr();
    let flattened_prefix = state.conversation_layout.lines[0].text.as_ptr();
    let copy_row = state
        .conversation_layout
        .copy_document
        .rows
        .iter()
        .position(|row| !row.is_empty())
        .unwrap();
    let copy_cells = state.conversation_layout.copy_document.rows[copy_row].as_ptr();
    let id = state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "first",
        DeliveryState::Preview,
    );
    draw_at(&mut state, 80);
    assert_eq!(
        state.conversation_layout.lines[state.conversation_layout.messages[0].start_row]
            .text
            .as_ptr(),
        prefix
    );
    assert_eq!(
        state.conversation_layout.lines[0].text.as_ptr(),
        flattened_prefix
    );
    assert_eq!(
        state.conversation_layout.copy_document.rows[copy_row].as_ptr(),
        copy_cells
    );
    state
        .conversation
        .replace_body(id, "first\n\nmore 中文", DeliveryState::Preview);
    draw_at(&mut state, 80);
    assert_eq!(
        state.conversation_layout.lines[state.conversation_layout.messages[0].start_row]
            .text
            .as_ptr(),
        prefix
    );
    assert_eq!(
        state.conversation_layout.lines[0].text.as_ptr(),
        flattened_prefix
    );
    assert_eq!(
        state.conversation_layout.copy_document.rows[copy_row].as_ptr(),
        copy_cells
    );
}

#[test]
fn incremental_reflow_preserves_copy_cells_separators_and_reading_anchor() {
    let mut state = TuiState::new(super::tests::metadata());
    state
        .conversation
        .push("Agent\n# 标题\n\n中文 e\u{301} 👩‍💻\n\n```rust\n  let x = 1;\n```".into());
    let mut group = ActivityGroup::new("layout-fixture".into(), Some(1));
    group.outcome = GroupOutcome::Completed;
    let empty = state.conversation.push_activity(group);
    let table = state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "| Key | Value |\n| --- | --- |\n| 中文 | wrapped long long cell |\n| e\u{301} | 👩‍💻 |",
        DeliveryState::Delivered,
    );
    state.conversation.push("You\n\nempty paragraphs\n".into());
    assert_full_reflow_equivalent(&mut state, 42);
    state.conversation_scroll.jump_to_start();
    state.conversation_scroll.scroll_down(3);
    draw_at(&mut state, 42);
    let anchor = state.conversation_layout.anchor;
    let tail = state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "",
        DeliveryState::Preview,
    );
    assert_full_reflow_equivalent(&mut state, 42);
    state
        .conversation
        .replace_body(tail, "**partial**\n\n中文 more", DeliveryState::Preview);
    assert_full_reflow_equivalent(&mut state, 42);
    state
        .conversation
        .replace_body(tail, "final", DeliveryState::Delivered);
    state.conversation.set_elapsed(tail, 1200);
    assert_full_reflow_equivalent(&mut state, 42);
    assert_eq!(state.conversation_layout.anchor, anchor);
    state.conversation.replace_body(
        table,
        "| A | B |\n| --- | --- |\n| replacement | 中文 |",
        DeliveryState::Delivered,
    );
    assert_full_reflow_equivalent(&mut state, 42);
    state.conversation.group_mut(empty).unwrap().outcome = GroupOutcome::Failed;
    assert_full_reflow_equivalent(&mut state, 42);
    state.conversation.group_mut(empty).unwrap().outcome = GroupOutcome::Completed;
    assert_full_reflow_equivalent(&mut state, 42);
    state.conversation.messages.remove(1);
    assert_full_reflow_equivalent(&mut state, 42);
    for width in [80, 22, 42] {
        assert_full_reflow_equivalent(&mut state, width);
    }
    state.conversation.truncate(1);
    assert_full_reflow_equivalent(&mut state, 42);
    state.conversation.clear();
    assert_full_reflow_equivalent(&mut state, 42);
    state.conversation.push("Agent\nnew after empty".into());
    assert_full_reflow_equivalent(&mut state, 42);
}

#[test]
fn empty_present_copy_prefix_still_separates_following_text() {
    let row = |entry, text| ConversationLine {
        copy: copy_text::CopyRow::plain(text, false),
        decoration: MessageDecoration::default(),
        is_header: false,
        text: text.into(),
        spans: Vec::new(),
        position: ConversationPosition {
            entry,
            part: 0,
            field: 0,
            byte: 0,
        },
        presentation: MessagePresentation::Plain,
    };
    let mut lines = vec![row(0, "")];
    let mut doc = selection::CopyDocument::new(&lines);
    assert!(doc.text.is_empty());
    lines.push(row(1, "next 中文"));
    doc.replace_suffix(&lines, 1);
    assert_eq!(doc.text, "\nnext 中文");
    let fresh = selection::CopyDocument::new(&lines);
    assert_eq!(doc.rows, fresh.rows);
    assert_eq!(doc.bounds, fresh.bounds);
    lines.truncate(1);
    doc.replace_suffix(&lines, 1);
    assert!(doc.text.is_empty());
}

#[test]
fn reading_snapshot_freezes_updates_until_release_then_reflows_current_revision() {
    let mut state = TuiState::new(super::tests::metadata());
    let first = state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "old **中文** text",
        DeliveryState::Preview,
    );
    draw_at(&mut state, 60);
    let area = state.regions.conversation_content();
    state.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: area.x + 2,
        row: area.y + 1,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(state.selection_snapshot.is_some());
    let frozen = state.conversation_layout.copy_document.text.clone();
    state
        .conversation
        .replace_body(first, "new current revision", DeliveryState::Delivered);
    state.conversation.push("Agent\nnew tail".into());
    draw_at(&mut state, 60);
    assert_eq!(state.conversation_layout.copy_document.text, frozen);
    assert_full_reflow_equivalent(&mut state, 30);
    assert_eq!(state.conversation_layout.copy_document.text, frozen);
    state.release_reading_selection();
    assert_eq!(state.conversation_layout.width, 0);
    assert_full_reflow_equivalent(&mut state, 30);
    assert!(
        state
            .conversation_layout
            .copy_document
            .text
            .contains("new current revision")
    );
    assert!(
        state
            .conversation_layout
            .copy_document
            .text
            .contains("new tail")
    );
    assert!(!state.conversation_layout.copy_document.text.contains("old"));
}

#[test]
fn middle_revision_and_insertions_keep_full_projection_equivalent() {
    let mut state = TuiState::new(super::tests::metadata());
    let mut seed = 17_usize;
    for step in 0..80 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        match seed % 5 {
            0 | 1 => {
                state.conversation.push_message(
                    MessagePresentation::Agent,
                    "Agent",
                    &format!(
                        "{step} 中文 e\u{301} 👩‍💻\n\n| A | B |\n|---|---|\n| value | {} |",
                        "wide ".repeat(step % 9)
                    ),
                    DeliveryState::Delivered,
                );
            }
            2 if !state.conversation.is_empty() => {
                let index = seed % state.conversation.len();
                let id = state.conversation.messages[index].id;
                state.conversation.replace_body(
                    id,
                    &format!("updated **{step}**\n\n```\n\n  code\n```"),
                    DeliveryState::Preview,
                );
            }
            3 if !state.conversation.is_empty() => {
                state
                    .conversation
                    .messages
                    .remove(seed % state.conversation.len());
            }
            4 if state.conversation.len() > 2 => {
                state
                    .conversation
                    .push("Agent\ninsert before existing rows".into());
                let inserted = state.conversation.messages.pop().unwrap();
                state.conversation.messages.insert(1, inserted);
            }
            _ => {}
        }
        assert_full_reflow_equivalent(&mut state, 40);
    }
}

#[test]
fn middle_update_moves_unchanged_suffix_rows_without_deep_copy() {
    let mut state = TuiState::new(super::tests::metadata());
    let first = state.conversation.push_message(
        MessagePresentation::Agent,
        "Agent",
        "first",
        DeliveryState::Delivered,
    );
    state
        .conversation
        .push("Agent\nunchanged suffix 中文".into());
    draw_at(&mut state, 80);
    let tail = state
        .conversation_layout
        .lines
        .last()
        .unwrap()
        .text
        .as_ptr();
    state
        .conversation
        .replace_body(first, "first\n\nextra row", DeliveryState::Delivered);
    draw_at(&mut state, 80);
    assert_eq!(
        state
            .conversation_layout
            .lines
            .last()
            .unwrap()
            .text
            .as_ptr(),
        tail,
        "unchanged suffix must retain its text allocation rather than clone a second layout"
    );
    assert_full_reflow_equivalent(&mut state, 80);
}
