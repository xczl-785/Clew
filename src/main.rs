use std::env;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use codebase_agent::{
    Agent, AgentLimits, DeepSeekModel, DeepSeekModelConfig, Model, ModelError, ModelRequest,
    ModelRequestTiming, ModelResponse, ProviderCallId, RepositoryBinding, ScriptedModel,
    SessionIdentity, ToolCallIntent, ToolRegistry, TraceEvent, TraceRecord, TurnError,
};
use serde_json::{Value, json};

const R1_QUESTION: &str = "这个程序的可执行入口在哪里，它直接调用哪个函数？";
const R1_ANSWER: &str =
    "可执行入口是 src/main.rs:5 的 main；它在 src/main.rs:7 直接调用 app::run()。";
const DEFAULT_DEEPSEEK_MODEL: &str = "deepseek-v4-flash";
const DEEPSEEK_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DEEPSEEK_READ_TIMEOUT: Duration = Duration::from_secs(300);
const MODEL_WAIT_NOTICE_AFTER: Duration = Duration::from_secs(30);
const MODEL_REQUEST_DEADLINE: Duration = Duration::from_secs(300);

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
    let arguments = CliArguments::parse(env::args().skip(1).collect())?;

    let repository = RepositoryBinding::new(&arguments.repository_root)
        .map_err(|error| format!("repository binding failed: {error:?}"))?;
    let (model, timing, model_request_limit, thread_id, session_id) = match arguments.provider {
        ProviderChoice::Scripted => {
            if arguments.question != R1_QUESTION {
                return Err("M1 ScriptedModel only supports the built-in R1 question".to_owned());
            }
            (
                SelectedModel::Scripted(ScriptedModel::from_responses([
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
                ])),
                None,
                3,
                "m1-r1-thread",
                "m1-r1-session",
            )
        }
        ProviderChoice::DeepSeek => {
            load_local_environment()?;
            if env::var("DEEPSEEK_API_KEY")
                .ok()
                .is_none_or(|key| key.trim().is_empty())
            {
                return Err("DEEPSEEK_API_KEY is required for the DeepSeek provider".to_owned());
            }
            let config = DeepSeekModelConfig::new(
                arguments
                    .model_name
                    .as_deref()
                    .unwrap_or(DEFAULT_DEEPSEEK_MODEL),
                DEEPSEEK_CONNECT_TIMEOUT,
                DEEPSEEK_READ_TIMEOUT,
            )
            .map_err(|error| format!("invalid DeepSeek configuration: {error:?}"))?;
            let timing = ModelRequestTiming::new(MODEL_WAIT_NOTICE_AFTER, MODEL_REQUEST_DEADLINE)
                .expect("fixed DeepSeek timing must be valid");
            (
                SelectedModel::DeepSeek(DeepSeekModel::new(config)),
                Some(timing),
                8,
                "deepseek-cli-thread",
                "deepseek-cli-session",
            )
        }
    };
    let tools = ToolRegistry::new(repository);
    let limits = AgentLimits::new(model_request_limit, 16, 1)
        .expect("the CLI execution limits must be valid");
    let identity = SessionIdentity::new(thread_id, session_id)
        .expect("the CLI lifecycle identity must be valid");
    let mut agent = Agent::with_tool_executor(model, tools, limits, identity);
    if let Some(timing) = timing {
        agent = agent.with_model_request_timing(timing);
    }
    let result = agent.run_turn(arguments.question).await;

    match arguments.view.as_str() {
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

enum SelectedModel {
    Scripted(ScriptedModel),
    DeepSeek(DeepSeekModel),
}

impl Model for SelectedModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        match self {
            Self::Scripted(model) => model.sample(request).await,
            Self::DeepSeek(model) => model.sample(request).await,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderChoice {
    Scripted,
    DeepSeek,
}

struct CliArguments {
    view: String,
    provider: ProviderChoice,
    model_name: Option<String>,
    repository_root: String,
    question: String,
}

impl CliArguments {
    fn parse(arguments: Vec<String>) -> Result<Self, String> {
        let usage = "usage: codebase-agent <ask|trace> [--provider scripted|deepseek] [--model <model>] --repo <repository-root> <question>";
        let Some(view) = arguments.first().cloned() else {
            return Err(usage.to_owned());
        };
        if !matches!(view.as_str(), "ask" | "trace") {
            return Err("command must be ask or trace".to_owned());
        }

        let mut provider = ProviderChoice::Scripted;
        let mut model_name = None;
        let mut repository_root = None;
        let mut index = 1;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--provider" => {
                    index += 1;
                    provider = match arguments.get(index).map(String::as_str) {
                        Some("scripted") => ProviderChoice::Scripted,
                        Some("deepseek") => ProviderChoice::DeepSeek,
                        _ => return Err("provider must be scripted or deepseek".to_owned()),
                    };
                    index += 1;
                }
                "--model" => {
                    index += 1;
                    model_name = Some(
                        arguments
                            .get(index)
                            .filter(|value| !value.trim().is_empty())
                            .cloned()
                            .ok_or_else(|| "--model requires a value".to_owned())?,
                    );
                    index += 1;
                }
                "--repo" => {
                    index += 1;
                    repository_root = Some(
                        arguments
                            .get(index)
                            .cloned()
                            .ok_or_else(|| "--repo requires a repository root".to_owned())?,
                    );
                    index += 1;
                }
                value if value.starts_with("--") => {
                    return Err(format!("unknown option: {value}"));
                }
                _ => break,
            }
        }

        let repository_root = repository_root.ok_or_else(|| usage.to_owned())?;
        let question = arguments[index..].join(" ");
        if question.trim().is_empty() {
            return Err(usage.to_owned());
        }
        if provider == ProviderChoice::Scripted && model_name.is_some() {
            return Err("--model is only valid with --provider deepseek".to_owned());
        }
        Ok(Self {
            view,
            provider,
            model_name,
            repository_root,
            question,
        })
    }
}

fn load_local_environment() -> Result<(), String> {
    if Path::new(".env.local").exists() {
        dotenvy::from_filename(".env.local")
            .map_err(|error| format!("failed to load .env.local: {error}"))?;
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
        TurnError::ToolCallLimitExceeded { limit, .. } => {
            format!("tool call limit exceeded: {limit}")
        }
    }
}

fn trace_json(record: &TraceRecord) -> Value {
    let mut value = match record.event() {
        TraceEvent::TurnStarted => json!({ "event": "turn_started" }),
        TraceEvent::ModelRequested { history_len } => {
            json!({ "event": "model_requested", "history_len": history_len })
        }
        TraceEvent::ModelWaitThresholdReached { threshold_millis } => json!({
            "event": "model_wait_threshold_reached",
            "threshold_millis": threshold_millis
        }),
        TraceEvent::ModelReturnedToolCalls { count } => {
            json!({ "event": "model_returned_tool_calls", "count": count })
        }
        TraceEvent::ModelReturnedFinalAnswer => {
            json!({ "event": "model_returned_final_answer" })
        }
        TraceEvent::ModelFailed { kind, reason } => {
            let mut value = json!({
                "event": "model_failed",
                "kind": format!("{kind:?}")
            });
            if let Some(reason) = reason {
                value
                    .as_object_mut()
                    .expect("model failure JSON must be an object")
                    .insert("reason".to_owned(), json!(format!("{reason:?}")));
            }
            value
        }
        TraceEvent::ModelRequestLimitReached { limit, used } => json!({
            "event": "model_request_limit_reached",
            "limit": limit,
            "used": used
        }),
        TraceEvent::ToolCallLimitReached {
            limit,
            used,
            requested,
        } => json!({
            "event": "tool_call_limit_reached",
            "limit": limit,
            "used": used,
            "requested": requested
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

#[cfg(test)]
mod tests {
    use codebase_agent::{
        Agent, AgentLimits, ModelError, ModelErrorKind, ModelErrorReason, ScriptedModel,
        SessionIdentity,
    };

    use super::{CliArguments, DEFAULT_DEEPSEEK_MODEL, ProviderChoice, trace_json};

    #[test]
    fn parses_an_explicit_deepseek_request_without_changing_the_question() {
        let arguments = CliArguments::parse(vec![
            "ask".to_owned(),
            "--provider".to_owned(),
            "deepseek".to_owned(),
            "--model".to_owned(),
            DEFAULT_DEEPSEEK_MODEL.to_owned(),
            "--repo".to_owned(),
            "D:\\code".to_owned(),
            "where".to_owned(),
            "is".to_owned(),
            "main?".to_owned(),
        ])
        .unwrap();

        assert_eq!(arguments.provider, ProviderChoice::DeepSeek);
        assert_eq!(
            arguments.model_name.as_deref(),
            Some(DEFAULT_DEEPSEEK_MODEL)
        );
        assert_eq!(arguments.repository_root, "D:\\code");
        assert_eq!(arguments.question, "where is main?");
    }

    #[test]
    fn preserves_the_existing_scripted_command_shape() {
        let arguments = CliArguments::parse(vec![
            "trace".to_owned(),
            "--repo".to_owned(),
            "fixture".to_owned(),
            "question".to_owned(),
        ])
        .unwrap();

        assert_eq!(arguments.provider, ProviderChoice::Scripted);
        assert_eq!(arguments.repository_root, "fixture");
        assert_eq!(arguments.question, "question");
    }

    #[tokio::test]
    async fn trace_exposes_a_safe_model_reason_without_the_raw_diagnostic() {
        let model = ScriptedModel::fail_with(ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::DuplicateToolCallId,
            "provider returned 2 calls with private payload details",
        ));
        let identity = SessionIdentity::new("trace-thread", "trace-session").unwrap();
        let mut agent = Agent::new(model, AgentLimits::new(1, 16, 1).unwrap(), identity);

        let _ = agent.run_turn("private question").await;
        let model_failure = agent
            .trace_records()
            .iter()
            .find(|record| {
                matches!(
                    record.event(),
                    codebase_agent::TraceEvent::ModelFailed { .. }
                )
            })
            .map(trace_json)
            .unwrap();

        assert_eq!(model_failure["kind"], "InvalidResponse");
        assert_eq!(model_failure["reason"], "DuplicateToolCallId");
        assert!(!model_failure.to_string().contains("private"));
        assert!(!model_failure.to_string().contains("provider returned"));
    }
}
