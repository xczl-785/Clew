use std::fmt::Debug;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use clew::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, RepositoryBinding, SessionIdentity, ThreadRecoveryEvent,
};
use serde_json::{Value, json};

struct ObservingModel;

impl Model for ObservingModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        emit(
            "model_request",
            json!({ "history_entries": request.history().len() }),
        );
        for (index, entry) in request.history().iter().enumerate() {
            emit(
                "history_entry",
                json!({
                    "index": index,
                    "entry": history_entry_json(entry)
                }),
            );
        }
        Ok(ModelResponse::final_text(
            "new turn completed after recovery",
        ))
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let interactive = arguments.first().map(String::as_str) == Some("--interactive");
    if interactive {
        arguments.remove(0);
    }
    let requested_question = arguments.join(" ");
    let new_question = if requested_question.trim().is_empty() {
        "question from the new session".to_owned()
    } else {
        requested_question
    };
    let case = WalkthroughCase::create().map_err(debug_error)?;
    let repository = RepositoryBinding::new(&case.repository).map_err(debug_error)?;
    drop(
        JsonlThreadStore::create(&case.thread_log, "walkthrough-thread", &repository)
            .map_err(debug_error)?,
    );

    append_interrupted_call(&case.thread_log).map_err(debug_error)?;
    emit(
        "interrupted_process_left_durable_tail",
        json!({
            "state": case.thread_log,
            "durable_events": event_names(&case.thread_log)?
        }),
    );
    pause_if_interactive(interactive, "inspect the durable tail, then press Enter")?;

    let before = JsonlThreadStore::inspect(&case.thread_log).map_err(debug_error)?;
    emit(
        "read_only_inspection_before_recovery",
        json!({
            "recovery_required": before.recovery_required(),
            "projected_history_entries_after_recovery": before.history_len(),
            "durable_events_unchanged": event_names(&case.thread_log)?
        }),
    );
    pause_if_interactive(
        interactive,
        "confirm that inspection did not modify the log, then press Enter to recover",
    )?;

    let recovery = JsonlThreadStore::open(&case.thread_log).map_err(debug_error)?;
    emit(
        "recovery_reported_actual_actions",
        json!({
            "actions": recovery
                .recovery_events()
                .iter()
                .map(recovery_event_json)
                .collect::<Vec<_>>(),
            "durable_events": event_names(&case.thread_log)?
        }),
    );
    pause_if_interactive(
        interactive,
        "inspect the appended recovery facts, then press Enter to create a new Session",
    )?;
    drop(recovery);

    let recovered = JsonlThreadStore::open(&case.thread_log).map_err(debug_error)?;
    let identity =
        SessionIdentity::new("walkthrough-thread", "new-session").map_err(debug_error)?;
    let limits = AgentLimits::new(1, 1024 * 1024).map_err(debug_error)?;
    let mut agent = Agent::new(ObservingModel, limits, identity)
        .with_thread_store(recovered)
        .map_err(debug_error)?;
    let answer = agent.run_turn(new_question).await.map_err(debug_error)?;
    emit("new_turn_completed", json!({ "answer": answer.content() }));

    let events_after_first_recovery = event_names(&case.thread_log)?;
    drop(agent);
    drop(JsonlThreadStore::open(&case.thread_log).map_err(debug_error)?);
    let events_after_second_recovery = event_names(&case.thread_log)?;
    emit(
        "second_recovery_is_idempotent",
        json!({
            "events_unchanged": events_after_first_recovery == events_after_second_recovery,
            "durable_events": events_after_second_recovery
        }),
    );

    emit(
        "walkthrough_complete",
        json!({
            "state": case.thread_log,
            "note": "the temporary directory is retained for manual inspection"
        }),
    );
    Ok(())
}

struct WalkthroughCase {
    repository: PathBuf,
    thread_log: PathBuf,
}

impl WalkthroughCase {
    fn create() -> std::io::Result<Self> {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "clew-m3-2-walkthrough-{}-{unique}",
            std::process::id()
        ));
        let repository = root.join("repository");
        fs::create_dir_all(&repository)?;
        fs::write(repository.join("main.rs"), "fn main() {}\n")?;
        Ok(Self {
            repository,
            thread_log: root.join("thread.jsonl"),
        })
    }
}

fn append_interrupted_call(path: &Path) -> std::io::Result<()> {
    let records = [
        scoped_record(2, json!({ "event": "turn_started" })),
        scoped_record(
            3,
            json!({
                "event": "user_message",
                "content": "question from the interrupted session"
            }),
        ),
        scoped_record(
            4,
            json!({
                "event": "function_call_batch",
                "calls": [{
                    "call_id": 1,
                    "provider_call_id": "provider-call-1",
                    "tool_name": "read_file",
                    "arguments": "{\"path\":\"main.rs\"}"
                }]
            }),
        ),
    ];
    let mut file = fs::OpenOptions::new().append(true).open(path)?;
    for record in records {
        serde_json::to_writer(&mut file, &record)?;
        file.write_all(b"\n")?;
    }
    file.sync_data()
}

fn scoped_record(sequence: u64, event: Value) -> Value {
    let mut record = json!({
        "schema_version": 1,
        "sequence": sequence,
        "thread_id": "walkthrough-thread",
        "session_id": "interrupted-session",
        "turn_id": 1
    });
    record
        .as_object_mut()
        .expect("record must be an object")
        .extend(event.as_object().expect("event must be an object").clone());
    record
}

fn event_names(path: &Path) -> Result<Vec<String>, String> {
    fs::read_to_string(path)
        .map_err(debug_error)?
        .lines()
        .map(|line| {
            let record: Value = serde_json::from_str(line).map_err(debug_error)?;
            Ok(record["event"]
                .as_str()
                .unwrap_or("<missing-event>")
                .to_owned())
        })
        .collect()
}

fn history_entry_json(entry: &HistoryEntry) -> Value {
    match entry {
        HistoryEntry::CommandCompletions(commands) => {
            json!({"kind":"command_completions","count":commands.len()})
        }
        HistoryEntry::WorldState(_) => json!({ "kind": "world_state" }),
        HistoryEntry::Collaboration(_) => json!({ "kind": "subagent_collaboration" }),
        HistoryEntry::PeerThread(_) => json!({ "kind": "peer_thread_message" }),
        HistoryEntry::SkillContext(context) => {
            json!({"kind":"skill_context","content":context.model_content()})
        }
        HistoryEntry::SkillUsageManifest(manifest) => {
            json!({"kind":"skill_usage","content":manifest.model_content()})
        }
        HistoryEntry::CompactionSummary(content) => {
            json!({ "kind": "compaction_summary", "content": content })
        }
        HistoryEntry::UserMessage(content) => {
            json!({ "kind": "user_message", "content": content })
        }
        HistoryEntry::UserMessageWithImages {
            content,
            attachments,
        } => json!({
            "kind": "user_message_with_images",
            "content": content,
            "image_count": attachments.len()
        }),
        HistoryEntry::FunctionCallBatch(batch) => json!({
            "kind": "function_call_batch",
            "calls": batch.calls().iter().map(|call| json!({
                "call_id": call.id().value(),
                "provider_call_id": call.provider_call_id().as_str(),
                "tool_name": call.tool_name(),
                "arguments": call.arguments()
            })).collect::<Vec<_>>()
        }),
        HistoryEntry::FunctionCallOutput(output) => json!({
            "kind": "function_call_output",
            "call_id": output.call_id().value(),
            "is_error": output.is_error(),
            "content": output.content()
        }),
        HistoryEntry::AssistantMessage(content)
        | HistoryEntry::AssistantMessageWithState { content, .. } => {
            json!({ "kind": "assistant_message", "content": content })
        }
    }
}

fn recovery_event_json(event: &ThreadRecoveryEvent) -> Value {
    match event {
        ThreadRecoveryEvent::CompatibilityWarning { line } => {
            json!({ "kind": "compatibility_warning", "line": line })
        }
        ThreadRecoveryEvent::TailBytesDiscarded { bytes } => {
            json!({ "kind": "tail_bytes_discarded", "bytes": bytes })
        }
        ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
            interrupted_session_id,
            interrupted_turn_id,
            call_id,
        } => json!({
            "kind": "call_outcome_unknown_recorded",
            "interrupted_session_id": interrupted_session_id,
            "interrupted_turn_id": interrupted_turn_id,
            "call_id": call_id
        }),
        ThreadRecoveryEvent::InterruptedRecorded {
            interrupted_session_id,
            interrupted_turn_id,
        } => json!({
            "kind": "interrupted_recorded",
            "interrupted_session_id": interrupted_session_id,
            "interrupted_turn_id": interrupted_turn_id
        }),
    }
}

fn emit(node: &str, details: Value) {
    println!("{}", json!({ "node": node, "details": details }));
}

fn debug_error(error: impl Debug) -> String {
    format!("{error:?}")
}

fn pause_if_interactive(interactive: bool, prompt: &str) -> Result<(), String> {
    if !interactive {
        return Ok(());
    }
    eprintln!("[walkthrough] {prompt}");
    let mut input = String::new();
    std::io::stdin()
        .read_line(&mut input)
        .map_err(debug_error)?;
    Ok(())
}
