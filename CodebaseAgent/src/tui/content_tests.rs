use super::*;
use codebase_agent::{
    Agent, AgentLimits, Model, ModelContentObserver, ModelContentUpdate, ModelError,
    ModelErrorKind, ModelRequest, ModelResponse, ModelSample, SessionIdentity,
};
use std::collections::VecDeque;

#[tokio::test]
async fn process_channel_coalesces_all_messages_and_flushes_before_acceptance() {
    let (observer, mut seed) = observation_channel();
    let mut runtime = agent(
        script(vec![Ok(ModelResponse::final_text("answer"))]),
        observer,
    );
    runtime.run_turn("question").await.unwrap();
    let mut scope = None;
    let mut accepted = None;
    while let Some(Some(event)) = seed.next().now_or_never() {
        match &event {
            RunObservation::ContentStarted(value) => scope = Some(value.clone()),
            RunObservation::Trace(record)
                if matches!(record.event(), TraceEvent::ModelReturnedFinalAnswer) =>
            {
                accepted = Some(event)
            }
            _ => {}
        }
    }
    let scope = scope.unwrap();
    let (mut sender, mut receiver) = observation_channel();
    sender
        .observe(&RunObservation::ContentStarted(scope.clone()))
        .unwrap();
    sender
        .observe(&RunObservation::ContentWithdrawn(scope.clone()))
        .unwrap();
    for n in 0..10_000 {
        sender
            .observe(&RunObservation::ProcessSnapshot {
                scope: scope.clone(),
                messages: vec![
                    codebase_agent::ProcessContent {
                        output_index: 1,
                        content: "first".into(),
                        message_id: Some("step-1-process-0".into()),
                    },
                    codebase_agent::ProcessContent {
                        output_index: 3,
                        content: format!("second {n}"),
                        message_id: Some("step-1-process-1".into()),
                    },
                ],
            })
            .unwrap();
    }
    let accepted = accepted.unwrap();
    sender.observe(&accepted).unwrap();
    sender
        .observe(&RunObservation::ProcessSnapshot {
            scope,
            messages: vec![],
        })
        .unwrap();
    let mut events = Vec::new();
    while let Some(Some(event)) = receiver.next().now_or_never() {
        events.push(event);
    }
    assert_eq!(events.len(), 4);
    let RunObservation::ProcessSnapshot { messages, .. } = &events[2] else {
        panic!("process mapping precedes acceptance");
    };
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "second 9999");
    assert_eq!(events[3], accepted);
}

#[tokio::test]
async fn steering_receipts_commit_messages_before_turn_finish_and_ignore_duplicates() {
    let (observer, mut events) = observation_channel();
    let mut runtime = agent(
        script(vec![Ok(ModelResponse::final_text("committed"))]),
        observer,
    );
    let mut ui = state();
    ui.delivery.steering_enabled = true;
    let initial = codebase_agent::TurnInput::new("input-1", "question").unwrap();
    ui.begin_input_turn(&initial);
    let original = ui.conversation.messages.last().unwrap().id;
    assert_eq!(
        ui.conversation.messages.last().unwrap().delivery,
        DeliveryState::Submitting
    );
    assert!(ui.pending_lines(100).is_empty());
    let result = runtime
        .run_turn_with_steering(initial, &TurnCancellation::new())
        .await;
    while let Some(Some(event)) = events.next().now_or_never() {
        if let RunObservation::UserMessageRecorded {
            thread_id,
            session_id,
            turn_id,
            ..
        } = &event
        {
            ui.record_user_message(
                thread_id.as_str(),
                session_id.as_str(),
                *turn_id,
                "stale-input".into(),
                "stale".into(),
            );
            assert!(ui.delivery.pending_inputs.starting());
        }
        ui.observe(event.clone());
        if matches!(
            event,
            RunObservation::UserMessageRecorded { .. }
                | RunObservation::AssistantMessageCommitted { .. }
        ) {
            ui.observe(event);
        }
    }
    let user = ui
        .conversation
        .messages
        .iter()
        .filter(|m| matches!(m.presentation, MessagePresentation::User))
        .collect::<Vec<_>>();
    assert_eq!(user.len(), 1);
    assert_eq!(user[0].id, original);
    assert_eq!(user[0].source, "You\nquestion");
    assert_eq!(user[0].delivery, DeliveryState::Delivered);
    assert!(!ui.delivery.pending_inputs.starting());
    assert!(
        ui.conversation
            .messages
            .iter()
            .any(|m| m.source == "Agent\ncommitted"),
        "committed reply must be visible while Turn is still running"
    );
    ui.finish_turn(result);
    assert_eq!(
        ui.conversation
            .messages
            .iter()
            .filter(|m| m.source == "Agent\ncommitted")
            .count(),
        1
    );
}

struct Script {
    results: VecDeque<Result<ModelResponse, ModelError>>,
    snapshots: usize,
    cancel: Option<TurnCancellation>,
}
impl Model for Script {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.results.pop_front().unwrap()
    }
    async fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        for n in 0..self.snapshots {
            observer.observe(ModelContentUpdate::Snapshot(format!("candidate {n}")));
        }
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
            tokio::task::yield_now().await;
        }
        self.sample(request).await.map(ModelSample::without_usage)
    }
}
fn script(results: Vec<Result<ModelResponse, ModelError>>) -> Script {
    Script {
        results: results.into(),
        snapshots: 10_000,
        cancel: None,
    }
}
fn state() -> TuiState {
    TuiState::new(super::tests::metadata())
}
fn agent(model: Script, observer: content_channel::ChannelObserver) -> Agent<Script> {
    Agent::new(
        model,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(observer)
}

#[tokio::test]
async fn many_snapshots_coalesce_and_finalize_once_without_late_revival() {
    let (sender, mut receiver) = observation_channel();
    let mut agent = agent(
        script(vec![Ok(ModelResponse::final_text("canonical"))]),
        sender,
    );
    let mut state = state();
    state.begin_turn("question".into());
    let result = agent.run_turn("question").await;
    let mut scope = None;
    let mut snapshots = 0;
    let mut facts = 0;
    while let Some(Some(event)) = receiver.next().now_or_never() {
        if let RunObservation::ContentStarted(s) = &event {
            scope = Some(s.clone());
        }
        if matches!(event, RunObservation::ContentSnapshot { .. }) {
            snapshots += 1;
        }
        facts += 1;
        state.observe(event);
    }
    assert_eq!(snapshots, 1);
    assert!(facts < 30);
    assert!(state.active_answer.is_some());
    state.finish_turn(result);
    let scope = scope.unwrap();
    state.observe(RunObservation::ContentSnapshot {
        scope: scope.clone(),
        text: "late".into(),
    });
    assert_eq!(
        state
            .conversation
            .messages
            .iter()
            .filter(|m| matches!(m.presentation, MessagePresentation::Agent))
            .count(),
        1
    );
    assert!(state.conversation.join("\n").contains("canonical"));
    assert!(!state.conversation.join("\n").contains("candidate"));
    state.begin_turn("next".into());
    state.observe(RunObservation::ContentStarted(scope.clone()));
    state.observe(RunObservation::ContentSnapshot {
        scope,
        text: "old turn".into(),
    });
    assert!(state.active_answer.is_none());
}

#[tokio::test]
async fn failed_or_cancelled_request_keeps_last_candidate_only_as_audit() {
    for cancelled in [false, true] {
        let cancellation = TurnCancellation::new();
        let mut model = script(vec![Err(ModelError::new(
            ModelErrorKind::InvalidResponse,
            "bad terminal",
        ))]);
        if cancelled {
            model.cancel = Some(cancellation.clone());
        }
        let (sender, mut receiver) = observation_channel();
        let mut agent = agent(model, sender);
        let mut state = state();
        state.begin_turn("question".into());
        let result = agent
            .run_turn_with_cancellation("question", &cancellation)
            .await;
        assert!(result.is_err());
        drain_ready_observations(&mut state, &mut receiver, 128);
        state.finish_turn(result);
        let answers = state
            .conversation
            .messages
            .iter()
            .filter(|m| matches!(m.presentation, MessagePresentation::Agent))
            .collect::<Vec<_>>();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].delivery, DeliveryState::Audit);
        assert!(answers[0].source.contains("candidate 9999"));
        assert!(!state.running);
    }
}

#[tokio::test(start_paused = true)]
async fn retry_discards_old_attempt_and_scopes_new_content() {
    let (sender, mut receiver) = observation_channel();
    let mut agent = agent(
        script(vec![
            Err(ModelError::transient(ModelErrorKind::Unavailable, "retry")),
            Ok(ModelResponse::final_text("canonical")),
        ]),
        sender,
    )
    .with_model_request_timing(
        codebase_agent::ModelRequestTiming::new(Duration::from_secs(2), Duration::from_secs(10))
            .unwrap(),
    )
    .with_model_retry_policy(
        codebase_agent::ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap(),
    )
    .unwrap();
    let mut state = state();
    state.begin_turn("question".into());
    let result = agent.run_turn("question").await;
    let mut scopes = Vec::new();
    while let Some(Some(event)) = receiver.next().now_or_never() {
        if let RunObservation::ContentStarted(scope) = &event {
            scopes.push(scope.clone());
        }
        state.observe(event);
        if scopes.len() == 2 && state.content_scope.as_ref() == scopes.last() {
            state.observe(RunObservation::ContentSnapshot {
                scope: scopes[0].clone(),
                text: "stale retry".into(),
            });
            assert!(!state.conversation.join("\n").contains("stale retry"));
        }
    }
    assert_eq!(scopes.len(), 2);
    assert_eq!(scopes[0].step_id, scopes[1].step_id);
    assert_eq!(scopes[1].attempt, 2);
    state.finish_turn(result);
    assert_eq!(
        state
            .conversation
            .messages
            .iter()
            .filter(|m| matches!(m.presentation, MessagePresentation::Agent))
            .count(),
        1
    );
}

#[tokio::test]
async fn candidate_with_tools_is_withdrawn_before_next_step() {
    let (sender, mut receiver) = observation_channel();
    let mut agent = agent(
        script(vec![
            Ok(ModelResponse::tool_call(
                codebase_agent::ToolCallIntent::new(
                    codebase_agent::ProviderCallId::new("call"),
                    "unknown",
                    "{}",
                ),
            )),
            Ok(ModelResponse::final_text("answer")),
        ]),
        sender,
    );
    let mut state = state();
    state.begin_turn("question".into());
    let result = agent.run_turn("question").await;
    let mut steps = Vec::new();
    while let Some(Some(event)) = receiver.next().now_or_never() {
        if let RunObservation::ContentStarted(scope) = &event {
            steps.push(scope.step_id);
        }
        let tools = matches!(&event,RunObservation::Trace(r) if matches!(r.event(),TraceEvent::ModelReturnedToolCalls{..}));
        state.observe(event);
        if tools {
            assert!(state.active_answer.is_none());
            assert!(state.content_scope.is_none());
        }
    }
    assert_eq!(steps.len(), 2);
    assert_ne!(steps[0], steps[1]);
    state.finish_turn(result);
    assert_eq!(
        state
            .conversation
            .messages
            .iter()
            .filter(|m| matches!(m.presentation, MessagePresentation::Agent))
            .count(),
        1
    );
}

#[tokio::test]
async fn mailbox_rejects_stale_scope_and_withdrawn_snapshots_even_before_ui_polls() {
    let (sender, mut seed) = observation_channel();
    let mut runtime = agent(
        script(vec![Ok(ModelResponse::final_text("answer"))]),
        sender,
    );
    runtime.run_turn("question").await.unwrap();
    let mut first = None;
    while let Some(Some(event)) = seed.next().now_or_never() {
        if let RunObservation::ContentStarted(s) = event {
            first = Some(s);
        }
    }
    let first = first.unwrap();
    let mut second = first.clone();
    second.attempt += 1;
    let (mut sender, mut receiver) = observation_channel();
    for event in [
        RunObservation::ContentStarted(first.clone()),
        RunObservation::ContentSnapshot {
            scope: first.clone(),
            text: "old".into(),
        },
        RunObservation::ContentStarted(second.clone()),
        RunObservation::ContentSnapshot {
            scope: first,
            text: "late old".into(),
        },
        RunObservation::ContentSnapshot {
            scope: second.clone(),
            text: "new".into(),
        },
        RunObservation::ContentWithdrawn(second.clone()),
        RunObservation::ContentSnapshot {
            scope: second,
            text: "late withdrawn".into(),
        },
    ] {
        sender.observe(&event).unwrap();
    }
    let mut count = 0;
    while let Some(Some(event)) = receiver.next().now_or_never() {
        assert!(!matches!(event, RunObservation::ContentSnapshot { .. }));
        count += 1;
    }
    assert_eq!(count, 3);
    drop(receiver);
    let (observer, receiver) = observation_channel();
    drop(receiver);
    let mut runtime = agent(
        script(vec![Ok(ModelResponse::final_text("observer closed"))]),
        observer,
    );
    assert_eq!(
        runtime.run_turn("question").await.unwrap().content(),
        "observer closed"
    );
}

#[tokio::test]
async fn empty_snapshot_clears_late_commentary_without_closing_attempt() {
    let (sender, mut receiver) = observation_channel();
    let mut runtime = agent(
        script(vec![Ok(ModelResponse::final_text("answer"))]),
        sender,
    );
    runtime.run_turn("question").await.unwrap();
    let mut state = state();
    state.begin_turn("question".into());
    let mut scope = None;
    while let Some(Some(event)) = receiver.next().now_or_never() {
        if let RunObservation::ContentStarted(s) = &event {
            scope = Some(s.clone());
            state.observe(event);
            break;
        }
        state.observe(event);
    }
    let scope = scope.unwrap();
    state.observe(RunObservation::ContentSnapshot {
        scope: scope.clone(),
        text: "unknown phase".into(),
    });
    assert!(state.active_answer.is_some());
    state.observe(RunObservation::ContentSnapshot {
        scope: scope.clone(),
        text: String::new(),
    });
    assert!(state.active_answer.is_none());
    assert_eq!(state.content_scope.as_ref(), Some(&scope));
    assert!(!state.conversation.join("\n").contains("unknown phase"));
    state.observe(RunObservation::ContentSnapshot {
        scope,
        text: "actual answer".into(),
    });
    assert!(state.active_answer.is_some());
}

#[tokio::test(start_paused = true)]
async fn preview_throttle_does_not_delay_lifecycle_facts() {
    let (observer, mut seed) = observation_channel();
    let mut runtime = agent(
        script(vec![Ok(ModelResponse::final_text("answer"))]),
        observer,
    );
    runtime.run_turn("question").await.unwrap();
    let mut scope = None;
    while let Some(Some(event)) = seed.next().now_or_never() {
        if let RunObservation::ContentStarted(s) = event {
            scope = Some(s);
        }
    }
    let scope = scope.unwrap();
    let (mut observer, mut receiver) = observation_channel();
    observer
        .observe(&RunObservation::ContentStarted(scope.clone()))
        .unwrap();
    receiver.next().await.unwrap();
    observer
        .observe(&RunObservation::ContentSnapshot {
            scope: scope.clone(),
            text: "one".into(),
        })
        .unwrap();
    assert!(matches!(
        receiver.next().await,
        Some(RunObservation::ContentSnapshot { .. })
    ));
    observer
        .observe(&RunObservation::ContentSnapshot {
            scope: scope.clone(),
            text: "two".into(),
        })
        .unwrap();
    assert!(receiver.next().now_or_never().is_none());
    tokio::time::advance(Duration::from_millis(33)).await;
    assert!(
        matches!(receiver.next().await,Some(RunObservation::ContentSnapshot{text,..}) if text=="two")
    );
    observer
        .observe(&RunObservation::ContentSnapshot {
            scope: scope.clone(),
            text: "three".into(),
        })
        .unwrap();
    observer
        .observe(&RunObservation::ContentWithdrawn(scope))
        .unwrap();
    assert!(matches!(
        receiver.next().now_or_never(),
        Some(Some(RunObservation::ContentWithdrawn(_)))
    ));
    assert!(receiver.next().now_or_never().is_none());
}

#[tokio::test]
async fn queued_attempt_start_always_precedes_its_latest_snapshot() {
    let (observer, mut seed) = observation_channel();
    let mut runtime = agent(
        script(vec![Ok(ModelResponse::final_text("answer"))]),
        observer,
    );
    runtime.run_turn("question").await.unwrap();
    let mut scope = None;
    while let Some(Some(event)) = seed.next().now_or_never() {
        if let RunObservation::ContentStarted(s) = event {
            scope = Some(s);
        }
    }
    let scope = scope.unwrap();
    let mut next = scope.clone();
    next.attempt += 1;
    let (mut observer, mut receiver) = observation_channel();
    for event in [
        RunObservation::ContentStarted(scope.clone()),
        RunObservation::ContentSnapshot {
            scope,
            text: "old".into(),
        },
        RunObservation::ContentStarted(next.clone()),
        RunObservation::ContentSnapshot {
            scope: next.clone(),
            text: "new".into(),
        },
    ] {
        observer.observe(&event).unwrap();
    }
    assert!(matches!(
        receiver.next().await,
        Some(RunObservation::ContentStarted(_))
    ));
    assert!(matches!(receiver.next().await,Some(RunObservation::ContentStarted(s)) if s==next));
    assert!(
        matches!(receiver.next().await,Some(RunObservation::ContentSnapshot{scope:s,text}) if s==next && text=="new")
    );
}

#[tokio::test]
async fn process_stream_updates_in_place_promotes_and_preserves_manual_fold() {
    let (sender, mut receiver) = observation_channel();
    let mut runtime = agent(script(vec![Ok(ModelResponse::final_text("done"))]), sender);
    let mut ui = state();
    ui.begin_turn("question".into());
    let _ = runtime.run_turn("question").await;
    let scope = loop {
        let event = receiver.next().await.unwrap();
        ui.observe(event.clone());
        if let RunObservation::ContentStarted(scope) = event {
            break scope;
        }
    };
    let id = ui.active_group.unwrap();
    let snapshot = |content: &str, message_id: Option<&str>| RunObservation::ProcessSnapshot {
        scope: scope.clone(),
        messages: vec![codebase_agent::ProcessContent {
            output_index: 3,
            content: content.into(),
            message_id: message_id.map(str::to_owned),
        }],
    };
    ui.observe(snapshot("first", None));
    ui.conversation.group_mut(id).unwrap().set_expanded(false);
    ui.observe(RunObservation::ContentWithdrawn(scope.clone()));
    ui.observe(snapshot("complete", Some("step-1-process-0")));
    assert_eq!(ui.conversation.group(id).unwrap().nodes.len(), 1);
    assert!(!ui.conversation.group(id).unwrap().expanded);
    ui.observe(RunObservation::AssistantProcessMessageCommitted {
        thread_id: scope.thread_id.clone(),
        session_id: scope.session_id.clone(),
        turn_id: scope.turn_id,
        step_id: scope.step_id,
        message_id: "step-1-process-0".into(),
        content: "committed".into(),
    });
    ui.observe(snapshot("late", Some("step-1-process-0")));
    let group = ui.conversation.group_mut(id).unwrap();
    assert_eq!(group.nodes.len(), 1);
    assert!(
        matches!(&group.nodes[0].content, ActivityNode::ProcessMessage { content, .. } if content == "committed")
    );
    group.set_expanded(true);
    let lines = group.lines(id, 50, &Default::default(), None, false);
    assert!(lines.iter().any(|line| line.text.contains("committed")));
    assert_eq!(
        lines
            .iter()
            .find(|line| line.text.contains("committed"))
            .unwrap()
            .position
            .part,
        1
    );
    // An earlier output item can acquire its phase only at the terminal snapshot.
    group.update_process_preview(
        &scope,
        codebase_agent::ProcessContent {
            output_index: 0,
            content: "earlier".into(),
            message_id: Some("earlier-id".into()),
        },
    );
    group.add_process_message("earlier-id".into(), "earlier".into());
    let lines = group.lines(id, 50, &Default::default(), None, false);
    let earlier = lines
        .iter()
        .position(|line| line.text.contains("earlier"))
        .unwrap();
    let committed = lines
        .iter()
        .position(|line| line.text.contains("committed"))
        .unwrap();
    assert!(earlier < committed);
    assert_eq!(lines[committed].position.part, 1);
    for replacement in [
        vec![codebase_agent::ProcessContent {
            output_index: 9,
            content: String::new(),
            message_id: Some("discarded".into()),
        }],
        vec![],
    ] {
        ui.observe(RunObservation::ProcessSnapshot {
            scope: scope.clone(),
            messages: vec![codebase_agent::ProcessContent {
                output_index: 9,
                content: "candidate only".into(),
                message_id: None,
            }],
        });
        assert_eq!(ui.conversation.group(id).unwrap().nodes.len(), 3);
        ui.observe(RunObservation::ProcessSnapshot {
            scope: scope.clone(),
            messages: replacement,
        });
        assert_eq!(
            ui.conversation.group(id).unwrap().nodes.len(),
            2,
            "empty/missing candidates disappear while committed messages survive"
        );
    }
}

#[tokio::test]
async fn process_stream_retry_discards_attempt_and_failure_keeps_audit_without_late_revival() {
    let (sender, mut receiver) = observation_channel();
    let mut runtime = agent(
        script(vec![
            Err(ModelError::transient(ModelErrorKind::Unavailable, "retry")),
            Err(ModelError::new(ModelErrorKind::InvalidResponse, "terminal")),
        ]),
        sender,
    )
    .with_model_request_timing(
        codebase_agent::ModelRequestTiming::new(Duration::from_secs(2), Duration::from_secs(10))
            .unwrap(),
    )
    .with_model_retry_policy(
        codebase_agent::ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap(),
    )
    .unwrap();
    let mut ui = state();
    ui.begin_turn("question".into());
    let result = runtime.run_turn("question").await;
    let id = ui.active_group.unwrap();
    let mut old_scope = None;
    let mut starts = 0;
    while let Some(Some(event)) = receiver.next().now_or_never() {
        ui.observe(event.clone());
        if let RunObservation::ContentStarted(scope) = &event {
            starts += 1;
            ui.observe(RunObservation::ProcessSnapshot {
                scope: scope.clone(),
                messages: vec![codebase_agent::ProcessContent {
                    output_index: 0,
                    content: format!("attempt {}", scope.attempt),
                    message_id: None,
                }],
            });
            old_scope = Some(scope.clone());
        }
        if matches!(&event, RunObservation::Trace(record) if matches!(record.event(), TraceEvent::ModelRetryScheduled { .. }))
        {
            assert!(ui.conversation.group(id).unwrap().nodes.is_empty());
            ui.observe(RunObservation::ProcessSnapshot {
                scope: old_scope.clone().unwrap(),
                messages: vec![codebase_agent::ProcessContent {
                    output_index: 0,
                    content: "stale".into(),
                    message_id: None,
                }],
            });
            assert!(ui.conversation.group(id).unwrap().nodes.is_empty());
        }
    }
    assert_eq!(starts, 2);
    ui.finish_turn(result);
    ui.observe(RunObservation::ProcessSnapshot {
        scope: old_scope.unwrap(),
        messages: vec![codebase_agent::ProcessContent {
            output_index: 0,
            content: "late".into(),
            message_id: None,
        }],
    });
    let group = ui.conversation.group(id).unwrap();
    assert_eq!(group.nodes.len(), 1);
    assert!(
        matches!(&group.nodes[0].content, ActivityNode::ProcessPreview { content, audit: true, .. } if content == "attempt 2")
    );
}
