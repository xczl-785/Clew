//! Opt-in, offline release benchmarks of the real TUI projection and renderer.
use super::*;
use ratatui::backend::TestBackend;
use std::hint::black_box;

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn report(turns: usize, operation: &str, mut samples: Vec<f64>) {
    samples.sort_by(f64::total_cmp);
    let percentile = |p: f64| samples[((samples.len() - 1) as f64 * p).ceil() as usize];
    println!(
        "{}",
        serde_json::json!({"turns":turns,"operation":operation,
        "samples":samples.len(),"p50_ms":percentile(0.50),"p95_ms":percentile(0.95),
        "max_ms":samples.last().unwrap()})
    );
}

fn answer(turn: usize) -> String {
    format!(
        "## 研究结果 {turn}\n\n{}\n\n```rust\nfn example() -> usize {{ 42 }}\n```\n\n- 证据：`src/main.rs:42`\n- 保留不确定性\n\nENDMARKER{turn}\n",
        "中文 English 🙂 e\u{301}：分析调用关系与失败恢复。 ".repeat(12)
    )
}

pub(super) fn restored_metadata(turns: usize) -> TuiMetadata {
    let mut conversation = Vec::with_capacity(turns * 3);
    for turn in 0..turns {
        let session_id = format!("session-{}", turn / 1000);
        if turn % 1000 == 0 {
            conversation.push(RestoredConversationEntry::SessionBoundary(
                session_id.clone(),
            ));
        }
        conversation.push(RestoredConversationEntry::TurnStarted {
            task_kind: clew::TaskKind::Regular,
            session_id: session_id.clone(),
            turn_id: turn as u64 + 1,
        });
        conversation.push(RestoredConversationEntry::UserMessage(format!(
            "研究问题 {turn}"
        )));
        if turn % 10 == 0 {
            conversation.push(RestoredConversationEntry::AssistantProcessMessage {
                session_id: session_id.clone(),
                turn_id: turn as u64 + 1,
                message_id: format!("process-{turn}"),
                content: "检查调用关系和失败分支".into(),
            });
            conversation.push(RestoredConversationEntry::ToolCall(clew::ThreadToolCall {
                sequence: turn as u64 * 10 + 1,
                session_id,
                turn_id: turn as u64 + 1,
                step_id: Some(1),
                call_id: turn as u64 + 1,
                tool_name: "read_file".into(),
                arguments: r#"{"path":"src/main.rs"}"#.into(),
                output: Some("fn example() -> usize { 42 }".into()),
                is_error: false,
                outcome_unknown: false,
                approval: None,
            }));
        }
        conversation.push(RestoredConversationEntry::AssistantMessage {
            content: answer(turn),
            delivered: true,
        });
        conversation.push(RestoredConversationEntry::TurnCompleted {
            elapsed_ms: Some(1200),
        });
        if (turn + 1) % 1000 == 0 {
            conversation.push(RestoredConversationEntry::CompactionBoundary {
                sequence: Some(turn as u64 * 10 + 9),
            });
        }
    }
    let mut metadata = super::tests::metadata();
    metadata.restored_session = Some(RestoredSessionView {
        usage: Default::default(),
        history_entries: turns * 2,
        conversation,
        context: None,
    });
    metadata
}

#[test]
#[ignore = "offline performance measurement; run with --release --ignored --exact --nocapture"]
fn large_history_tui_benchmark() {
    println!(
        "{}",
        serde_json::json!({"benchmark":"large_history_tui", "profile":if cfg!(debug_assertions){"debug"}else{"release"},
        "os":std::env::consts::OS,"arch":std::env::consts::ARCH,"viewport":"120x40", "backend":"ratatui TestBackend; excludes terminal I/O and provider latency"})
    );
    for turns in [10, 200, 500, 5_000, 10_000] {
        let metadata = restored_metadata(turns);
        let started = Instant::now();
        let mut state = TuiState::new(metadata);
        report(turns, "restored_view_projection", vec![elapsed_ms(started)]);
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        let started = Instant::now();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        report(turns, "cold_draw", vec![elapsed_ms(started)]);
        assert!(state.conversation_layout.lines.len() > turns * 2);
        let visible = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(
            visible.contains(&format!("ENDMARKER{}", turns - 1)),
            "benchmark must render the real tail"
        );
        for operation in [
            "steady_draw",
            "scroll_draw",
            "append_draw",
            "stream_tail_draw",
        ] {
            let preview = (operation == "stream_tail_draw").then(|| {
                state.conversation.push_message(
                    MessagePresentation::Agent,
                    "Agent",
                    "",
                    DeliveryState::Preview,
                )
            });
            let mut samples = Vec::new();
            for index in 0..if operation == "append_draw" { 8 } else { 30 } {
                if operation == "scroll_draw" {
                    state.conversation_scroll.jump_to_start();
                    state.conversation_scroll.scroll_down(index * 17);
                } else if operation == "append_draw" {
                    state.conversation_scroll.jump_to_end();
                    state
                        .conversation
                        .push(format!("You\nadditional message {index}"));
                }
                if let Some(preview) = preview {
                    state.conversation.replace_body(
                        preview,
                        &format!(
                            "## Streaming\n\n{}",
                            "中文 e\u{301} 👩‍💻 text ".repeat(index + 1)
                        ),
                        DeliveryState::Preview,
                    );
                }
                let started = Instant::now();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                black_box(terminal.backend().buffer());
                samples.push(elapsed_ms(started));
            }
            report(turns, operation, samples);
        }
        let mut samples = Vec::new();
        for width in [80, 160, 120] {
            terminal.resize(Rect::new(0, 0, width, 40)).unwrap();
            terminal.backend_mut().resize(width, 40);
            let started = Instant::now();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            samples.push(elapsed_ms(started));
        }
        report(turns, "width_reflow", samples);
    }
}

#[test]
#[ignore = "offline selection cost measurement; excludes terminal I/O"]
fn selection_large_history_benchmark() {
    for count in [500, 5_000] {
        let mut state = TuiState::new(super::tests::metadata());
        for n in 0..count {
            state.conversation.push_message(
                MessagePresentation::Agent,
                "Agent",
                &format!("Message {n}: {}", "plain text ".repeat(12)),
                DeliveryState::Delivered,
            );
        }
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let area = state.regions.conversation_content();
        let started = Instant::now();
        state.handle_event(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: area.x + 3,
            row: area.y + 1,
            modifiers: KeyModifiers::NONE,
        }));
        report(count, "selection_snapshot", vec![elapsed_ms(started)]);
        let pointer = state.conversation_layout.copy_document.text.as_ptr();
        let mut samples = Vec::new();
        for n in 0..20 {
            let started = Instant::now();
            state.handle_event(Event::Mouse(MouseEvent {
                kind: MouseEventKind::Drag(MouseButton::Left),
                column: area.x + 10 + n,
                row: area.y + 3,
                modifiers: KeyModifiers::NONE,
            }));
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            samples.push(elapsed_ms(started));
            assert_eq!(
                state.conversation_layout.copy_document.text.as_ptr(),
                pointer
            );
        }
        assert!(state.has_copy_selection());
        report(count, "cached_selection_drag_draw", samples);
    }
}

#[test]
#[ignore = "offline text-animation measurement; run release with --ignored --exact --nocapture"]
fn text_animation_tui_benchmark() {
    println!(
        "{}",
        serde_json::json!({"benchmark":"text_animation_tui", "profile":if cfg!(debug_assertions){"debug"}else{"release"}, "viewport":"120x40", "backend":"TestBackend; includes full UI draw and diff, excludes terminal I/O and provider latency", "frames_per_mode":200, "order":"alternating animated/static; static disables projection without changing layout or source"})
    );
    for history in [0, 500, 5_000] {
        for repeat in [1, 4] {
            let mut state = TuiState::new(super::tests::metadata());
            for index in 0..history {
                state.conversation.push_message(
                    MessagePresentation::Agent,
                    "Agent",
                    &format!("History {index}: short static content"),
                    DeliveryState::Delivered,
                );
            }
            state.start_local_operation(if repeat == 1 {
                "正在思考中".into()
            } else {
                "正在检查中文 English e\u{301} 👩‍💻 status across wrapped lines ".repeat(repeat)
            });
            let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let pointer = state.conversation_layout.lines.as_ptr();
            let geometry = state.conversation_layout.animation_rows.as_ptr();
            let copy = state.conversation_layout.copy_document.text.clone();
            assert!(state.activity_animation_visible());
            let mut operations = display_messages::LocalOperations::default();
            let mut sweep_samples = Vec::new();
            let mut static_samples = Vec::new();
            for frame_index in 0..200 {
                for animated in if frame_index % 2 == 0 {
                    [true, false]
                } else {
                    [false, true]
                } {
                    if !animated {
                        std::mem::swap(&mut operations, &mut state.local_operations);
                    }
                    state.activity_clock = Instant::now() - Duration::from_millis(frame_index * 50);
                    let started = Instant::now();
                    black_box(state.activity_animation_visible());
                    terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                    if animated {
                        sweep_samples.push(elapsed_ms(started));
                    } else {
                        static_samples.push(elapsed_ms(started));
                    }
                    if !animated {
                        std::mem::swap(&mut operations, &mut state.local_operations);
                    }
                    assert_eq!(pointer, state.conversation_layout.lines.as_ptr());
                    assert_eq!(geometry, state.conversation_layout.animation_rows.as_ptr());
                    assert_eq!(copy, state.conversation_layout.copy_document.text);
                }
            }
            report(
                history,
                &format!("sweep_full_ui_frame_text_repeat_{repeat}"),
                sweep_samples,
            );
            report(
                history,
                &format!("static_full_ui_frame_text_repeat_{repeat}"),
                static_samples,
            );
        }
    }
}

#[test]
#[ignore = "offline exhaustive large-history layout equivalence; run release explicitly"]
fn large_history_layout_equivalence() {
    use super::layout_cache_tests::assert_full_reflow_equivalent as equivalent;
    for turns in [10, 200, 500, 5_000, 10_000] {
        let mut state = TuiState::new(restored_metadata(turns));
        equivalent(&mut state, 120);
        state.conversation_scroll.jump_to_start();
        equivalent(&mut state, 120);
        state
            .conversation_scroll
            .scroll_down(state.conversation_layout.lines.len() / 2);
        equivalent(&mut state, 120);
        let anchor = state.conversation_layout.anchor;
        state
            .conversation
            .push("You\nappended after full history".into());
        equivalent(&mut state, 120);
        assert_eq!(state.conversation_layout.anchor, anchor);
        let tail = state.conversation.push_message(
            MessagePresentation::Agent,
            "Agent",
            "",
            DeliveryState::Preview,
        );
        for repeat in [1, 5, 30] {
            state.conversation.replace_body(
                tail,
                &"中文 e\u{301} 👩‍💻 **stream** ".repeat(repeat),
                DeliveryState::Preview,
            );
            equivalent(&mut state, 120);
            assert_eq!(state.conversation_layout.anchor, anchor);
        }
        for width in [80, 160, 120] {
            equivalent(&mut state, width);
            assert_eq!(state.conversation_layout.anchor, anchor);
        }
        let group = state
            .conversation
            .messages
            .iter()
            .find(|m| m.activity.is_some())
            .unwrap()
            .id;
        for expanded in [true, false] {
            for node in &mut state.conversation.group_mut(group).unwrap().nodes {
                if let activity::ActivityNode::Tool(tool) = &mut node.content {
                    tool.expanded = expanded;
                }
            }
            equivalent(&mut state, 120);
        }
        state.conversation_scroll.jump_to_end();
        equivalent(&mut state, 120);
        assert!(
            state
                .conversation_layout
                .copy_document
                .text
                .contains("研究问题 0")
        );
        assert!(
            state
                .conversation_layout
                .copy_document
                .text
                .contains(&format!("ENDMARKER{}", turns - 1))
        );
        println!("full layout/copy/anchor equivalence: {turns} turns");
    }
}
