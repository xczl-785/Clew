use codebase_agent::{
    Agent, AgentLimits, ModelError, ModelErrorKind, ScriptedModel, TraceEvent, TurnError,
    TurnFailureKind,
};

#[test]
fn agent_returns_the_models_final_answer() {
    let question = "这个项目做什么？";
    let expected_answer = "这是一个代码理解 Agent。";
    let model = ScriptedModel::respond_with(expected_answer);
    let mut agent = Agent::new(model, AgentLimits::new(1).unwrap());

    let answer = agent
        .run_turn(question)
        .expect("a scripted final answer should complete the turn");

    assert_eq!(answer.content(), expected_answer);

    let model = agent.into_model();
    assert_eq!(model.received_questions(), &[question]);
}

#[test]
fn agent_classifies_model_failure_and_preserves_diagnostics() {
    let question = "这个项目做什么？";
    let model = ScriptedModel::fail_with(ModelError::new(
        ModelErrorKind::Unavailable,
        "connection reset by peer",
    ));
    let mut agent = Agent::new(model, AgentLimits::new(1).unwrap());

    let error = agent
        .run_turn(question)
        .expect_err("a model failure must fail the turn");

    assert_eq!(
        error,
        TurnError::Model {
            kind: ModelErrorKind::Unavailable,
            diagnostic: "connection reset by peer".to_owned(),
        }
    );
    assert_eq!(
        agent.trace_events(),
        &[
            TraceEvent::TurnStarted,
            TraceEvent::ModelRequested { history_len: 1 },
            TraceEvent::ModelFailed {
                kind: ModelErrorKind::Unavailable,
            },
            TraceEvent::TurnFailed {
                kind: TurnFailureKind::Model,
            },
        ]
    );

    let model = agent.into_model();
    assert_eq!(model.received_questions(), &[question]);
}
