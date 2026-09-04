use codebase_agent::{Agent, AgentLimits, ModelResponse, SessionIdentity, TraceEvent};

mod support;
use support::ScriptedModel;

#[tokio::test]
async fn trace_records_keep_session_order_while_turn_and_step_ids_follow_their_scopes() {
    let model = ScriptedModel::from_responses([
        ModelResponse::final_text("first"),
        ModelResponse::final_text("second"),
    ]);
    let identity = SessionIdentity::new("thread-alpha", "session-one").unwrap();
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 16, 1, 1024 * 1024).unwrap(),
        identity,
    );

    agent.run_turn("first question").await.unwrap();
    let first = agent.trace_records();
    assert_eq!(
        first
            .iter()
            .map(|record| record.event_sequence().value())
            .collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    assert!(first.iter().all(|record| {
        record.thread_id().as_str() == "thread-alpha"
            && record.session_id().as_str() == "session-one"
            && record.turn_id().value() == 1
    }));
    assert_eq!(first[0].step_id(), None);
    assert_eq!(first[1].step_id().unwrap().value(), 1);
    assert_eq!(first[2].step_id().unwrap().value(), 1);
    assert_eq!(first[3].step_id(), None);
    assert!(matches!(first[3].event(), TraceEvent::TurnCompleted));

    agent.run_turn("second question").await.unwrap();
    let second = agent.trace_records();
    assert_eq!(
        second
            .iter()
            .map(|record| record.event_sequence().value())
            .collect::<Vec<_>>(),
        [5, 6, 7, 8]
    );
    assert!(second.iter().all(|record| record.turn_id().value() == 2));
    assert_eq!(second[1].step_id().unwrap().value(), 1);
}

#[test]
fn session_identity_rejects_empty_components() {
    assert!(SessionIdentity::new("", "session-one").is_err());
    assert!(SessionIdentity::new("thread-alpha", "   ").is_err());
}
