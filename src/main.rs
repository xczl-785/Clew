use std::env;
use std::process::ExitCode;

use codebase_agent::{
    Agent, AgentLimits, ModelResponse, ProviderCallId, RepositoryBinding, ScriptedModel,
    SessionIdentity, ToolCallIntent, ToolRegistry, TraceEvent, TraceRecord, TurnError,
};
use serde_json::{Value, json};

const R1_QUESTION: &str = "这个程序的可执行入口在哪里，它直接调用哪个函数？";
const R1_ANSWER: &str =
    "可执行入口是 src/main.rs:5 的 main；它在 src/main.rs:7 直接调用 app::run()。";

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    if arguments.len() < 4 || arguments[1] != "--repo" {
        return Err(
            "usage: codebase-agent <ask|trace> --repo <repository-root> <question>".to_owned(),
        );
    }
    let view = arguments[0].as_str();
    if !matches!(view, "ask" | "trace") {
        return Err("command must be ask or trace".to_owned());
    }
    let question = arguments[3..].join(" ");
    if question != R1_QUESTION {
        return Err("M1 ScriptedModel only supports the built-in R1 question".to_owned());
    }

    let repository = RepositoryBinding::new(&arguments[2])
        .map_err(|error| format!("repository binding failed: {error:?}"))?;
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("r1-search"),
            "search_text",
            r#"{"query":"fn main","extensions":["rs"]}"#,
        )),
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("r1-read"),
            "read_file",
            r#"{"path":"src/main.rs","start_line":1,"end_line":8}"#,
        )),
        ModelResponse::final_text(R1_ANSWER),
    ]);
    let tools = ToolRegistry::new(repository);
    let limits = AgentLimits::new(3).expect("the fixed R1 request budget must be valid");
    let identity = SessionIdentity::new("m1-r1-thread", "m1-r1-session")
        .expect("the fixed R1 lifecycle identity must be valid");
    let mut agent = Agent::with_tool_executor(model, tools, limits, identity);
    let result = agent.run_turn(question).await;

    match view {
        "ask" => match result {
            Ok(answer) => println!("{}", answer.content()),
            Err(error) => return Err(user_error(error)),
        },
        "trace" => {
            for record in agent.trace_records() {
                println!("{}", trace_json(record));
            }
            println!(
                "{}",
                json!({ "status": if result.is_ok() { "completed" } else { "failed" } })
            );
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn user_error(error: TurnError) -> String {
    match error {
        TurnError::Model { kind, .. } => format!("model failed: {kind:?}"),
        TurnError::History(_) => "internal history consistency failure".to_owned(),
        TurnError::ModelRequestLimitExceeded { limit, .. } => {
            format!("model request limit exceeded: {limit}")
        }
    }
}

fn trace_json(record: &TraceRecord) -> Value {
    let mut value = match record.event() {
        TraceEvent::TurnStarted => json!({ "event": "turn_started" }),
        TraceEvent::ModelRequested { history_len } => {
            json!({ "event": "model_requested", "history_len": history_len })
        }
        TraceEvent::ModelReturnedToolIntent { tool_name } => {
            json!({ "event": "model_returned_tool_intent", "tool_name": tool_name })
        }
        TraceEvent::ModelReturnedFinalAnswer => {
            json!({ "event": "model_returned_final_answer" })
        }
        TraceEvent::ModelFailed { kind } => {
            json!({ "event": "model_failed", "kind": format!("{kind:?}") })
        }
        TraceEvent::ModelRequestLimitReached { limit, used } => json!({
            "event": "model_request_limit_reached",
            "limit": limit,
            "used": used
        }),
        TraceEvent::CallIdAllocated {
            call_id,
            provider_call_id,
        } => json!({
            "event": "call_id_allocated",
            "call_id": call_id.value(),
            "provider_call_id": provider_call_id.as_str()
        }),
        TraceEvent::CallRecorded { call_id } => {
            json!({ "event": "call_recorded", "call_id": call_id.value() })
        }
        TraceEvent::ToolStarted { call_id, tool_name } => json!({
            "event": "tool_started",
            "call_id": call_id.value(),
            "tool_name": tool_name
        }),
        TraceEvent::ToolFinished { call_id, outcome } => json!({
            "event": "tool_finished",
            "call_id": call_id.value(),
            "outcome": format!("{outcome:?}").to_lowercase()
        }),
        TraceEvent::OutputRecorded { call_id } => {
            json!({ "event": "output_recorded", "call_id": call_id.value() })
        }
        TraceEvent::HistoryRejected { operation, error } => json!({
            "event": "history_rejected",
            "operation": format!("{operation:?}"),
            "error": format!("{error:?}")
        }),
        TraceEvent::TurnCompleted => json!({ "event": "turn_completed" }),
        TraceEvent::TurnFailed { kind } => {
            json!({ "event": "turn_failed", "kind": format!("{kind:?}") })
        }
    };
    let object = value
        .as_object_mut()
        .expect("trace event JSON must be an object");
    object.insert(
        "event_sequence".to_owned(),
        json!(record.event_sequence().value()),
    );
    object.insert("thread_id".to_owned(), json!(record.thread_id().as_str()));
    object.insert("session_id".to_owned(), json!(record.session_id().as_str()));
    object.insert("turn_id".to_owned(), json!(record.turn_id().value()));
    object.insert(
        "step_id".to_owned(),
        record
            .step_id()
            .map(|step_id| json!(step_id.value()))
            .unwrap_or(Value::Null),
    );
    value
}
