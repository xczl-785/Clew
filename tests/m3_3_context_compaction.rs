use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, RepositoryBinding,
    RestoredConversationEntry, SessionIdentity, ThreadDisplayEntry, ThreadStoreError, TraceEvent,
    TurnError, TurnFailureKind,
};

mod support;
use support::ScriptedModel;

const LARGE_REQUEST_LIMIT: usize = 1024 * 1024;

struct TemporaryCase {
    root: PathBuf,
}

impl TemporaryCase {
    fn new(name: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-m3-3-{name}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn repository(&self) -> PathBuf {
        self.root.join("repository")
    }

    fn thread_log(&self) -> PathBuf {
        self.root.join("thread.jsonl")
    }
}

impl Drop for TemporaryCase {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn create_repository(path: &Path) -> RepositoryBinding {
    fs::create_dir_all(path).unwrap();
    fs::write(path.join("main.rs"), "fn main() {}\n").unwrap();
    RepositoryBinding::new(path).unwrap()
}

fn create_thread(case: &TemporaryCase) -> JsonlThreadStore {
    let repository = create_repository(&case.repository());
    JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap()
}

fn identity(session_id: &str) -> SessionIdentity {
    SessionIdentity::new("thread-alpha", session_id).unwrap()
}

#[tokio::test]
async fn oversized_request_fails_before_model_sampling_and_persists_a_terminal() {
    let case = TemporaryCase::new("overflow");
    let store = create_thread(&case);
    let model = ScriptedModel::respond_with("must not be sampled");
    let limits = AgentLimits::new(1, 1).unwrap();
    let mut agent = Agent::new(model, limits, identity("session-one"))
        .with_thread_store(store)
        .unwrap();

    let error = agent
        .run_turn("persisted before capacity check")
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        TurnError::ContextLimitExceeded {
            limit_bytes: 1,
            actual_bytes
        } if actual_bytes > 1
    ));
    assert!(agent.trace_records().iter().any(|record| matches!(
        record.event(),
        TraceEvent::ContextLimitReached {
            limit_bytes: 1,
            actual_bytes
        } if *actual_bytes > 1
    )));
    assert!(
        !agent
            .trace_records()
            .iter()
            .any(|record| matches!(record.event(), TraceEvent::ModelRequested { .. }))
    );
    assert!(agent.trace_records().iter().any(|record| matches!(
        record.event(),
        TraceEvent::TurnFailed {
            kind: TurnFailureKind::ContextLimit
        }
    )));
    let model = agent.into_model();
    assert!(model.received_requests().is_empty());

    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(log.contains("persisted before capacity check"));
    assert!(log.contains(r#""kind":"context_limit""#));
}

#[tokio::test]
async fn checkpoint_replaces_prior_model_history_without_deleting_durable_facts() {
    let case = TemporaryCase::new("checkpoint-projection");
    let store = create_thread(&case);
    let mut old_agent = Agent::new(
        ScriptedModel::respond_with("old answer"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("old-session"),
    )
    .with_thread_store(store)
    .unwrap();
    old_agent.run_turn("old question").await.unwrap();
    drop(old_agent);

    let mut store = JsonlThreadStore::open(case.thread_log()).unwrap();
    let receipt = store.compact("accepted complete summary").unwrap();
    assert!(receipt.checkpoint_sequence() > receipt.compacted_through_sequence());
    assert_eq!(receipt.summary_bytes(), "accepted complete summary".len());
    drop(store);

    let durable_log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(durable_log.contains("old question"));
    assert!(durable_log.contains("old answer"));
    assert!(durable_log.contains("accepted complete summary"));

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(recovered.history_len(), 1);
    assert!(recovered.display_history().iter().any(
        |entry| matches!(entry, ThreadDisplayEntry::UserMessage(content) if content == "old question")
    ));
    assert!(recovered.display_history().iter().any(|entry| matches!(
        entry,
        ThreadDisplayEntry::AssistantMessage {
            content,
            delivered: true
        } if content == "old answer"
    )));
    assert!(recovered.display_history().iter().any(|entry| matches!(
        entry,
        ThreadDisplayEntry::CompactionCheckpoint { sequence }
            if *sequence == receipt.checkpoint_sequence()
    )));
    let mut new_agent = Agent::new(
        ScriptedModel::respond_with("new answer"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("new-session"),
    )
    .with_thread_store(recovered)
    .unwrap();
    let restored_view = new_agent.restored_session_view();
    assert!(restored_view.conversation.iter().any(
        |entry| matches!(entry, RestoredConversationEntry::UserMessage(content) if content == "old question")
    ));
    assert!(restored_view.conversation.iter().any(|entry| matches!(
        entry,
        RestoredConversationEntry::CompactionBoundary { sequence: Some(sequence) }
            if *sequence == receipt.checkpoint_sequence()
    )));
    new_agent.run_turn("new question").await.unwrap();

    let model = new_agent.into_model();
    let history = model.received_requests()[0].history();
    assert_eq!(history.len(), 2);
    assert!(matches!(
        &history[0],
        HistoryEntry::CompactionSummary(content) if content == "accepted complete summary"
    ));
    assert!(matches!(
        &history[1],
        HistoryEntry::UserMessage(content) if content == "new question"
    ));
    assert!(!format!("{history:?}").contains("old question"));
    assert!(!format!("{history:?}").contains("old answer"));
}

#[tokio::test]
async fn recovery_uses_the_latest_checkpoint_and_replays_only_later_facts() {
    let case = TemporaryCase::new("latest-checkpoint");
    let store = create_thread(&case);
    let mut agent = Agent::new(
        ScriptedModel::respond_with("answer A"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("session-a"),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("question A").await.unwrap();
    drop(agent);

    let mut store = JsonlThreadStore::open(case.thread_log()).unwrap();
    store.compact("summary H1").unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("answer B"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("session-b"),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("question B").await.unwrap();
    drop(agent);

    let mut store = JsonlThreadStore::open(case.thread_log()).unwrap();
    store.compact("summary H2").unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("answer C"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("session-c"),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("question C").await.unwrap();
    drop(agent);

    let durable_log = fs::read_to_string(case.thread_log()).unwrap();
    for fact in [
        "question A",
        "answer A",
        "summary H1",
        "question B",
        "answer B",
        "summary H2",
        "question C",
        "answer C",
    ] {
        assert!(durable_log.contains(fact), "missing durable fact: {fact}");
    }

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("answer D"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("session-d"),
    )
    .with_thread_store(recovered)
    .unwrap();
    agent.run_turn("question D").await.unwrap();

    let model = agent.into_model();
    let history = model.received_requests()[0].history();
    assert_eq!(history.len(), 4);
    assert!(matches!(
        &history[0],
        HistoryEntry::CompactionSummary(content) if content == "summary H2"
    ));
    assert!(matches!(
        &history[1],
        HistoryEntry::UserMessage(content) if content == "question C"
    ));
    assert!(matches!(
        &history[2],
        HistoryEntry::AssistantMessage(content) if content == "answer C"
    ));
    assert!(matches!(
        &history[3],
        HistoryEntry::UserMessage(content) if content == "question D"
    ));
    let projected = format!("{history:?}");
    for hidden in [
        "question A",
        "answer A",
        "summary H1",
        "question B",
        "answer B",
    ] {
        assert!(
            !projected.contains(hidden),
            "obsolete fact leaked: {hidden}"
        );
    }
}

#[tokio::test]
async fn completed_turn_after_checkpoint_survives_a_second_recovery() {
    let case = TemporaryCase::new("post-checkpoint-turn");
    let mut store = create_thread(&case);
    store.compact("recovery baseline").unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("persisted answer"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("post-checkpoint-session"),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("persisted question").await.unwrap();
    drop(agent);

    // Opening and dropping once models one successful process recovery before
    // the later session consumes the reconstructed model projection.
    drop(JsonlThreadStore::open(case.thread_log()).unwrap());
    let recovered_again = JsonlThreadStore::open(case.thread_log()).unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("continued answer"),
        AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
        identity("continued-session"),
    )
    .with_thread_store(recovered_again)
    .unwrap();
    agent.run_turn("continued question").await.unwrap();

    let model = agent.into_model();
    let history = model.received_requests()[0].history();
    assert_eq!(history.len(), 4);
    assert!(matches!(
        &history[0],
        HistoryEntry::CompactionSummary(content) if content == "recovery baseline"
    ));
    assert!(matches!(
        &history[1],
        HistoryEntry::UserMessage(content) if content == "persisted question"
    ));
    assert!(matches!(
        &history[2],
        HistoryEntry::AssistantMessage(content) if content == "persisted answer"
    ));
    assert!(matches!(
        &history[3],
        HistoryEntry::UserMessage(content) if content == "continued question"
    ));
}

#[tokio::test]
async fn legacy_count_limit_failures_remain_recoverable_terminal_facts() {
    for kind in ["model_request_limit", "tool_call_limit"] {
        let case = TemporaryCase::new(kind);
        let mut agent = Agent::new(
            ScriptedModel::respond_with("must not sample"),
            AgentLimits::new(1, 1).unwrap(),
            identity("old-session"),
        )
        .with_thread_store(create_thread(&case))
        .unwrap();
        assert!(matches!(
            agent.run_turn("old question").await,
            Err(TurnError::ContextLimitExceeded { .. })
        ));
        drop(agent);

        // Model an existing schema-v1 log written by the former count gate.
        let log = fs::read_to_string(case.thread_log()).unwrap();
        assert!(log.contains(r#""kind":"context_limit""#));
        let legacy = log.replace(r#""kind":"context_limit""#, &format!(r#""kind":"{kind}""#));
        fs::write(case.thread_log(), &legacy).unwrap();

        let store = JsonlThreadStore::open(case.thread_log()).unwrap();
        assert_eq!(store.history_len(), 1);
        assert_eq!(fs::read_to_string(case.thread_log()).unwrap(), legacy);
        let mut resumed = Agent::new(
            ScriptedModel::respond_with("new answer"),
            AgentLimits::new(1, LARGE_REQUEST_LIMIT).unwrap(),
            identity("new-session"),
        )
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            resumed.run_turn("continue").await.unwrap().content(),
            "new answer"
        );
    }
}

#[test]
fn empty_compaction_summary_is_rejected_without_appending_a_record() {
    let case = TemporaryCase::new("empty-summary");
    let mut store = create_thread(&case);
    let before = fs::read(case.thread_log()).unwrap();

    assert_eq!(
        store.compact(" \r\n ").unwrap_err(),
        ThreadStoreError::EmptyCompactionSummary
    );
    assert_eq!(fs::read(case.thread_log()).unwrap(), before);
}

#[test]
fn forged_checkpoint_boundary_is_rejected_instead_of_hiding_unvalidated_facts() {
    let case = TemporaryCase::new("forged-checkpoint");
    let mut store = create_thread(&case);
    store.compact("accepted complete summary").unwrap();
    drop(store);

    let mut lines = fs::read_to_string(case.thread_log())
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut checkpoint: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();
    checkpoint["compacted_through_sequence"] = serde_json::json!(0);
    lines[1] = checkpoint.to_string();
    fs::write(case.thread_log(), format!("{}\n", lines.join("\n"))).unwrap();

    assert!(matches!(
        JsonlThreadStore::open(case.thread_log()),
        Err(ThreadStoreError::InvalidRecord)
    ));
}
