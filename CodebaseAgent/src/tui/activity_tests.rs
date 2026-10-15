use super::*;
use codebase_agent::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, ProviderCallId,
    ScriptedTool, SessionIdentity, ToolCallIntent, ToolResult,
};
use ratatui::backend::TestBackend;

fn state() -> TuiState {
    TuiState::new(super::tests::metadata())
}
fn render(state: &mut TuiState, width: u16, height: u16) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame, state)).unwrap();
}
fn tools(state: &mut TuiState) -> usize {
    state.begin_turn("question".into());
    let id = state.active_group.unwrap();
    for call in 1..=2 {
        state
            .conversation
            .group_mut(id)
            .unwrap()
            .add_tool(call)
            .status = ToolStatus::Success;
        state.conversation.tools.insert(
            (state.session_id.clone(), call),
            ToolDetail {
                tool_name: "read_file".into(),
                arguments: Some(format!("{{\"path\":\"file{call}.rs\"}}")),
                output: Some(
                    (0..80)
                        .map(|n| format!("line {n} 中文 utf8 output"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                is_error: false,
            },
        );
    }
    id
}

#[tokio::test]
async fn real_tool_events_update_one_group_and_successful_finish_closes_it() {
    struct Script(bool);
    impl Model for Script {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            if self.0 {
                return Ok(ModelResponse::final_text("final answer"));
            }
            self.0 = true;
            Ok(ModelResponse::tool_calls([
                ToolCallIntent::new(ProviderCallId::new("a"), "read_file", "{}"),
                ToolCallIntent::new(ProviderCallId::new("b"), "search_text", "{}"),
            ])
            .unwrap())
        }
    }
    let mut state = state();
    state.begin_turn("question".into());
    let id = state.active_group.unwrap();
    let (sender, mut receiver) = observation_channel();
    let mut agent = Agent::with_tool_executor(
        Script(false),
        ScriptedTool::from_results([ToolResult::failure("missing"), ToolResult::success("found")]),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(sender);
    let result = agent.run_turn("question").await;
    drain_ready_observations(&mut state, &mut receiver, 128);
    let group = state.conversation.group(id).unwrap();
    assert_eq!(group.turn_id, Some(1));
    assert_eq!(group.nodes.len(), 2);
    assert!(matches!(&group.nodes[0],ActivityNode::Tool(t) if t.status==ToolStatus::Failure));
    assert!(matches!(&group.nodes[1],ActivityNode::Tool(t) if t.status==ToolStatus::Success));
    assert_eq!(state.conversation.tools.len(), 2);
    state.finish_turn(result);
    let group = state.conversation.group(id).unwrap();
    assert!(!group.expanded);
    assert_eq!(group.outcome, GroupOutcome::Completed);
    render(&mut state, 90, 30);
    let lines = state
        .conversation_layout
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(lines.contains("含异常调用"));
    assert!(lines.contains("final answer"));
    assert!(!lines.contains("正在思考"));
    assert!(!lines.contains("missing"));
    assert_eq!(
        state
            .conversation
            .messages
            .iter()
            .filter(|m| m.activity.is_some())
            .count(),
        1
    );
}

#[test]
fn mouse_and_keyboard_share_node_identity_and_manual_choice_survives_finish() {
    let mut state = state();
    let id = tools(&mut state);
    render(&mut state, 90, 32);
    state.handle_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
    assert_eq!(state.selected_activity, Some((id, 2)));
    state.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert!(
        matches!(&state.conversation.group(id).unwrap().nodes[1],ActivityNode::Tool(t) if t.expanded)
    );
    state.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    render(&mut state, 90, 32);
    let row = state
        .conversation_layout
        .lines
        .iter()
        .position(|l| l.position.entry == id && l.position.part == 1 && l.position.byte == 0)
        .unwrap();
    state.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: state.regions.conversation.x + 3,
        row: state.regions.conversation.y + 1 + (row - state.conversation_scroll.offset) as u16,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(state.selected_activity, Some((id, 1)));
    assert!(
        matches!(&state.conversation.group(id).unwrap().nodes[0],ActivityNode::Tool(t) if t.expanded)
    );
    state.handle_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
    assert_eq!(state.focus, Focus::Input);
    state.return_to_latest();
    state
        .conversation
        .group_mut(id)
        .unwrap()
        .finish(GroupOutcome::Completed, false);
    assert!(state.conversation.group(id).unwrap().expanded);
    state.selected_activity = Some((id, 0));
    state.toggle_activity(Some(false));
    state.conversation.group_mut(id).unwrap().add_tool(3);
    assert!(!state.conversation.group(id).unwrap().expanded);
}

#[test]
fn node_source_anchor_survives_other_expansion_resize_and_collapses_to_summary() {
    let mut state = state();
    let id = tools(&mut state);
    if let ActivityNode::Tool(t) = &mut state.conversation.group_mut(id).unwrap().nodes[1] {
        t.expanded = true;
    }
    for n in 0..60 {
        state.conversation.push(format!("later message {n}"));
    }
    render(&mut state, 90, 24);
    let row = state
        .conversation_layout
        .lines
        .iter()
        .position(|l| {
            l.position.entry == id
                && l.position.part == 2
                && l.position.field == 1
                && l.position.byte > 150
        })
        .unwrap();
    state.conversation_scroll.offset = row;
    state.conversation_scroll.follow_tail = false;
    state.conversation_layout.anchor = None;
    render(&mut state, 90, 24);
    let anchor = state.conversation_layout.anchor.unwrap();
    if let ActivityNode::Tool(t) = &mut state.conversation.group_mut(id).unwrap().nodes[0] {
        t.expanded = true;
    }
    for width in [45, 100, 60, 90] {
        render(&mut state, width, 24);
        assert_eq!(state.conversation_layout.anchor, Some(anchor));
        let visible = state.conversation_layout.lines[state.conversation_scroll.offset].position;
        assert_eq!(visible.part, 2);
        assert_eq!(visible.field, 1);
    }
    state.selected_activity = Some((id, 2));
    state.toggle_activity(Some(false));
    render(&mut state, 90, 24);
    assert_eq!(state.conversation_layout.anchor.unwrap().part, 2);
    assert_eq!(state.conversation_layout.anchor.unwrap().field, 0);
    state.selected_activity = Some((id, 0));
    state.toggle_activity(Some(false));
    render(&mut state, 90, 24);
    assert_eq!(state.conversation_layout.anchor.unwrap().part, 0);
}

#[test]
fn restored_turn_scope_keeps_duplicate_call_ids_and_checkpoint_without_running_state() {
    let mut metadata = super::tests::metadata();
    let mut entries = Vec::new();
    for (session, completed) in [("old-a", true), ("old-b", false)] {
        entries.extend([
            RestoredConversationEntry::SessionBoundary(session.into()),
            RestoredConversationEntry::TurnStarted {
                session_id: session.into(),
                turn_id: 1,
            },
            RestoredConversationEntry::UserMessage("question".into()),
            RestoredConversationEntry::ToolCall(codebase_agent::ThreadToolCall {
                sequence: 1,
                session_id: session.into(),
                turn_id: 1,
                step_id: Some(1),
                call_id: 1,
                tool_name: "read_file".into(),
                arguments: "{}".into(),
                output: Some(session.into()),
                is_error: !completed,
                outcome_unknown: !completed,
            }),
            RestoredConversationEntry::CompactionBoundary { sequence: Some(8) },
        ]);
        if completed {
            entries.extend([
                RestoredConversationEntry::AssistantMessage {
                    content: "answer".into(),
                    delivered: true,
                },
                RestoredConversationEntry::TurnCompleted,
            ]);
        } else {
            entries.push(RestoredConversationEntry::Interrupted);
        }
    }
    metadata.restored_session = Some(codebase_agent::RestoredSessionView {
        history_entries: 1,
        conversation: entries,
        context: None,
    });
    let mut state = TuiState::new(metadata);
    render(&mut state, 90, 30);
    let groups = state
        .conversation
        .messages
        .iter()
        .filter_map(|m| m.activity.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 2);
    assert!(!groups[0].expanded);
    assert!(groups[1].expanded);
    assert_eq!(groups[0].outcome, GroupOutcome::Completed);
    assert_eq!(groups[1].outcome, GroupOutcome::Interrupted);
    assert!(matches!(groups[0].nodes[1], ActivityNode::Checkpoint(_)));
    assert_eq!(state.conversation.tools.len(), 2);
    assert_eq!(
        state.conversation.tools[&("old-a".into(), 1)]
            .output
            .as_deref(),
        Some("old-a")
    );
    assert!(
        !state
            .conversation_layout
            .lines
            .iter()
            .any(|l| l.text.contains("正在思考") || l.text.contains("执行中"))
    );
}

#[test]
fn wrapped_activity_summary_click_uses_content_padding_and_f6_hint() {
    let mut state = state();
    let id = tools(&mut state);
    state.observation_mode = ObservationMode::Hidden;
    render(&mut state, 24, 22);
    state.conversation_scroll.jump_to_start();
    render(&mut state, 24, 22);
    let row = state
        .conversation_layout
        .lines
        .iter()
        .position(|l| l.position.entry == id && l.position.part == 0 && l.position.byte > 0)
        .expect("wrapped title");
    let y = state.regions.conversation.y + 1 + (row - state.conversation_scroll.offset) as u16;
    state.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: state.regions.conversation.x,
        row: y,
        modifiers: KeyModifiers::NONE,
    });
    assert!(state.conversation.group(id).unwrap().expanded);
    state.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: state.regions.conversation.x + 2,
        row: y,
        modifiers: KeyModifiers::NONE,
    });
    assert!(!state.conversation.group(id).unwrap().expanded);
    assert_eq!(state.selected_activity, Some((id, 0)));
    state.handle_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
    assert_eq!(state.focus, Focus::Input);
}

#[tokio::test]
#[ignore = "exports conversation activity TestBackend cells for visual review"]
async fn export_conversation_experience_renderings() {
    struct Answer(String);
    impl Model for Answer {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse::final_text(self.0.clone()))
        }
    }
    use ratatui::style::{Color, Modifier};
    let directory = std::path::Path::new("tmp/conversation-experience");
    std::fs::create_dir_all(directory).unwrap();
    for (name, width, height) in [
        ("working-wide", 100, 32),
        ("working-narrow", 40, 32),
        ("details-narrow", 40, 32),
        ("answer-preview", 60, 36),
        ("completed", 100, 36),
        ("completed-narrow", 40, 36),
    ] {
        let mut state = state();
        let id = tools(&mut state);
        if name == "details-narrow"
            && let ActivityNode::Tool(tool) =
                &mut state.conversation.group_mut(id).unwrap().nodes[0]
        {
            tool.expanded = true;
        }
        if name == "answer-preview" || name.starts_with("completed") {
            let text = "## 中文回答\n\n已检查两个文件，工具结果保存在工作过程里。\n\n~~~rust\nfn main() {\n    println!(\"你好，世界\");\n}\n~~~\n\n| 文件 | 结论 |\n| --- | --- |\n| file1.rs | 已检查，包含中文长文本 |\n| file2.rs | 已检查 |\n\n可以展开过程查看参数和原始结果。";
            if name == "answer-preview" {
                state.show_answer_preview(text);
            } else {
                let mut agent = Agent::new(
                    Answer(text.into()),
                    AgentLimits::new(1, 1_000_000).unwrap(),
                    SessionIdentity::new("thread", "session").unwrap(),
                );
                state.finish_turn(agent.run_turn("question").await);
                assert!(!state.running);
                assert!(!state.status.contains("running"));
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let rgb = |c, default| match c {
            Color::Rgb(r, g, b) => [r, g, b],
            _ => default,
        };
        let cells=terminal.backend().buffer().content().iter().map(|c|serde_json::json!({"text":c.symbol(),"fg":rgb(c.fg,[214,223,231]),"bg":rgb(c.bg,[12,12,12]),"bold":c.modifier.contains(Modifier::BOLD)})).collect::<Vec<_>>();
        std::fs::write(
            directory.join(format!("{name}.json")),
            serde_json::to_vec(&serde_json::json!({"width":width,"height":height,"cells":cells}))
                .unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn breathing_refresh_is_visible_only_and_does_not_mutate_layout_identity() {
    let mut state = state();
    let id = tools(&mut state);
    state.activity.phase = RunPhase::Request {
        compaction: false,
        attempt: 1,
        waiting: false,
    };
    render(&mut state, 40, 20);
    assert!(state.activity_animation_visible());
    let revisions = state
        .conversation
        .messages
        .iter()
        .map(|m| m.revision)
        .collect::<Vec<_>>();
    let positions = state
        .conversation_layout
        .lines
        .iter()
        .map(|l| l.position)
        .collect::<Vec<_>>();
    let unread = state.conversation_unread;
    state.activity_clock = Instant::now() - Duration::from_millis(1400);
    render(&mut state, 40, 20);
    assert_eq!(
        revisions,
        state
            .conversation
            .messages
            .iter()
            .map(|m| m.revision)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        positions,
        state
            .conversation_layout
            .lines
            .iter()
            .map(|l| l.position)
            .collect::<Vec<_>>()
    );
    assert_eq!(unread, state.conversation_unread);
    state
        .conversation
        .group_mut(id)
        .unwrap()
        .set_expanded(false);
    render(&mut state, 40, 20);
    assert!(!state.activity_animation_visible());
    state.conversation.group_mut(id).unwrap().set_expanded(true);
    state.show_answer_preview("实际回答");
    render(&mut state, 40, 20);
    assert!(!state.activity_animation_visible());
    state.running = false;
    assert!(!state.activity_animation_visible());
}
