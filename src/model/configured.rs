use std::time::Duration;

use serde_json::Value;

use super::{Model, ModelError, ModelRequest, ModelResponse, ModelSample};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelProtocol {
    ChatCompletions,
    Responses,
    GeminiGenerateContent,
    AnthropicMessages,
}
impl ModelProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChatCompletions => "chat_completions",
            Self::Responses => "responses",
            Self::GeminiGenerateContent => "gemini_generate_content",
            Self::AnthropicMessages => "anthropic_messages",
        }
    }

    pub(super) fn dedicated_adapter_error(self) -> Option<&'static str> {
        match self {
            Self::GeminiGenerateContent => Some("Gemini requires its dedicated transport"),
            Self::AnthropicMessages => Some("Anthropic Messages requires its dedicated transport"),
            Self::ChatCompletions | Self::Responses => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum ModelAuth {
    None,
    Bearer(String),
}

impl std::fmt::Debug for ModelAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Bearer(_) => f.write_str("Bearer(REDACTED)"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredModelConfig {
    pub(super) model_name: String,
    pub(super) base_url: String,
    pub(super) auth: ModelAuth,
    pub(super) connect_timeout: Duration,
    pub(super) read_timeout: Duration,
    pub(super) max_output_tokens: u32,
    pub(super) extra_body: Value,
    pub(super) protocol: ModelProtocol,
    pub(super) reasoning: super::ReasoningOptions,
    pub(super) additional_tools: bool,
    tool_image_input: bool,
    pub(super) image_input: Option<super::ImageInputFormats>,
    pub(super) image_capabilities: super::ImageCapabilities,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfiguredModelConfigError {
    EmptyModelName,
    InvalidBaseUrl,
    EmptyBearerToken,
    ZeroConnectTimeout,
    ZeroReadTimeout,
    InvalidMaxOutputTokens,
    ExtraBodyNotObject,
    ReservedExtraBodyField,
}

impl ConfiguredModelConfig {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        model_name: impl Into<String>,
        base_url: impl Into<String>,
        auth: ModelAuth,
        connect_timeout: Duration,
        read_timeout: Duration,
        max_output_tokens: u64,
        extra_body: Value,
    ) -> Result<Self, ConfiguredModelConfigError> {
        let model_name = model_name.into();
        if model_name.trim().is_empty() {
            return Err(ConfiguredModelConfigError::EmptyModelName);
        }
        let base_url = base_url.into();
        let mut url = reqwest::Url::parse(&base_url)
            .map_err(|_| ConfiguredModelConfigError::InvalidBaseUrl)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ConfiguredModelConfigError::InvalidBaseUrl);
        }
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        if let ModelAuth::Bearer(token) = &auth
            && (token.trim().is_empty()
                || reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")).is_err())
        {
            return Err(ConfiguredModelConfigError::EmptyBearerToken);
        }
        if connect_timeout.is_zero() {
            return Err(ConfiguredModelConfigError::ZeroConnectTimeout);
        }
        if read_timeout.is_zero() {
            return Err(ConfiguredModelConfigError::ZeroReadTimeout);
        }
        let max_output_tokens = u32::try_from(max_output_tokens)
            .ok()
            .filter(|v| *v > 0)
            .ok_or(ConfiguredModelConfigError::InvalidMaxOutputTokens)?;
        let Some(extra) = extra_body.as_object() else {
            return Err(ConfiguredModelConfigError::ExtraBodyNotObject);
        };
        // Transport and the Agent's history/tool contract cannot be replaced by extensions.
        if [
            "model",
            "messages",
            "tools",
            "tool_choice",
            "stream",
            "stream_options",
            "max_tokens",
            "max_completion_tokens",
            "input",
            "instructions",
            "store",
            "previous_response_id",
            "max_output_tokens",
        ]
        .iter()
        .any(|key| extra.contains_key(*key))
        {
            return Err(ConfiguredModelConfigError::ReservedExtraBodyField);
        }
        Ok(Self {
            model_name,
            base_url: url.into(),
            auth,
            connect_timeout,
            read_timeout,
            max_output_tokens,
            extra_body,
            protocol: ModelProtocol::ChatCompletions,
            reasoning: Default::default(),
            additional_tools: false,
            tool_image_input: false,
            image_input: None,
            image_capabilities: Default::default(),
        })
    }

    /// Explicit opt-in for a Custom connection; SDK construction replaces
    /// this value with the reviewed official connection/model capability.
    pub fn with_additional_tools(mut self, enabled: bool) -> Self {
        self.additional_tools = enabled;
        self
    }

    /// Explicit Custom Responses model capability, independent of user images.
    pub fn with_tool_image_input(mut self, enabled: bool) -> Self {
        self.tool_image_input = enabled;
        self
    }

    pub(super) fn custom_capabilities(&self) -> super::ModelCapabilities {
        // A ConfiguredModel is not the native Gemini implementation.
        if self.protocol.dedicated_adapter_error().is_some() {
            return super::ModelCapabilities::default();
        }
        super::ModelCapabilities::resolve(
            self.protocol,
            super::capabilities::CapabilityEvidence {
                user_images: self.image_capabilities.user(),
                tool_images: self.tool_image_input,
                incremental_tool_declarations: self.additional_tools,
                mcp_tool_dispatch: true,
            },
        )
    }

    pub(super) fn sdk_capabilities(&self) -> super::ModelCapabilities {
        super::ModelCapabilities::resolve(
            self.protocol,
            super::capabilities::CapabilityEvidence {
                user_images: self.image_capabilities.user(),
                tool_images: self.image_capabilities.tool(),
                incremental_tool_declarations: self.additional_tools,
                mcp_tool_dispatch: false,
            },
        )
    }

    pub fn with_image_input(mut self, actual: Option<super::ImageInputFormats>) -> Self {
        self.image_input = actual;
        self.image_capabilities = super::ImageCapabilities::from_formats(
            self.protocol,
            actual.unwrap_or_default(),
            false,
        );
        self
    }

    pub fn with_reasoning(
        mut self,
        reasoning: super::ReasoningOptions,
    ) -> Result<Self, &'static str> {
        match self.protocol {
            ModelProtocol::Responses => reasoning.validate_responses()?,
            ModelProtocol::ChatCompletions => reasoning.validate()?,
            protocol => return Err(protocol.dedicated_adapter_error().expect("native protocol")),
        }
        self.reasoning = reasoning;
        Ok(self)
    }
    pub(super) fn credential_scope(&self) -> String {
        // A key change is a different replay connection. Persist only a digest,
        // never authentication itself.
        let key = match &self.auth {
            ModelAuth::None => "",
            ModelAuth::Bearer(key) => key,
        };
        let digest = ring::digest::digest(&ring::digest::SHA256, key.as_bytes());
        let identity: String = digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("api:{identity}")
    }

    pub(super) fn chat_scope(
        &self,
        provider: Option<super::SdkProvider>,
    ) -> crate::ResponsesReplayScope {
        let path = provider.map_or("chat/completions", |p| p.generation_path(self.protocol));
        crate::ResponsesReplayScope {
            connection: format!(
                "chat:{provider:?}:{:?}:{}",
                self.reasoning.dialect,
                self.credential_scope()
            ),
            endpoint: reqwest::Url::parse(&self.base_url)
                .expect("validated URL")
                .join(path)
                .expect("validated URL")
                .into(),
            model: self.model_name.clone(),
        }
    }

    pub(super) fn responses_scope(&self) -> crate::ResponsesReplayScope {
        crate::ResponsesReplayScope {
            connection: self.credential_scope(),
            endpoint: reqwest::Url::parse(&self.base_url)
                .expect("validated URL")
                .join("responses")
                .expect("validated URL")
                .into(),
            model: self.model_name.clone(),
        }
    }
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    pub fn with_protocol(mut self, protocol: ModelProtocol) -> Self {
        self.protocol = protocol;
        self.image_capabilities = super::ImageCapabilities::from_formats(
            protocol,
            self.image_input.unwrap_or_default(),
            false,
        );
        self
    }

    pub fn protocol(&self) -> ModelProtocol {
        self.protocol
    }
}

pub struct ConfiguredModel {
    client: reqwest::Client,
    image_client: Option<reqwest::Client>,
    config: ConfiguredModelConfig,
    endpoint: String,
}

impl ConfiguredModel {
    pub fn new(config: ConfiguredModelConfig) -> Self {
        Self::new_with_transport_policy(config, true, false)
    }

    pub(super) fn new_with_transport_policy(
        config: ConfiguredModelConfig,
        follow_redirects: bool,
        no_retry: bool,
    ) -> Self {
        let url = reqwest::Url::parse(&config.base_url).expect("configuration validates URL");
        let mut transport = crate::http_client_builder()
            .connect_timeout(config.connect_timeout)
            .read_timeout(config.read_timeout);
        if !follow_redirects {
            transport = transport.redirect(reqwest::redirect::Policy::none());
        }
        if no_retry {
            transport = transport.retry(reqwest::retry::never());
        }
        // Local service traffic must stay local even when the machine uses a cloud proxy.
        if matches!(
            url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
        ) {
            transport = transport.no_proxy();
        }
        let endpoint = url
            .join(match config.protocol {
                ModelProtocol::ChatCompletions => "chat/completions",
                ModelProtocol::Responses => "responses",
                ModelProtocol::GeminiGenerateContent | ModelProtocol::AnthropicMessages => "",
            })
            .expect("validated hierarchical URL")
            .into();
        let capabilities = config.custom_capabilities();
        let image_client = (capabilities.user_images || capabilities.tool_images).then(|| {
            let mut builder = crate::http_client_builder()
                .connect_timeout(config.connect_timeout)
                .read_timeout(config.read_timeout)
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never());
            if matches!(
                url.host_str(),
                Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
            ) {
                builder = builder.no_proxy();
            }
            builder.build().expect("image model HTTP client")
        });
        Self {
            client: transport
                .build()
                .expect("failed to build model HTTP client"),
            image_client,
            config,
            endpoint,
        }
    }
}

impl Model for ConfiguredModel {
    fn capabilities(&self) -> super::ModelCapabilities {
        self.config.custom_capabilities()
    }
    fn supports_user_images(&self) -> bool {
        self.capabilities().user_images
    }
    fn project_rule_projection_scope(&self) -> Option<String> {
        Some(super::hash_project_rule_route(
            "custom",
            self.config.protocol,
            &self.endpoint,
            &self.config.model_name,
            &self.config.credential_scope(),
        ))
    }

    fn supports_tool_images(&self) -> bool {
        self.capabilities().tool_images
    }

    fn supports_incremental_tool_declarations(&self) -> bool {
        self.capabilities().incremental_tool_declarations
    }

    fn supports_mcp_tool_dispatch(&self) -> bool {
        self.capabilities().mcp_tool_dispatch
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
        if request.has_user_images() && !self.supports_user_images() {
            return Err(ModelError::new(
                super::ModelErrorKind::RequestRejected,
                "selected model does not support user image attachments",
            ));
        }
        if let Some(message) = self.config.protocol.dedicated_adapter_error() {
            return Err(ModelError::new(
                super::ModelErrorKind::RequestRejected,
                message,
            ));
        }
        let client = if request.has_user_images()
            || (request.has_mcp_images() && self.supports_tool_images())
        {
            self.image_client
                .as_ref()
                .expect("image capability creates an image client")
        } else {
            &self.client
        };
        self.config
            .reasoning
            .validate_history(request.history(), !request.tools().is_empty())
            .inspect_err(|error| {
                if self.config.protocol == ModelProtocol::Responses {
                    super::responses_diagnostics::failure(
                        "request_projection",
                        &error.diagnostic,
                        None,
                        0,
                    );
                }
            })?;
        if self.config.protocol == ModelProtocol::Responses {
            if self.config.reasoning.policy.may_reason() {
                let body = super::responses::configured_request_body(
                    &request,
                    &self.config,
                    &self.config.model_name,
                )
                .inspect_err(|error| {
                    super::responses_diagnostics::failure(
                        "request_projection",
                        &error.diagnostic,
                        None,
                        0,
                    )
                })?;
                observer.request_started();
                let response =
                    super::sdk_stream::send(client, &self.endpoint, &self.config.auth, &body, None)
                        .await?;
                return super::responses::read_stream_with_scope(
                    response,
                    observer,
                    Some(self.config.responses_scope()),
                )
                .await;
            }
            let body = super::responses::configured_request_body(
                &request,
                &self.config,
                &self.config.model_name,
            )
            .inspect_err(|error| {
                super::responses_diagnostics::failure(
                    "request_projection",
                    &error.diagnostic,
                    None,
                    0,
                )
            })?;
            observer.request_started();
            return super::responses::sample(
                client,
                &self.endpoint,
                &self.config.auth,
                body,
                observer,
            )
            .await;
        }
        let body = super::chat_wire::custom_body(&request, &self.config)?;
        observer.request_started();
        super::chat_wire::sample_with_reasoning(
            client,
            &self.endpoint,
            &self.config,
            body,
            observer,
        )
        .await
    }

    fn supports_new_context_compaction(&self) -> bool {
        true
    }

    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        let text_only = request
            .clone()
            .with_user_images(Default::default())
            .with_mcp_images(Default::default());
        let body = match self.config.protocol {
            ModelProtocol::ChatCompletions => {
                super::chat_wire::custom_body(&text_only, &self.config)
            }
            ModelProtocol::Responses => super::responses::configured_request_body(
                &text_only,
                &self.config,
                &self.config.model_name,
            ),
            ModelProtocol::GeminiGenerateContent | ModelProtocol::AnthropicMessages => return None,
        }
        .ok()?;
        Some(
            super::chat::estimate_wire_tokens(&body)
                .saturating_add(if self.supports_user_images() {
                    super::image_capabilities::user_image_tokens(request)
                } else {
                    0
                })
                .saturating_add(if self.supports_tool_images() {
                    super::image_capabilities::tool_image_tokens(request)
                } else {
                    0
                }),
        )
    }
}

#[cfg(test)]
#[path = "configured_wire_tests.rs"]
pub(crate) mod wire_tests;
