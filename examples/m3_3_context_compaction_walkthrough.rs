use std::fmt::Debug;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use clew::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, RepositoryBinding, SessionIdentity, TraceEvent,
};
use serde_json::{Value, json};

struct MustNotRunModel;

impl Model for MustNotRunModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        panic!("the capacity gate must reject the request before Model::sample")
    }
}

struct ObservingModel;

impl Model for ObservingModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        emit(
            "model_request_after_checkpoint",
            json!({
                "encoded_size_bytes": request.encoded_size_bytes(),
                "history": request.history().iter().map(history_entry_json).collect::<Vec<_>>()
            }),
        );
        Ok(ModelResponse::final_text(
            "new turn completed from compacted context",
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
    let new_question = if arguments.is_empty() {
        "question after the accepted checkpoint".to_owned()
    } else {
        arguments.join(" ")
    };

    let case = WalkthroughCase::create().map_err(debug_error)?;
    let repository = RepositoryBinding::new(&case.repository).map_err(debug_error)?;
    let store = JsonlThreadStore::create(&case.thread_log, "walkthrough-thread", &repository)
        .map_err(debug_error)?;
    let identity =
        SessionIdentity::new("walkthrough-thread", "overflow-session").map_err(debug_error)?;
    let limits = AgentLimits::new(1, 1).map_err(debug_error)?;
    let mut agent = Agent::new(MustNotRunModel, limits, identity)
        .with_thread_store(store)
        .map_err(debug_error)?;

    let error = agent
        .run_turn("this user fact is persisted before capacity admission")
        .await
        .expect_err("the one-byte limit must reject the request");
    emit(
        "capacity_rejected_before_model",
        json!({
            "error": format!("{error:?}"),
            "trace": agent.trace_records().iter().map(trace_event_json).collect::<Vec<_>>(),
            "durable_events": event_names(&case.thread_log)?
        }),
    );
    drop(agent);
    pause_if_interactive(
        interactive,
        "inspect ContextLimitReached and TurnFailed(context_limit), then press Enter",
    )?;

    let log_before = fs::read_to_string(&case.thread_log).map_err(debug_error)?;
    let mut store = JsonlThreadStore::open(&case.thread_log).map_err(debug_error)?;
    let receipt = store
        .compact("accepted summary: the prior turn exceeded the context byte limit")
        .map_err(debug_error)?;
    drop(store);
    let log_after = fs::read_to_string(&case.thread_log).map_err(debug_error)?;
    emit(
        "explicit_checkpoint_appended",
        json!({
            "checkpoint_sequence": receipt.checkpoint_sequence(),
            "compacted_through_sequence": receipt.compacted_through_sequence(),
            "old_log_is_prefix": log_after.starts_with(&log_before),
            "durable_events": event_names(&case.thread_log)?
        }),
    );
    pause_if_interactive(
        interactive,
        "confirm that the old JSONL remains a prefix, then press Enter",
    )?;

    let recovered = JsonlThreadStore::open(&case.thread_log).map_err(debug_error)?;
    let identity =
        SessionIdentity::new("walkthrough-thread", "new-session").map_err(debug_error)?;
    let limits = AgentLimits::new(1, 1024 * 1024).map_err(debug_error)?;
    let mut agent = Agent::new(ObservingModel, limits, identity)
        .with_thread_store(recovered)
        .map_err(debug_error)?;
    let answer = agent.run_turn(new_question).await.map_err(debug_error)?;
    emit(
        "new_session_completed",
        json!({ "answer": answer.content(), "state": case.thread_log }),
    );
    emit(
        "walkthrough_complete",
        json!({ "note": "the temporary directory is retained for manual inspection" }),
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
            "clew-m3-3-walkthrough-{}-{unique}",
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

fn event_names(path: &PathBuf) -> Result<Vec<String>, String> {
    fs::read_to_string(path)
        .map_err(debug_error)?
        .lines()
        .map(|line| {
            let record: Value = serde_json::from_str(line).map_err(debug_error)?;
            Ok(record["event"].as_str().unwrap_or("<missing>").to_owned())
        })
        .collect()
}

fn trace_event_json(record: &clew::TraceRecord) -> Value {
    match record.event() {
        TraceEvent::TurnStarted { .. } => json!({ "event": "turn_started" }),
        TraceEvent::ContextLimitReached {
            limit_bytes,
            actual_bytes,
        } => json!({
            "event": "context_limit_reached",
            "limit_bytes": limit_bytes,
            "actual_bytes": actual_bytes
        }),
        TraceEvent::TurnFailed { kind } => {
            json!({ "event": "turn_failed", "kind": format!("{kind:?}") })
        }
        other => json!({ "event": format!("{other:?}") }),
    }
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
        HistoryEntry::AssistantMessage(content)
        | HistoryEntry::AssistantMessageWithState { content, .. } => {
            json!({ "kind": "assistant_message", "content": content })
        }
        HistoryEntry::FunctionCallBatch(batch) => {
            json!({ "kind": "function_call_batch", "count": batch.calls().len() })
        }
        HistoryEntry::FunctionCallOutput(output) => json!({
            "kind": "function_call_output",
            "call_id": output.call_id().value(),
            "is_error": output.is_error()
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
