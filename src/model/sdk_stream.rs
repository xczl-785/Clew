//! Fixed-provider transport for legacy SDK configurations. One raw SSE request;
//! protocol owners validate complete facts before returning a ModelSample.
use super::{
    ConfiguredModelConfig, ModelAuth, ModelError, ModelErrorKind, ModelProtocol, ModelRequest,
    SdkProvider,
};
use serde_json::{Value, json};

pub(super) fn request_body(
    request: &ModelRequest,
    config: &ConfiguredModelConfig,
    provider: SdkProvider,
) -> Result<Value, ModelError> {
    if request.has_user_images() && !supports_user_images(config, provider) {
        return Err(ModelError::new(
            ModelErrorKind::RequestRejected,
            "selected model does not support user image attachments",
        ));
    }
    let body = request_body_with_images(
        request,
        config,
        provider,
        supports_mcp_images(config, provider),
        supports_user_images(config, provider),
    )?;
    if request.has_user_images()
        && serde_json::to_vec(&body).expect("wire body").len() > 16 * 1024 * 1024
    {
        return Err(ModelError::new(
            ModelErrorKind::RequestRejected,
            "image request exceeds the 16 MiB wire limit",
        ));
    }
    Ok(body)
}

pub(super) fn supports_user_images(config: &ConfiguredModelConfig, _provider: SdkProvider) -> bool {
    config.sdk_capabilities().user_images
}
pub(super) fn supports_mcp_images(config: &ConfiguredModelConfig, _provider: SdkProvider) -> bool {
    config.sdk_capabilities().tool_images
}

pub(super) fn estimate_request_tokens(
    request: &ModelRequest,
    config: &ConfiguredModelConfig,
    provider: SdkProvider,
) -> Option<u64> {
    // The provider sees decoded pixels, not base64 text. Keep the existing text
    // estimate and reserve a conservative budget per ≤1 MP image. This is not usage.
    let text_only = request_body_with_images(request, config, provider, false, false).ok()?;
    let tool_image_tokens = if supports_mcp_images(config, provider) {
        super::image_capabilities::tool_image_tokens(request)
    } else {
        0
    };
    // Each ≤2048² prepared user image gets a conservative pixel reserve, not Base64 tokens.
    // This is admission accounting, never reported usage or a billing estimate.
    let user_image_tokens = if supports_user_images(config, provider) {
        super::image_capabilities::user_image_tokens(request)
    } else {
        0
    };
    Some(
        super::chat::estimate_wire_tokens(&text_only)
            .saturating_add(tool_image_tokens)
            .saturating_add(user_image_tokens),
    )
}

fn wire_model(provider: SdkProvider, protocol: ModelProtocol, model: &str) -> &str {
    let alias = match protocol {
        ModelProtocol::Responses if provider == SdkProvider::OpenAI => {
            model.strip_prefix("openai::")
        }
        ModelProtocol::ChatCompletions
            if !matches!(provider, SdkProvider::Glm | SdkProvider::MiniMax) =>
        {
            model.rsplit_once("::").map(|(_, name)| name)
        }
        _ => None,
    };
    let Some(alias) = alias else {
        return model;
    };
    match alias.rsplit_once('-') {
        Some((name, "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max")) => name,
        _ => alias,
    }
}

#[test]
fn only_explicit_legacy_aliases_lose_effort_suffixes() {
    for name in [
        "gpt-5.1-codex-max",
        "model-high",
        "model-none",
        "other::model-low",
    ] {
        assert_eq!(
            wire_model(SdkProvider::OpenAI, ModelProtocol::Responses, name),
            name
        );
        assert_eq!(
            wire_model(SdkProvider::DeepSeek, ModelProtocol::Responses, name),
            name
        );
    }
    assert_eq!(
        wire_model(
            SdkProvider::DeepSeek,
            ModelProtocol::ChatCompletions,
            "deepseek::fixture-max"
        ),
        "fixture"
    );
    assert_eq!(
        wire_model(
            SdkProvider::OpenAI,
            ModelProtocol::Responses,
            "openai::gpt-4.1-high"
        ),
        "gpt-4.1"
    );
}

fn request_body_with_images(
    request: &ModelRequest,
    config: &ConfiguredModelConfig,
    provider: SdkProvider,
    include_mcp_images: bool,
    include_user_images: bool,
) -> Result<Value, ModelError> {
    if let Some(message) = config.protocol.dedicated_adapter_error() {
        return Err(ModelError::new(ModelErrorKind::RequestRejected, message));
    }
    let wire_name = wire_model(provider, config.protocol, &config.model_name);
    let mut body = match config.protocol {
        ModelProtocol::ChatCompletions => super::chat_wire::request_body_with_images(
            request,
            wire_name,
            config.max_output_tokens,
            &json!({}),
            &config.reasoning,
            include_user_images,
            Some(&config.chat_scope(Some(provider))),
        )?,
        ModelProtocol::Responses => super::responses::fixed_request_body(
            request,
            config,
            wire_name,
            provider,
            include_mcp_images,
            include_user_images,
        )?,
        ModelProtocol::GeminiGenerateContent | ModelProtocol::AnthropicMessages => {
            unreachable!("checked transport")
        }
    };
    match config.protocol {
        ModelProtocol::ChatCompletions => {
            let mut extra = json!({});
            config.reasoning.apply_body(&mut extra);
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            // Preserve genai 0.6.5's existing fixed-provider wire fields.
            if provider == SdkProvider::MiniMax
                || (provider != SdkProvider::Glm
                    && ["gpt-5", "o1", "o3", "o4"]
                        .iter()
                        .any(|prefix| wire_name.starts_with(prefix)))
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
            if provider == SdkProvider::OpenAI
                && matches!(wire_name, "gpt-4.1" | "gpt-4.1-2025-04-14")
            {
                body.as_object_mut().unwrap().remove("reasoning");
            }
            for item in body["input"].as_array_mut().unwrap() {
                if item["role"] == "assistant"
                    && let Some(text) = item["content"].as_str()
                {
                    item["content"] = json!([{"type":"output_text","text":text}]);
                    item["type"] = json!("message");
                }
            }
            if let Some(tools) = body.get_mut("tools").and_then(Value::as_array_mut) {
                for tool in tools {
                    tool["strict"] = json!(false);
                }
            }
        }
        ModelProtocol::GeminiGenerateContent | ModelProtocol::AnthropicMessages => {
            unreachable!("checked transport")
        }
    }
    Ok(body)
}

pub(super) fn has_mcp_images(body: &Value) -> bool {
    body["input"].as_array().into_iter().flatten().any(|entry| {
        entry["type"] == "function_call_output"
            && entry["output"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|item| item["type"] == "input_image")
    })
}

pub(super) fn has_images(body: &Value) -> bool {
    body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|entry| {
            entry["role"] == "user"
                && entry["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|part| part["type"] == "image_url")
        })
        || has_mcp_images(body)
        || body["input"].as_array().into_iter().flatten().any(|entry| {
            entry["role"] == "user"
                && entry["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|part| part["type"] == "input_image")
        })
}

pub(super) async fn send(
    client: &crate::HttpClient,
    endpoint: &str,
    auth: &ModelAuth,
    body: &Value,
    go_session: Option<&str>,
) -> Result<reqwest::Response, ModelError> {
    if body.get("input").is_some() {
        super::responses_diagnostics::request(body);
    }
    let mut request = client
        .post(endpoint)
        .header("Accept", "text/event-stream")
        .json(body);
    if let Some(session) = go_session {
        request = request
            .header("x-opencode-session", session)
            .header("User-Agent", concat!("clew/", env!("CARGO_PKG_VERSION")));
    }
    if let ModelAuth::Bearer(key) = auth {
        request = request.bearer_auth(key);
    }
    let mut response = client
        .send(request)
        .await
        .map_err(super::chat_wire::transport_error)?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        if response.status().is_redirection() && has_images(body) {
            return Err(ModelError::new(
                ModelErrorKind::RequestRejected,
                "fixed provider redirected a request containing images",
            )
            .with_facts(super::ModelFailureFacts::HttpStatus(status)));
        }
        if status == 429
            && let Some(error) = super::responses::http_429_permanent_failure(&mut response).await
        {
            return Err(error);
        }
        if matches!(status, 400 | 413)
            && let Some(body) = super::http_failure::error_body(&mut response).await
        {
            if super::http_failure::overflow_code(&body["error"]["code"]) {
                return Err(ModelError::input_overflow()
                    .with_retry_headers(response.headers())
                    .with_facts(super::ModelFailureFacts::HttpStatus(status)));
            }
            if status == 400 && unsupported_reasoning_effort(&body) {
                return Err(ModelError::with_reason(
                    ModelErrorKind::RequestRejected,
                    super::ModelErrorReason::UnsupportedReasoningEffort,
                    "model rejected the reasoning effort parameter",
                )
                .with_facts(super::ModelFailureFacts::HttpStatus(status)));
            }
        }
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
        return Err(error
            .with_retry_headers(response.headers())
            .with_facts(super::ModelFailureFacts::HttpStatus(status)));
    }
    Ok(response)
}

// Match only protocol identifiers. The arbitrary service message and unknown
// code/type/parameter values never become diagnostics or user-visible text.
fn unsupported_reasoning_effort(body: &Value) -> bool {
    let error = &body["error"];
    matches!(
        error["code"].as_str(),
        Some("unsupported_value" | "unsupported_parameter")
    ) && matches!(
        error["param"].as_str(),
        Some("reasoning.effort" | "reasoning_effort")
    ) && error
        .get("type")
        .is_none_or(|value| value.is_null() || value == "invalid_request_error")
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    use std::io::{Read, Write};

    async fn rejection(body: String) -> ModelError {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/responses", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let client: crate::HttpClient = client.into();
        let error = send(&client, &endpoint, &ModelAuth::None, &json!({}), None)
            .await
            .unwrap_err();
        worker.join().unwrap();
        error
    }

    #[tokio::test]
    async fn reasoning_parameter_rejection_keeps_http_status_without_service_text() {
        for parameter in ["reasoning.effort", "reasoning_effort"] {
            let error = rejection(
                json!({"error": {
                    "code": "unsupported_value", "type": "invalid_request_error",
                    "param": parameter, "message": "PRIVATE key and prompt"
                }})
                .to_string(),
            )
            .await;
            assert_eq!(error.kind(), ModelErrorKind::RequestRejected);
            assert_eq!(
                error.facts(),
                Some(super::super::ModelFailureFacts::HttpStatus(400))
            );
            assert_eq!(
                error.reason(),
                Some(super::super::ModelErrorReason::UnsupportedReasoningEffort)
            );
            assert!(!error.is_retryable());
            assert!(!format!("{error:?}").contains("PRIVATE"));
            assert!(matches!(
                crate::TurnError::from(error),
                crate::TurnError::Model {
                    reason: Some(super::super::ModelErrorReason::UnsupportedReasoningEffort),
                    facts: Some(super::super::ModelFailureFacts::HttpStatus(400)),
                    ..
                }
            ));
        }
    }

    #[tokio::test]
    async fn unknown_or_oversized_http_error_never_exposes_body_or_invents_a_reason() {
        for body in [
            json!({"error":{"code":"PRIVATE", "type":"PRIVATE", "param":"PRIVATE", "message":"PRIVATE"}}).to_string(),
            json!({"error":{"code":"unsupported_value", "param":"PRIVATE", "message":"PRIVATE"}}).to_string(),
            json!({"error":{"code":"unsupported_value", "type":"PRIVATE", "param":"reasoning.effort", "message":"PRIVATE"}}).to_string(),
            json!({"error":{"code":"unsupported_value", "param":"reasoning.effort", "message":"PRIVATE".repeat(4000)}}).to_string(),
            "<html>PRIVATE</html>".to_owned(),
        ] {
            let error = rejection(body).await;
            assert_eq!(error.facts(), Some(super::super::ModelFailureFacts::HttpStatus(400)));
            assert_eq!(error.reason(), None);
            assert!(!format!("{error:?}").contains("PRIVATE"));
        }
    }
}
