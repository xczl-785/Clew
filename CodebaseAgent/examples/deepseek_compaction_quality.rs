use std::env;
use std::time::Duration;

use codebase_agent::{
    Compactor, DeepSeekModel, DeepSeekModelConfig, HistoryEntry, ModelCompactor, ModelRequest,
};
use serde_json::json;

const REQUIRED_FACTS: &[&str] = &[
    "GOAL-ORION",
    "DECISION-ALPHA",
    "EVIDENCE-BETA",
    "TODO-GAMMA",
    "UNCERTAINTY-DELTA",
    "FAILURE-EPSILON",
];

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
    let mut compactor = ModelCompactor::new(DeepSeekModel::new(config));
    let request = benchmark_request();
    let summary = compactor
        .compact(&request)
        .await
        .map_err(|error| format!("compaction request failed: {error:?}"))?;
    let missing = REQUIRED_FACTS
        .iter()
        .copied()
        .filter(|fact| !summary.contains(fact))
        .collect::<Vec<_>>();

    println!(
        "{}",
        json!({
            "model": model_name,
            "required_facts": REQUIRED_FACTS,
            "retained_facts": REQUIRED_FACTS.len() - missing.len(),
            "missing_facts": missing,
            "summary_bytes": summary.len()
        })
    );
    println!("--- summary ---\n{summary}");
    if missing.is_empty() {
        Ok(())
    } else {
        Err("compaction summary omitted required benchmark facts".to_owned())
    }
}

fn benchmark_request() -> ModelRequest {
    ModelRequest::new(
        "Summarize a fictional Mars greenhouse mission while preserving its exact tracking codes."
            .to_owned(),
        vec![
            HistoryEntry::UserMessage(
                "The fictional mission objective is GOAL-ORION: grow twelve basil plants in the north greenhouse by sol 40."
                    .to_owned(),
            ),
            HistoryEntry::AssistantMessage(
                "The latest sensor reading is EVIDENCE-BETA: humidity held at 61 percent for six hours."
                    .to_owned(),
            ),
            HistoryEntry::UserMessage(
                "Record DECISION-ALPHA: use nutrient mix seven for the next irrigation cycle."
                    .to_owned(),
            ),
            HistoryEntry::AssistantMessage(
                "Yesterday's pump test ended with FAILURE-EPSILON: valve three remained closed."
                    .to_owned(),
            ),
            HistoryEntry::UserMessage(
                "Keep UNCERTAINTY-DELTA explicit: the cause of the valve fault is not yet known."
                    .to_owned(),
            ),
            HistoryEntry::AssistantMessage(
                "The next unfinished action is TODO-GAMMA: inspect the valve wiring before sol 18."
                    .to_owned(),
            ),
            HistoryEntry::UserMessage(
                "Continue from the recorded goal, decision, evidence, failure, uncertainty, and unfinished action."
                    .to_owned(),
            ),
        ],
        Vec::new(),
    )
}
