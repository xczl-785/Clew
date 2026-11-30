use super::*;
use codebase_agent::{
    AgentLimits, JsonlThreadStore, ModelError, ModelRequest, ModelResponse, RunObservation,
    SessionIdentity, TraceEvent,
};
use futures::{FutureExt, StreamExt};

const THREAD: &str = "fixture-thread";
const SESSION: &str = "fixture-session";

struct FixtureModel(Option<&'static str>);

impl Model for FixtureModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        match self.0 {
            Some(answer) => Ok(ModelResponse::final_text(answer)),
            None => std::future::pending().await,
        }
    }
}

struct FixturePath(PathBuf);
impl FixturePath {
    fn new() -> Self {
        let root = std::env::temp_dir().join(crate::new_runtime_id("application-port"));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn create_log(&self) -> JsonlThreadStore {
        let repo = self.0.join("repo");
        std::fs::create_dir(&repo).unwrap();
        let repo = RepositoryBinding::new(repo).unwrap();
        JsonlThreadStore::create(self.0.join("history.jsonl"), THREAD, &repo).unwrap()
    }
}
impl Drop for FixturePath {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn single_port_handoff_preserves_snapshot_then_events_in_both_consumers() {
    async fn run(consumer_is_tui: bool) -> (Vec<String>, Vec<String>) {
        let path = FixturePath::new();
        let initial = path.create_log();
        let mut writer = Agent::new(
            FixtureModel(Some("first answer")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(THREAD, "seed-session").unwrap(),
        )
        .with_thread_store(initial)
        .unwrap();
        writer.run_turn("first question").await.unwrap();
        drop(writer);

        let log_path = path.0.join("history.jsonl");
        let data = JsonlThreadStore::open(&log_path).unwrap();
        let resumed = Agent::new(
            FixtureModel(Some("second answer")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(THREAD, SESSION).unwrap(),
        )
        .with_thread_store(data)
        .unwrap();
        let mut port = SessionPort::new(resumed);
        let initial = port.take_initial_view().unwrap();
        assert_eq!(initial.history_entries, 2);
        assert!(port.take_initial_view().is_none());
        assert!(port.observations().next().now_or_never().is_none());

        let (turn, stream, _, _) = port.start(TurnRequest::Steered(
            TurnInput::new("second-input", "second question").unwrap(),
        ));
        let TurnCompletion::Regular(Ok(answer)) = turn.await else {
            panic!("fixture turn should complete");
        };
        assert_eq!(answer.content(), "second answer");
        let mut events = Vec::new();
        while let Some(Some(observation)) = stream.next().now_or_never() {
            events.push(observation);
        }
        let signature = events
            .iter()
            .filter_map(|event| match event {
                RunObservation::Trace(record) => {
                    assert_eq!(record.thread_id().as_str(), THREAD);
                    assert_eq!(record.session_id().as_str(), SESSION);
                    match record.event() {
                        TraceEvent::TurnCompleted => Some("complete".to_owned()),
                        _ => None,
                    }
                }
                RunObservation::AssistantMessageCommitted { content, .. } => Some(content.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(signature, ["second answer", "complete"]);
        if consumer_is_tui {
            let visible = crate::tui::application_port_projection_fixture(initial, events, answer);
            for text in [
                "first question",
                "first answer",
                "second question",
                "second answer",
            ] {
                assert_eq!(
                    visible.iter().filter(|entry| entry.contains(text)).count(),
                    1,
                    "{text}: {visible:?}"
                );
            }
        }
        drop(port);
        let store = JsonlThreadStore::open(&log_path).unwrap();
        let durable = store
            .restored_history()
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                codebase_agent::HistoryEntry::UserMessage(text)
                | codebase_agent::HistoryEntry::AssistantMessage(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        (signature, durable)
    }
    let app = run(false).await;
    let tui = run(true).await;
    assert_eq!(app, tui);
    assert_eq!(
        app.1,
        [
            "first question",
            "first answer",
            "second question",
            "second answer"
        ]
    );
}

#[tokio::test]
async fn dropping_active_port_clears_escape_route_without_faking_cancellation() {
    let path = FixturePath::new();
    let store = path.create_log();
    let agent = Agent::new(
        FixtureModel(None),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(THREAD, SESSION).unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let mut port = SessionPort::new(agent);
    let escape = port.cancel_route();
    let (future, _, _, status) = port.start(TurnRequest::Question("waiting".into()));
    assert!(future.now_or_never().is_none()); // poll once and drop
    assert!(escape.active.lock().unwrap().is_none());
    escape.interrupt_if_no_ask();
    assert!(!status.is_cancelled());
    drop(port);

    let store = JsonlThreadStore::open(path.0.join("history.jsonl")).unwrap();
    let resumed = Agent::new(
        FixtureModel(Some("resumed")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(THREAD, "resumed").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let mut reopened = SessionPort::new(resumed);
    let view = reopened.take_initial_view().unwrap();
    assert!(view.conversation.iter().any(|entry| matches!(
        entry,
        codebase_agent::RestoredConversationEntry::Interrupted
    )));
    assert!(!view.conversation.iter().any(|entry| matches!(
        entry,
        codebase_agent::RestoredConversationEntry::TurnCancelled
    )));
}
