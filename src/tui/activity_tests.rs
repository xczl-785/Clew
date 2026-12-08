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

#[test]
fn code_block_closing_row_shares_background_without_leaking_into_following_text() {
    let commands = [
        "harness2-judge --bench lab --substrate cx --k 1 --mode parallel",
        "harness2-report --bench lab --substrate cx --k 1 --mode parallel",
    ];
    let body = format!(
        "Before\n\n```bash\n{}\n{}\n```\n\nAfter",
        commands[0], commands[1]
    );
    for width in [100, 40] {
        let mut state = state();
        state.conversation.push_message(
            MessagePresentation::Agent,
            "Agent",
            &body,
            DeliveryState::Delivered,
        );
        let original = state.conversation.messages[0].source.clone();
        let body_start = state.conversation.messages[0].body_start;
        let mut terminal = Terminal::new(TestBackend::new(width, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let area = state.regions.conversation_content();
        let lines = &state.conversation_layout.lines;
        let start = lines
            .iter()
            .position(|line| line.text.starts_with("┌ bash"))
            .unwrap();
        let end = lines
            .iter()
            .position(|line| line.text.trim_end() == "└")
            .unwrap();
        let after = lines.iter().position(|line| line.text == "After").unwrap();
        let buffer = terminal.backend().buffer();
        let border_x = area.x + 2;
        for row in start..=end {
            let y = area.y + row as u16;
            assert_eq!(lines[row].decoration.inset, 2);
            assert_eq!(
                buffer[(border_x, y)].symbol(),
                if row == start {
                    "┌"
                } else if row == end {
                    "└"
                } else {
                    "│"
                }
            );
            for x in border_x..area.right() {
                assert_eq!(
                    buffer[(x, y)].bg,
                    theme::COMPOSER,
                    "{width} cols, cell {x},{y}"
                );
            }
            assert_ne!(buffer[(border_x - 1, y)].bg, theme::COMPOSER);
        }
        assert_eq!(buffer[(border_x + 2, area.y + start as u16)].symbol(), "b");
        for command in commands {
            let source_byte = original.find(command).unwrap();
            let row = lines
                .iter()
                .position(|line| line.position.byte == source_byte)
                .unwrap();
            assert_eq!(buffer[(border_x + 2, area.y + row as u16)].symbol(), "h");
            let rendered = lines[row..end]
                .iter()
                .take_while(|line| line.position.byte < source_byte + command.len())
                .map(|line| line.text.strip_prefix("│ ").unwrap().trim_end())
                .collect::<String>();
            assert_eq!(rendered, command);
        }
        for row in end + 1..=after {
            for x in area.x..area.right() {
                assert_ne!(buffer[(x, area.y + row as u16)].bg, theme::COMPOSER);
            }
        }
        assert!(
            lines
                .windows(2)
                .all(|pair| pair[0].position <= pair[1].position)
        );
        assert!(
            lines
                .iter()
                .all(|line| original.is_char_boundary(line.position.byte))
        );
        assert_eq!(
            lines[after].position.byte,
            body_start + body.find("After").unwrap()
        );
        assert_eq!(state.conversation.messages[0].source, original);
    }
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
                approval: None,
                ..ToolDetail::default()
            },
        );
    }
    id
}

#[tokio::test]
async fn process_reply_is_readable_inside_work_group_before_tool_and_final_answer() {
    struct Script(bool);
    impl Model for Script {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            if self.0 {
                return Ok(ModelResponse::final_text("final answer"));
            }
            self.0 = true;
            Ok(ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("a"),
                "read_file",
                "{}",
            ))
            .with_state(codebase_agent::AssistantState {
                text: Some("先检查 **入口**，再核对配置。".into()),
                ..Default::default()
            }))
        }
    }
    let mut state = state();
    state.begin_turn("question".into());
    let id = state.active_group.unwrap();
    let (sender, mut receiver) = observation_channel();
    let mut agent = Agent::with_tool_executor(
        Script(false),
        ScriptedTool::from_results([ToolResult::success("found")]),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(sender);
    let result = agent.run_turn("question").await;
    let mut process_event = None;
    while let Some(Some(event)) = receiver.next().now_or_never() {
        state.observe(event.clone());
        if matches!(
            event,
            RunObservation::AssistantProcessMessageCommitted { .. }
        ) {
            process_event = Some(event.clone());
            state.observe(event);
        }
    }
    assert_eq!(state.conversation.group(id).unwrap().nodes.len(), 2);
    render(&mut state, 90, 30);
    let lines = &state.conversation_layout.lines;
    let process = lines
        .iter()
        .position(|line| line.text.contains("先检查 入口"))
        .expect("accepted process reply should appear inside work group");
    let tool = lines
        .iter()
        .position(|line| line.text.contains("读取文件"))
        .unwrap();
    assert!(process < tool);
    assert_eq!(lines[process].position.entry, id);
    assert!(
        lines[process]
            .spans
            .iter()
            .any(|span| span.style.add_modifier.contains(Modifier::BOLD))
    );
    state
        .conversation
        .group_mut(id)
        .unwrap()
        .set_expanded(false);
    state.finish_turn(result);
    state.observe(process_event.unwrap());
    assert_eq!(state.conversation.group(id).unwrap().nodes.len(), 2);
    render(&mut state, 90, 30);
    let lines = &state.conversation_layout.lines;
    assert!(!lines.iter().any(|line| line.text.contains("先检查")));
    assert!(!lines.iter().any(|line| line.text.contains("读取文件")));
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.text.contains("final answer"))
            .count(),
        1
    );
}

#[test]
fn process_replies_share_manual_fold_and_keep_tool_detail_independent() {
    let mut state = state();
    state.begin_turn("question".into());
    let id = state.active_group.unwrap();
    let group = state.conversation.group_mut(id).unwrap();
    group.add_process_message("s1:0".into(), "先查入口".into());
    group.add_tool(1).expanded = true;
    group.set_expanded(false);
    group.add_process_message("s2:0".into(), "接下来核对配置".into());
    group.add_process_message(
        "s2:0".into(),
        "duplicate must not replace committed text".into(),
    );
    group.add_tool(2);
    assert!(!group.expanded);
    assert_eq!(group.nodes.len(), 4);
    render(&mut state, 90, 30);
    assert!(
        !state
            .conversation_layout
            .lines
            .iter()
            .any(|l| l.text.contains("先查入口"))
    );
    assert!(
        state
            .conversation_layout
            .lines
            .iter()
            .any(|l| l.text.contains("工作过程 · 2 次工具调用"))
    );
    state.conversation.group_mut(id).unwrap().set_expanded(true);
    render(&mut state, 90, 30);
    let group = state.conversation.group(id).unwrap();
    assert!(matches!(&group.nodes[1].content, ActivityNode::Tool(t) if t.expanded));
    assert!(matches!(&group.nodes[3].content, ActivityNode::Tool(t) if !t.expanded));
    assert_eq!(state.disclosure_targets(), vec![(id, 0), (id, 2), (id, 4)]);
    let visible = state
        .conversation_layout
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(visible.find("先查入口").unwrap() < visible.find("调用 #1").unwrap());
    assert!(visible.find("调用 #1").unwrap() < visible.find("接下来核对配置").unwrap());
    assert!(visible.find("接下来核对配置").unwrap() < visible.find("调用 #2").unwrap());
    state
        .conversation
        .group_mut(id)
        .unwrap()
        .finish(GroupOutcome::Completed, false);
    assert!(state.conversation.group(id).unwrap().expanded);
}

#[tokio::test]
async fn process_reply_without_tools_and_final_answer_have_separate_display_lifetimes() {
    struct Script;
    impl Model for Script {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(
                ModelResponse::final_text("最终结论").with_state(codebase_agent::AssistantState {
                    process_messages: vec!["已核对上下文中的证据。".into()],
                    ..Default::default()
                }),
            )
        }
    }
    let mut state = state();
    state.delivery.steering_enabled = true;
    state.begin_turn("question".into());
    let (sender, mut receiver) = observation_channel();
    let mut agent = Agent::new(
        Script,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(sender);
    let result = agent
        .run_turn_with_steering(
            codebase_agent::TurnInput::new("input", "question").unwrap(),
            &TurnCancellation::new(),
        )
        .await;
    drain_ready_observations(&mut state, &mut receiver, 128);
    let id = state.active_group.unwrap();
    let group = state.conversation.group(id).unwrap();
    assert_eq!(group.nodes.len(), 1);
    assert_eq!(group.outcome, GroupOutcome::Running);
    render(&mut state, 90, 30);
    assert!(
        state
            .conversation_layout
            .lines
            .iter()
            .any(|l| l.text.contains("已核对上下文"))
    );
    state.finish_turn(result);
    render(&mut state, 90, 30);
    let lines = &state.conversation_layout.lines;
    assert!(
        lines
            .iter()
            .any(|l| l.text.contains("工作过程 · 0 次工具调用"))
    );
    assert!(!lines.iter().any(|l| l.text.contains("已核对上下文")));
    assert_eq!(
        lines.iter().filter(|l| l.text.contains("最终结论")).count(),
        1
    );
    state.conversation.group_mut(id).unwrap().set_expanded(true);
    render(&mut state, 90, 30);
    assert!(
        state
            .conversation_layout
            .lines
            .iter()
            .any(|l| l.text.contains("已核对上下文"))
    );
}

#[test]
fn restored_process_replies_keep_turn_order_and_survive_cancel_failure_and_interrupt() {
    for terminal in [
        RestoredConversationEntry::TurnCompleted { elapsed_ms: None },
        RestoredConversationEntry::TurnCancelled,
        RestoredConversationEntry::TurnFailed("model".into()),
        RestoredConversationEntry::Interrupted,
    ] {
        let completed = matches!(terminal, RestoredConversationEntry::TurnCompleted { .. });
        let mut metadata = super::tests::metadata();
        let process = RestoredConversationEntry::AssistantProcessMessage {
            session_id: "old".into(),
            turn_id: 1,
            message_id: "s1:0".into(),
            content: "检查 **入口**".into(),
        };
        metadata.restored_session = Some(RestoredSessionView {
            usage: Default::default(),
            history_entries: 3,
            context: None,
            conversation: vec![
                RestoredConversationEntry::TurnStarted {
                    task_kind: codebase_agent::TaskKind::Regular,
                    session_id: "old".into(),
                    turn_id: 1,
                },
                RestoredConversationEntry::UserMessage("question".into()),
                process.clone(),
                process,
                RestoredConversationEntry::ToolCall(codebase_agent::ThreadToolCall {
                    sequence: 1,
                    session_id: "old".into(),
                    turn_id: 1,
                    step_id: Some(1),
                    call_id: 1,
                    tool_name: "read_file".into(),
                    arguments: "{}".into(),
                    output: Some("found".into()),
                    is_error: false,
                    outcome_unknown: false,
                    approval: None,
                }),
                RestoredConversationEntry::AssistantProcessMessage {
                    session_id: "old".into(),
                    turn_id: 1,
                    message_id: "s2:0".into(),
                    content: "找到两条路径".into(),
                },
                RestoredConversationEntry::AssistantMessage {
                    content: "final answer".into(),
                    delivered: true,
                },
                terminal,
            ],
        });
        let mut state = TuiState::new(metadata);
        let groups = state
            .conversation
            .messages
            .iter()
            .filter_map(|m| state.conversation.group(m.id))
            .collect::<Vec<_>>();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].nodes.len(), 3);
        assert_eq!(groups[0].expanded, !completed);
        assert!(matches!(
            groups[0].nodes[0].content,
            ActivityNode::ProcessMessage { .. }
        ));
        assert!(matches!(groups[0].nodes[1].content, ActivityNode::Tool(_)));
        assert!(matches!(
            groups[0].nodes[2].content,
            ActivityNode::ProcessMessage { .. }
        ));
        render(&mut state, 90, 30);
        assert_eq!(
            state
                .conversation_layout
                .lines
                .iter()
                .filter(|l| l.text.contains("final answer"))
                .count(),
            1
        );
        assert_eq!(
            state
                .conversation_layout
                .lines
                .iter()
                .any(|l| l.text.contains("检查 入口")),
            !completed
        );
    }
}

#[test]
fn process_reply_source_anchor_survives_tools_new_messages_and_resize() {
    let mut state = state();
    let id = tools(&mut state);
    state
        .conversation
        .group_mut(id)
        .unwrap()
        .add_process_message(
            "s2:0".into(),
            (0..40)
                .map(|n| format!("段落 {n}：检查入口及配置。\n\n"))
                .collect(),
        );
    for n in 0..40 {
        state.conversation.push(format!("later {n}"));
    }
    render(&mut state, 90, 24);
    let row = state
        .conversation_layout
        .lines
        .iter()
        .position(|l| l.position.entry == id && l.position.part == 3 && l.position.byte > 150)
        .unwrap();
    state.conversation_scroll.offset = row;
    state.conversation_scroll.follow_tail = false;
    state.conversation_layout.anchor = None;
    render(&mut state, 90, 24);
    let anchor = state.conversation_layout.anchor.unwrap();
    let group = state.conversation.group_mut(id).unwrap();
    group.add_tool(1).expanded = true;
    group.add_process_message("s3:0".into(), "更多发现".into());
    for width in [45, 100, 60] {
        render(&mut state, width, 24);
        assert_eq!(state.conversation_layout.anchor, Some(anchor));
        let visible = state.conversation_layout.lines[state.conversation_scroll.offset].position;
        assert_eq!((visible.entry, visible.part, visible.field), (id, 3, 1));
    }
    state
        .conversation
        .group_mut(id)
        .unwrap()
        .set_expanded(false);
    render(&mut state, 60, 24);
    assert_eq!(state.conversation_layout.anchor.unwrap().part, 0);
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
    assert!(
        matches!(&group.nodes[0].content,ActivityNode::Tool(t) if t.status==ToolStatus::Failure)
    );
    assert!(
        matches!(&group.nodes[1].content,ActivityNode::Tool(t) if t.status==ToolStatus::Success)
    );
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
    assert!(lines.contains("工作过程 · 2 次工具调用"));
    assert!(!lines.contains("含异常调用"));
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
fn mouse_disclosure_keeps_input_focus_and_manual_choice_survives_finish() {
    let mut state = state();
    let id = tools(&mut state);
    render(&mut state, 90, 32);
    state.handle_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
    state.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert!(
        matches!(&state.conversation.group(id).unwrap().nodes[1].content, ActivityNode::Tool(t) if !t.expanded)
    );
    let follow_tail = state.conversation_scroll.follow_tail;
    let offset = state.conversation_scroll.offset;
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
    assert_eq!(state.conversation_scroll.follow_tail, follow_tail);
    assert_eq!(state.conversation_scroll.offset, offset);
    assert!(
        matches!(&state.conversation.group(id).unwrap().nodes[0].content,ActivityNode::Tool(t) if t.expanded)
    );
    state.handle_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
    state.return_to_latest();
    state
        .conversation
        .group_mut(id)
        .unwrap()
        .finish(GroupOutcome::Completed, false);
    assert!(state.conversation.group(id).unwrap().expanded);
    state.toggle_activity((id, 0));
    state.conversation.group_mut(id).unwrap().add_tool(3);
    assert!(!state.conversation.group(id).unwrap().expanded);
}

#[test]
fn retired_activity_shortcut_is_absent_from_help_in_each_locale() {
    for language in ["en", "zh-Hans", "zh-Hant"] {
        for width in [24, 100] {
            let mut state = state();
            state.locale = codebase_agent::i18n::LocaleSnapshot::new(language).unwrap();
            tools(&mut state);
            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let visible = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(!visible.contains("F6"), "{language}/{width}");
            state.handle_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
        }
    }
}

#[test]
fn node_source_anchor_survives_other_expansion_resize_and_collapses_to_summary() {
    let mut state = state();
    let id = tools(&mut state);
    if let ActivityNode::Tool(t) = &mut state.conversation.group_mut(id).unwrap().nodes[1].content {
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
    if let ActivityNode::Tool(t) = &mut state.conversation.group_mut(id).unwrap().nodes[0].content {
        t.expanded = true;
    }
    for width in [45, 100, 60, 90] {
        render(&mut state, width, 24);
        assert_eq!(state.conversation_layout.anchor, Some(anchor));
        let visible = state.conversation_layout.lines[state.conversation_scroll.offset].position;
        assert_eq!(visible.part, 2);
        assert_eq!(visible.field, 1);
    }
    state.toggle_activity((id, 2));
    render(&mut state, 90, 24);
    assert_eq!(state.conversation_layout.anchor.unwrap().part, 2);
    assert_eq!(state.conversation_layout.anchor.unwrap().field, 0);
    state.toggle_activity((id, 0));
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
                task_kind: codebase_agent::TaskKind::Regular,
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
                approval: None,
            }),
            RestoredConversationEntry::CompactionBoundary { sequence: Some(8) },
        ]);
        if completed {
            entries.extend([
                RestoredConversationEntry::AssistantMessage {
                    content: "answer".into(),
                    delivered: true,
                },
                RestoredConversationEntry::TurnCompleted { elapsed_ms: None },
            ]);
        } else {
            entries.push(RestoredConversationEntry::Interrupted);
        }
    }
    metadata.restored_session = Some(codebase_agent::RestoredSessionView {
        usage: Default::default(),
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
        .filter_map(|m| state.conversation.group(m.id))
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 2);
    assert!(!groups[0].expanded);
    assert!(groups[1].expanded);
    assert_eq!(groups[0].outcome, GroupOutcome::Completed);
    assert_eq!(groups[1].outcome, GroupOutcome::Interrupted);
    assert!(matches!(
        groups[0].nodes[1].content,
        ActivityNode::Checkpoint(_)
    ));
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
fn wrapped_activity_summary_click_uses_content_padding_without_stealing_focus() {
    let mut state = state();
    let id = tools(&mut state);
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
    assert!(state.conversation.group(id).unwrap().manual);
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
                &mut state.conversation.group_mut(id).unwrap().nodes[0].content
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
                assert!(state.activity.terminal());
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
fn animated_refresh_is_visible_only_and_does_not_mutate_layout_identity() {
    let mut state = state();
    let id = tools(&mut state);
    state.activity.phase = RunPhase::Request { compaction: false };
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
    let anchor = state.conversation_layout.anchor;
    let copy = state.conversation_layout.copy_document.text.clone();
    let rows = state.conversation_layout.animation_rows.clone();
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
    assert_eq!(anchor, state.conversation_layout.anchor);
    assert_eq!(copy, state.conversation_layout.copy_document.text);
    assert_eq!(rows, state.conversation_layout.animation_rows);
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

/// Opt-in visual fixture export; never connects to a provider or loads user data.
#[tokio::test]
#[ignore = "exports current spacing fixtures for visual review"]
async fn export_tui_spacing_baseline() {
    struct Answer;
    impl Model for Answer {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse::final_text(
                "## Review result / 检查结果\n\nThe entry delegates to the worker.\n入口负责校验，工作模块执行任务。\n\n- `src/main.rs`: entry\n- `src/worker.rs`: execution\n\n```rust\nfn run() {\n    worker::execute();\n}\n```",
            ))
        }
    }
    fn escape(value: &str) -> String {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }
    let directory = std::env::var_os("CBA_TUI_SPACING_OUTPUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("docs/assets/tui-spacing"));
    std::fs::create_dir_all(&directory).unwrap();
    let mut cases = Vec::new();
    for language in ["zh-Hans", "zh-Hant", "en"] {
        cases.push((
            format!("answer-{language}-wide"),
            language,
            "answer",
            100,
            32,
        ));
        cases.push((
            format!("answer-{language}-narrow"),
            language,
            "answer",
            40,
            24,
        ));
    }
    for (kind, width, height) in [
        ("empty", 100, 32),
        ("running-queue", 100, 32),
        ("error", 40, 16),
        ("multiline", 40, 16),
        ("language-popup", 100, 32),
        ("language-popup-narrow", 40, 24),
        ("running-queue-narrow", 40, 24),
        ("multiline-wide", 100, 32),
    ] {
        cases.push((kind.to_owned(), "zh-Hans", kind, width, height));
    }
    let mut index = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>TUI spacing baseline</title><style>body{background:#202326;color:#eee;font:16px sans-serif;margin:24px}article{margin-bottom:40px}img{max-width:100%;border:1px solid #555}</style><h1>Current Ratatui spacing fixtures</h1><p>Actual TestBackend cells from the production draw function; synthetic public fixture data. Browser font rendering is illustrative, not a native terminal screenshot. Body text intentionally remains bilingual in every locale.</p>",
    );
    for (name, language, kind, width, height) in cases {
        let mut state = state();
        state.locale = codebase_agent::i18n::LocaleSnapshot::new(language).unwrap();
        state.managed_commands = true;
        if kind == "answer" {
            state.begin_turn("Explain the entry / 解释入口".into());
            let mut agent = Agent::new(
                Answer,
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("fixture-thread", "fixture-session").unwrap(),
            );
            state.finish_turn(agent.run_turn("Explain the entry / 解释入口").await);
        } else if kind.starts_with("running-queue") {
            tools(&mut state);
            state.activity.phase = RunPhase::Request { compaction: false };
            state
                .delivery
                .pending_inputs
                .enqueue("Next: check error handling / 下一步检查错误处理".into())
                .unwrap();
            state.input.insert("Current draft / 当前草稿");
        } else if kind == "error" {
            state.input.insert("/unknown");
            state.report_input_feedback(ComposerFeedback::UnknownCommand("/unknown".into()));
        } else if kind.starts_with("multiline") {
            state.input.insert("First line / 第一行\nSecond line: preserve text and cursor when wrapping.\n第三行：中文长输入也应该保持自然换行。\nFourth line\nFifth line\nSixth line");
        } else if kind.starts_with("language-popup") {
            state.app_settings = Some(settings_panel::SettingsPanel::new(true, language));
        }
        state.delivery.steering_enabled = true;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let rgb = |color, default| match color {
            ratatui::style::Color::Rgb(r, g, b) => [r, g, b],
            _ => default,
        };
        let cells = terminal.backend().buffer().content().iter().map(|cell| serde_json::json!({"text":cell.symbol(),"fg":rgb(cell.fg,[214,223,231]),"bg":rgb(cell.bg,[12,12,12]),"bold":cell.modifier.contains(ratatui::style::Modifier::BOLD)})).collect::<Vec<_>>();
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\"><rect width=\"100%\" height=\"100%\" fill=\"#0c0c0c\"/>",
            width * 10,
            height * 20,
            width * 10,
            height * 20
        );
        for (i, cell) in terminal.backend().buffer().content().iter().enumerate() {
            let [r, g, b] = rgb(cell.bg, [12, 12, 12]);
            svg.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"20\" fill=\"rgb({r},{g},{b})\"/>",
                i % usize::from(width) * 10,
                i / usize::from(width) * 20
            ));
        }
        for y in 0..height {
            let mut x = 0;
            while x < width {
                let cell = &terminal.backend().buffer()[(x, y)];
                let columns = cell.symbol().width().max(1) as u16;
                let [r, g, b] = rgb(cell.fg, [214, 223, 231]);
                if !cell.symbol().trim().is_empty() {
                    svg.push_str(&format!("<text x=\"{}\" y=\"{}\" font-family=\"Consolas,Microsoft YaHei,monospace\" font-size=\"16\" textLength=\"{}\" lengthAdjust=\"spacingAndGlyphs\" fill=\"rgb({r},{g},{b})\"{}>{}</text>",x*10,y*20+16,columns*10,if cell.modifier.contains(ratatui::style::Modifier::BOLD) {" font-weight=\"bold\""} else {""},escape(cell.symbol())));
                }
                x += columns;
            }
        }
        svg.push_str("</svg>");
        std::fs::write(directory.join(format!("{name}.svg")), svg).unwrap();
        let rect = |area: Rect| serde_json::json!({"x":area.x,"y":area.y,"width":area.width,"height":area.height});
        let rows = (0..height)
            .map(|y| {
                let mut text = String::new();
                let mut x = 0;
                while x < width {
                    let cell = &terminal.backend().buffer()[(x, y)];
                    text.push_str(cell.symbol());
                    x += cell.symbol().width().max(1) as u16;
                }
                serde_json::json!({"y":y,"text":text.trim_end()})
            })
            .collect::<Vec<_>>();
        std::fs::write(directory.join(format!("{name}.json")),serde_json::to_vec(&serde_json::json!({"fixture":kind,"locale":language,"width":width,"height":height,"input":rect(state.input_region),"body":rect(state.body_area),"help_rows":height.saturating_sub(state.input_region.bottom()),"rows":rows,"cells":cells})).unwrap()).unwrap();
        index.push_str(&format!("<article><h2>{name} ({width} × {height})</h2><img src=\"{name}.svg\" alt=\"{name}\"><p><a href=\"{name}.json\">Cell and geometry data</a></p></article>"));
    }
    std::fs::write(directory.join("index.html"), index).unwrap();
}

/// Production draw cells for the conversation design review; all inputs are public fixtures.
#[test]
fn tool_group_and_answer_have_a_separate_visual_boundary() {
    for expanded in [false, true] {
        let mut state = state();
        let group = tools(&mut state);
        state
            .conversation
            .group_mut(group)
            .unwrap()
            .set_expanded(expanded);
        let answer = state.conversation.push_message(
            MessagePresentation::Agent,
            "Agent",
            "final answer",
            DeliveryState::Delivered,
        );
        render(&mut state, 64, 30);
        let lines = &state.conversation_layout.lines;
        let first = lines
            .iter()
            .position(|line| line.position.entry == answer)
            .unwrap();
        assert!(lines[first - 1].text.is_empty());
        assert_eq!(lines[first - 1].position.entry, group);
        assert_ne!(lines[first - 1].position.field, 0);
        assert!(lines[first - 2].position <= lines[first - 1].position);
        assert_eq!(lines[first].text, "final answer");
    }
}

/// Opt-in export, never calls a model or reads user data.
#[test]
#[ignore = "exports conversation design comparison fixtures"]
fn export_conversation_design() {
    let examples: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/tui/conversation-design-scenarios.json"
    ))
    .unwrap();
    let directory = std::path::PathBuf::from("docs/assets/conversation-design/implemented");
    std::fs::create_dir_all(&directory).unwrap();
    for kind in [
        "short",
        "long-user",
        "multi",
        "long",
        "tools",
        "tools-collapsed",
        "tools-details",
        "tools-failure",
        "tool-states",
        "states",
    ] {
        for width in [64u16, 36] {
            let mut state = state();
            state.locale = codebase_agent::i18n::LocaleSnapshot::new("zh-Hans").unwrap();
            let fixture = &examples[kind];
            for message in fixture["messages"].as_array().unwrap() {
                let role = message[0].as_str().unwrap();
                let body = message[1].as_str().unwrap();
                if role == "process" {
                    let group_id = state
                        .conversation
                        .push_activity(ActivityGroup::new(state.session_id.clone(), Some(1)));
                    if kind == "tool-states" {
                        // A state catalogue, not a real turn: do not finish the group,
                        // since finish reconciles outstanding calls into terminal states.
                        for (index, (status, name)) in [
                            (ToolStatus::Queued, "queued"),
                            (ToolStatus::Running, "running"),
                            (ToolStatus::Success, "success"),
                            (ToolStatus::Failure, "failure"),
                            (ToolStatus::Rejected, "rejected"),
                            (ToolStatus::Skipped, "skipped"),
                            (ToolStatus::Aborted, "aborted"),
                            (ToolStatus::Unknown, "unknown"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let call_id = index as u64 + 1;
                            state
                                .conversation
                                .group_mut(group_id)
                                .unwrap()
                                .add_tool(call_id)
                                .status = status;
                            state.conversation.tools.insert(
                                (state.session_id.clone(), call_id),
                                ToolDetail {
                                    tool_name: "read_file".into(),
                                    arguments: Some(format!(r#"{{"path":"src/{name}.rs"}}"#)),
                                    output: None,
                                    is_error: status == ToolStatus::Failure,
                                    approval: None,
                                    ..ToolDetail::default()
                                },
                            );
                        }
                        let group = state.conversation.group_mut(group_id).unwrap();
                        group.outcome = GroupOutcome::Running;
                        group.set_expanded(true);
                        continue;
                    }
                    for (call_id, name, arguments, output) in [
                        (
                            1,
                            "read_file",
                            r#"{"path":"src/main.rs"}"#,
                            "1: fn main() {\n2:     let config = load_config();\n3: }",
                        ),
                        (
                            2,
                            "search_text",
                            r#"{"query":"config error","path":"src"}"#,
                            "src/config.rs:42: config error: invalid format",
                        ),
                    ] {
                        let failed = kind == "tools-failure" && call_id == 2;
                        let node = state
                            .conversation
                            .group_mut(group_id)
                            .unwrap()
                            .add_tool(call_id);
                        node.status = if failed {
                            ToolStatus::Failure
                        } else {
                            ToolStatus::Success
                        };
                        node.expanded = kind == "tools-details" || failed;
                        state.conversation.tools.insert(
                            (state.session_id.clone(), call_id),
                            ToolDetail {
                                tool_name: name.into(),
                                arguments: Some(arguments.into()),
                                output: Some(
                                    if failed {
                                        "搜索 src 失败：目录不存在。"
                                    } else {
                                        output
                                    }
                                    .into(),
                                ),
                                is_error: failed,
                                approval: None,
                                ..ToolDetail::default()
                            },
                        );
                    }
                    let group = state.conversation.group_mut(group_id).unwrap();
                    group.finish(
                        if kind == "tools-failure" {
                            GroupOutcome::Failed
                        } else {
                            GroupOutcome::Completed
                        },
                        false,
                    );
                    group.set_expanded(kind != "tools-collapsed");
                    continue;
                }
                let presentation = if role == "user" {
                    MessagePresentation::User
                } else {
                    MessagePresentation::Agent
                };
                let delivery = match message.get(3).and_then(|v| v.as_str()) {
                    Some("submitting") => DeliveryState::Submitting,
                    Some("failed") => DeliveryState::SubmissionFailed,
                    Some("preview") => DeliveryState::Preview,
                    Some("audit") => DeliveryState::Audit,
                    _ => DeliveryState::Delivered,
                };
                let id = state.conversation.push_message(
                    presentation,
                    if role == "user" { "You" } else { "Agent" },
                    body,
                    delivery,
                );
                if let Some(time) = message
                    .get(2)
                    .and_then(|v| v.as_str())
                    .filter(|v| !v.is_empty())
                {
                    let seconds: u64 = time.split_whitespace().next().unwrap().parse().unwrap();
                    state.conversation.set_elapsed(id, seconds * 1000);
                }
            }
            // Four columns belong to the existing outer conversation padding.
            // Extra height keeps every fixture visible; crop only after production draw.
            let mut terminal = Terminal::new(TestBackend::new(width + 4, 150)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let content = state.regions.conversation_content();
            assert_eq!(content.width, width);
            let height = u16::try_from(state.conversation_layout.lines.len())
                .unwrap()
                .max(1);
            assert!(
                height <= content.height,
                "fixture must fit without scrolling"
            );
            let rgb = |color, default| match color {
                ratatui::style::Color::Rgb(r, g, b) => [r, g, b],
                _ => default,
            };
            let mut cells = Vec::new();
            let mut rows = Vec::new();
            for y in 0..height {
                let mut row = String::new();
                let mut x = 0;
                while x < width {
                    let cell = &terminal.backend().buffer()[(content.x + x, content.y + y)];
                    row.push_str(cell.symbol());
                    x += cell.symbol().width().max(1) as u16;
                }
                rows.push(row.trim_end().to_owned());
                for x in 0..width {
                    let cell = &terminal.backend().buffer()[(content.x + x, content.y + y)];
                    cells.push(serde_json::json!({"text":cell.symbol(),"fg":rgb(cell.fg,[214,223,231]),"bg":rgb(cell.bg,[12,12,12]),"bold":cell.modifier.contains(Modifier::BOLD),"columns":cell.symbol().width().max(1)}));
                }
            }
            let data = serde_json::json!({"fixture":kind,"locale":"zh-Hans","width":width,"height":height,"crop":{"x":content.x,"y":content.y},"rows":rows,"cells":cells});
            std::fs::write(
                directory.join(format!("{kind}-{width}.json")),
                serde_json::to_vec(&data).unwrap(),
            )
            .unwrap();
        }
    }
}

fn command_card_fixture() -> (
    TuiState,
    usize,
    codebase_agent::command_activity::CommandActivity,
) {
    use codebase_agent::command_activity::*;
    let mut state = state();
    let group = state
        .conversation
        .push_activity(ActivityGroup::new(state.session_id.clone(), Some(1)));
    state
        .conversation
        .group_mut(group)
        .unwrap()
        .add_tool(7)
        .status = ToolStatus::Success;
    state.conversation.tools.insert(
        (state.session_id.clone(), 7),
        ToolDetail {
            tool_name: "run_command".into(),
            output: Some(r#"{"process_id":"command-1","state":"running"}"#.into()),
            ..Default::default()
        },
    );
    let activity = CommandActivity {
        thread_id: state.thread_id.clone(),
        session_id: state.session_id.clone(),
        origin_turn: 1,
        origin_step: 1,
        origin_call: 7,
        process_id: "command-1".into(),
        state: CommandActivityState::Running,
        exit_code: None,
        stop_reason: None,
        resources_reclaimed: false,
        continuation: CommandContinuation::Resume,
    };
    (state, group, activity)
}
fn command_card_lines(state: &TuiState, group: usize) -> String {
    state
        .conversation
        .group(group)
        .unwrap()
        .lines_localized(
            group,
            140,
            &state.conversation.tools,
            None,
            false,
            &state.locale,
        )
        .into_iter()
        .map(|line| line.text)
        .collect::<Vec<_>>()
        .join("\n")
}
#[test]
fn background_command_card_survives_normal_turn_and_updates_in_place() {
    use codebase_agent::command_activity::*;
    let (mut state, group, mut fact) = command_card_fixture();
    let source = state.conversation.tools[&(state.session_id.clone(), 7)]
        .output
        .clone();
    state.observe(RunObservation::CommandActivity {
        activity: fact.clone(),
    });
    state
        .conversation
        .group_mut(group)
        .unwrap()
        .finish(GroupOutcome::Completed, false);
    assert!(!state.conversation.group(group).unwrap().expanded);
    let running = command_card_lines(&state, group);
    assert!(running.contains("后台运行中 · 完成后继续"), "{running}");
    let count = state.conversation.len();
    let revision = state.conversation.messages[0].revision;
    fact.state = CommandActivityState::Exited;
    fact.exit_code = Some(17);
    fact.resources_reclaimed = true;
    state.observe(RunObservation::CommandActivity {
        activity: fact.clone(),
    });
    assert_eq!(state.conversation.len(), count);
    assert!(state.conversation.messages[0].revision > revision);
    let final_text = command_card_lines(&state, group);
    assert!(
        final_text.contains("exit=17") && final_text.contains('×'),
        "{final_text}"
    );
    assert!(!final_text.contains("后台运行中"));
    let revision = state.conversation.messages[0].revision;
    state.observe(RunObservation::CommandActivity {
        activity: fact.clone(),
    });
    fact.state = CommandActivityState::Running;
    fact.exit_code = None;
    fact.resources_reclaimed = false;
    state.observe(RunObservation::CommandActivity { activity: fact });
    assert_eq!(state.conversation.messages[0].revision, revision);
    assert_eq!(
        state.conversation.tools[&(state.session_id.clone(), 7)].output,
        source
    );
}
#[test]
fn command_activity_identity_rejects_cross_turn_process_and_session() {
    let (mut state, group, fact) = command_card_fixture();
    for bad in 0..4 {
        let mut event = fact.clone();
        match bad {
            0 => event.session_id.push_str("-other"),
            1 => event.origin_turn += 1,
            2 => event.process_id.push_str("-other"),
            _ => event.thread_id.push_str("-other"),
        }
        state.observe(RunObservation::CommandActivity { activity: event });
        assert!(
            state.conversation.tools[&(state.session_id.clone(), 7)]
                .command_activity
                .is_none()
        );
    }
    state
        .conversation
        .group_mut(group)
        .unwrap()
        .set_expanded(false);
    state.observe(RunObservation::CommandActivity { activity: fact });
    assert!(
        !command_card_lines(&state, group).contains("后台运行中"),
        "Manual collapse is respected"
    );
}
#[test]
fn notify_only_command_never_promises_resume_and_unknown_is_not_success() {
    use codebase_agent::command_activity::*;
    let (mut state, group, mut fact) = command_card_fixture();
    fact.continuation = CommandContinuation::Notify;
    state.observe(RunObservation::CommandActivity {
        activity: fact.clone(),
    });
    let text = command_card_lines(&state, group);
    assert!(
        text.contains("后台运行中") && !text.contains("完成后继续"),
        "{text}"
    );
    fact.state = CommandActivityState::Unknown;
    state.observe(RunObservation::CommandActivity { activity: fact });
    let text = command_card_lines(&state, group);
    assert!(
        text.contains("最终状态未确认") && !text.contains('✓'),
        "{text}"
    );
}
#[test]
fn cold_legacy_running_receipt_is_unknown_not_a_completed_command() {
    let (mut state, group, _) = command_card_fixture();
    state
        .conversation
        .tools
        .get_mut(&(state.session_id.clone(), 7))
        .unwrap()
        .command_state_unknown = true;
    let text = command_card_lines(&state, group);
    assert!(
        text.contains("最终状态未确认") && !text.contains('✓'),
        "{text}"
    );
}
#[test]
fn command_followup_begin_does_not_add_a_user_message_or_clear_draft() {
    let mut state = state();
    state.input = String::from("unsent draft").into();
    let before = state.input.clone();
    let count = state.conversation.len();
    state.begin_task(false);
    assert_eq!(state.input.text, before.text);
    assert_eq!(state.input.cursor_byte, before.cursor_byte);
    assert_eq!(state.conversation.len(), count);
    assert!(state.running);
}
