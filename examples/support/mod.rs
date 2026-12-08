use codebase_agent::{ConfiguredModelConfig, ModelAuth, ModelProtocol};
use std::{env, time::Duration};
pub fn configuration() -> Result<ConfiguredModelConfig, String> {
    let required = |name| env::var(name).map_err(|_| format!("{name} is required"));
    let model = required("MODEL_ID")?;
    let base_url = required("MODEL_BASE_URL")?;
    let auth = env::var("MODEL_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
        .map_or(ModelAuth::None, ModelAuth::Bearer);
    let extra = env::var("MODEL_EXTRA_BODY")
        .map_or(Ok(serde_json::json!({})), |value| {
            serde_json::from_str(&value)
        })
        .map_err(|_| "MODEL_EXTRA_BODY must be JSON")?;
    let protocol = match env::var("MODEL_PROTOCOL")
        .as_deref()
        .unwrap_or("chat_completions")
    {
        "chat_completions" => ModelProtocol::ChatCompletions,
        "responses" => ModelProtocol::Responses,
        _ => return Err("MODEL_PROTOCOL must be chat_completions or responses".to_owned()),
    };
    ConfiguredModelConfig::new(
        model,
        base_url,
        auth,
        Duration::from_secs(15),
        Duration::from_secs(300),
        8192,
        extra,
    )
    .map(|config| config.with_protocol(protocol))
    .map_err(|error| format!("invalid configuration: {error:?}"))
}
