//! Native Anthropic Messages transport. Policy (profiles, authentication inputs
//! and model catalog) belongs to the composition root, not to this codec.
use super::{
    Model, ModelCapabilities, ModelContentObserver, ModelError, ModelErrorKind, ModelProtocol,
    ModelRequest, ModelResponse, ModelSample,
};
use crate::{
    AssistantState, ProviderCallId, ToolCallBatch, ToolCallIntent, history::AnthropicReplyState,
};
use reqwest::{Url, header::HeaderValue};
use serde_json::{Value, json};
use std::time::Duration;

mod projection;
mod stream;

pub const API_VERSION: &str = "2026-10-21";
pub(super) const BASE: &str = "https://api.anthropic.com/v1/";
const IMAGE_WIRE_LIMIT: usize = 16 * 1024 * 1024;
const IMAGE_BLOCK_LIMIT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnthropicEffort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
    Other(String),
}
impl AnthropicEffort {
    pub fn from_token(value: &str) -> Option<Self> {
        if value.is_empty()
            || value.len() > 32
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return None;
        }
        Some(match value {
            "low" => Self::Low,
            "medium" => Self::Medium,
            "high" => Self::High,
            "xhigh" => Self::XHigh,
            "max" => Self::Max,
            _ => Self::Other(value.to_owned()),
        })
    }
    fn as_str(&self) -> &str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
            Self::Other(value) => value,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AnthropicThinking {
    #[default]
    ServiceDefault,
    Disabled,
    Enabled {
        budget_tokens: u32,
    },
    Adaptive {
        effort: Option<AnthropicEffort>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnthropicModelConfig {
    model: String,
    auth: super::ModelAuth,
    base: Url,
    scope: String,
    max_output: u32,
    connect_timeout: Duration,
    read_timeout: Duration,
    user_image_formats: Option<super::ImageInputFormats>,
    tool_png: bool,
    thinking: AnthropicThinking,
    cache_prefix: bool,
}

impl AnthropicModelConfig {
    /// Library entry point for Messages. This does not advertise a product
    /// provider or decide any model's vision, thinking or catalog eligibility.
    pub fn new(
        model: impl Into<String>,
        api_key: String,
        max_output: u32,
        connect_timeout: Duration,
        read_timeout: Duration,
    ) -> Result<Self, &'static str> {
        Self::with_base(
            model.into(),
            api_key,
            max_output,
            connect_timeout,
            read_timeout,
            Url::parse(BASE).expect("fixed Anthropic base"),
        )
    }

    fn with_base(
        model: String,
        key: String,
        max_output: u32,
        connect_timeout: Duration,
        read_timeout: Duration,
        base: Url,
    ) -> Result<Self, &'static str> {
        Self::from_route(
            "anthropic",
            model,
            super::ModelAuth::Bearer(key),
            max_output,
            connect_timeout,
            read_timeout,
            base,
        )
    }

    /// Explicit Custom Messages route. This never guesses native support
    /// from a URL/model name or reuses official credentials at another host.
    pub fn custom(
        model: String,
        auth: super::ModelAuth,
        max_output: u32,
        connect_timeout: Duration,
        read_timeout: Duration,
        endpoint: &str,
    ) -> Result<Self, &'static str> {
        let mut base = Url::parse(endpoint).map_err(|_| "invalid Messages base URL")?;
        if !matches!(base.scheme(), "http" | "https")
            || base.host_str().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err("invalid Messages base URL");
        }
        if !base.path().ends_with('/') {
            base.path_segments_mut()
                .map_err(|_| "invalid Messages base path")?
                .push("");
        }
        Self::from_route(
            "anthropic-custom",
            model,
            auth,
            max_output,
            connect_timeout,
            read_timeout,
            base,
        )
    }

    fn from_route(
        route: &str,
        model: String,
        auth: super::ModelAuth,
        max_output: u32,
        connect_timeout: Duration,
        read_timeout: Duration,
        base: Url,
    ) -> Result<Self, &'static str> {
        let key = match &auth {
            super::ModelAuth::Bearer(key)
                if !key.trim().is_empty() && HeaderValue::from_str(key).is_ok() =>
            {
                key
            }
            super::ModelAuth::None if route == "anthropic-custom" => "",
            _ => return Err("invalid Anthropic credentials"),
        };
        if model.trim().is_empty()
            || model.chars().any(char::is_control)
            || max_output == 0
            || connect_timeout.is_zero()
            || read_timeout.is_zero()
        {
            return Err("invalid Anthropic model configuration");
        }
        let scope = super::hash_project_rule_route(
            route,
            ModelProtocol::AnthropicMessages,
            base.as_str(),
            &model,
            key,
        );
        Ok(Self {
            model,
            auth,
            base,
            scope,
            max_output,
            connect_timeout,
            read_timeout,
            user_image_formats: None,
            tool_png: false,
            thinking: AnthropicThinking::ServiceDefault,
            cache_prefix: false,
        })
    }

    /// A caller supplies authoritative support for the two different roles;
    /// unknown model identity grants neither one.
    pub fn with_image_capabilities(
        mut self,
        user_formats: Option<super::ImageInputFormats>,
        verified_tool_png: bool,
    ) -> Self {
        self.user_image_formats = user_formats;
        self.tool_png = verified_tool_png;
        self
    }

    pub fn with_thinking(mut self, thinking: AnthropicThinking) -> Result<Self, &'static str> {
        if matches!(thinking, AnthropicThinking::Enabled {budget_tokens}
            if !(1024..self.max_output).contains(&budget_tokens))
        {
            return Err("Anthropic thinking budget must be at least 1024 and less than max_tokens");
        }
        if let AnthropicThinking::Adaptive {
            effort: Some(effort),
        } = &thinking
            && AnthropicEffort::from_token(effort.as_str()).is_none()
        {
            return Err("invalid Anthropic effort token");
        }
        self.thinking = thinking;
        Ok(self)
    }

    pub fn with_prefix_cache(mut self, enabled: bool) -> Self {
        self.cache_prefix = enabled;
        self
    }

    pub fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities::resolve(
            ModelProtocol::AnthropicMessages,
            super::capabilities::CapabilityEvidence {
                user_images: self
                    .user_image_formats
                    .is_some_and(|formats| formats.png && formats.jpeg),
                tool_images: self.tool_png,
                ..Default::default()
            },
        )
    }

    pub fn model_name(&self) -> &str {
        &self.model
    }
    pub fn base_url(&self) -> &str {
        self.base.as_str()
    }
    pub(super) fn auth(&self) -> &super::ModelAuth {
        &self.auth
    }
    pub(super) fn image_input(&self) -> Option<super::ImageInputFormats> {
        self.user_image_formats
    }

    fn project(
        &self,
        request: &ModelRequest,
        outgoing: bool,
    ) -> Result<(Value, String), ModelError> {
        let capabilities = self.capabilities();
        if outgoing && request.has_user_images() && !capabilities.user_images {
            return Err(rejected(
                "selected Anthropic route does not support user images",
            ));
        }
        if outgoing && request.has_mcp_images() && !capabilities.tool_images {
            return Err(rejected(
                "selected Anthropic route does not support tool images",
            ));
        }
        let mut body = json!({"model": self.model, "max_tokens": self.max_output, "stream": true});
        if !request.instructions().is_empty() {
            let mut system = json!({"type":"text","text":request.instructions()});
            if self.cache_prefix {
                system["cache_control"] = json!({"type":"ephemeral"});
            }
            body["system"] = json!([system]);
        }
        let mut tools: Vec<_> = request.top_level_tools().map(|tool| json!({
            "name":tool.name(), "description":tool.description(), "input_schema":tool.parameters()
        })).collect();
        if !tools.is_empty() {
            if self.cache_prefix && body.get("system").is_none() {
                tools.last_mut().expect("tool")["cache_control"] = json!({"type":"ephemeral"});
            }
            body["tools"] = Value::Array(tools);
        }
        match &self.thinking {
            AnthropicThinking::ServiceDefault => {}
            AnthropicThinking::Disabled => {
                body["thinking"] = json!({"type":"disabled"});
            }
            AnthropicThinking::Enabled { budget_tokens } => {
                body["thinking"] = json!({"type":"enabled","budget_tokens":budget_tokens});
            }
            AnthropicThinking::Adaptive { effort } => {
                body["thinking"] = json!({"type":"adaptive"});
                if let Some(effort) = effort {
                    body["output_config"] = json!({"effort":effort.as_str()});
                }
            }
        }
        let (messages, prefix_hash, image_count) =
            projection::messages(request, &body, &self.scope, outgoing)?;
        // A saved checkpoint can end on the assistant. Only an outgoing
        // Messages request must end with a user block; estimation is read-only.
        if outgoing && messages.last().is_some_and(|last| last["role"] != "user") {
            return Err(rejected(
                "Messages requires a user request without assistant prefill",
            ));
        }
        body["messages"] = Value::Array(messages);
        if image_count > IMAGE_BLOCK_LIMIT
            || (image_count > 0 && body.to_string().len() > IMAGE_WIRE_LIMIT)
        {
            return Err(rejected(
                "Anthropic image request exceeds Clew's wire limits",
            ));
        }
        super::history_projection::check_wire_size(request, &body)?;
        Ok((body, prefix_hash))
    }

    pub fn request_body(&self, request: &ModelRequest) -> Result<Value, ModelError> {
        self.project(request, true).map(|(wire, _)| wire)
    }
}

pub struct AnthropicModel {
    config: AnthropicModelConfig,
    client: crate::HttpClient,
    endpoint: Url,
}

impl AnthropicModel {
    pub fn new(config: AnthropicModelConfig) -> Result<Self, ModelError> {
        let endpoint = config
            .base
            .join("messages")
            .map_err(|_| rejected("invalid Messages route"))?;
        let builder = crate::http_client_builder()
            .connect_timeout(config.connect_timeout)
            .read_timeout(config.read_timeout)
            .no_redirects()
            .no_retries();
        let client = builder
            .build()
            .map_err(|_| rejected("Anthropic HTTP setup failed"))?;
        Ok(Self {
            config,
            client,
            endpoint,
        })
    }
}

impl Model for AnthropicModel {
    fn capabilities(&self) -> ModelCapabilities {
        self.config.capabilities()
    }
    fn supports_user_images(&self) -> bool {
        self.capabilities().user_images
    }
    fn supports_tool_images(&self) -> bool {
        self.capabilities().tool_images
    }
    fn project_rule_projection_scope(&self) -> Option<String> {
        Some(self.config.scope.clone())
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
        observer: &mut dyn ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        let (body, prefix_hash) = self.config.project(&request, true)?;
        let request = self
            .client
            .post(self.endpoint.clone())
            .header("anthropic-version", API_VERSION)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .json(&body);
        let request = match &self.config.auth {
            super::ModelAuth::None => request,
            super::ModelAuth::Bearer(key) => {
                let mut key = HeaderValue::from_str(key)
                    .map_err(|_| rejected("invalid Anthropic credentials"))?;
                key.set_sensitive(true);
                request.header("x-api-key", key)
            }
        };
        observer.request_started();
        let response = self
            .client
            .send(request)
            .await
            .map_err(super::chat_wire::transport_error)?;
        let (blocks, usage, context_input) = stream::read_stream(response, observer).await?;
        let state = AnthropicReplyState::new(self.config.scope.clone(), prefix_hash, blocks)
            .map_err(|error| invalid(error).with_usage(usage))?;
        let calls: Vec<_> = state
            .calls()
            .map(|(id, name, input)| {
                ToolCallIntent::new(
                    ProviderCallId::new(id),
                    name,
                    Value::Object(input.clone()).to_string(),
                )
            })
            .collect();
        let response = if calls.is_empty() {
            let text = state.texts().collect::<String>();
            state
                .validate_final(&text)
                .map_err(|error| invalid(error).with_usage(usage))?;
            ModelResponse::FinalText(text)
        } else {
            ModelResponse::ToolCalls(ToolCallBatch::new(calls).map_err(|_| {
                ModelError::with_reason(
                    ModelErrorKind::InvalidResponse,
                    super::ModelErrorReason::DuplicateToolCallId,
                    "duplicate Anthropic Call identity",
                )
                .with_usage(usage)
            })?)
        };
        Ok(ModelSample::new(
            response.with_state(AssistantState {
                anthropic: Some(state),
                ..Default::default()
            }),
            usage,
        )
        .with_context_input(context_input))
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        let (wire, _) = self.config.project(request, false).ok()?;
        let capabilities = self.capabilities();
        Some(
            super::chat::estimate_wire_tokens(&wire)
                .saturating_add(if capabilities.user_images {
                    super::image_capabilities::user_image_tokens(request)
                } else {
                    0
                })
                .saturating_add(if capabilities.tool_images {
                    super::image_capabilities::tool_image_tokens(request)
                } else {
                    0
                }),
        )
    }
}

fn rejected(message: &'static str) -> ModelError {
    ModelError::new(ModelErrorKind::RequestRejected, message)
}

fn invalid(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        super::ModelErrorReason::ProviderResponseParse,
        message,
    )
}

#[cfg(test)]
mod tests;
