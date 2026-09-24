use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, RepositoryError, SessionIdentity,
    ThreadStoreError, ToolCallIntent, ToolExecutor, ToolRegistry, ToolResult, ToolSpec,
};
use serde_json::{Value, json};

mod support;
use support::ScriptedModel;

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
            "codebase-agent-{name}-{}-{unique}",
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

fn append_records(path: &Path, records: impl IntoIterator<Item = Value>) {
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    for record in records {
        serde_json::to_writer(&mut file, &record).unwrap();
        file.write_all(b"\n").unwrap();
    }
}

struct OrderingModel {
    log: PathBuf,
    samples: usize,
}

impl Model for OrderingModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let log = fs::read_to_string(&self.log).unwrap();
        self.samples += 1;
        match self.samples {
            1 => {
                assert!(log.contains(r#""event":"turn_started""#));
                assert!(log.contains(r#""event":"user_message""#));
                assert!(!log.contains(r#""event":"function_call_batch""#));
                Ok(ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new("provider-ordering-call"),
                    "observe",
                    "{}",
                )))
            }
            2 => {
                assert!(log.contains(r#""event":"function_call_output""#));
                assert!(!log.contains(r#""event":"assistant_message""#));
                Ok(ModelResponse::final_text("ordered answer"))
            }
            _ => panic!("the ordering model should be sampled twice"),
        }
    }
}

struct OrderingTool {
    log: PathBuf,
}

impl ToolExecutor for OrderingTool {
    fn specifications(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn prepare(&mut self, tool_name: &str, _arguments: &str) -> codebase_agent::ToolJob {
        assert_eq!(tool_name, "observe");
        let path = self.log.clone();
        Box::new(move |_| {
            let log = fs::read_to_string(path).unwrap();
            assert!(log.contains(r#""event":"function_call_batch""#));
            assert!(!log.contains(r#""event":"function_call_output""#));
            ToolResult::success("observed output")
        })
    }
}

#[tokio::test]
async fn completed_thread_facts_are_rebuilt_for_a_fresh_session() {
    let case = TemporaryCase::new("normal-recovery");
    let repository = create_repository(&case.repository());
    let first_store =
        JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap();
    let first_model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("provider-call-1"),
            "read_file",
            r#"{"path":"main.rs","start_line":1,"end_line":1}"#,
        )),
        ModelResponse::final_text("first answer"),
    ]);
    let first_tool = codebase_agent::ScriptedTool::respond_with(
        codebase_agent::ToolResult::success("1: fn main() {}"),
    );
    let first_identity = SessionIdentity::new("thread-alpha", "session-one").unwrap();
    let mut first_agent = Agent::with_tool_executor(
        first_model,
        first_tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        first_identity,
    )
    .with_thread_store(first_store)
    .unwrap();

    first_agent.run_turn("first question").await.unwrap();
    drop(first_agent);

    let resumed_store = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(resumed_store.thread_id(), "thread-alpha");
    assert_eq!(resumed_store.repository().root(), repository.root());

    let second_model = ScriptedModel::respond_with("second answer");
    let second_identity = SessionIdentity::new("thread-alpha", "session-two").unwrap();
    let mut second_agent = Agent::new(
        second_model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        second_identity,
    )
    .with_thread_store(resumed_store)
    .unwrap();

    second_agent.run_turn("second question").await.unwrap();
    let model = second_agent.into_model();
    let request = &model.received_requests()[0];

    assert_eq!(request.history().len(), 5);
    assert!(matches!(
        &request.history()[0],
        HistoryEntry::UserMessage(content) if content == "first question"
    ));
    assert!(matches!(
        &request.history()[1],
        HistoryEntry::FunctionCallBatch(batch) if batch.calls().len() == 1
    ));
    assert!(matches!(
        &request.history()[2],
        HistoryEntry::FunctionCallOutput(output)
            if output.content() == "1: fn main() {}" && !output.is_error()
    ));
    assert!(matches!(
        &request.history()[3],
        HistoryEntry::AssistantMessage(content) if content == "first answer"
    ));
    assert!(matches!(
        &request.history()[4],
        HistoryEntry::UserMessage(content) if content == "second question"
    ));
}

#[test]
fn recovery_revalidates_the_persisted_repository_binding() {
    let case = TemporaryCase::new("missing-repository");
    let repository = create_repository(&case.repository());
    let store = JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap();
    drop(store);
    fs::remove_dir_all(case.repository()).unwrap();

    assert_eq!(
        JsonlThreadStore::open(case.thread_log()).unwrap_err(),
        ThreadStoreError::RepositoryUnavailable(RepositoryError::RootNotFound)
    );
}

#[test]
fn creating_a_thread_rejects_an_empty_identity() {
    let case = TemporaryCase::new("empty-thread-id");
    let repository = create_repository(&case.repository());

    assert_eq!(
        JsonlThreadStore::create(case.thread_log(), "  ", &repository).unwrap_err(),
        ThreadStoreError::EmptyThreadId
    );
    assert!(!case.thread_log().exists());
}

#[test]
fn thread_state_cannot_be_created_inside_the_bound_repository() {
    let case = TemporaryCase::new("state-inside-repository");
    let repository = create_repository(&case.repository());
    let state = case.repository().join("thread.jsonl");

    assert_eq!(
        JsonlThreadStore::create(&state, "thread-alpha", &repository).unwrap_err(),
        ThreadStoreError::StateInsideRepository
    );
    assert!(!state.exists());
}

#[test]
fn opening_forged_state_inside_repository_does_not_create_a_lock_file() {
    let case = TemporaryCase::new("forged-state-inside-repository");
    let repository = create_repository(&case.repository());
    let state = case.repository().join("thread.jsonl");
    let record = json!({
        "schema_version": 1,
        "sequence": 1,
        "thread_id": "thread-alpha",
        "event": "thread_created",
        "repository_root": repository.root()
    });
    fs::write(
        &state,
        format!("{}\n", serde_json::to_string(&record).unwrap()),
    )
    .unwrap();

    assert_eq!(
        JsonlThreadStore::open(&state).unwrap_err(),
        ThreadStoreError::StateInsideRepository
    );
    let lock_path = PathBuf::from(format!("{}.lock", state.display()));
    assert!(!lock_path.exists());
}

#[test]
fn invalid_sequence_fails_closed() {
    let sequence_case = TemporaryCase::new("invalid-sequence");
    let repository = create_repository(&sequence_case.repository());
    drop(
        JsonlThreadStore::create(sequence_case.thread_log(), "thread-alpha", &repository).unwrap(),
    );
    append_records(
        &sequence_case.thread_log(),
        [json!({
            "schema_version": 1,
            "sequence": 3,
            "thread_id": "thread-alpha",
            "session_id": "session-one",
            "turn_id": 1,
            "event": "turn_started"
        })],
    );
    assert_eq!(
        JsonlThreadStore::open(sequence_case.thread_log()).unwrap_err(),
        ThreadStoreError::InvalidSequence {
            expected: 2,
            actual: 3
        }
    );
}

#[tokio::test]
async fn session_scoped_call_ids_can_repeat_without_cross_pairing() {
    let case = TemporaryCase::new("session-scoped-call-ids");
    let repository = create_repository(&case.repository());
    drop(JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap());

    let mut records = Vec::new();
    let mut sequence = 2_u64;
    for (session_id, question, provider_call_id, output, answer) in [
        (
            "session-one",
            "first",
            "provider-one",
            "output-one",
            "answer-one",
        ),
        (
            "session-two",
            "second",
            "provider-two",
            "output-two",
            "answer-two",
        ),
    ] {
        for event in [
            json!({"event": "turn_started"}),
            json!({"event": "user_message", "content": question}),
            json!({
                "event": "function_call_batch",
                "calls": [{
                    "call_id": 1,
                    "provider_call_id": provider_call_id,
                    "tool_name": "read_file",
                    "arguments": "{}"
                }]
            }),
            json!({
                "event": "function_call_output",
                "call_id": 1,
                "content": output,
                "is_error": false
            }),
            json!({"event": "assistant_message", "content": answer}),
            json!({"event": "turn_completed"}),
        ] {
            let mut record = json!({
                "schema_version": 1,
                "sequence": sequence,
                "thread_id": "thread-alpha",
                "session_id": session_id,
                "turn_id": 1
            });
            record
                .as_object_mut()
                .unwrap()
                .extend(event.as_object().unwrap().clone());
            records.push(record);
            sequence += 1;
        }
    }
    append_records(&case.thread_log(), records);

    let store = JsonlThreadStore::open(case.thread_log()).unwrap();
    let identity = SessionIdentity::new("thread-alpha", "session-three").unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("third answer"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("third").await.unwrap();

    let model = agent.into_model();
    let history = model.received_requests()[0].history();
    let first_call_id = match &history[1] {
        HistoryEntry::FunctionCallBatch(batch) => batch.calls()[0].id(),
        other => panic!("expected the first call batch, got {other:?}"),
    };
    let second_call_id = match &history[5] {
        HistoryEntry::FunctionCallBatch(batch) => batch.calls()[0].id(),
        other => panic!("expected the second call batch, got {other:?}"),
    };
    assert_ne!(first_call_id, second_call_id);
    assert!(matches!(
        &history[2],
        HistoryEntry::FunctionCallOutput(value)
            if value.call_id() == first_call_id && value.content() == "output-one"
    ));
    assert!(matches!(
        &history[6],
        HistoryEntry::FunctionCallOutput(value)
            if value.call_id() == second_call_id && value.content() == "output-two"
    ));
}

#[test]
fn attaching_a_store_rejects_a_different_tool_repository() {
    let case = TemporaryCase::new("repository-mismatch");
    let first_repository = create_repository(&case.repository().join("first"));
    let second_repository = create_repository(&case.repository().join("second"));
    let store =
        JsonlThreadStore::create(case.thread_log(), "thread-alpha", &first_repository).unwrap();
    let identity = SessionIdentity::new("thread-alpha", "session-one").unwrap();
    let agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("unused"),
        ToolRegistry::new(second_repository),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    );

    let result = agent.with_thread_store(store);
    assert!(matches!(result, Err(ThreadStoreError::RepositoryMismatch)));
}

#[tokio::test]
async fn a_failed_turn_is_terminal_and_recoverable() {
    let case = TemporaryCase::new("failed-turn");
    let repository = create_repository(&case.repository());
    let store = JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap();
    let first_identity = SessionIdentity::new("thread-alpha", "session-one").unwrap();
    let mut first_agent = Agent::new(
        ScriptedModel::fail_with(ModelError::new(
            codebase_agent::ModelErrorKind::Unavailable,
            "deterministic failure",
        )),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        first_identity,
    )
    .with_thread_store(store)
    .unwrap();

    first_agent.run_turn("failed question").await.unwrap_err();
    drop(first_agent);

    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(log.contains(r#""event":"turn_failed","kind":"model""#));

    let resumed_store = JsonlThreadStore::open(case.thread_log()).unwrap();
    let second_identity = SessionIdentity::new("thread-alpha", "session-two").unwrap();
    let mut second_agent = Agent::new(
        ScriptedModel::respond_with("recovered answer"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        second_identity,
    )
    .with_thread_store(resumed_store)
    .unwrap();

    second_agent.run_turn("next question").await.unwrap();
    let model = second_agent.into_model();
    assert!(matches!(
        &model.received_requests()[0].history()[0],
        HistoryEntry::UserMessage(content) if content == "failed question"
    ));
    assert!(matches!(
        &model.received_requests()[0].history()[1],
        HistoryEntry::UserMessage(content) if content == "next question"
    ));
}

#[tokio::test]
async fn durable_facts_precede_model_tool_and_success_boundaries() {
    let case = TemporaryCase::new("write-ahead-ordering");
    let repository = create_repository(&case.repository());
    let log = case.thread_log();
    let store = JsonlThreadStore::create(&log, "thread-ordering", &repository).unwrap();
    let identity = SessionIdentity::new("thread-ordering", "session-one").unwrap();
    let model = OrderingModel {
        log: log.clone(),
        samples: 0,
    };
    let tool = OrderingTool { log: log.clone() };
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_thread_store(store)
    .unwrap();

    let answer = agent.run_turn("ordering question").await.unwrap();
    assert_eq!(answer.content(), "ordered answer");
    let log = fs::read_to_string(log).unwrap();
    let call = log.find(r#""event":"function_call_batch""#).unwrap();
    let output = log.find(r#""event":"function_call_output""#).unwrap();
    let assistant = log.find(r#""event":"assistant_message""#).unwrap();
    let completed = log.find(r#""event":"turn_completed""#).unwrap();
    assert!(call < output && output < assistant && assistant < completed);
}
