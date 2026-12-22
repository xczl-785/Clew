//! Native, stateless Google GenerateContent transport. History remains Clew-owned.
use std::{collections::VecDeque, sync::Arc, time::Duration};

use futures::future::BoxFuture;
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::{Value, json};

use super::{
    Model, ModelContentObserver, ModelContentUpdate, ModelError, ModelErrorKind, ModelErrorReason,
    ModelRequest, ModelResponse, ModelSample, TokenUsage, ToolCallIntent,
};
use crate::{GeminiReplyState, HistoryEntry, ProviderCallId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GeminiRoute {
    Developer,
    Vertex { project: String, location: String },
    VertexApiKey,
}

pub(super) const VERTEX_BASE_URL: &str = "https://aiplatform.googleapis.com/v1/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GeminiThinkingConfig {
    /// Discrete thinking level for Gemini 3 / Gemini 4 models (e.g. `minimal`, `low`, `medium`, `high`, `xhigh`).
    Level(String),
    /// Token budget for Gemini 2.5 models (`0` = off, `-1` = dynamic, `> 0` = previously validated positive budget).
    Budget { tokens: i32, include_thoughts: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeminiModelConfig {
    pub route: GeminiRoute,
    pub model_name: String,
    pub max_output_tokens: u32,
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    /// Opaque route + service + credential identity, frozen by the host.
    pub replay_scope: String,
    /// Optional native thinking configuration; `None` means `ServiceDefault` (omit `thinkingConfig`).
    pub thinking: Option<GeminiThinkingConfig>,
    /// Resolved model facts, frozen together with the selected route.
    pub image_input: Option<super::ImageInputFormats>,
}

/// Only stable classifications leave this adapter. Never an upstream message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeminiFailureReason {
    InvalidCredential,
    CredentialPermission,
    ApiDisabled,
    ProjectOrBilling,
    ModelOrLocation,
    RateLimited,
    InvalidRequest,
    Blocked,
    Incomplete,
    Unknown,
}

/// Supplies headers from an already-selected credential identity. A token may
/// renew, but the owner must not reselect identity during a running Turn.
pub trait GeminiHeaders: Send + Sync {
    fn headers(&self) -> BoxFuture<'_, Result<HeaderMap, ModelError>>;

    fn sampling_scope(&self) -> Option<Box<dyn Send>> {
        None
    }
}

pub struct GeminiModel {
    config: GeminiModelConfig,
    client: reqwest::Client,
    endpoint: String,
    headers: Arc<dyn GeminiHeaders>,
}

impl GeminiModelConfig {
    pub fn validate(&self) -> Result<(), ModelError> {
        if !route_segment(&self.model_name)
            || self.max_output_tokens == 0
            || self.connect_timeout.is_zero()
            || self.read_timeout.is_zero()
            || self.replay_scope.len() != 64
            || !self.replay_scope.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(rejected("invalid Gemini model configuration"));
        }
        if let GeminiRoute::Vertex { project, location } = &self.route
            && !valid_vertex_route(project, location)
        {
            return Err(rejected("invalid Vertex project or location"));
        }
        if let Some(thinking) = &self.thinking {
            match thinking {
                GeminiThinkingConfig::Level(level) => {
                    if !matches!(
                        level.as_str(),
                        "minimal" | "low" | "medium" | "high" | "xhigh"
                    ) {
                        return Err(rejected("invalid Gemini thinking level"));
                    }
                }
                GeminiThinkingConfig::Budget { tokens, .. } => {
                    if *tokens < -1 || (*tokens > 0 && *tokens as u32 >= self.max_output_tokens) {
                        return Err(rejected("invalid Gemini thinking budget"));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn request_body(&self, request: &ModelRequest) -> Result<Value, ModelError> {
        self.request_body_with_images(request, true)
            .map(|(body, _)| body)
    }

    pub fn capabilities(&self) -> super::ModelCapabilities {
        let formats = self.image_input.unwrap_or_default();
        super::ModelCapabilities::resolve(
            super::ModelProtocol::GeminiGenerateContent,
            super::capabilities::CapabilityEvidence {
                user_images: formats.png && formats.jpeg,
                tool_images: self.tool_image_evidence(),
                ..Default::default()
            },
        )
    }

    pub fn supports_user_images(&self) -> bool {
        self.capabilities().user_images
    }
    pub fn supports_tool_images(&self) -> bool {
        self.capabilities().tool_images
    }

    fn tool_image_evidence(&self) -> bool {
        // The bundled catalog confirms the exact model on this native route.
        // PNG and tools alone do not prove multimodal function responses:
        // Google's GenerateContent contract extends that role to Gemini 3+.
        let provider = match self.route {
            GeminiRoute::Developer => "google",
            GeminiRoute::Vertex { .. } | GeminiRoute::VertexApiKey => "google-vertex",
        };
        let Some(model) = crate::model_reference::bundled_snapshot()
            .providers
            .get(provider)
            .and_then(|models| models.get(&self.model_name))
        else {
            return false;
        };
        model.tools == Some(true)
            && model.image_input.is_some_and(|formats| formats.png)
            && self
                .model_name
                .strip_prefix("gemini-")
                .and_then(|name| name.split(['.', '-']).next())
                .and_then(|generation| generation.parse::<u8>().ok())
                .is_some_and(|generation| generation >= 3)
    }

    fn request_body_with_images(
        &self,
        request: &ModelRequest,
        include_images: bool,
    ) -> Result<(Value, u64), ModelError> {
        self.validate()?;
        if request.has_mcp_images() && !self.supports_tool_images() {
            return Err(rejected(
                "selected Gemini model does not support image tool results",
            ));
        }
        if request.has_user_images() && !self.supports_user_images() {
            return Err(ModelError::with_reason(
                ModelErrorKind::RequestRejected,
                ModelErrorReason::UnsupportedUserImages,
                "selected Gemini model does not support the supplied image role",
            ));
        }
        let (contents, tool_images) = project_history(request, &self.replay_scope, include_images)?;
        let mut generation_config = json!({
            "maxOutputTokens": self.max_output_tokens,
            "candidateCount": 1
        });
        if let Some(thinking) = &self.thinking {
            generation_config["thinkingConfig"] = match thinking {
                GeminiThinkingConfig::Level(level) => json!({
                    "thinkingLevel": level,
                    "includeThoughts": true
                }),
                GeminiThinkingConfig::Budget {
                    tokens,
                    include_thoughts,
                } => json!({
                    "thinkingBudget": tokens,
                    "includeThoughts": include_thoughts
                }),
            };
        }
        let mut body = json!({
            "contents": contents,
            "generationConfig": generation_config
        });
        if !request.instructions().is_empty() {
            body["systemInstruction"] = json!({"parts":[{"text": request.instructions()}]});
        }
        let declarations = request
            .top_level_tools()
            .map(|tool| {
                json!({
                    "name": tool.name(), "description":tool.description(),
                    // Native JSON Schema avoids lossy conversion to Google's smaller Schema union.
                    "parametersJsonSchema":tool.parameters()
                })
            })
            .collect::<Vec<_>>();
        if !declarations.is_empty() {
            body["tools"] = json!([{"functionDeclarations":declarations}]);
        }
        super::history_projection::check_wire_size(request, &body)?;
        Ok((body, tool_images))
    }

    pub fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        self.request_body_with_images(request, false)
            .ok()
            .map(|(body, tool_images)| {
                // Only actual native function-response images incur the shared
                // per-image reserve. Base64 bytes are not model text tokens.
                super::chat::estimate_wire_tokens(&body)
                    .saturating_add(
                        tool_images
                            .saturating_mul(super::image_capabilities::TOOL_IMAGE_TOKEN_RESERVE),
                    )
                    .saturating_add(super::image_capabilities::user_image_tokens(request))
            })
    }

    fn endpoint(&self) -> Result<String, ModelError> {
        self.validate()?;
        Ok(match &self.route {
            GeminiRoute::Developer => format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?alt=sse",
                self.model_name
            ),
            GeminiRoute::VertexApiKey => format!(
                "https://aiplatform.googleapis.com/v1beta1/publishers/google/models/{}:streamGenerateContent?alt=sse",
                self.model_name
            ),
            GeminiRoute::Vertex { project, location } => {
                let host = vertex_host(location);
                format!(
                    "https://{host}/v1beta1/projects/{project}/locations/{location}/publishers/google/models/{}:streamGenerateContent?alt=sse",
                    self.model_name
                )
            }
        })
    }
}

fn vertex_host(location: &str) -> String {
    match location {
        "global" => "aiplatform.googleapis.com".to_owned(),
        "us" | "eu" => format!("aiplatform.{location}.rep.googleapis.com"),
        _ => format!("{location}-aiplatform.googleapis.com"),
    }
}

/// The Model Garden list uses the configured service host, not the inference
/// resource path: its parent is the publisher rather than a Cloud project.
pub fn vertex_publisher_catalog_endpoint(project: &str, location: &str) -> Option<String> {
    valid_vertex_route(project, location).then(|| {
        format!(
            "https://{}/v1beta1/publishers/google/models",
            vertex_host(location)
        )
    })
}

pub(super) fn valid_vertex_route(project: &str, location: &str) -> bool {
    route_segment(project)
        && !location.is_empty()
        && location.len() + "-aiplatform".len() <= 63
        && !location.starts_with('-')
        && !location.ends_with('-')
        && location
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn route_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

struct ApiKeyHeaders(HeaderValue);
impl GeminiHeaders for ApiKeyHeaders {
    fn headers(&self) -> BoxFuture<'_, Result<HeaderMap, ModelError>> {
        Box::pin(async move {
            let mut headers = HeaderMap::new();
            headers.insert("x-goog-api-key", self.0.clone());
            Ok(headers)
        })
    }
}

impl GeminiModel {
    pub fn new(
        config: GeminiModelConfig,
        headers: Arc<dyn GeminiHeaders>,
    ) -> Result<Self, ModelError> {
        let endpoint = config.endpoint()?;
        let client = crate::http_client_builder()
            .connect_timeout(config.connect_timeout)
            .read_timeout(config.read_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(super::chat_wire::transport_error)?;
        Ok(Self {
            config,
            client,
            endpoint,
            headers,
        })
    }

    pub fn developer(
        config: GeminiModelConfig,
        key: impl Into<String>,
    ) -> Result<Self, ModelError> {
        if config.route != GeminiRoute::Developer {
            return Err(rejected(
                "API key credentials require the Gemini Developer route",
            ));
        }
        Self::api_key(config, key.into())
    }

    pub(super) fn api_key(config: GeminiModelConfig, key: String) -> Result<Self, ModelError> {
        if !matches!(
            config.route,
            GeminiRoute::Developer | GeminiRoute::VertexApiKey
        ) {
            return Err(rejected("API key credentials require an API key route"));
        }
        let mut key = HeaderValue::from_str(&key)
            .ok()
            .filter(|_| !key.trim().is_empty())
            .ok_or_else(|| rejected("invalid Gemini API key"))?;
        key.set_sensitive(true);
        Self::new(config, Arc::new(ApiKeyHeaders(key)))
    }

    async fn request(
        &self,
        request: ModelRequest,
        observer: &mut dyn ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        // Validate history and unsupported inputs before even resolving credentials.
        let body = self.config.request_body(&request)?;
        let headers = self.headers.headers().await?;
        let response = self
            .client
            .post(&self.endpoint)
            .headers(headers)
            .header("Accept", "text/event-stream")
            .header("User-Agent", concat!("clew/", env!("CARGO_PKG_VERSION")))
            .json(&body)
            .send()
            .await
            .map_err(super::chat_wire::transport_error)?;
        if !response.status().is_success() {
            return Err(http_error(response).await);
        }
        read_stream(response, &self.config.replay_scope, observer).await
    }

    #[cfg(test)]
    pub(crate) fn with_test_endpoint(mut self, endpoint: String) -> Self {
        let url = reqwest::Url::parse(&endpoint).expect("test URL");
        assert_eq!(url.scheme(), "http");
        assert!(matches!(url.host_str(), Some("127.0.0.1" | "[::1]")));
        self.endpoint = endpoint;
        self.client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(self.config.connect_timeout)
            .read_timeout(self.config.read_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .unwrap();
        self
    }
}

impl Model for GeminiModel {
    fn capabilities(&self) -> super::ModelCapabilities {
        self.config.capabilities()
    }
    fn supports_user_images(&self) -> bool {
        self.capabilities().user_images
    }
    fn supports_tool_images(&self) -> bool {
        self.capabilities().tool_images
    }
    fn sampling_scope(&self) -> Option<Box<dyn Send>> {
        self.headers.sampling_scope()
    }

    fn project_rule_projection_scope(&self) -> Option<String> {
        Some(self.config.replay_scope.clone())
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
        self.request(request, &mut super::IgnoreModelContent).await
    }
    async fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        self.request(request, observer).await
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        self.config.estimate_request_tokens(request)
    }
}

/// The existing projection owns source closure, World State overlays and Skills.
/// Native replacement is allowed only for an exact compatible Gemini segment.
fn project_history(
    request: &ModelRequest,
    scope: &str,
    include_images: bool,
) -> Result<(Vec<Value>, u64), ModelError> {
    use super::history_projection::{Entry, Part};
    let projected = super::history_projection::project_request(request, None)?;
    let mut states = request
        .history()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::AssistantMessage(_)
            | HistoryEntry::AssistantMessageWithState { .. }
            | HistoryEntry::FunctionCallBatch(_) => {
                Some(entry.assistant_state().and_then(|s| s.gemini.as_ref()))
            }
            _ => None,
        })
        .collect::<VecDeque<_>>();
    let mut contents = Vec::new();
    let mut tool_images = 0_u64;
    // Projected identity, original functionCall, collected result. Original order
    // wins even when parallel tool Outputs were committed in completion order.
    let mut pending: Vec<(String, Value, Option<Value>)> = Vec::new();
    for entry in projected {
        match entry {
            Entry::Assistant(parts) => {
                let saved = states
                    .pop_front()
                    .ok_or_else(|| history_error("Gemini history association failed"))?;
                if let Some(saved) = saved.filter(|s| s.scope() == scope) {
                    let wire_calls = saved.parts().iter().filter_map(|p| p.get("functionCall"));
                    let ids = parts.iter().filter_map(|p| {
                        if let Part::Call { id, .. } = p {
                            Some(id)
                        } else {
                            None
                        }
                    });
                    pending = ids
                        .zip(wire_calls)
                        .map(|(id, call)| (id.clone(), call.clone(), None))
                        .collect();
                    contents.push(json!({"role":"model","parts":saved.parts()}));
                } else {
                    // Foreign/legacy Calls are facts, not fabricated native signed calls.
                    let text = parts.into_iter().map(|part| match part {
                        Part::Text(text) => text,
                        Part::Reasoning(_) => String::new(),
                        Part::Call {id,name,arguments} => format!("\n[Historical tool call {id}: {name}]\n{arguments}\n[End historical tool call]\n"),
                    }).collect::<String>();
                    push_text(&mut contents, "model", text);
                }
            }
            Entry::Output {
                id,
                name,
                content,
                successful_call_id,
            } => {
                if pending.is_empty() {
                    push_text(
                        &mut contents,
                        "user",
                        format!(
                            "[Historical tool result {id}: {name}]\n{content}\n[End historical tool result]"
                        ),
                    );
                } else {
                    let (_, call, result) = pending
                        .iter_mut()
                        .find(|(original, _, _)| original == &id)
                        .ok_or_else(|| history_error("Gemini tool result identity mismatch"))?;
                    if result.is_some() {
                        return Err(history_error("duplicate Gemini tool result"));
                    }
                    let response = if successful_call_id.is_some() {
                        json!({"output":content})
                    } else {
                        json!({"error":content})
                    };
                    let mut response = json!({"name":name,"response":response});
                    if let Some(id) = call.get("id") {
                        response["id"] = id.clone();
                    }
                    if let Some(images) = successful_call_id
                        .and_then(|id| request.mcp_images().get(&id))
                        .filter(|images| !images.is_empty())
                    {
                        tool_images = tool_images.saturating_add(images.len() as u64);
                        if include_images {
                            let mut parts = Vec::with_capacity(images.len());
                            let mut refs = Vec::with_capacity(images.len());
                            for (index, image) in images.iter().enumerate() {
                                let display_name = format!("image-{}.png", index + 1);
                                parts.push(json!({"inlineData": {
                                    "mimeType": "image/png",
                                    "data": image.png_base64(),
                                    "displayName": display_name,
                                }}));
                                refs.push(json!({"$ref": display_name}));
                            }
                            response["response"]["images"] = json!(refs);
                            response["parts"] = json!(parts);
                        }
                    }
                    *result = Some(json!({"functionResponse":response}));
                    if pending.iter().all(|(_, _, result)| result.is_some()) {
                        let parts = pending
                            .drain(..)
                            .map(|(_, _, result)| result.unwrap())
                            .collect::<Vec<_>>();
                        contents.push(json!({"role":"user","parts":parts}));
                    }
                }
            }
            Entry::User(text) => push_text(&mut contents, "user", text),
            Entry::UserImages { index, text, count } => {
                if let Some(images) = include_images
                    .then(|| request.user_images_at(index))
                    .flatten()
                {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    let mut parts = Vec::new();
                    if !text.is_empty() {
                        parts.push(json!({"text":text}));
                    }
                    parts.extend(images.iter().map(|image| json!({"inlineData":{"mimeType":image.reference().mime,"data":STANDARD.encode(image.bytes())}})));
                    contents.push(json!({"role":"user","parts":parts}));
                } else {
                    push_text(
                        &mut contents,
                        "user",
                        super::history_projection::unavailable_images_text(&text, count),
                    );
                }
            }
            Entry::Summary(text) => push_text(
                &mut contents,
                "user",
                super::history_projection::compaction_summary_context(&text),
            ),
            Entry::Host(text) => {
                push_text(&mut contents, "user", format!("[Clew host state]\n{text}"))
            }
            Entry::ProjectRule(rule) => push_text(&mut contents, "user", rule.text().to_owned()),
            Entry::ToolCatalog { delta, .. } => {
                if request.dispatches_mcp_tools()
                    && let Some(text) = super::history_projection::mcp_catalog_notice(&delta)
                {
                    push_text(&mut contents, "user", text);
                }
            }
            Entry::Native(_) => {
                return Err(history_error(
                    "unexpected foreign native history projection",
                ));
            }
        }
    }
    if !states.is_empty() || !pending.is_empty() {
        return Err(history_error("unclosed Gemini history"));
    }
    Ok((contents, tool_images))
}

fn push_text(contents: &mut Vec<Value>, role: &str, text: String) {
    if !text.is_empty() {
        contents.push(json!({"role":role,"parts":[{"text":text}]}));
    }
}

#[derive(Default)]
struct StreamReply {
    parts: Vec<Value>,
    terminal: bool,
    response_id: Option<String>,
    usage: Option<TokenUsage>,
}

impl StreamReply {
    fn push(&mut self, event: Value) -> Result<(), ModelError> {
        if !event.is_object() {
            return Err(invalid("Gemini stream event is not an object"));
        }
        if let Some(error) = event.get("error") {
            if !error.is_object() {
                return Err(invalid("invalid Gemini stream error frame"));
            }
            let code = error
                .get("code")
                .and_then(Value::as_u64)
                .and_then(|n| u16::try_from(n).ok());
            let mut failure = service_error(code, error);
            if failure.kind() == ModelErrorKind::RateLimited
                && matches!(
                    failure.facts(),
                    Some(super::ModelFailureFacts::Gemini {
                        reason: GeminiFailureReason::RateLimited,
                        ..
                    })
                )
            {
                // A numeric embedded code is not the HTTP status of the SSE
                // connection. Preserve the retry kind without claiming HTTP 429.
                return Err(ModelError::with_reason(
                    failure.kind(),
                    ModelErrorReason::ResponsesStreamRateLimit,
                    "Gemini reported a rate limit in the response stream",
                ));
            }
            if matches!(
                failure.facts(),
                Some(super::ModelFailureFacts::Gemini {
                    reason: GeminiFailureReason::Unknown,
                    ..
                })
            ) {
                failure.reason = Some(ModelErrorReason::ResponsesServiceFailure);
                failure.facts = None;
            }
            return Err(failure);
        }
        if let Some(reason) = event
            .pointer("/promptFeedback/blockReason")
            .and_then(Value::as_str)
            && reason != "BLOCK_REASON_UNSPECIFIED"
        {
            return Err(failure(
                ModelErrorKind::RequestRejected,
                None,
                GeminiFailureReason::Blocked,
                "Gemini blocked the request",
            ));
        }
        if let Some(id) = event.get("responseId") {
            let id = id
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| invalid("invalid Gemini response identity"))?;
            if self.response_id.as_deref().is_some_and(|prior| prior != id) {
                return Err(invalid("Gemini response identity changed"));
            }
            self.response_id = Some(id.to_owned());
        }
        if let Some(usage) = event.get("usageMetadata") {
            self.usage = parse_usage(usage);
        }
        let Some(candidates) = event.get("candidates") else {
            return Ok(());
        };
        let candidates = candidates
            .as_array()
            .ok_or_else(|| invalid("invalid Gemini candidates"))?;
        if candidates.is_empty() {
            return Ok(());
        }
        if candidates.len() != 1 {
            return Err(invalid("Gemini returned multiple candidates"));
        }
        let candidate = &candidates[0];
        if !candidate.is_object()
            || candidate
                .get("index")
                .is_some_and(|v| v.as_u64() != Some(0))
        {
            return Err(invalid("invalid Gemini candidate index"));
        }
        if candidate
            .get("continuationToken")
            .is_some_and(|v| !v.is_null())
        {
            return Err(failure(
                ModelErrorKind::InvalidResponse,
                None,
                GeminiFailureReason::Incomplete,
                "Gemini response requires unsupported continuation",
            ));
        }
        if let Some(content) = candidate.get("content") {
            if !content.is_object() {
                return Err(invalid("invalid Gemini content"));
            }
            if let Some(role) = content.get("role") {
                if role != "model" {
                    return Err(invalid("unexpected Gemini content role"));
                }
            }
            if let Some(parts) = content.get("parts") {
                let parts = parts
                    .as_array()
                    .ok_or_else(|| invalid("invalid Gemini Parts"))?;
                if self.terminal && !parts.is_empty() {
                    return Err(invalid("Gemini content arrived after terminal event"));
                }
                // Preserve each delivered Part, including its own signature. Text
                // chunks are not cumulative snapshots; usage is (handled above).
                self.parts.extend(parts.iter().cloned());
            }
        }
        if let Some(finish) = candidate.get("finishReason") {
            if self.terminal {
                return Err(invalid("duplicate Gemini terminal event"));
            }
            match finish.as_str() {
                Some("FINISH_REASON_UNSPECIFIED") => {}
                Some("STOP") => self.terminal = true,
                Some(
                    "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII"
                    | "IMAGE_SAFETY",
                ) => {
                    return Err(failure(
                        ModelErrorKind::RequestRejected,
                        None,
                        GeminiFailureReason::Blocked,
                        "Gemini blocked the response",
                    ));
                }
                Some("MAX_TOKENS" | "CONTINUATION") => {
                    return Err(failure(
                        ModelErrorKind::InvalidResponse,
                        None,
                        GeminiFailureReason::Incomplete,
                        "Gemini response is incomplete",
                    ));
                }
                // A generic malformed-function finish reason does not say
                // whether the bad field was the function name, ID or arguments.
                _ => return Err(invalid("Gemini response did not finish successfully")),
            }
        }
        Ok(())
    }

    fn text(&self) -> String {
        self.parts
            .iter()
            .filter(|p| matches!(p.get("thought"), None | Some(Value::Bool(false))))
            .filter_map(|p| p["text"].as_str())
            .collect()
    }
    fn has_calls(&self) -> bool {
        self.parts.iter().any(|p| p.get("functionCall").is_some())
    }

    fn finish(self, scope: &str) -> Result<ModelSample, ModelError> {
        if !self.terminal {
            return Err(ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::MissingTerminalEvent,
                "Gemini stream ended before successful completion",
            ));
        }
        let saved = GeminiReplyState::from_wire(scope.to_owned(), self.parts).map_err(|error| {
            use crate::history::GeminiReplyStateError::*;
            let reason = match error {
                Empty => ModelErrorReason::EmptyResponse,
                ToolIdentity => ModelErrorReason::IncompleteToolIdentity,
                ToolArguments => ModelErrorReason::MalformedToolArguments,
                DuplicateToolIdentity => ModelErrorReason::DuplicateToolCallId,
                Structural(_) => ModelErrorReason::ProviderResponseParse,
            };
            classified(reason, error.diagnostic())
        })?;
        let calls = saved
            .parts()
            .iter()
            .enumerate()
            .filter_map(|(index, part)| {
                part.get("functionCall").map(|call| {
                    ToolCallIntent::new(
                        ProviderCallId::new(GeminiReplyState::call_identity(index)),
                        call["name"].as_str().unwrap(),
                        call.get("args")
                            .cloned()
                            .unwrap_or_else(|| json!({}))
                            .to_string(),
                    )
                })
            })
            .collect::<Vec<_>>();
        let reply = if calls.is_empty() {
            let text = saved.text();
            if text.trim().is_empty() {
                return Err(classified(
                    ModelErrorReason::EmptyResponse,
                    "Gemini returned no visible assistant text or calls",
                ));
            }
            saved.validate_final(&text).map_err(invalid)?;
            ModelResponse::FinalText(text)
        } else {
            ModelResponse::tool_calls(calls).map_err(|_| {
                classified(
                    ModelErrorReason::DuplicateToolCallId,
                    "duplicate Gemini tool call",
                )
            })?
        };
        Ok(ModelSample::new(
            reply.with_state(crate::history::AssistantState {
                gemini: Some(saved),
                ..Default::default()
            }),
            self.usage,
        ))
    }
}

fn parse_usage(usage: &Value) -> Option<TokenUsage> {
    // Latest HTTP-sample snapshot, never sum repeated SSE usage frames. Prompt
    // already includes cached content. Tool-use prompt is a distinct input metric;
    // output includes separately reported thoughts.
    let input = usage.get("promptTokenCount")?.as_u64()?.saturating_add(
        usage
            .get("toolUsePromptTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    );
    let output = usage
        .get("candidatesTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(
            usage
                .get("thoughtsTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        );
    Some(TokenUsage::with_cached(
        input,
        usage.get("cachedContentTokenCount").and_then(Value::as_u64),
        output,
    ))
}

// Bound the remote response at its owner, including an unterminated SSE frame.
const MAX_STREAM_BYTES: usize = 16 * 1024 * 1024;
async fn read_stream(
    mut response: reqwest::Response,
    scope: &str,
    observer: &mut dyn ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    let mut decoder = super::chat_wire::SseDecoder::default();
    let mut reply = StreamReply::default();
    let mut total = 0usize;
    let mut publisher = super::ContentPublisher::new(observer);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(super::chat_wire::transport_error)?
    {
        total = total.saturating_add(chunk.len());
        if total > MAX_STREAM_BYTES {
            return Err(invalid("Gemini stream exceeds response limit"));
        }
        for data in decoder.push(&chunk)? {
            let event = serde_json::from_str(&data)
                .map_err(|_| invalid("invalid JSON in Gemini SSE event"))?;
            reply.push(event)?;
            publisher.publish(if reply.has_calls() {
                ModelContentUpdate::Withdrawn
            } else {
                ModelContentUpdate::Snapshot(reply.text())
            });
        }
    }
    if !decoder.is_complete() && reply.terminal {
        return Err(invalid("truncated Gemini SSE frame after completion"));
    }
    reply.finish(scope)
}

fn invalid(message: &'static str) -> ModelError {
    classified(ModelErrorReason::ProviderResponseParse, message)
}

fn classified(reason: ModelErrorReason, message: &'static str) -> ModelError {
    ModelError::with_reason(ModelErrorKind::InvalidResponse, reason, message)
}
fn history_error(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::HistoryProjectionInvalid,
        message,
    )
}

fn rejected(message: &'static str) -> ModelError {
    ModelError::new(ModelErrorKind::RequestRejected, message)
}
fn failure(
    kind: ModelErrorKind,
    status: Option<u16>,
    reason: GeminiFailureReason,
    message: &'static str,
) -> ModelError {
    ModelError::new(kind, message).with_facts(super::ModelFailureFacts::Gemini { status, reason })
}

async fn http_error(mut response: reqwest::Response) -> ModelError {
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        if bytes.len() + chunk.len() > 16 * 1024 {
            bytes.clear();
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    gemini_request_error(status, &bytes)
}

/// Bounded Google error classification shared by generation and explicit model
/// discovery. Only whitelisted ErrorInfo reason codes survive; raw message,
/// metadata, identifiers, URLs and credentials are never copied into the error.
pub fn gemini_request_error(status: u16, body: &[u8]) -> ModelError {
    let parsed = (body.len() <= 16 * 1024)
        .then(|| serde_json::from_slice::<Value>(body).ok())
        .flatten();
    service_error(
        Some(status),
        parsed
            .as_ref()
            .and_then(|v| v.get("error"))
            .unwrap_or(&Value::Null),
    )
}

fn service_error(status: Option<u16>, error: &Value) -> ModelError {
    use GeminiFailureReason::*;
    let reasons = error
        .get("details")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| entry["@type"] == "type.googleapis.com/google.rpc.ErrorInfo")
        .filter_map(|entry| entry["reason"].as_str())
        .collect::<Vec<_>>();
    let reason = reasons
        .iter()
        .find_map(|reason| match *reason {
            "API_KEY_INVALID"
            | "API_KEY_EXPIRED"
            | "ACCESS_TOKEN_EXPIRED"
            | "CREDENTIALS_MISSING" => Some(InvalidCredential),
            "API_KEY_SERVICE_BLOCKED"
            | "API_KEY_HTTP_REFERRER_BLOCKED"
            | "API_KEY_IP_ADDRESS_BLOCKED"
            | "IAM_PERMISSION_DENIED"
            | "ACCESS_TOKEN_SCOPE_INSUFFICIENT" => Some(CredentialPermission),
            "SERVICE_DISABLED" => Some(ApiDisabled),
            "BILLING_DISABLED" | "BILLING_NOT_ACTIVE" | "PROJECT_DELETED" | "CONSUMER_INVALID" => {
                Some(ProjectOrBilling)
            }
            "RATE_LIMIT_EXCEEDED" | "RESOURCE_QUOTA_EXCEEDED" => Some(RateLimited),
            _ => None,
        })
        .unwrap_or(match status {
            Some(401) => InvalidCredential,
            Some(404) => ModelOrLocation,
            Some(429) => RateLimited,
            Some(400) => InvalidRequest,
            _ => Unknown,
        });
    let kind = match status {
        Some(401) => ModelErrorKind::Authentication,
        Some(429) => ModelErrorKind::RateLimited,
        Some(400..=499) => ModelErrorKind::RequestRejected,
        _ => ModelErrorKind::Unavailable,
    };
    let retry = matches!(status, Some(429 | 500 | 502 | 503 | 504));
    let error = if retry {
        ModelError::transient(kind, "Google model request failed")
    } else {
        ModelError::new(kind, "Google model request failed")
    };
    error.with_facts(super::ModelFailureFacts::Gemini { status, reason })
}

#[cfg(test)]
mod tests;
