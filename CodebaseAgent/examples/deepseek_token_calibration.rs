use std::env;
use std::time::Duration;

use codebase_agent::{
    DeepSeekModel, DeepSeekModelConfig, HistoryEntry, Model, ModelRequest, ToolSpec,
};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), String> {
    let _ = dotenvy::from_filename(".env.local");
    if env::var("DEEPSEEK_API_KEY")
        .ok()
        .is_none_or(|key| key.trim().is_empty())
    {
        return Err("DEEPSEEK_API_KEY is required".to_owned());
    }
    let model_name = env::var("DEEPSEEK_MODEL").unwrap_or_else(|_| "deepseek-v4-flash".to_owned());
    let config = DeepSeekModelConfig::new(
        &model_name,
        Duration::from_secs(15),
        Duration::from_secs(300),
    )
    .map_err(|error| format!("invalid model configuration: {error:?}"))?;
    let mut model = DeepSeekModel::new(config);
    let cases = calibration_cases();
    let mut absolute_percent_errors = Vec::new();

    for (name, request) in cases {
        let estimated = model
            .estimate_request_tokens(&request)
            .ok_or_else(|| "DeepSeek estimator is unavailable".to_owned())?;
        let sample = model
            .sample_with_usage(request)
            .await
            .map_err(|error| format!("{name} request failed: {error:?}"))?;
        let (_, usage) = sample.into_parts();
        let actual = usage
            .ok_or_else(|| format!("{name} response did not include token usage"))?
            .input_tokens();
        let signed_percent_error = (estimated as f64 - actual as f64) * 100.0 / actual as f64;
        absolute_percent_errors.push(signed_percent_error.abs());
        println!(
            "{}",
            json!({
                "case": name,
                "model": model_name,
                "estimated_input_tokens": estimated,
                "provider_input_tokens": actual,
                "signed_percent_error": signed_percent_error
            })
        );
    }

    let mean_absolute_percent_error =
        absolute_percent_errors.iter().sum::<f64>() / absolute_percent_errors.len() as f64;
    let maximum_absolute_percent_error = absolute_percent_errors
        .iter()
        .copied()
        .fold(0.0_f64, f64::max);
    println!(
        "{}",
        json!({
            "summary": {
                "cases": absolute_percent_errors.len(),
                "mean_absolute_percent_error": mean_absolute_percent_error,
                "maximum_absolute_percent_error": maximum_absolute_percent_error
            }
        })
    );
    Ok(())
}

fn calibration_cases() -> Vec<(&'static str, ModelRequest)> {
    let instructions =
        "Reply with exactly OK. Do not call tools and do not explain your answer.".to_owned();
    let english =
        "A compact calibration sentence about repository evidence and control flow. ".repeat(80);
    let chinese =
        "这是一段用于校准上下文估算的中文文本，包含仓库证据、控制流程和恢复边界。".repeat(80);
    let mixed = "Rust ownership 与 agent history recovery need explicit evidence. ".repeat(80);
    let tool = ToolSpec::new(
        "read_file",
        "Read a bounded line range from a repository file.",
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "start_line": { "type": "integer" },
                "end_line": { "type": "integer" }
            },
            "required": ["path", "start_line", "end_line"]
        }),
    );

    vec![
        (
            "english",
            ModelRequest::new(
                instructions.clone(),
                vec![HistoryEntry::UserMessage(format!(
                    "{english}\nReply with exactly OK."
                ))],
                Vec::new(),
            ),
        ),
        (
            "chinese",
            ModelRequest::new(
                instructions.clone(),
                vec![HistoryEntry::UserMessage(format!("{chinese}\n只回复 OK。"))],
                Vec::new(),
            ),
        ),
        (
            "mixed_history_and_tool_schema",
            ModelRequest::new(
                instructions,
                vec![
                    HistoryEntry::UserMessage(mixed),
                    HistoryEntry::AssistantMessage("Evidence was inspected.".repeat(20)),
                    HistoryEntry::UserMessage("Reply with exactly OK.".to_owned()),
                ],
                vec![tool],
            ),
        ),
    ]
}
