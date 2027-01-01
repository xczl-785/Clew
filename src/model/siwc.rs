//! SIWC Responses adapter. Agent remains the sole owner of retries and tool execution.
use super::{
    Model, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelResponse, ModelSample,
};
use crate::ResponsesReplayScope;
use crate::siwc_auth::{AuthErrorKind, SiwcConnection};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

use super::responses_diagnostics as diagnostics;
mod stream;

pub const SIWC_RESPONSES_ENDPOINT: &str = "https://api.openai.com/v1/responses";

#[derive(Clone)]
pub struct SiwcModelConfig {
    model: String,
    connection: TokenSource,
    reasoning_effort: Option<String>,
    additional_tools: bool,
    user_images_disabled: bool,
    connect_timeout: Duration,
    read_timeout: Duration,
}
// Production always obtains tokens through the protected connection. The
// synthetic source exists only inside this crate's unit-test build.
#[derive(Clone)]
enum TokenSource {
    Protected(Arc<SiwcConnection>),
    #[cfg(all(test, not(windows)))]
    Synthetic {
        scope_id: String,
    },
}
impl TokenSource {
    fn scope_id(&self) -> &str {
        match self {
            Self::Protected(connection) => connection.scope_id(),
            #[cfg(all(test, not(windows)))]
            Self::Synthetic { scope_id } => scope_id,
        }
    }

    async fn access_token(&self) -> Result<String, crate::siwc_auth::SiwcAuthError> {
        match self {
            Self::Protected(connection) => connection.access_token().await,
            #[cfg(all(test, not(windows)))]
            Self::Synthetic { .. } => Ok("synthetic-access".to_owned()),
        }
    }
}
impl std::fmt::Debug for SiwcModelConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SiwcModelConfig")
            .field("model", &self.model)
            .field("scope_id", &self.connection.scope_id())
            .field("reasoning_effort", &self.reasoning_effort)
            .field("additional_tools", &self.additional_tools)
            .field("user_images_disabled", &self.user_images_disabled)
            .field("connect_timeout", &self.connect_timeout)
            .field("read_timeout", &self.read_timeout)
            .finish()
    }
}
impl PartialEq for SiwcModelConfig {
    fn eq(&self, other: &Self) -> bool {
        self.model == other.model
            && self.connection.scope_id() == other.connection.scope_id()
            && self.reasoning_effort == other.reasoning_effort
            && self.additional_tools == other.additional_tools
            && self.user_images_disabled == other.user_images_disabled
            && self.connect_timeout == other.connect_timeout
            && self.read_timeout == other.read_timeout
    }
}
impl Eq for SiwcModelConfig {}
impl SiwcModelConfig {
    pub fn new(
        model: String,
        connection: Arc<SiwcConnection>,
        reasoning_effort: Option<String>,
        connect_timeout: Duration,
        read_timeout: Duration,
    ) -> Result<Self, &'static str> {
        Self::with_source(
            model,
            TokenSource::Protected(connection),
            reasoning_effort,
            connect_timeout,
            read_timeout,
        )
    }

    pub fn with_user_images_disabled(mut self, disabled: bool) -> Self {
        self.user_images_disabled = disabled;
        self
    }

    pub fn image_input(&self) -> Option<super::ImageInputFormats> {
        if self.user_images_disabled {
            Some(super::ImageInputFormats::default())
        } else {
            Self::reference_image_input(&self.model)
        }
    }

    pub fn allows_user_images(model: &str) -> bool {
        Self::reference_image_input(model).is_some_and(|formats| formats.png && formats.jpeg)
    }

    fn reference_image_input(model: &str) -> Option<super::ImageInputFormats> {
        super::ImageCapabilities::reference_input(Some(super::SdkProvider::OpenAI), model)
    }

    pub(super) fn capabilities(&self) -> super::ModelCapabilities {
        let formats = Self::reference_image_input(&self.model).unwrap_or_default();
        super::ModelCapabilities::resolve(
            super::ModelProtocol::Responses,
            super::capabilities::CapabilityEvidence {
                user_images: !self.user_images_disabled && formats.png && formats.jpeg,
                tool_images: formats.png,
                incremental_tool_declarations: self.additional_tools,
                ..Default::default()
            },
        )
    }

    fn with_source(
        model: String,
        connection: TokenSource,
        reasoning_effort: Option<String>,
        connect_timeout: Duration,
        read_timeout: Duration,
    ) -> Result<Self, &'static str> {
        if model.trim().is_empty() {
            return Err("SIWC model identity is empty");
        }
        if connect_timeout.is_zero() || read_timeout.is_zero() {
            return Err("SIWC timeouts must be positive");
        }
        if reasoning_effort.as_deref().is_some_and(|effort| {
            effort.is_empty()
                || effort.len() > 32
                || !effort
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        }) {
            return Err("invalid SIWC reasoning effort identifier");
        }
        let additional_tools = super::tool_capabilities::supports_additional_tools(
            super::tool_capabilities::Connection::ChatGptSiwc,
            &model,
        );
        Ok(Self {
            model,
            additional_tools,
            user_images_disabled: false,
            connection,
            reasoning_effort,
            connect_timeout,
            read_timeout,
        })
    }
    pub fn model_name(&self) -> &str {
        &self.model
    }
    pub fn reasoning_effort(&self) -> Option<&str> {
        self.reasoning_effort.as_deref()
    }
    pub fn scope(&self) -> ResponsesReplayScope {
        ResponsesReplayScope {
            connection: self.connection.scope_id().to_owned(),
            endpoint: SIWC_RESPONSES_ENDPOINT.to_owned(),
            model: self.model.clone(),
        }
    }
    pub fn validate_history(&self, history: &[crate::HistoryEntry]) -> Result<(), ModelError> {
        super::replay_responses_history(&self.scope(), history).map(|_| ())
    }
}

pub struct SiwcModel {
    config: SiwcModelConfig,
    client: crate::HttpClient,
    endpoint: String,
}
impl SiwcModel {
    pub fn new(config: SiwcModelConfig) -> Self {
        let builder = crate::http_client_builder();
        #[cfg(all(test, not(windows)))]
        let builder = if matches!(config.connection, TokenSource::Synthetic { .. }) {
            builder.no_proxy()
        } else {
            builder
        };
        let client = builder
            .connect_timeout(config.connect_timeout)
            .read_timeout(config.read_timeout)
            .no_redirects()
            .build()
            .expect("validated SIWC transport configuration");
        Self {
            config,
            client,
            endpoint: SIWC_RESPONSES_ENDPOINT.to_owned(),
        }
    }
}
impl Model for SiwcModel {
    fn project_rule_projection_scope(&self) -> Option<String> {
        Some(super::hash_project_rule_route(
            "siwc",
            super::ModelProtocol::Responses,
            &self.endpoint,
            self.config.model_name(),
            self.config.connection.scope_id(),
        ))
    }

    fn capabilities(&self) -> super::ModelCapabilities {
        self.config.capabilities()
    }
    fn supports_user_images(&self) -> bool {
        self.capabilities().user_images
    }
    fn supports_tool_images(&self) -> bool {
        self.capabilities().tool_images
    }

    fn supports_incremental_tool_declarations(&self) -> bool {
        self.capabilities().incremental_tool_declarations
    }
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.sample_with_usage(request)
            .await
            .map(|sample| sample.into_parts().0)
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        self.sample_observed(request, &mut super::IgnoreModelContent)
            .await
    }
    async fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn super::ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        let body = request_body(&self.config, &request).inspect_err(|error| {
            diagnostics::failure("request_projection", &error.diagnostic, None, 0);
        })?;
        #[cfg(all(test, not(windows)))]
        if matches!(self.config.connection, TokenSource::Synthetic { .. }) {
            assert!(
                self.endpoint.parse::<url::Url>().is_ok_and(|endpoint| {
                    endpoint.scheme() == "http"
                        && matches!(endpoint.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback())
                }),
                "synthetic SIWC credentials may target only the test's IPv4 loopback HTTP fixture"
            );
        }
        let token = self
            .config
            .connection
            .access_token()
            .await
            .map_err(|error| auth_failure(error.kind))?;
        observer.request_started();
        send_native(
            &self.client,
            &self.endpoint,
            &token,
            body,
            self.config.scope(),
            observer,
        )
        .await
    }
    fn supports_new_context_compaction(&self) -> bool {
        true
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        // Capacity proxy: one unit per byte of the full wire input. This deliberately
        // counts opaque ciphertext as transport size, never as decoded reasoning tokens.
        // Agent applies real provider usage anchors and subsequent growth consistently.
        let text_only = request
            .clone()
            .with_mcp_images(Default::default())
            .with_user_images(Default::default());
        request_body(&self.config, &text_only)
            .ok()
            .and_then(|body| serde_json::to_vec(&body).ok())
            .and_then(|bytes| u64::try_from(bytes.len()).ok())
            .map(|text| {
                text.saturating_add(if self.supports_user_images() {
                    super::image_capabilities::user_image_tokens(request)
                } else {
                    0
                })
                .saturating_add(if self.supports_tool_images() {
                    super::image_capabilities::tool_image_tokens(request)
                } else {
                    0
                })
            })
    }
}

fn auth_failure(kind: AuthErrorKind) -> ModelError {
    match kind {
        AuthErrorKind::Network => ModelError::transient(
            ModelErrorKind::Unavailable,
            "SIWC authentication transport failed",
        ),
        AuthErrorKind::IdentityExpired | AuthErrorKind::IdentityNotYetValid => {
            ModelError::transient(
                ModelErrorKind::Unavailable,
                "SIWC identity receipt is not current; saved grant retained",
            )
        }
        AuthErrorKind::Proxy(fact) => super::chat_wire::transport_failure(fact),
        AuthErrorKind::HttpStatus(status) => {
            let kind = match status {
                401 | 403 => ModelErrorKind::Authentication,
                429 => ModelErrorKind::RateLimited,
                408 | 500..=599 => ModelErrorKind::Unavailable,
                _ => ModelErrorKind::RequestRejected,
            };
            let error = if status == 408 || status == 429 || status >= 500 {
                ModelError::transient(kind, "SIWC authentication service failed")
            } else {
                ModelError::new(kind, "SIWC authentication service rejected the request")
            };
            error.with_facts(super::ModelFailureFacts::SiwcAuthorizationHttpStatus(
                status,
            ))
        }
        _ => ModelError::new(
            ModelErrorKind::Authentication,
            "SIWC connection requires login or account access",
        ),
    }
}

fn request_body(config: &SiwcModelConfig, request: &ModelRequest) -> Result<Value, ModelError> {
    let capabilities = config.capabilities();
    if request.has_user_images() && !capabilities.user_images {
        return Err(ModelError::new(
            ModelErrorKind::RequestRejected,
            "This model transport does not support user images",
        ));
    }
    let mut input = super::history_projection::responses_request_input_with_options(
        request,
        Some(&config.scope()),
        capabilities.tool_images,
        capabilities.user_images,
        Some("functions"),
    )?;
    super::responses::map_openai_progress(&mut input);
    let mut body = json!({"model":config.model,"instructions":request.instructions(),"input":input,"stream":true,"store":false,"include":["reasoning.encrypted_content"]});
    if let Some(effort) = &config.reasoning_effort {
        body["reasoning"] = json!({"effort":effort});
    }
    let tools: Vec<_> = request.top_level_tools().collect();
    if !tools.is_empty() {
        body["tools"] = json!([{"type":"namespace","name":"functions","description":"Read-only repository tools","tools":tools.into_iter().map(|tool| json!({"type":"function","name":tool.name(),"description":tool.description(),"parameters":tool.parameters(),"strict":false})).collect::<Vec<_>>()}]);
    }
    if let Some(thread_id) = request.cache_root_thread_id() {
        body["prompt_cache_key"] = json!(thread_id);
    }
    super::history_projection::check_wire_size(request, &body)?;
    Ok(body)
}

async fn send_native(
    client: &crate::HttpClient,
    endpoint: &str,
    token: &str,
    body: Value,
    scope: ResponsesReplayScope,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    diagnostics::request(&body);
    let request = client
        .post(endpoint)
        .bearer_auth(token)
        .header("Accept", "text/event-stream")
        .json(&body);
    let mut response = client
        .send(request)
        .await
        .map_err(super::chat_wire::transport_error)?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(super::chat_wire::transport_error)?
        {
            if bytes.len() + chunk.len() > 64 * 1024 {
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        if let Ok(body) = serde_json::from_slice::<Value>(&bytes) {
            if matches!(status, 400 | 413)
                && super::http_failure::overflow_code(&body["error"]["code"])
            {
                return Err(ModelError::input_overflow()
                    .with_retry_headers(response.headers())
                    .with_facts(super::ModelFailureFacts::HttpStatus(status)));
            }
            if let Some(error) = structured_failure(&body) {
                return Err(error.with_retry_headers(response.headers()));
            }
            if status == 429
                && body
                    .get("error")
                    .and_then(responses_protocol::ServiceFailure::from_error_object)
                    == Some(responses_protocol::ServiceFailure::QuotaExhausted)
            {
                return Err(ModelError::with_reason(
                    ModelErrorKind::RateLimited,
                    ModelErrorReason::ProviderQuotaExhausted,
                    "SIWC model service quota is exhausted",
                )
                .with_facts(super::ModelFailureFacts::HttpStatus(status)));
            }
        }
        let kind = match status {
            401 | 403 => ModelErrorKind::Authentication,
            429 => ModelErrorKind::RateLimited,
            400..=499 => ModelErrorKind::RequestRejected,
            _ => ModelErrorKind::Unavailable,
        };
        let diagnostic = format!("SIWC model service returned HTTP {status}");
        return Err(if status >= 500 {
            ModelError::transient(kind, diagnostic)
        } else {
            ModelError::new(kind, diagnostic)
        }
        .with_retry_headers(response.headers())
        .with_facts(super::ModelFailureFacts::HttpStatus(status)));
    }
    read_native_stream(response, scope, observer).await
}

async fn read_native_stream(
    mut response: reqwest::Response,
    scope: ResponsesReplayScope,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    let mut decoder = super::chat_wire::SseDecoder::default();
    let mut turn = stream::Stream::new(scope);
    let mut publisher = super::ContentPublisher::new(observer);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(super::chat_wire::transport_error)?
    {
        let mut events = Vec::new();
        if let Err(error) = decoder.push_into(&chunk, &mut events) {
            // Preserve metering from complete prefix events without committing
            // an answer or tools from a transport chunk known to be malformed.
            for data in events {
                if !matches!(turn.push(&data), Ok(None)) {
                    break;
                }
            }
            diagnostics::failure("sse_decode", &error.diagnostic, None, 0);
            return Err(error.with_usage(turn.terminal_usage()));
        }
        for data in events {
            let sample = turn.push(&data)?;
            publisher.responses(turn.content_preview());
            publisher.process(turn.process_preview());
            if let Some(sample) = sample {
                if let ModelResponse::WithState { state, .. } = &sample.response
                    && let Some(native) = &state.responses
                {
                    publisher.process_completed(native.output(), true);
                }
                return Ok(sample);
            }
        }
    }
    turn.finish()?;
    Err(ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::EmptyResponse,
        "SIWC stream returned no accepted reply",
    ))
}

pub(super) fn structured_failure(body: &Value) -> Option<ModelError> {
    let code = body["error"]["code"]
        .as_str()
        .or_else(|| body["response"]["error"]["code"].as_str())
        .or_else(|| body["code"].as_str())?;
    match code {
        "subscription_sharing_usage_limit_exceeded" => Some(
            ModelError::new(
                ModelErrorKind::RequestRejected,
                "SIWC shared usage limit reached; manage shared usage in ChatGPT settings",
            )
            .with_facts(super::ModelFailureFacts::SiwcUsageLimitExceeded),
        ),
        "subscription_sharing_usage_unavailable" | "usage_unavailable" => Some(
            ModelError::transient(
                ModelErrorKind::Unavailable,
                "SIWC shared usage is temporarily unavailable",
            )
            .with_facts(super::ModelFailureFacts::SiwcUsageUnavailable),
        ),
        "subscription_sharing_user_not_eligible" | "user_not_eligible" => Some(ModelError::new(
            ModelErrorKind::RequestRejected,
            "SIWC account is not eligible for shared model usage",
        )),
        "subscription_sharing_unsupported_capability" | "unsupported_capability" => {
            Some(ModelError::new(
                ModelErrorKind::RequestRejected,
                "SIWC model does not support the requested capability",
            ))
        }
        "subscription_sharing_route_not_supported" | "route_not_supported" => {
            Some(ModelError::new(
                ModelErrorKind::RequestRejected,
                "SIWC model route is unsupported",
            ))
        }
        "rate_limit_exceeded" => Some(ModelError::new(
            ModelErrorKind::RateLimited,
            "SIWC model service rate limit reached",
        )),
        _ => None,
    }
}

#[cfg(test)]
fn complete_native(response: &serde_json::Value) -> Result<super::ModelSample, super::ModelError> {
    stream::Stream::new(crate::ResponsesReplayScope {
        connection: "offline".to_owned(),
        endpoint: "https://api.openai.com/v1/responses".to_owned(),
        model: "m".to_owned(),
    })
    .push(&serde_json::json!({"type":"response.completed","response":response}).to_string())
    .map(|sample| sample.expect("successful terminal produces a sample"))
}

#[cfg(test)]
#[path = "prefix_wire_baseline.rs"]
mod prefix_wire_baseline;
#[cfg(test)]
#[path = "siwc/tests.rs"]
mod wire_tests;
#[cfg(test)]
mod tests {
    use serde_json::json;
    #[test]
    fn authorization_proxy_configuration_is_not_retried() {
        use super::super::{ModelFailureFacts, ModelTransportKind};
        for (fact, retryable) in [
            (ModelTransportKind::ProxyConfiguration, false),
            (ModelTransportKind::ProxyAutomaticUnsupported, false),
            (ModelTransportKind::ProxyUnavailable, true),
        ] {
            let failure = super::auth_failure(super::AuthErrorKind::Proxy(fact));
            assert_eq!(failure.kind(), super::ModelErrorKind::Unavailable);
            assert_eq!(failure.is_retryable(), retryable);
            assert_eq!(failure.facts(), Some(ModelFailureFacts::Transport(fact)));
        }
    }
    #[test]
    fn authentication_http_status_keeps_service_failures_distinct_from_login_failures() {
        for (status, kind, retryable) in [
            (403, super::ModelErrorKind::Authentication, false),
            (408, super::ModelErrorKind::Unavailable, true),
            (503, super::ModelErrorKind::Unavailable, true),
            (429, super::ModelErrorKind::RateLimited, true),
        ] {
            let failure = super::auth_failure(super::AuthErrorKind::HttpStatus(status));
            assert_eq!(failure.kind(), kind);
            assert_eq!(failure.is_retryable(), retryable);
            assert_eq!(
                failure.facts(),
                Some(super::super::ModelFailureFacts::SiwcAuthorizationHttpStatus(status))
            );
        }
    }
    #[test]
    fn thinking_terminal_remains_an_ordered_native_reply() {
        let response = json!({"id":"r","status":"completed","output":[
            {"type":"reasoning","id":"reasoning","summary":[],"encrypted_content":"opaque"},
            {"type":"message","id":"comment","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking","annotations":[]}]},
            {"type":"function_call","id":"item","call_id":"call","namespace":"functions","name":"read_file","arguments":"{}"}
        ]});
        assert!(super::complete_native(&response).is_ok());
    }
    #[test]
    fn native_stream_checks_incremental_identity_phase_reasoning_and_encrypted_done() {
        let scope = crate::ResponsesReplayScope {
            connection: "offline".to_owned(),
            endpoint: super::SIWC_RESPONSES_ENDPOINT.to_owned(),
            model: "m".to_owned(),
        };
        let item = json!({"type":"reasoning","id":"reasoning","summary":[{"type":"summary_text","text":"checking"}],"encrypted_content":"opaque"});
        let final_item = json!({"type":"message","id":"final","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]});
        let response = json!({"id":"r","status":"completed","output":[item.clone(), final_item]});
        let events = [
            json!({"type":"response.created","response":{"id":"r"}}),
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"reasoning","summary":[]}}),
            json!({"type":"response.reasoning_summary_text.delta","item_id":"reasoning","output_index":0,"summary_index":0,"delta":"checking"}),
            json!({"type":"response.reasoning_summary_text.done","item_id":"reasoning","output_index":0,"summary_index":0,"text":"checking"}),
            json!({"type":"response.output_item.done","output_index":0,"item":item}),
            json!({"type":"response.completed","response":response}),
        ];
        let mut turn = super::stream::Stream::new(scope.clone());
        for event in &events[..5] {
            assert!(turn.push(&event.to_string()).unwrap().is_none());
        }
        assert!(turn.push(&events[5].to_string()).unwrap().is_some());
        let mut turn = super::stream::Stream::new(scope.clone());
        for event in &events[..5] {
            turn.push(&event.to_string()).unwrap();
        }
        let mut terminal = response.clone();
        terminal["output"][0]["encrypted_content"] = json!("terminal-ciphertext");
        terminal["output"][0]["summary"][0]["text"] = json!("authoritative summary");
        // An unknown extension event is neither an error nor a terminal.
        assert!(
            turn.push(&json!({"type":"opaque-private-server-error"}).to_string())
                .unwrap()
                .is_none()
        );
        assert!(turn.finish().is_err());
        let (reply, _) = turn
            .push(&json!({"type":"response.completed","response":terminal}).to_string())
            .unwrap()
            .expect("explicit terminal")
            .into_parts();
        let (reply, state) = reply.into_assistant_parts();
        assert_eq!(reply, crate::ModelResponse::FinalText("answer".into()));
        let native = state.responses.unwrap();
        assert_eq!(
            native.output()[0]["summary"][0]["text"],
            "authoritative summary"
        );
        // The opaque continuation fact still follows output_item.done.
        assert_eq!(native.output()[0]["encrypted_content"], "opaque");
        assert!(turn.finish().is_ok());
        for mutation in ["identity", "encrypted_type", "response_id"] {
            let mut turn = super::stream::Stream::new(scope.clone());
            for event in &events[..5] {
                turn.push(&event.to_string()).unwrap();
            }
            let mut terminal = response.clone();
            match mutation {
                "identity" => terminal["output"][0]["id"] = json!("changed"),
                "encrypted_type" => terminal["output"][0]["encrypted_content"] = json!(123),
                _ => terminal["id"] = json!("changed"),
            }
            assert!(
                turn.push(&json!({"type":"response.completed","response":terminal}).to_string())
                    .is_err()
            );
        }
        let mut turn = super::stream::Stream::new(scope);
        assert!(
            turn.push(&json!({"type":"opaque-private-server-error"}).to_string())
                .unwrap()
                .is_none()
        );
        let error = turn.finish().unwrap_err();
        assert!(!format!("{error:?}").contains("opaque-private-server-error"));
    }
}
