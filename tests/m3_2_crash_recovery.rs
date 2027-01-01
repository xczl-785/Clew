use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use clew::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, RepositoryBinding, ScriptedTool,
    SessionIdentity, ThreadDisplayEntry, ThreadRecoveryEvent, ThreadStoreError, ToolResult,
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
        let root =
            std::env::temp_dir().join(format!("clew-m3-2-{name}-{}-{unique}", std::process::id()));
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

fn create_thread(case: &TemporaryCase) {
    let repository = create_repository(&case.repository());
    drop(JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap());
}

fn append_records(path: &Path, records: impl IntoIterator<Item = Value>) {
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    for record in records {
        serde_json::to_writer(&mut file, &record).unwrap();
        file.write_all(b"\n").unwrap();
    }
}

fn scoped_record(sequence: u64, event: Value) -> Value {
    let mut record = json!({
        "schema_version": 1,
        "sequence": sequence,
        "thread_id": "thread-alpha",
        "session_id": "session-one",
        "turn_id": 1
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(event.as_object().unwrap().clone());
    record
}

fn event_count(log: &str, event: &str) -> usize {
    log.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|record| record["event"] == event)
        .count()
}

#[tokio::test]
async fn dangling_call_is_repaired_once_and_projected_as_unknown_output() {
    let case = TemporaryCase::new("dangling-call");
    create_thread(&case);
    append_records(
        &case.thread_log(),
        [
            scoped_record(2, json!({"event": "turn_started"})),
            scoped_record(
                3,
                json!({"event": "user_message", "content": "interrupted question"}),
            ),
            scoped_record(
                4,
                json!({
                    "event": "function_call_batch",
                    "calls": [{
                        "call_id": 1,
                        "provider_call_id": "provider-call-1",
                        "tool_name": "read_file",
                        "arguments": "{}"
                    }]
                }),
            ),
        ],
    );

    let first_recovery = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(
        first_recovery.recovery_events(),
        &[
            ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
                interrupted_session_id: "session-one".to_owned(),
                interrupted_turn_id: 1,
                call_id: 1,
            },
            ThreadRecoveryEvent::InterruptedRecorded {
                interrupted_session_id: "session-one".to_owned(),
                interrupted_turn_id: 1,
            },
        ]
    );
    assert!(
        first_recovery
            .display_history()
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::CallOutcomeUnknown))
    );
    assert!(
        first_recovery
            .display_history()
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::Interrupted))
    );
    drop(first_recovery);
    let first_log = fs::read_to_string(case.thread_log()).unwrap();
    assert_eq!(event_count(&first_log, "call_outcome_unknown"), 1);
    assert_eq!(event_count(&first_log, "interrupted"), 1);

    let second_recovery = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert!(second_recovery.recovery_events().is_empty());
    drop(second_recovery);
    let second_log = fs::read_to_string(case.thread_log()).unwrap();
    assert_eq!(event_count(&second_log, "call_outcome_unknown"), 1);
    assert_eq!(event_count(&second_log, "interrupted"), 1);

    let second_recovery = JsonlThreadStore::open(case.thread_log()).unwrap();
    let identity = SessionIdentity::new("thread-alpha", "session-two").unwrap();
    let tool = ScriptedTool::respond_with(ToolResult::success("must not execute"));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("recovered"),
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_thread_store(second_recovery)
    .unwrap();
    agent.run_turn("new question").await.unwrap();
    let (model, tool, _) = agent.into_parts();
    assert_eq!(tool.received_invocations().len(), 0);
    let history = model.received_requests()[0].history();
    assert!(matches!(
        &history[0],
        HistoryEntry::UserMessage(content) if content == "interrupted question"
    ));
    assert!(matches!(&history[1], HistoryEntry::FunctionCallBatch(_)));
    assert!(matches!(
        &history[2],
        HistoryEntry::FunctionCallOutput(output)
            if output.is_error()
                && output.content().contains("CallOutcomeUnknown")
    ));
    assert!(matches!(
        &history[3],
        HistoryEntry::UserMessage(content) if content == "new question"
    ));
}

#[tokio::test]
async fn persisted_output_survives_interruption_without_tool_reexecution() {
    let case = TemporaryCase::new("output-before-interruption");
    create_thread(&case);
    append_records(
        &case.thread_log(),
        [
            scoped_record(2, json!({"event": "turn_started"})),
            scoped_record(3, json!({"event": "user_message", "content": "old"})),
            scoped_record(
                4,
                json!({
                    "event": "function_call_batch",
                    "calls": [{
                        "call_id": 1,
                        "provider_call_id": "provider-call-1",
                        "tool_name": "read_file",
                        "arguments": "{}"
                    }]
                }),
            ),
            scoped_record(
                5,
                json!({
                    "event": "function_call_output",
                    "call_id": 1,
                    "content": "real output",
                    "is_error": false
                }),
            ),
        ],
    );

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    drop(recovered);
    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert_eq!(event_count(&log, "call_outcome_unknown"), 0);
    assert_eq!(event_count(&log, "interrupted"), 1);

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    let identity = SessionIdentity::new("thread-alpha", "session-two").unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("done"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_thread_store(recovered)
    .unwrap();
    agent.run_turn("new").await.unwrap();
    let model = agent.into_model();
    assert!(matches!(
        &model.received_requests()[0].history()[2],
        HistoryEntry::FunctionCallOutput(output)
            if !output.is_error() && output.content() == "real output"
    ));
}

#[tokio::test]
async fn uncommitted_assistant_message_remains_auditable_but_is_not_projected() {
    let case = TemporaryCase::new("uncommitted-assistant");
    create_thread(&case);
    append_records(
        &case.thread_log(),
        [
            scoped_record(2, json!({"event": "turn_started"})),
            scoped_record(3, json!({"event": "user_message", "content": "old"})),
            scoped_record(
                4,
                json!({"event": "assistant_message", "content": "not delivered"}),
            ),
        ],
    );

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert!(recovered.display_history().iter().any(|entry| matches!(
        entry,
        ThreadDisplayEntry::AssistantMessage {
            content,
            delivered: false
        } if content == "not delivered"
    )));
    drop(recovered);
    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(log.contains("not delivered"));
    assert_eq!(event_count(&log, "interrupted"), 1);

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    let identity = SessionIdentity::new("thread-alpha", "session-two").unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("new answer"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_thread_store(recovered)
    .unwrap();
    agent.run_turn("new").await.unwrap();
    let model = agent.into_model();
    let history = model.received_requests()[0].history();
    assert_eq!(history.len(), 2);
    assert!(matches!(&history[0], HistoryEntry::UserMessage(value) if value == "old"));
    assert!(matches!(&history[1], HistoryEntry::UserMessage(value) if value == "new"));
}

#[test]
fn an_unterminated_final_json_fragment_is_discarded_before_recovery_appends() {
    let case = TemporaryCase::new("torn-final-record");
    create_thread(&case);
    let valid_length = fs::metadata(case.thread_log()).unwrap().len();
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(case.thread_log())
        .unwrap();
    let torn_tail = br#"{"schema_version":1,"sequence":2"#;
    file.write_all(torn_tail).unwrap();
    drop(file);

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(
        recovered.recovery_events(),
        &[ThreadRecoveryEvent::TailBytesDiscarded {
            bytes: torn_tail.len() as u64,
        }]
    );
    drop(recovered);
    assert_eq!(fs::metadata(case.thread_log()).unwrap().len(), valid_length);
}

#[test]
fn a_second_writer_is_rejected_until_the_first_store_is_dropped() {
    let case = TemporaryCase::new("exclusive-writer");
    let repository = create_repository(&case.repository());
    let first = JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap();

    let error = JsonlThreadStore::open(case.thread_log()).unwrap_err();
    assert_eq!(error, ThreadStoreError::ThreadAlreadyActive);

    drop(first);
    JsonlThreadStore::open(case.thread_log()).unwrap();
}

#[test]
fn recovery_continues_after_only_outcome_unknown_was_persisted() {
    let case = TemporaryCase::new("partial-recovery");
    create_thread(&case);
    append_records(
        &case.thread_log(),
        [
            scoped_record(2, json!({"event": "turn_started"})),
            scoped_record(3, json!({"event": "user_message", "content": "old"})),
            scoped_record(
                4,
                json!({
                    "event": "function_call_batch",
                    "calls": [{
                        "call_id": 1,
                        "provider_call_id": "provider-call-1",
                        "tool_name": "read_file",
                        "arguments": "{}"
                    }]
                }),
            ),
            json!({
                "schema_version": 1,
                "sequence": 5,
                "thread_id": "thread-alpha",
                "event": "call_outcome_unknown",
                "interrupted_session_id": "session-one",
                "interrupted_turn_id": 1,
                "call_id": 1
            }),
        ],
    );

    drop(JsonlThreadStore::open(case.thread_log()).unwrap());
    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert_eq!(event_count(&log, "call_outcome_unknown"), 1);
    assert_eq!(event_count(&log, "interrupted"), 1);
}

#[test]
fn inline_checkpoint_survives_a_crash_before_the_turn_terminal() {
    let case = TemporaryCase::new("inline-checkpoint-crash");
    create_thread(&case);
    append_records(
        &case.thread_log(),
        [
            scoped_record(2, json!({"event": "turn_started"})),
            scoped_record(
                3,
                json!({"event": "user_message", "content": "old question"}),
            ),
            scoped_record(
                4,
                json!({
                    "event": "function_call_batch",
                    "calls": [{
                        "call_id": 1,
                        "provider_call_id": "provider-call-1",
                        "tool_name": "read_file",
                        "arguments": "{}"
                    }]
                }),
            ),
            scoped_record(
                5,
                json!({
                    "event": "function_call_output",
                    "call_id": 1,
                    "content": "real output",
                    "is_error": false
                }),
            ),
            json!({
                "schema_version": 1,
                "sequence": 6,
                "thread_id": "thread-alpha",
                "event": "compaction_checkpoint",
                "compacted_through_sequence": 5,
                "summary": "replacement history"
            }),
        ],
    );

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(
        recovered.recovery_events(),
        &[ThreadRecoveryEvent::InterruptedRecorded {
            interrupted_session_id: "session-one".to_owned(),
            interrupted_turn_id: 1,
        }]
    );
    assert_eq!(recovered.history_len(), 1);
    drop(recovered);

    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert_eq!(event_count(&log, "call_outcome_unknown"), 0);
    assert_eq!(event_count(&log, "interrupted"), 1);
    assert!(log.contains("replacement history"));
}

#[test]
fn a_complete_but_invalid_final_line_is_repaired_as_a_tail() {
    let case = TemporaryCase::new("invalid-complete-line");
    create_thread(&case);
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(case.thread_log())
        .unwrap();
    file.write_all(b"not-json\n").unwrap();
    drop(file);

    let store = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert!(
        store
            .recovery_events()
            .iter()
            .any(|e| matches!(e, ThreadRecoveryEvent::TailBytesDiscarded { bytes: 9 }))
    );
    assert!(
        !fs::read_to_string(case.thread_log())
            .unwrap()
            .contains("not-json")
    );
}

#[test]
fn read_only_inspection_neither_locks_nor_repairs_the_thread() {
    let case = TemporaryCase::new("read-only-inspection");
    let repository = create_repository(&case.repository());
    let active = JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap();
    let inspection = JsonlThreadStore::inspect(case.thread_log()).unwrap();
    assert!(!inspection.recovery_required());
    drop(active);

    append_records(
        &case.thread_log(),
        [
            scoped_record(2, json!({"event": "turn_started"})),
            scoped_record(3, json!({"event": "user_message", "content": "old"})),
        ],
    );
    let before = fs::read(case.thread_log()).unwrap();
    let inspection = JsonlThreadStore::inspect(case.thread_log()).unwrap();
    let after = fs::read(case.thread_log()).unwrap();

    assert!(inspection.recovery_required());
    assert_eq!(inspection.history_len(), 1);
    assert_eq!(before, after);
    assert_eq!(
        event_count(&String::from_utf8(after).unwrap(), "interrupted"),
        0
    );
}
