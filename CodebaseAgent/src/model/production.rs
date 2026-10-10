//! Production model choice. SDK clients own provider requests; custom keeps native protocols.
#[cfg(test)]
mod tests {
    use super::super::configured::wire_tests::mock_json;
    use super::*;
    use crate::{
        CallId, Compactor, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry,
        ModelCompactor, ProviderCallId, ToolSpec,
    };
    use std::time::Duration;

    #[tokio::test]
    async fn sdk_reasoning_effort_state_replay_and_compactor_use_one_frozen_policy() {
        for (provider, effort) in [
            (SdkProvider::DeepSeek, Some("low")),
            (SdkProvider::DeepSeek, Some("high")),
            (SdkProvider::DeepSeek, Some("max")),
            (SdkProvider::MimoApi, None),
            (SdkProvider::MimoTokenPlan, None),
        ] {
            let response = complete(
                json!({"role":"assistant","content":"answer","reasoning_content":"new captured state"}),
                json!("stop"),
            );
            let (url, worker) = mock_json(response.to_string(), 200);
            let ProductionModelConfig::Sdk(mut config) = config(provider, url) else {
                panic!()
            };
            config.transport = config
                .transport
                .with_reasoning(super::super::ReasoningOptions {
                    dialect: Some(provider.reasoning_dialect()),
                    policy: super::super::ReasoningPolicy::Enabled {
                        effort: effort.map(str::to_owned),
                    },
                })
                .unwrap();
            let original = request();
            let history = original
                .history()
                .iter()
                .cloned()
                .map(|entry| match entry {
                    HistoryEntry::FunctionCallBatch(batch) => {
                        HistoryEntry::FunctionCallBatch(batch.with_state(crate::AssistantState {
                            reasoning: Some(crate::ReasoningState {
                                dialect: provider.reasoning_dialect(),
                                content: "previous-state".to_owned(),
                            }),
                            text: None,
                        }))
                    }
                    entry => entry,
                })
                .collect();
            let request = ModelRequest::new(
                original.instructions().to_owned(),
                history,
                original.tools().to_vec(),
            );
            let frozen = ProductionModelConfig::Sdk(config);
            let sample = ProductionModel::new(frozen.clone())
                .sample(request.clone())
                .await
                .unwrap();
            assert_eq!(
                sample.into_assistant_parts().1.reasoning.unwrap().content,
                "new captured state"
            );
            let (_, body) = worker.join().unwrap();
            assert_eq!(body["thinking"]["type"], "enabled");
            assert_eq!(body["reasoning_effort"].as_str(), effort);
            assert!(
                body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|message| message["reasoning_content"] == "previous-state")
            );
            let (url,worker) = mock_json(complete(json!({"role":"assistant","content":"summary","reasoning_content":"compactor thinking"}),json!("stop")).to_string(),200);
            let ProductionModelConfig::Sdk(mut compact) = frozen else {
                panic!()
            };
            compact.transport.base_url = url + "/";
            let summary =
                ModelCompactor::new(ProductionModel::new(ProductionModelConfig::Sdk(compact)))
                    .compact(&request)
                    .await
                    .unwrap();
            assert_eq!(summary, "summary");
            let (_, body) = worker.join().unwrap();
            assert_eq!(body["thinking"]["type"], "enabled");
            assert_eq!(body["reasoning_effort"].as_str(), effort);
        }
    }
    #[tokio::test]
    async fn enabled_sdk_refuses_missing_required_reasoning_before_returning_any_tools() {
        for provider in [SdkProvider::DeepSeek, SdkProvider::MimoApi] {
            let response = complete(
                json!({"role":"assistant","content":null,"tool_calls":[{"id":"new-call","type":"function","function":{"name":"read_file","arguments":"{}"}}]}),
                json!("tool_calls"),
            );
            let (url, worker) = mock_json(response.to_string(), 200);
            let ProductionModelConfig::Sdk(mut config) = config(provider, url) else {
                panic!()
            };
            config.transport = config
                .transport
                .with_reasoning(super::super::ReasoningOptions {
                    dialect: Some(provider.reasoning_dialect()),
                    policy: super::super::ReasoningPolicy::Enabled { effort: None },
                })
                .unwrap();
            let request = ModelRequest::new(
                "instructions".to_owned(),
                vec![HistoryEntry::UserMessage("question".to_owned())],
                request().tools().to_vec(),
            );
            assert!(
                ProductionModel::new(ProductionModelConfig::Sdk(config))
                    .sample(request)
                    .await
                    .is_err()
            );
            worker.join().unwrap();
        }
    }
    fn config(provider: SdkProvider, url: String) -> ProductionModelConfig {
        ProductionModelConfig::Sdk(
            SdkModelConfig::new(
                provider,
                ConfiguredModelConfig::new(
                    "explicit-model-id",
                    url,
                    ModelAuth::Bearer("sdk-fake-frozen-key".to_owned()),
                    Duration::from_secs(2),
                    Duration::from_secs(3),
                    512,
                    json!({}),
                )
                .unwrap(),
            )
            .unwrap(),
        )
    }
    fn request() -> ModelRequest {
        ModelRequest::new(
            "instructions".to_owned(),
            vec![
                HistoryEntry::UserMessage("inspect".to_owned()),
                HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
                    CallId::new(99),
                    ProviderCallId::new("previous-provider-id"),
                    "read_file",
                    r#"{"path":"main.rs"}"#,
                )])),
                HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                    CallId::new(99),
                    "source text",
                )),
            ],
            vec![ToolSpec::new(
                "read_file",
                "Read source",
                json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
            )],
        )
    }
    fn complete(message: Value, reason: Value) -> Value {
        json!({"id":"mock","model":"explicit-model-id","choices":[{"index":0,"message":message,"finish_reason":reason}],"usage":{"prompt_tokens":123,"completion_tokens":7,"total_tokens":130}})
    }
    #[test]
    fn sdk_terminal_reason_must_agree_with_complete_tool_batch() {
        let call =
            json!({"id":"id","type":"function","function":{"name":"read_file","arguments":"{}"}});
        for body in [
            complete(
                json!({"role":"assistant","content":"text","tool_calls":[call.clone()]}),
                json!("stop"),
            ),
            complete(
                json!({"role":"assistant","content":"text"}),
                json!("tool_calls"),
            ),
            complete(
                json!({"role":"assistant","content":"text","function_call":{"name":"read_file","arguments":"{}"}}),
                json!("function_call"),
            ),
            complete(json!({"role":"assistant","content":"text"}), Value::Null),
            complete(
                json!({"role":"assistant","content":"text","thought_signature":"signature"}),
                json!("stop"),
            ),
        ] {
            assert!(
                complete_turn(&body, crate::ReasoningDialect::Deepseek).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn sdk_plaintext_reasoning_is_an_assistant_fact_not_an_unsupported_signature() {
        let body = complete(
            json!({"role":"assistant","content":"answer","reasoning_content":"private thinking"}),
            json!("stop"),
        );
        assert!(complete_turn(&body, crate::ReasoningDialect::Deepseek).is_ok());
    }
    #[tokio::test]
    async fn sdk_clients_send_frozen_auth_thinking_and_history_ids_and_keep_complete_multi_tool_batch()
     {
        for provider in [
            SdkProvider::DeepSeek,
            SdkProvider::MimoApi,
            SdkProvider::MimoTokenPlan,
        ] {
            let body = complete(
                json!({"role":"assistant","content":null,"tool_calls":[
                    {"id":"next-id","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"main.rs\"}"}},
                    {"id":"second-id","type":"function","function":{"name":"list_files","arguments":"{}"}}
                ]}),
                json!("tool_calls"),
            );
            let (url, worker) = mock_json(body.to_string(), 200);
            let sample = ProductionModel::new(config(provider, url))
                .sample_with_usage(request())
                .await
                .unwrap();
            let (response, usage) = sample.into_parts();
            assert_eq!(usage.unwrap().input_tokens(), 123);
            let ModelResponse::ToolCalls(batch) = response else {
                panic!("complete ordered batch")
            };
            assert_eq!(batch.len(), 2);
            assert_eq!(batch.intents()[1].provider_call_id().as_str(), "second-id");
            let (headers, body) = worker.join().unwrap();
            assert!(
                headers
                    .to_ascii_lowercase()
                    .contains("authorization: bearer sdk-fake-frozen-key")
            );
            assert_eq!(body["thinking"]["type"], "disabled");
            assert!(body["stream"].is_null() || body["stream"] == false);
            assert_eq!(body["model"], "explicit-model-id");
            assert!(
                body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|message| message["tool_call_id"] == "previous-provider-id")
            );
            assert!(!body.to_string().contains("99"));
            let (url, worker) = mock_json(
                complete(
                    json!({"role":"assistant","content":"compact summary"}),
                    json!("stop"),
                )
                .to_string(),
                200,
            );
            let frozen = config(provider, url);
            assert!(!format!("{frozen:?}").contains("sdk-fake-frozen-key"));
            let summary = ModelCompactor::new(ProductionModel::new(frozen))
                .compact(&request())
                .await
                .unwrap();
            assert_eq!(summary, "compact summary");
            let (_, compact_body) = worker.join().unwrap();
            assert!(
                compact_body
                    .get("tools")
                    .is_none_or(|tools| tools.as_array().is_some_and(|tools| tools.is_empty()))
            );
            assert_eq!(compact_body["thinking"]["type"], "disabled");
        }
    }
    #[tokio::test]
    async fn sdk_wire_auth_failures_are_safe_and_missing_terminal_is_rejected() {
        for (body, status, kind) in [
            (
                json!({"error":{"message":"private sdk-fake-frozen-key"}}),
                401,
                ModelErrorKind::Authentication,
            ),
            (
                complete(json!({"role":"assistant","content":"partial"}), Value::Null),
                200,
                ModelErrorKind::InvalidResponse,
            ),
        ] {
            let (url, worker) = mock_json(body.to_string(), status);
            let error = ProductionModel::new(config(SdkProvider::MimoApi, url))
                .sample(request())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), kind);
            assert_eq!(
                error.facts(),
                (status != 200).then_some(crate::ModelFailureFacts::HttpStatus(status))
            );
            assert!(!format!("{error:?}").contains("sdk-fake-frozen-key"));
            worker.join().unwrap();
        }
    }

    #[tokio::test]
    async fn sdk_wire_http_facts_preserve_classification_and_do_not_expose_error_bodies() {
        for (status, kind, retryable) in [
            (402, ModelErrorKind::RequestRejected, false),
            (403, ModelErrorKind::Authentication, false),
            (421, ModelErrorKind::RequestRejected, false),
            (429, ModelErrorKind::RateLimited, true),
            (503, ModelErrorKind::Unavailable, true),
        ] {
            let (url, worker) =
                mock_json("<html>private SDK key and message</html>".into(), status);
            let error = ProductionModel::new(config(SdkProvider::MimoApi, url))
                .sample(request())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), kind);
            assert_eq!(error.is_retryable(), retryable);
            assert_eq!(
                error.facts(),
                Some(crate::ModelFailureFacts::HttpStatus(status))
            );
            assert!(!format!("{error:?}").contains("private SDK"));
            worker.join().unwrap();
        }
    }
}
use super::chat::{ProviderTurn, estimate_request_tokens, map_provider_turn, to_genai_request};
use super::{
    ConfiguredModel, ConfiguredModelConfig, Model, ModelAuth, ModelError, ModelErrorKind,
    ModelErrorReason, ModelProtocol, ModelRequest, ModelResponse, ModelSample, TokenUsage,
};
use genai::adapter::AdapterKind;
use genai::chat::{ChatOptions, ToolCall};
use genai::resolver::{AuthData, Endpoint};
use genai::{Client, ModelIden};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SdkProvider {
    DeepSeek,
    MimoApi,
    MimoTokenPlan,
}
impl SdkProvider {
    pub fn reasoning_dialect(self) -> crate::ReasoningDialect {
        match self {
            Self::DeepSeek => crate::ReasoningDialect::Deepseek,
            Self::MimoApi | Self::MimoTokenPlan => crate::ReasoningDialect::Mimo,
        }
    }

    pub fn endpoint(self) -> &'static str {
        match self {
            Self::DeepSeek => "https://api.deepseek.com/v1/",
            Self::MimoApi => "https://api.xiaomimimo.com/v1/",
            Self::MimoTokenPlan => "https://token-plan-cn.xiaomimimo.com/v1/",
        }
    }
    fn adapter(self) -> AdapterKind {
        match self {
            Self::DeepSeek => AdapterKind::DeepSeek,
            Self::MimoApi | Self::MimoTokenPlan => AdapterKind::Mimo,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SdkModelConfig {
    provider: SdkProvider,
    transport: ConfiguredModelConfig,
}
impl SdkModelConfig {
    pub fn new(
        provider: SdkProvider,
        transport: ConfiguredModelConfig,
    ) -> Result<Self, &'static str> {
        if transport.protocol != ModelProtocol::ChatCompletions {
            return Err("SDK only supports chat_completions");
        }
        if !matches!(transport.auth, ModelAuth::Bearer(_)) {
            return Err("SDK requires a Bearer key");
        }
        if transport.extra_body != json!({})
            && transport.extra_body != json!({"thinking":{"type":"disabled"}})
        {
            return Err("SDK only supports thinking.type=disabled");
        }
        let mut transport = transport;
        if transport.reasoning.dialect.is_none() {
            transport.reasoning.dialect = Some(provider.reasoning_dialect());
        }
        if transport.reasoning.dialect != Some(provider.reasoning_dialect()) {
            return Err("SDK reasoning dialect mismatch");
        }
        transport.reasoning.validate()?;
        Ok(Self {
            provider,
            transport,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProductionModelConfig {
    Custom(ConfiguredModelConfig),
    Sdk(SdkModelConfig),
}
impl ProductionModelConfig {
    pub fn catalog_target(&self) -> (&str, &ModelAuth) {
        let transport = match self {
            Self::Custom(config) => config,
            Self::Sdk(config) => &config.transport,
        };
        (&transport.base_url, &transport.auth)
    }
    pub fn validate_history(
        &self,
        history: &[crate::HistoryEntry],
        has_tools: bool,
    ) -> Result<(), ModelError> {
        match self {
            Self::Custom(config) => config.reasoning.validate_history(history, has_tools),
            Self::Sdk(config) => config
                .transport
                .reasoning
                .validate_history(history, has_tools),
        }
    }

    pub fn model_name(&self) -> &str {
        match self {
            Self::Custom(config) => config.model_name(),
            Self::Sdk(config) => config.transport.model_name(),
        }
    }
    pub fn protocol(&self) -> ModelProtocol {
        match self {
            Self::Custom(config) => config.protocol(),
            Self::Sdk(_) => ModelProtocol::ChatCompletions,
        }
    }
}
pub enum ProductionModel {
    Custom(ConfiguredModel),
    Sdk(SdkModel),
}
impl ProductionModel {
    pub fn new(config: ProductionModelConfig) -> Self {
        match config {
            ProductionModelConfig::Custom(config) => Self::Custom(ConfiguredModel::new(config)),
            ProductionModelConfig::Sdk(config) => Self::Sdk(SdkModel::new(config)),
        }
    }
}
impl Model for ProductionModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.sample_with_usage(request)
            .await
            .map(|sample| sample.into_parts().0)
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        match self {
            Self::Custom(model) => model.sample_with_usage(request).await,
            Self::Sdk(model) => model.sample_with_usage(request).await,
        }
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        Some(estimate_request_tokens(request))
    }
}
pub struct SdkModel {
    client: Client,
    target: ModelIden,
    reasoning: super::ReasoningOptions,
}
impl SdkModel {
    fn new(config: SdkModelConfig) -> Self {
        let transport = config.transport;
        let endpoint = transport.base_url.clone();
        let key = match transport.auth {
            ModelAuth::Bearer(key) => key,
            _ => unreachable!("validated SDK auth"),
        };
        let url = reqwest::Url::parse(&endpoint).expect("validated SDK URL");
        let mut http = reqwest::Client::builder()
            .connect_timeout(transport.connect_timeout)
            .read_timeout(transport.read_timeout);
        if matches!(
            url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
        ) {
            http = http.no_proxy();
        }
        let adapter = config.provider.adapter();
        let mut extra = json!({});
        transport.reasoning.apply_body(&mut extra);
        let client = Client::builder()
            .with_reqwest(http.build().expect("SDK HTTP client"))
            .with_adapter_kind(adapter)
            .with_auth_resolver_fn(move |_| Ok(Some(AuthData::from_single(key.clone()))))
            .with_service_target_resolver_fn(move |mut target: genai::ServiceTarget| {
                target.endpoint = Endpoint::from_owned(endpoint.clone());
                Ok(target)
            })
            .with_chat_options(
                ChatOptions::default()
                    .with_capture_raw_body(true)
                    .with_max_tokens(transport.max_output_tokens)
                    .with_extra_body(extra),
            )
            .build();
        Self {
            client,
            target: ModelIden::new(adapter, transport.model_name),
            reasoning: transport.reasoning,
        }
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        // Current UI does not stream answer text. Complete SDK responses avoid the
        // 0.6.5 streamer's lossy non-terminal multi-tool delta aggregation.
        self.reasoning
            .validate_history(request.history(), !request.tools().is_empty())?;
        let requested_tools = !request.tools().is_empty();
        let response = self
            .client
            .exec_chat(self.target.clone(), to_genai_request(&request)?, None)
            .await
            .map_err(sdk_error)?;
        let body = response
            .captured_raw_body
            .as_ref()
            .ok_or_else(|| invalid("SDK response lacks captured body"))?;
        let turn = complete_turn(body, self.reasoning.dialect.expect("SDK dialect"))?;
        self.reasoning.validate_received(
            &turn.assistant_state,
            requested_tools,
            !turn.tool_calls.is_empty(),
        )?;
        let usage = response
            .usage
            .prompt_tokens
            .and_then(|tokens| u64::try_from(tokens).ok())
            .map(|input| {
                TokenUsage::new(
                    input,
                    response
                        .usage
                        .completion_tokens
                        .and_then(|tokens| u64::try_from(tokens).ok())
                        .unwrap_or(0),
                )
            });
        map_provider_turn(turn).map(|response| ModelSample::new(response, usage))
    }
}
fn invalid(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        message,
    )
}
fn complete_turn(
    body: &Value,
    dialect: crate::ReasoningDialect,
) -> Result<ProviderTurn, ModelError> {
    let choices = body["choices"]
        .as_array()
        .filter(|choices| choices.len() == 1)
        .ok_or_else(|| invalid("SDK requires exactly one complete choice"))?;
    let choice = &choices[0];
    if !matches!(
        choice["finish_reason"].as_str(),
        Some("stop" | "tool_calls")
    ) {
        return Err(ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MissingTerminalEvent,
            "SDK response has no supported successful terminal reason",
        ));
    }
    let message = choice["message"]
        .as_object()
        .ok_or_else(|| invalid("SDK lacks assistant message"))?;
    if message.get("role").and_then(Value::as_str) != Some("assistant") {
        return Err(invalid("SDK response role is not assistant"));
    }
    for field in [
        "reasoning",
        "refusal",
        "thought_signature",
        "thought_signatures",
    ] {
        if message
            .get(field)
            .is_some_and(|value| !value.is_null() && value != "" && value != &json!([]))
        {
            return Err(invalid("SDK reasoning/refusal state is unsupported"));
        }
    }
    let text = match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid("SDK content is not text")),
    };
    let mut tool_calls = Vec::new();
    if let Some(calls) = message.get("tool_calls").filter(|value| !value.is_null()) {
        for call in calls
            .as_array()
            .ok_or_else(|| invalid("SDK tool_calls is not an array"))?
        {
            if call["type"] != "function" {
                return Err(invalid("SDK unknown tool type"));
            }
            let id = call["id"]
                .as_str()
                .ok_or_else(|| invalid("SDK tool lacks identity"))?;
            let name = call["function"]["name"]
                .as_str()
                .ok_or_else(|| invalid("SDK tool lacks function name"))?;
            let arguments = call["function"]["arguments"]
                .as_str()
                .ok_or_else(|| invalid("SDK tool arguments are not encoded JSON"))?;
            tool_calls.push(ToolCall {
                call_id: id.to_owned(),
                fn_name: name.to_owned(),
                fn_arguments: Value::String(arguments.to_owned()),
                thought_signatures: None,
            });
        }
    }
    if (choice["finish_reason"] == "tool_calls") == tool_calls.is_empty() {
        return Err(invalid("SDK terminal reason disagrees with tool batch"));
    }
    if message
        .get("function_call")
        .is_some_and(|value| !value.is_null())
    {
        return Err(invalid("SDK legacy function_call is unsupported"));
    }
    let reasoning = match message.get("reasoning_content") {
        None | Some(Value::Null) => None,
        Some(Value::String(content)) => Some(crate::ReasoningState {
            dialect,
            content: content.clone(),
        }),
        _ => return Err(invalid("SDK reasoning_content is not plaintext")),
    };
    let assistant_text = (!tool_calls.is_empty() && !text.is_empty()).then(|| text.clone());
    Ok(ProviderTurn {
        text,
        tool_calls,
        assistant_state: crate::AssistantState {
            reasoning,
            text: assistant_text,
        },
    })
}
fn sdk_error(error: genai::Error) -> ModelError {
    let facts = match &error {
        genai::Error::HttpError { status, .. } => {
            Some(super::ModelFailureFacts::HttpStatus(status.as_u16()))
        }
        genai::Error::WebModelCall { webc_error, .. }
        | genai::Error::WebAdapterCall { webc_error, .. } => match webc_error {
            genai::webc::Error::ResponseFailedStatus { status, .. } => {
                Some(super::ModelFailureFacts::HttpStatus(status.as_u16()))
            }
            genai::webc::Error::Reqwest(error) => Some(super::ModelFailureFacts::Transport(
                super::ModelTransportKind::from_reqwest(error),
            )),
            _ => None,
        },
        _ => None,
    };
    let (kind, retry) = match error {
        genai::Error::HttpError { status, .. } => match status.as_u16() {
            401 | 403 => (ModelErrorKind::Authentication, false),
            429 => (ModelErrorKind::RateLimited, true),
            400..=499 => (ModelErrorKind::RequestRejected, false),
            _ => (ModelErrorKind::Unavailable, true),
        },
        genai::Error::RequiresApiKey { .. }
        | genai::Error::NoAuthData { .. }
        | genai::Error::NoAuthResolver { .. } => (ModelErrorKind::Authentication, false),
        genai::Error::WebModelCall { webc_error, .. }
        | genai::Error::WebAdapterCall { webc_error, .. } => match webc_error {
            genai::webc::Error::ResponseFailedStatus { status, .. } => match status.as_u16() {
                401 | 403 => (ModelErrorKind::Authentication, false),
                429 => (ModelErrorKind::RateLimited, true),
                400..=499 => (ModelErrorKind::RequestRejected, false),
                _ => (ModelErrorKind::Unavailable, true),
            },
            genai::webc::Error::Reqwest(error) => (
                if error.is_timeout() {
                    ModelErrorKind::DeadlineExceeded
                } else {
                    ModelErrorKind::Unavailable
                },
                true,
            ),
            _ => (ModelErrorKind::InvalidResponse, false),
        },
        _ => (ModelErrorKind::InvalidResponse, false),
    };
    let result = if retry {
        ModelError::transient(kind, "SDK provider request failed")
    } else {
        ModelError::new(kind, "SDK provider request failed")
    };
    match facts {
        Some(facts) => result.with_facts(facts),
        None => result,
    }
}
