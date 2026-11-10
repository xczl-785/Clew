use codebase_agent::{
    Agent, AgentLimits, ModelError, ModelErrorKind, ModelErrorReason, SessionIdentity, TraceEvent,
    TurnError, TurnFailureKind,
};

mod support;
use support::ScriptedModel;

#[tokio::test]
async fn agent_returns_the_models_final_answer() {
    let question = "这个项目做什么？";
    let expected_answer = "这是一个代码理解 Agent。";
    let model = ScriptedModel::respond_with(expected_answer);
    let identity = SessionIdentity::new("test-thread", "success-session").unwrap();
    let mut agent = Agent::new(model, AgentLimits::new(1, 1024 * 1024).unwrap(), identity);

    let answer = agent
        .run_turn(question)
        .await
        .expect("a scripted final answer should complete the turn");

    assert_eq!(answer.content(), expected_answer);

    let model = agent.into_model();
    assert_eq!(model.received_questions(), &[question]);
}

#[tokio::test]
async fn agent_records_a_safe_model_failure_reason_without_copying_the_diagnostic() {
    let model = ScriptedModel::fail_with(ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::DuplicateToolCallId,
        "provider returned two calls with raw payload details",
    ));
    let identity = SessionIdentity::new("test-thread", "reason-session").unwrap();
    let mut agent = Agent::new(model, AgentLimits::new(1, 1024 * 1024).unwrap(), identity);

    let _ = agent.run_turn("question").await;

    assert!(agent.trace_records().iter().any(|record| {
        matches!(
            record.event(),
            TraceEvent::ModelFailed {
                kind: ModelErrorKind::InvalidResponse,
                reason: Some(ModelErrorReason::DuplicateToolCallId),
            }
        )
    }));
}

#[tokio::test]
async fn agent_classifies_model_failure_and_preserves_diagnostics() {
    let question = "这个项目做什么？";
    let model = ScriptedModel::fail_with(ModelError::new(
        ModelErrorKind::Unavailable,
        "connection reset by peer",
    ));
    let identity = SessionIdentity::new("test-thread", "failure-session").unwrap();
    let mut agent = Agent::new(model, AgentLimits::new(1, 1024 * 1024).unwrap(), identity);

    let error = agent
        .run_turn(question)
        .await
        .expect_err("a model failure must fail the turn");

    assert_eq!(
        error,
        TurnError::Model {
            kind: ModelErrorKind::Unavailable,
            reason: None,
            diagnostic: "connection reset by peer".to_owned(),
            facts: None,
        }
    );
    assert_eq!(
        agent
            .trace_records()
            .iter()
            .map(|record| record.event().clone())
            .collect::<Vec<_>>(),
        [
            TraceEvent::TurnStarted {
                task_kind: codebase_agent::TaskKind::Regular
            },
            TraceEvent::ModelRequested { history_len: 1 },
            TraceEvent::ModelFailed {
                kind: ModelErrorKind::Unavailable,
                reason: None,
            },
            TraceEvent::TurnFailed {
                kind: TurnFailureKind::Model,
            },
        ]
    );
    let records = agent.trace_records();
    assert!(records.iter().all(|record| record.turn_id().value() == 1));
    assert_eq!(records[0].step_id(), None);
    assert_eq!(records[1].step_id().unwrap().value(), 1);
    assert_eq!(records[2].step_id().unwrap().value(), 1);
    assert_eq!(records[3].step_id(), None);

    let model = agent.into_model();
    assert_eq!(model.received_questions(), &[question]);
}
