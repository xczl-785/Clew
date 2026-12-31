use super::*;
use clew::{
    AgentLimits, JsonlThreadStore, ModelError, ModelRequest, ModelResponse, RunObservation,
    SessionIdentity, TraceEvent,
};
use futures::{FutureExt, StreamExt};

const THREAD: &str = "fixture-thread";
const SESSION: &str = "fixture-session";

fn child_result(inbox: &clew::collaboration_input::CollaborationInbox, id: &str) {
    use clew::collaboration_input::*;
    inbox
        .send(CollaborationMessage {
            id: id.into(),
            source: CollaborationSource {
                thread_id: "child".into(),
                session_id: "child-session".into(),
                turn_id: Some(1),
            },
            kind: CollaborationKind::Result,
            content: "child completed".into(),
            trigger_ids: vec![],
        })
        .unwrap();
}

#[tokio::test]
async fn collaboration_result_at_turn_finishing_wakes_once_without_duplicate_history() {
    use clew::collaboration_input::CollaborationInbox;
    struct FinishResult(CollaborationInbox);
    impl clew::RunObserver for FinishResult {
        fn observe(
            &mut self,
            event: &RunObservation,
        ) -> Result<(), clew::ObservationDeliveryError> {
            if matches!(event, RunObservation::TurnFinishing { .. }) {
                let _ = self
                    .0
                    .send(clew::collaboration_input::CollaborationMessage {
                        id: "late-result".into(),
                        source: clew::collaboration_input::CollaborationSource {
                            thread_id: "child".into(),
                            session_id: "child-session".into(),
                            turn_id: Some(1),
                        },
                        kind: clew::collaboration_input::CollaborationKind::Result,
                        content: "late result".into(),
                        trigger_ids: vec![],
                    });
            }
            Ok(())
        }
    }
    let path = FixturePath::new();
    let inbox = CollaborationInbox::default();
    let mut agent = Agent::new(
        FixtureModel(Some("answer")),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new(THREAD, SESSION).unwrap(),
    )
    .with_collaboration_inbox(inbox.clone())
    .with_thread_store(path.create_log())
    .unwrap()
    .with_run_observer(FinishResult(inbox.clone()));
    // The result arrives after the last sampling, while the original Turn still owns the Agent.
    agent.run_turn("delegate").await.unwrap();
    assert!(inbox.has_pending());
    let mut port = SessionPort::new(agent);
    assert!(port.has_collaboration_followup());
    let (turn, _, _, _) = {
        let request = port.claim_collaboration_followup(None).unwrap();
        port.start(request)
    };
    assert!(matches!(turn.await, TurnCompletion::Regular(Ok(_))));
    assert!(!port.has_collaboration_followup());
    assert!(!inbox.has_pending());
    drop(port);
    let log = JsonlThreadStore::open(path.0.join("history.jsonl")).unwrap();
    assert_eq!(log.restored_history().entries().iter().filter(|entry|
        matches!(entry, clew::HistoryEntry::Collaboration(message) if message.id == "late-result" && message.content == "late result")
    ).count(), 1);
}

#[tokio::test]
async fn cancelled_collaboration_wake_does_not_retry_until_another_result_arrives() {
    let inbox = clew::collaboration_input::CollaborationInbox::default();
    child_result(&inbox, "first");
    let agent = Agent::new(
        FixtureModel(Some("answer")),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new(THREAD, SESSION).unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    let mut port = SessionPort::new(agent);
    assert!(port.has_collaboration_followup());
    let (turn, _, _, cancellation) = {
        let request = port.claim_collaboration_followup(None).unwrap();
        port.start(request)
    };
    cancellation.0.cancel();
    assert!(matches!(
        turn.await,
        TurnCompletion::Regular(Err(TurnError::Cancelled))
    ));
    assert!(!port.has_collaboration_followup());
    assert!(inbox.has_pending(), "cancelled work was not sampled");
    // Switching the model reassembles this session port with the same parent mailbox.
    drop(port);
    let agent = Agent::new(
        FixtureModel(Some("replacement model")),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new(THREAD, "replacement-session").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    let mut port = SessionPort::new(agent);
    assert!(
        !port.has_collaboration_followup(),
        "rebuilding cannot retry the same result"
    );
    child_result(&inbox, "second");
    assert!(port.has_collaboration_followup());
    let (turn, _, _, _) = {
        let request = port.claim_collaboration_followup(None).unwrap();
        port.start(request)
    };
    assert!(matches!(turn.await, TurnCompletion::Regular(Ok(_))));
    assert!(!port.has_collaboration_followup());
}

#[test]
fn collaboration_result_claim_does_not_spend_a_newer_or_later_offer() {
    let inbox = clew::collaboration_input::CollaborationInbox::default();
    child_result(&inbox, "first");
    assert_eq!(inbox.result_wake_offer().as_deref(), Some("first"));
    child_result(&inbox, "superseding");
    assert!(!inbox.claim_result_wake(Some("first")));
    assert_eq!(inbox.result_wake_offer().as_deref(), Some("superseding"));
    assert!(inbox.claim_result_wake(Some("superseding")));
    assert!(inbox.result_wake_offer().is_none());
    assert!(inbox.has_pending(), "claim is not model sampling");
    child_result(&inbox, "arrived-after-admission");
    assert_eq!(
        inbox.result_wake_offer().as_deref(),
        Some("arrived-after-admission")
    );
}

#[tokio::test]
async fn collaboration_result_sampled_by_current_turn_does_not_start_an_extra_turn() {
    let inbox = clew::collaboration_input::CollaborationInbox::default();
    let agent = Agent::new(
        FixtureModel(Some("answer")),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new(THREAD, SESSION).unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    let mut port = SessionPort::new(agent);
    child_result(&inbox, "completed");
    let (turn, _, _, _) = port.start(TurnRequest::Question("user input wins scheduling".into()));
    assert!(matches!(turn.await, TurnCompletion::Regular(Ok(_))));
    assert!(!port.has_collaboration_followup());
}

#[tokio::test]
async fn collaboration_result_during_sampling_waits_for_active_turn_to_finish() {
    struct GatedModel(Option<Arc<tokio::sync::Notify>>);
    impl Model for GatedModel {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            if let Some(gate) = self.0.take() {
                gate.notified().await;
            }
            Ok(ModelResponse::final_text("answer"))
        }
    }
    let inbox = clew::collaboration_input::CollaborationInbox::default();
    let release = Arc::new(tokio::sync::Notify::new());
    let agent = Agent::new(
        GatedModel(Some(release.clone())),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new(THREAD, SESSION).unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    let mut port = SessionPort::new(agent);
    let (turn, _, _, _) = port.start(TurnRequest::Question("delegate".into()));
    let mut turn = Box::pin(turn);
    assert!(turn.as_mut().now_or_never().is_none());
    child_result(&inbox, "while-sampling");
    assert!(
        turn.as_mut().now_or_never().is_none(),
        "mailbox activity cannot interrupt sampling"
    );
    release.notify_one();
    assert!(matches!(turn.await, TurnCompletion::Regular(Ok(_))));
    assert!(port.has_collaboration_followup());
    let (turn, _, _, _) = {
        let request = port.claim_collaboration_followup(None).unwrap();
        port.start(request)
    };
    assert!(matches!(turn.await, TurnCompletion::Regular(Ok(_))));
    assert!(!port.has_collaboration_followup());
}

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
                clew::HistoryEntry::UserMessage(text)
                | clew::HistoryEntry::AssistantMessage(text) => Some(text.clone()),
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

    // Dropping a future cannot cancel an already-running durable write. Wait
    // for the existing single writer to release the journal before reopening.
    let journal = path.0.join("history.jsonl");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while clew::is_thread_occupied(&journal) {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("abandoned turn writer released journal");
    let store = JsonlThreadStore::open(journal).unwrap();
    let resumed = Agent::new(
        FixtureModel(Some("resumed")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(THREAD, "resumed").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let mut reopened = SessionPort::new(resumed);
    let view = reopened.take_initial_view().unwrap();
    assert!(
        view.conversation
            .iter()
            .any(|entry| matches!(entry, clew::RestoredConversationEntry::Interrupted))
    );
    assert!(
        !view
            .conversation
            .iter()
            .any(|entry| matches!(entry, clew::RestoredConversationEntry::TurnCancelled))
    );
}
