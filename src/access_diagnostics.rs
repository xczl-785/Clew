//! Application-owned explanations from bounded facts and explicit access context.
use crate::app_config::{ResolvedModel, ServiceBackend};
use clew::{
    GeminiFailureReason, ModelErrorKind, ModelFailureFacts, ModelTransportKind, VertexAdcError,
};

/// Bounded application feedback. Desktop receives only this fixed code, never
/// the localized message or any remote error payload. TUI keeps its rich text.
#[derive(Clone, Debug)]
pub(crate) struct RequestFailure {
    pub text: clew::i18n::Text,
    pub code: &'static str,
}
impl RequestFailure {
    pub fn new(text: impl Into<clew::i18n::Text>, code: &'static str) -> Self {
        Self {
            text: text.into(),
            code,
        }
    }
    pub fn model(
        text: impl Into<clew::i18n::Text>,
        kind: ModelErrorKind,
        facts: Option<ModelFailureFacts>,
    ) -> Self {
        let code = match facts {
            Some(ModelFailureFacts::VertexAdc(reason)) => reason.code(),
            Some(ModelFailureFacts::Gemini { reason, .. }) => {
                google_failure_code(reason).unwrap_or("model_access_failed")
            }
            Some(ModelFailureFacts::HttpStatus(400 | 422)) => "model_access_request_rejected",
            Some(ModelFailureFacts::HttpStatus(401)) => "model_access_http_401",
            Some(ModelFailureFacts::HttpStatus(402)) => "model_access_http_402",
            Some(ModelFailureFacts::HttpStatus(403)) => "model_access_http_403",
            Some(ModelFailureFacts::HttpStatus(404)) => "model_access_http_404",
            Some(ModelFailureFacts::HttpStatus(429)) => "model_access_http_429",
            Some(ModelFailureFacts::HttpStatus(307)) => "model_access_http_307",
            Some(ModelFailureFacts::HttpStatus(500..=599)) => "model_access_server",
            Some(ModelFailureFacts::Transport(ModelTransportKind::Timeout)) => {
                "model_access_timeout"
            }
            Some(ModelFailureFacts::Transport(ModelTransportKind::ProxyConfiguration)) => {
                "model_access_proxy_config"
            }
            Some(ModelFailureFacts::Transport(ModelTransportKind::ProxyAutomaticUnsupported)) => {
                "model_access_proxy_automatic"
            }
            Some(ModelFailureFacts::Transport(ModelTransportKind::ProxyUnavailable)) => {
                "model_access_proxy_failed"
            }
            Some(ModelFailureFacts::Transport(_)) => "model_access_network",
            _ => match kind {
                ModelErrorKind::Authentication => "model_access_authentication",
                ModelErrorKind::RateLimited => "model_access_rate_limited",
                ModelErrorKind::RequestRejected => "model_access_request_rejected",
                ModelErrorKind::LocalRejected => "local_rejected",
                ModelErrorKind::InvalidResponse => "model_access_invalid_response",
                ModelErrorKind::DeadlineExceeded => "model_access_timeout",
                ModelErrorKind::Unavailable => "model_access_unavailable",
            },
        };
        Self::new(text, code)
    }
}
impl From<clew::i18n::Text> for RequestFailure {
    fn from(text: clew::i18n::Text) -> Self {
        Self::new(text, "model_access_failed")
    }
}
impl From<clew::i18n::Message> for RequestFailure {
    fn from(text: clew::i18n::Message) -> Self {
        Self::new(text, "model_access_failed")
    }
}
impl std::ops::Deref for RequestFailure {
    type Target = clew::i18n::Text;
    fn deref(&self) -> &Self::Target {
        &self.text
    }
}

// Only the verified service scope is retained; raw endpoints never enter diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AccessContext {
    #[default]
    Generic,
    Openai,
    Siwc,
    Deepseek,
    MimoApi,
    MimoTokenPlan,
    OpenCodeGo,
    Kimi,
    Glm,
    MiniMax,
}

impl AccessContext {
    pub(crate) fn new(backend: ServiceBackend, endpoint: &str) -> Self {
        if backend == ServiceBackend::ChatgptSiwc {
            return Self::Siwc;
        }
        let Some(provider) = backend.provider() else {
            return Self::Generic;
        };
        if !provider.matches_official_endpoint(endpoint) {
            return Self::Generic;
        }
        match backend {
            ServiceBackend::OpenaiSdk => Self::Openai,
            ServiceBackend::DeepseekSdk => Self::Deepseek,
            ServiceBackend::MimoApiSdk => Self::MimoApi,
            ServiceBackend::MimoTokenPlanSdk => Self::MimoTokenPlan,
            ServiceBackend::OpencodeGo => Self::OpenCodeGo,
            ServiceBackend::KimiSdk => Self::Kimi,
            ServiceBackend::GlmSdk => Self::Glm,
            ServiceBackend::MinimaxSdk => Self::MiniMax,
            ServiceBackend::Custom
            | ServiceBackend::AnthropicSdk
            | ServiceBackend::GeminiDeveloper
            | ServiceBackend::GoogleVertex => Self::Generic,
            ServiceBackend::ChatgptSiwc => Self::Siwc,
        }
    }
    pub(crate) fn from_model(model: &ResolvedModel) -> Self {
        Self::new(model.backend(), model.endpoint())
    }
}

pub(crate) fn google_failure_code(reason: GeminiFailureReason) -> Option<&'static str> {
    use GeminiFailureReason::*;
    Some(match reason {
        InvalidCredential => "google_authentication",
        CredentialPermission => "google_permission",
        ApiDisabled => "google_api_disabled",
        ProjectOrBilling => "google_project_or_billing",
        ModelOrLocation => "google_model_or_location",
        RateLimited => "google_rate_limited",
        InvalidRequest => "google_invalid_request",
        Blocked => "google_blocked",
        Incomplete => "google_incomplete",
        Unknown => return None,
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Generation,
    DraftProbe,
    Catalog,
}

impl Operation {
    fn name(self) -> clew::i18n::Message {
        use clew::i18n::messages;
        match self {
            Self::Generation => messages::diagnostics_operation_generation(),
            Self::DraftProbe => messages::diagnostics_operation_probe(),
            Self::Catalog => messages::diagnostics_operation_catalog(),
        }
    }
}

pub(crate) fn failure_message(
    kind: ModelErrorKind,
    facts: Option<ModelFailureFacts>,
    context: AccessContext,
    operation: Operation,
) -> clew::i18n::Message {
    use clew::i18n::messages;
    let operation_name = operation.name();
    let explanation = match facts {
        Some(ModelFailureFacts::SiwcAuthorizationHttpStatus(status)) => {
            messages::diagnostics_authorization_http(u64::from(status))
        }
        Some(ModelFailureFacts::SiwcUsageLimitExceeded) => messages::diagnostics_usage_limit(),
        Some(ModelFailureFacts::SiwcUsageUnavailable) => messages::diagnostics_usage_unavailable(),
        Some(ModelFailureFacts::SiwcServiceError) => messages::diagnostics_service_error(),
        Some(ModelFailureFacts::VertexAdc(reason)) => match reason {
            VertexAdcError::SourceUnavailable => messages::diagnostics_vertex_adc_missing(),
            VertexAdcError::InvalidSource | VertexAdcError::UnsupportedSource => {
                messages::diagnostics_vertex_adc_invalid()
            }
            VertexAdcError::TokenUnavailable => messages::diagnostics_vertex_adc_token(),
            VertexAdcError::TokenTemporarilyUnavailable => messages::diagnostics_vertex_adc_retry(),
            VertexAdcError::InvalidHeaders | VertexAdcError::LeaseUnavailable => {
                messages::diagnostics_invalid_response()
            }
            VertexAdcError::HostTransport { .. } => messages::diagnostics_transport(),
        },
        Some(ModelFailureFacts::Gemini { status, reason }) => {
            use GeminiFailureReason::*;
            let explanation = match reason {
                InvalidCredential => messages::diagnostics_google_auth(),
                CredentialPermission => messages::diagnostics_google_permission(),
                ApiDisabled => messages::diagnostics_google_api_disabled(),
                ProjectOrBilling => messages::diagnostics_google_project(),
                ModelOrLocation => messages::diagnostics_google_model(),
                RateLimited => messages::diagnostics_rate(),
                InvalidRequest => messages::diagnostics_google_request(),
                Blocked => messages::diagnostics_google_blocked(),
                Incomplete => messages::diagnostics_google_incomplete(),
                Unknown => messages::diagnostics_status(),
            };
            match status {
                Some(status) => messages::diagnostics_http(explanation, u64::from(status)),
                None => explanation,
            }
        }
        Some(ModelFailureFacts::HttpStatus(status)) => {
            let reason = match (context, status) {
                (AccessContext::Siwc, 401) => messages::diagnostics_siwc_auth(),
                (AccessContext::Siwc, 403) => messages::diagnostics_siwc_permission(),
                (AccessContext::Siwc, 429) => messages::diagnostics_siwc_rate(),
                (
                    AccessContext::Deepseek | AccessContext::MimoApi | AccessContext::MimoTokenPlan,
                    402,
                ) => messages::diagnostics_balance(),
                (AccessContext::MimoApi | AccessContext::MimoTokenPlan, 401) => {
                    messages::diagnostics_mimo_auth()
                }
                (AccessContext::MimoTokenPlan, 429) => messages::diagnostics_mimo_rate(),
                (AccessContext::MimoApi | AccessContext::MimoTokenPlan, 421) => {
                    messages::diagnostics_moderation()
                }
                (_, 401) => messages::diagnostics_authentication(),
                (_, 403) => messages::diagnostics_forbidden(),
                (_, 404) if matches!(operation, Operation::Catalog) => {
                    messages::diagnostics_catalog_missing()
                }
                (_, 404) => messages::diagnostics_resource_missing(),
                (_, 429) => messages::diagnostics_rate(),
                (_, 400 | 422) => messages::diagnostics_rejected(),
                (_, 500..=599) => messages::diagnostics_server(),
                _ => messages::diagnostics_status(),
            };
            messages::diagnostics_http(reason, u64::from(status))
        }
        Some(ModelFailureFacts::Transport(transport)) => match transport {
            ModelTransportKind::Timeout => messages::diagnostics_timeout(),
            ModelTransportKind::Connection => messages::diagnostics_connection(),
            ModelTransportKind::ProxyConfiguration => messages::diagnostics_proxy_config(),
            ModelTransportKind::ProxyAutomaticUnsupported => {
                messages::diagnostics_proxy_automatic()
            }
            ModelTransportKind::ProxyUnavailable => messages::diagnostics_proxy_failed(),
            ModelTransportKind::Request => messages::diagnostics_transport_request(),
            ModelTransportKind::Other => messages::diagnostics_transport(),
        },
        None if context == AccessContext::Siwc && kind == ModelErrorKind::Authentication => {
            messages::diagnostics_siwc_signin()
        }
        None => match kind {
            ModelErrorKind::Authentication => messages::diagnostics_authentication(),
            ModelErrorKind::RateLimited => messages::diagnostics_rate(),
            ModelErrorKind::RequestRejected => messages::diagnostics_request_rejected(),
            ModelErrorKind::LocalRejected => messages::diagnostics_local_rejected(),
            ModelErrorKind::Unavailable => messages::diagnostics_unavailable(),
            ModelErrorKind::InvalidResponse => messages::diagnostics_invalid_response(),
            ModelErrorKind::DeadlineExceeded => messages::diagnostics_deadline(),
        },
    };
    messages::diagnostics_failed(operation_name, explanation)
}

pub(crate) fn failure_message_with_reason(
    kind: ModelErrorKind,
    reason: Option<clew::ModelErrorReason>,
    facts: Option<ModelFailureFacts>,
    context: AccessContext,
    operation: Operation,
) -> clew::i18n::Message {
    use clew::ModelErrorReason::*;
    use clew::i18n::messages;
    // Service-specific facts already have localized repair guidance.
    if !matches!(facts, None | Some(ModelFailureFacts::HttpStatus(_))) {
        return failure_message(kind, facts, context, operation);
    }
    let explanation = match reason {
        Some(EmptyResponse) => messages::diagnostics_empty_response(),
        Some(MissingTerminalEvent) => messages::diagnostics_missing_terminal_event(),
        Some(IncompleteToolIdentity) => messages::diagnostics_incomplete_tool_identity(),
        Some(MalformedToolArguments) => messages::diagnostics_malformed_tool_arguments(),
        Some(DuplicateToolCallId) => messages::diagnostics_duplicate_tool_call_id(),
        Some(ProviderResponseParse) => messages::diagnostics_provider_response_parse(),
        Some(OutputLimitReached) => messages::diagnostics_output_limit_reached(),
        Some(ContextWindowExceeded) => messages::diagnostics_context_window_exceeded(),
        Some(ModelRefusal) => messages::diagnostics_model_refusal(),
        Some(ProviderPaused) => messages::diagnostics_provider_paused(),
        Some(MalformedFunctionCall) => messages::diagnostics_malformed_function_call(),
        Some(HistoryProjectionInvalid) => messages::diagnostics_history_projection_invalid(),
        Some(ResponsesStreamRateLimit) => messages::diagnostics_stream_rate_limited(),
        Some(ProviderQuotaExhausted) => messages::diagnostics_quota_exhausted(),
        Some(ResponsesServiceFailure) if kind != ModelErrorKind::Authentication => {
            messages::diagnostics_service_error()
        }
        Some(UnsupportedReasoningEffort) => messages::diagnostics_reasoning_effort(),
        Some(UnsupportedUserImages) => messages::diagnostics_images_unsupported(),
        _ => return failure_message(kind, facts, context, operation),
    };
    let explanation = match facts {
        Some(ModelFailureFacts::HttpStatus(status)) => {
            messages::diagnostics_http(explanation, u64::from(status))
        }
        _ => explanation,
    };
    messages::diagnostics_failed(operation.name(), explanation)
}

#[cfg(test)]
pub(crate) fn format_failure(
    kind: ModelErrorKind,
    facts: Option<ModelFailureFacts>,
    context: AccessContext,
    operation: Operation,
) -> String {
    clew::i18n::LocaleSnapshot::new("zh-Hans")
        .expect("bundled locale")
        .format(&failure_message(kind, facts, context, operation))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxy_diagnostics_distinguish_configuration_automatic_and_connection() {
        let cases = [
            (
                ModelTransportKind::ProxyConfiguration,
                "model_access_proxy_config",
            ),
            (
                ModelTransportKind::ProxyAutomaticUnsupported,
                "model_access_proxy_automatic",
            ),
            (
                ModelTransportKind::ProxyUnavailable,
                "model_access_proxy_failed",
            ),
        ];
        for language in ["zh-Hans", "zh-Hant", "en"] {
            let locale = clew::i18n::LocaleSnapshot::new(language).unwrap();
            for operation in [
                Operation::Generation,
                Operation::DraftProbe,
                Operation::Catalog,
            ] {
                let mut seen = std::collections::BTreeSet::new();
                for (transport, code) in cases {
                    let facts = Some(ModelFailureFacts::Transport(transport));
                    let message = failure_message(
                        ModelErrorKind::Unavailable,
                        facts,
                        AccessContext::Generic,
                        operation,
                    );
                    assert_eq!(
                        RequestFailure::model(message.clone(), ModelErrorKind::Unavailable, facts)
                            .code,
                        code
                    );
                    let rendered = locale.format(&message);
                    assert!(seen.insert(rendered.clone()), "{rendered}");
                    assert!(
                        rendered.to_lowercase().contains(if language == "en" {
                            "proxy"
                        } else {
                            "代理"
                        }),
                        "{rendered}"
                    );
                }
            }
        }
    }

    #[test]
    fn invalid_response_reasons_are_distinct_in_each_locale() {
        use clew::ModelErrorReason::*;
        for locale in ["zh-Hans", "zh-Hant", "en"] {
            let locale = clew::i18n::LocaleSnapshot::new(locale).unwrap();
            let mut seen = std::collections::BTreeSet::new();
            for reason in [
                None,
                Some(EmptyResponse),
                Some(MissingTerminalEvent),
                Some(IncompleteToolIdentity),
                Some(MalformedToolArguments),
                Some(DuplicateToolCallId),
                Some(ProviderResponseParse),
                Some(OutputLimitReached),
                Some(ContextWindowExceeded),
                Some(ModelRefusal),
                Some(ProviderPaused),
                Some(MalformedFunctionCall),
                Some(HistoryProjectionInvalid),
                Some(ResponsesStreamRateLimit),
                Some(ProviderQuotaExhausted),
                Some(ResponsesServiceFailure),
            ] {
                let message = failure_message_with_reason(
                    ModelErrorKind::InvalidResponse,
                    reason,
                    None,
                    AccessContext::Generic,
                    Operation::Generation,
                );
                let rendered = locale.format(&message);
                assert!(seen.insert(rendered.clone()), "{rendered}");
            }
        }
    }

    #[test]
    fn rejected_reasoning_has_actionable_localized_message_and_keeps_http_status() {
        let message = failure_message_with_reason(
            ModelErrorKind::RequestRejected,
            Some(clew::ModelErrorReason::UnsupportedReasoningEffort),
            Some(ModelFailureFacts::HttpStatus(400)),
            AccessContext::Openai,
            Operation::Generation,
        );
        for (language, expected) in [
            ("zh-Hans", "思考参数"),
            ("zh-Hant", "思考參數"),
            ("en", "reasoning parameter"),
        ] {
            let rendered = clew::i18n::LocaleSnapshot::new(language)
                .unwrap()
                .format(&message);
            assert!(rendered.contains("HTTP 400"), "{rendered}");
            assert!(rendered.contains(expected), "{rendered}");
            assert!(rendered.contains("/models"), "{rendered}");
        }
    }
    #[test]
    fn service_error_is_presented_without_protocol_or_network_blame() {
        let message = failure_message(
            ModelErrorKind::Unavailable,
            Some(ModelFailureFacts::SiwcServiceError),
            AccessContext::Siwc,
            Operation::Generation,
        );
        for (language, text) in [
            ("zh-Hans", "模型服务返回错误"),
            ("zh-Hant", "模型服務回傳錯誤"),
            ("en", "model service returned an unclassified error"),
        ] {
            let rendered = clew::i18n::LocaleSnapshot::new(language)
                .unwrap()
                .format(&message);
            assert!(rendered.contains(text), "{rendered}");
            assert!(!rendered.contains("响应不符合当前协议"));
        }
    }
    #[test]
    fn one_bounded_failure_can_be_presented_again_after_language_switch() {
        let failure = failure_message(
            ModelErrorKind::RequestRejected,
            Some(ModelFailureFacts::HttpStatus(404)),
            AccessContext::Generic,
            Operation::Catalog,
        );
        let english = clew::i18n::LocaleSnapshot::new("en")
            .unwrap()
            .format(&failure);
        let traditional = clew::i18n::LocaleSnapshot::new("zh-Hant")
            .unwrap()
            .format(&failure);
        assert!(english.contains("HTTP 404"));
        assert!(english.contains("does not establish that generation is unavailable"));
        assert!(traditional.contains("HTTP 404"));
        assert!(traditional.contains("不證明生成介面無法使用"));
        assert!(!english.contains("模型"));
        assert_eq!(failure.key(), "diagnostics-failed");
    }
    fn http(context: AccessContext, status: u16) -> String {
        format_failure(
            ModelErrorKind::RequestRejected,
            Some(ModelFailureFacts::HttpStatus(status)),
            context,
            Operation::Generation,
        )
    }
    #[test]
    fn official_service_interpretation_preserves_ambiguity() {
        assert!(http(AccessContext::Deepseek, 402).contains("余额"));
        assert!(http(AccessContext::MimoApi, 401).contains("配对"));
        assert!(http(AccessContext::MimoApi, 403).contains("不能据此确定密钥错误"));
        assert!(http(AccessContext::MimoTokenPlan, 429).contains("频率限制或套餐限额"));
        assert!(http(AccessContext::Generic, 404).contains("不能据此确定模型不存在"));
        assert!(!http(AccessContext::Generic, 402).contains("余额"));
    }
    #[test]
    fn only_confirmed_sdk_endpoint_gets_official_scope() {
        let backend = ServiceBackend::DeepseekSdk;
        for url in [
            "https://api.deepseek.com",
            "https://api.deepseek.com/",
            "https://api.deepseek.com/v1",
            "https://api.deepseek.com/v1/",
            "https://api.deepseek.com:443/",
        ] {
            assert_eq!(AccessContext::new(backend, url), AccessContext::Deepseek);
        }
        for url in [
            "http://api.deepseek.com/v1/",
            "https://proxy.invalid/v1",
            "https://api.deepseek.com/v1?key=secret",
            "https://user:secret@api.deepseek.com/v1",
            "https://api.deepseek.com/other",
            "https://api.deepseek.com:444/",
            "https://api.deepseek.com/?key=secret",
            "https://api.deepseek.com/#fragment",
            "https://api.deepseek.com/responses",
            "https://api.deepseek.com//",
        ] {
            assert_eq!(AccessContext::new(backend, url), AccessContext::Generic);
        }
        assert_eq!(
            AccessContext::new(ServiceBackend::Custom, "https://api.deepseek.com/v1"),
            AccessContext::Generic
        );
    }
    #[test]
    fn catalog_missing_route_is_not_generation_failure() {
        let rendered = format_failure(
            ModelErrorKind::RequestRejected,
            Some(ModelFailureFacts::HttpStatus(404)),
            AccessContext::Generic,
            Operation::Catalog,
        );
        assert!(rendered.contains("不证明生成接口不可用"));
        assert!(!rendered.contains("F5"));
    }
}
