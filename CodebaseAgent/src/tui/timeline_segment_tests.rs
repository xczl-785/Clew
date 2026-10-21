use super::*;
use codebase_agent::{
    AgentLimits, ContentScope, ModelError, ModelRequest, ModelResponse, ProcessContent,
    ProviderCallId, ScriptedTool, SessionIdentity, ToolCallIntent, ToolResult,
};

// Obtain real opaque scope/call identities, then drive only the display projection.
async fn started() -> (TuiState, ContentScope, RunObservation) {
    struct ModelScript(bool);
    impl Model for ModelScript {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            if self.0 {
                return Ok(ModelResponse::final_text("done"));
            }
            self.0 = true;
            Ok(ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("call"),
                "read_file",
                "{}",
            )))
        }
    }
    let mut ui = TuiState::new(super::tests::metadata());
    ui.delivery.steering_enabled = true;
    let input = ui
        .delivery
        .pending_inputs
        .create("question".into())
        .unwrap();
    ui.begin_input_turn(&input);
    let (observer, mut receiver) = observation_channel();
    let mut agent = Agent::with_tool_executor(
        ModelScript(false),
        ScriptedTool::from_results([ToolResult::success("result")]),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(observer);
    agent
        .run_turn_with_steering(input, &TurnCancellation::new())
        .await
        .unwrap();
    let mut scope = None;
    let mut invocation = None;
    while let Some(Some(event)) = receiver.next().now_or_never() {
        if scope.is_none() {
            ui.observe(event.clone());
            if let RunObservation::ContentStarted(value) = &event {
                scope = Some(value.clone());
            }
        }
        if matches!(event, RunObservation::ToolInvocation { .. }) {
            invocation = Some(event);
        }
    }
    (ui, scope.unwrap(), invocation.unwrap())
}

fn process(ui: &mut TuiState, scope: &ContentScope, id: &str, text: &str) {
    ui.observe(RunObservation::AssistantProcessMessageCommitted {
        thread_id: scope.thread_id.clone(),
        session_id: scope.session_id.clone(),
        turn_id: scope.turn_id,
        step_id: scope.step_id,
        message_id: id.into(),
        content: text.into(),
    });
}
fn user(ui: &mut TuiState, scope: &ContentScope, id: &str, text: &str) {
    ui.record_user_message(
        scope.thread_id.as_str(),
        scope.session_id.as_str(),
        scope.turn_id,
        id.into(),
        text.into(),
    );
}
fn answer(ui: &mut TuiState, scope: &ContentScope, text: &str) {
    ui.commit_answer(
        scope.thread_id.as_str(),
        scope.session_id.as_str(),
        scope.turn_id,
        scope.step_id,
        text.into(),
    );
}
fn text(ui: &mut TuiState) -> String {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    terminal.draw(|frame| draw(frame, ui)).unwrap();
    ui.conversation_layout
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
fn ordered(text: &str, parts: &[&str]) {
    let mut remaining = text;
    for part in parts {
        let at = remaining
            .find(part)
            .unwrap_or_else(|| panic!("missing/inverted {part}: {text}"));
        remaining = &remaining[at + part.len()..];
    }
}
fn segments(ui: &TuiState) -> Vec<usize> {
    ui.conversation
        .messages
        .iter()
        .filter(|m| m.activity.is_some())
        .map(|m| m.id)
        .collect()
}

#[tokio::test]
async fn steer_segments_share_disclosure_and_keep_late_tool_output_in_its_original_slot() {
    let (mut ui, scope, invocation) = started().await;
    let group = ui.active_group.unwrap();
    process(&mut ui, &scope, "before", "process-before");
    ui.observe(invocation.clone());
    let tool = &ui.conversation.group(group).unwrap().nodes[1];
    let tool_anchor = (tool.segment, tool.id + 1);
    user(&mut ui, &scope, "one", "supplement-one");
    process(&mut ui, &scope, "middle", "process-middle");
    user(&mut ui, &scope, "two", "supplement-two");
    process(&mut ui, &scope, "after", "process-after");
    answer(&mut ui, &scope, "final-answer");
    let entries = segments(&ui);
    assert_eq!(entries.len(), 3);
    ordered(
        &text(&mut ui),
        &[
            "process-before",
            "supplement-one",
            "process-middle",
            "supplement-two",
            "process-after",
            "final-answer",
        ],
    );
    // The later event updates the original tool, never the segment after the user.
    let RunObservation::ToolInvocation {
        turn_id,
        step_id,
        call_id,
        ..
    } = invocation
    else {
        unreachable!()
    };
    ui.observe(RunObservation::ToolOutput {
        turn_id,
        step_id,
        call_id,
        content: "late-result".into(),
        is_error: false,
    });
    ui.selected_activity = Some(tool_anchor);
    ui.toggle_activity(Some(true));
    ordered(&text(&mut ui), &["late-result", "supplement-one"]);
    ui.selected_activity = Some((entries[1], 0));
    ui.toggle_activity(Some(false));
    let folded = text(&mut ui);
    for hidden in [
        "process-before",
        "process-middle",
        "process-after",
        "late-result",
    ] {
        assert!(!folded.contains(hidden));
    }
    ordered(
        &folded,
        &["supplement-one", "supplement-two", "final-answer"],
    );
    assert!(
        entries
            .iter()
            .all(|id| !ui.conversation.group(*id).unwrap().expanded)
    );
    ui.selected_activity = Some((entries[2], 0));
    ui.toggle_activity(Some(true));
    assert!(text(&mut ui).contains("late-result"));
}

#[tokio::test]
async fn commentary_precedes_existing_final_preview_and_committed_answer_is_a_boundary() {
    let (mut ui, scope, _) = started().await;
    ui.observe(RunObservation::ContentSnapshot {
        scope: scope.clone(),
        text: "candidate-final".into(),
    });
    let candidate = ui.active_answer.unwrap();
    process(&mut ui, &scope, "commentary", "late-commentary");
    ordered(&text(&mut ui), &["late-commentary", "candidate-final"]);
    answer(&mut ui, &scope, "committed-final");
    assert_eq!(
        ui.conversation
            .messages
            .iter()
            .find(|m| m.source.contains("committed-final"))
            .unwrap()
            .id,
        candidate
    );
    process(&mut ui, &scope, "next", "next-work");
    ordered(
        &text(&mut ui),
        &["late-commentary", "committed-final", "next-work"],
    );
    assert_eq!(segments(&ui).len(), 2);
}

#[tokio::test]
async fn preview_reconciliation_and_retry_preserve_later_segment_node_identity() {
    let (mut ui, scope, invocation) = started().await;
    let snapshot = |text: &str| RunObservation::ProcessSnapshot {
        scope: scope.clone(),
        messages: vec![ProcessContent {
            output_index: 0,
            content: text.into(),
            message_id: Some("preview".into()),
        }],
    };
    ui.observe(snapshot("old-preview"));
    let original = ui
        .conversation
        .group(ui.active_group.unwrap())
        .unwrap()
        .nodes[0]
        .segment;
    user(&mut ui, &scope, "one", "supplement");
    ui.observe(invocation);
    let group = ui.active_group.unwrap();
    let node = &ui.conversation.group(group).unwrap().nodes[1];
    let anchor = (node.segment, node.id + 1);
    ui.observe(snapshot("updated-original"));
    assert_eq!(segments(&ui).len(), 2);
    assert_eq!(
        ui.conversation.group(group).unwrap().nodes[0].segment,
        original
    );
    ordered(
        &text(&mut ui),
        &["updated-original", "supplement", "读取文件"],
    );
    // Retry removes the earlier node; the later node's ID/segment must not shift.
    let mut retry = scope.clone();
    retry.attempt += 1;
    ui.observe(RunObservation::ContentStarted(retry.clone()));
    let remaining = &ui.conversation.group(group).unwrap().nodes[0];
    assert_eq!((remaining.segment, remaining.id + 1), anchor);
    assert!(matches!(remaining.content, ActivityNode::Tool(_)));
    assert!(ui.activity_targets().contains(&anchor));
    ui.observe(RunObservation::ProcessSnapshot {
        scope: retry,
        messages: vec![ProcessContent {
            output_index: 1,
            content: "audit-process".into(),
            message_id: None,
        }],
    });
    ui.finish_turn(Err(TurnError::Cancelled));
    assert!(text(&mut ui).contains("audit-process"));
    assert!(!text(&mut ui).contains("updated-original"));
}

#[tokio::test]
async fn restored_segments_match_live_durable_message_order_and_share_final_outcome() {
    let (mut ui, scope, invocation) = started().await;
    process(&mut ui, &scope, "before", "process-before");
    ui.observe(invocation.clone());
    user(&mut ui, &scope, "one", "supplement");
    process(&mut ui, &scope, "after", "process-after");
    answer(&mut ui, &scope, "final-answer");
    let RunObservation::ToolInvocation { call_id, .. } = invocation else {
        unreachable!()
    };
    let mut metadata = super::tests::metadata();
    metadata.restored_session = Some(RestoredSessionView {
        history_entries: 5,
        context: None,
        conversation: vec![
            RestoredConversationEntry::TurnStarted {
                session_id: "session".into(),
                turn_id: scope.turn_id.value(),
            },
            RestoredConversationEntry::UserMessage("question".into()),
            RestoredConversationEntry::AssistantProcessMessage {
                session_id: "session".into(),
                turn_id: scope.turn_id.value(),
                message_id: "before".into(),
                content: "process-before".into(),
            },
            RestoredConversationEntry::ToolCall(codebase_agent::ThreadToolCall {
                sequence: 1,
                session_id: "session".into(),
                turn_id: scope.turn_id.value(),
                step_id: Some(scope.step_id.value()),
                call_id: call_id.value(),
                tool_name: "read_file".into(),
                arguments: "{}".into(),
                output: Some("saved-result".into()),
                is_error: false,
                outcome_unknown: false,
            }),
            RestoredConversationEntry::UserMessage("supplement".into()),
            RestoredConversationEntry::AssistantProcessMessage {
                session_id: "session".into(),
                turn_id: scope.turn_id.value(),
                message_id: "after".into(),
                content: "process-after".into(),
            },
            RestoredConversationEntry::AssistantMessage {
                content: "final-answer".into(),
                delivered: true,
            },
            RestoredConversationEntry::TurnCompleted {
                elapsed_ms: Some(2345),
            },
        ],
    });
    let mut restored = TuiState::new(metadata);
    let entries = segments(&restored);
    assert_eq!(entries.len(), 2);
    assert!(
        entries
            .iter()
            .all(|id| restored.conversation.group(*id).unwrap().outcome == GroupOutcome::Completed)
    );
    assert!(
        entries
            .iter()
            .all(|id| !restored.conversation.group(*id).unwrap().expanded)
    );
    restored.selected_activity = Some((entries[1], 0));
    restored.toggle_activity(Some(true));
    let expected = [
        "question",
        "process-before",
        "supplement",
        "process-after",
        "final-answer",
    ];
    ordered(&text(&mut restored), &expected);
    ordered(&text(&mut ui), &expected);
    assert_eq!(
        restored
            .conversation
            .messages
            .iter()
            .filter(|message| message.elapsed_ms.is_some())
            .count(),
        1
    );
}
