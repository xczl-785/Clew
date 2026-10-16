//! Fixed-provider transport for legacy SDK configurations. One raw SSE request;
//! protocol owners validate complete facts before returning a ModelSample.
use super::{
    ConfiguredModelConfig, ModelAuth, ModelError, ModelErrorKind, ModelProtocol, ModelRequest,
};
use serde_json::{Value, json};

pub(super) fn request_body(
    request: &ModelRequest,
    config: &ConfiguredModelConfig,
) -> Result<Value, ModelError> {
    let name = genai::ModelName::from(config.model_name.as_str());
    let (_, name) = name.namespace_and_name();
    let (suffix_effort, wire_name) = genai::chat::ReasoningEffort::from_model_name(name);
    let mut body = match config.protocol {
        ModelProtocol::ChatCompletions => super::chat_wire::request_body(
            request,
            wire_name,
            config.max_output_tokens,
            &json!({}),
            &config.reasoning,
        )?,
        ModelProtocol::Responses => super::responses::request_body(
            request,
            wire_name,
            config.max_output_tokens,
            &json!({}),
        )?,
    };
    match config.protocol {
        ModelProtocol::ChatCompletions => {
            if let Some(effort) = suffix_effort.and_then(|e| e.as_keyword()) {
                body["reasoning_effort"] = json!(effort);
            }
            let mut extra = json!({});
            config.reasoning.apply_body(&mut extra);
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            // Preserve genai 0.6.5's existing fixed-provider wire fields.
            if ["gpt-5", "o1", "o3", "o4"]
                .iter()
                .any(|prefix| wire_name.starts_with(prefix))
            {
                let budget = body.as_object_mut().unwrap().remove("max_tokens").unwrap();
                body["max_completion_tokens"] = budget;
            }
            for message in body["messages"].as_array_mut().unwrap() {
                if message["role"] == "assistant" && message["content"].is_null() {
                    message["content"] = json!("");
                }
            }
            if let Some(tools) = body.get_mut("tools").and_then(Value::as_array_mut) {
                for tool in tools {
                    tool["function"]["strict"] = json!(false);
                }
            }
        }
        ModelProtocol::Responses => {
            if matches!(config.model_name.as_str(), "gpt-4.1" | "gpt-4.1-2025-04-14") {
                body.as_object_mut().unwrap().remove("reasoning");
            }
            for item in body["input"].as_array_mut().unwrap() {
                if item["role"] == "assistant"
                    && let Some(text) = item["content"].as_str()
                {
                    *item = json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]});
                }
            }
            if let Some(tools) = body.get_mut("tools").and_then(Value::as_array_mut) {
                for tool in tools {
                    tool["strict"] = json!(false);
                }
            }
        }
    }
    Ok(body)
}

pub(super) async fn send(
    client: &reqwest::Client,
    endpoint: &str,
    auth: &ModelAuth,
    body: &Value,
) -> Result<reqwest::Response, ModelError> {
    let mut request = client
        .post(endpoint)
        .header("Accept", "text/event-stream")
        .json(body);
    if let ModelAuth::Bearer(key) = auth {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .map_err(super::chat_wire::transport_error)?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let (kind, retry) = match status {
            401 | 403 => (ModelErrorKind::Authentication, false),
            429 => (ModelErrorKind::RateLimited, true),
            400..=499 => (ModelErrorKind::RequestRejected, false),
            _ => (ModelErrorKind::Unavailable, true),
        };
        let error = if retry {
            ModelError::transient(kind, "fixed provider request failed")
        } else {
            ModelError::new(kind, "fixed provider request failed")
        };
        return Err(error.with_facts(super::ModelFailureFacts::HttpStatus(status)));
    }
    Ok(response)
}
