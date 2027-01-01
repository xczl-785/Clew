//! Connection facts for the fixed SDK routes. Native Anthropic does not use the compatibility codec. An endpoint and its
//! adapter policy are distinct from per-model discovery and user preferences.
use super::{ConfiguredModelConfig, ModelProtocol, ReasoningPolicy};
use crate::ReasoningDialect;
use ModelProtocol::{AnthropicMessages, ChatCompletions, Responses};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum SdkProvider {
    OpenAI,
    DeepSeek,
    MimoApi,
    MimoTokenPlan,
    OpenCodeGo,
    Kimi,
    Glm,
    MiniMax,
    Anthropic,
}

#[derive(Clone, Copy)]
enum ModelSet {
    None,
    All,
    Exact(&'static [&'static str]),
}

impl ModelSet {
    fn contains(self, model: &str) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Exact(ids) => ids.contains(&model),
        }
    }
}

#[derive(Clone, Copy)]
enum Effort {
    Adapter,
    Toggle,
    Levels(&'static [&'static str], ModelSet),
}

impl Effort {
    fn admits(self, model: &str, effort: &str) -> bool {
        match self {
            Self::Adapter => true,
            Self::Toggle => false,
            Self::Levels(levels, excluded) => !excluded.contains(model) && levels.contains(&effort),
        }
    }
}

struct ProviderSpec {
    endpoint: &'static str,
    // Overrides keep the known compatibility default; official destinations
    // may promote an exact dual-protocol model using reviewed wire evidence.
    compatibility_default: ModelProtocol,
    priority: &'static [ModelProtocol],
    // Exact entries are already reviewed per-SDK model protocol facts; the
    // generic models.dev text/modality catalog does not negotiate wire protocols.
    responses_models: ModelSet,
    responses_path: &'static str,
    responses_origin_at_root: Option<&'static str>,
    chat_reasoning: Option<ReasoningDialect>,
    chat_effort: Effort,
    responses_effort: Effort,
    thinking_required: ModelSet,
    legacy_thinking_option: bool,
    canonical_backend: &'static str,
    replay_tag: Option<&'static str>,
}

const RESPONSES_ONLY: &[ModelProtocol] = &[Responses];
const CHAT_ONLY: &[ModelProtocol] = &[ChatCompletions];
const PREFER_RESPONSES: &[ModelProtocol] = &[Responses, ChatCompletions];
const STANDARD_LEVELS: Effort = Effort::Levels(&["low", "high", "max"], ModelSet::None);
const MIMO_RESPONSES: ModelSet = ModelSet::Exact(&[
    "mimo-v2.6-flash",
    "mimo-v2.6-pro",
    "mimo-v2.6-pro-ultraspeed",
]);
const STANDARD_RESPONSES: ProviderSpec = ProviderSpec {
    endpoint: "",
    compatibility_default: Responses,
    priority: RESPONSES_ONLY,
    responses_models: ModelSet::All,
    responses_path: "responses",
    responses_origin_at_root: None,
    chat_reasoning: None,
    chat_effort: Effort::Adapter,
    responses_effort: Effort::Adapter,
    thinking_required: ModelSet::None,
    legacy_thinking_option: false,
    canonical_backend: "",
    replay_tag: None,
};
const STANDARD_CHAT: ProviderSpec = ProviderSpec {
    compatibility_default: ChatCompletions,
    priority: CHAT_ONLY,
    responses_models: ModelSet::None,
    ..STANDARD_RESPONSES
};
const MIMO: ProviderSpec = ProviderSpec {
    priority: PREFER_RESPONSES,
    responses_models: MIMO_RESPONSES,
    chat_reasoning: Some(ReasoningDialect::Mimo),
    chat_effort: Effort::Toggle,
    responses_effort: Effort::Toggle,
    legacy_thinking_option: true,
    ..STANDARD_CHAT
};
static SPECS: [ProviderSpec; 9] = [
    ProviderSpec {
        endpoint: "https://api.openai.com/v1/",
        canonical_backend: "openai",
        ..STANDARD_RESPONSES
    },
    ProviderSpec {
        endpoint: "https://api.deepseek.com/v1/",
        canonical_backend: "deepseek",
        priority: PREFER_RESPONSES,
        responses_models: ModelSet::Exact(&["deepseek-flash", "deepseek-v4-pro"]),
        responses_origin_at_root: Some("https://api.deepseek.com/"),
        chat_reasoning: Some(ReasoningDialect::Deepseek),
        responses_effort: STANDARD_LEVELS,
        legacy_thinking_option: true,
        ..STANDARD_CHAT
    },
    ProviderSpec {
        endpoint: "https://api.xiaomimimo.com/v1/",
        canonical_backend: "mimo-api",
        replay_tag: Some("mimo-api"),
        ..MIMO
    },
    ProviderSpec {
        endpoint: "https://token-plan-cn.xiaomimimo.com/v1/",
        canonical_backend: "mimo-token-plan",
        replay_tag: Some("mimo-token-plan"),
        ..MIMO
    },
    ProviderSpec {
        endpoint: "https://opencode.ai/inference/go/",
        canonical_backend: "opencode-go",
        replay_tag: Some("opencode-go"),
        responses_path: "openai/v1/responses",
        ..STANDARD_RESPONSES
    },
    ProviderSpec {
        endpoint: "https://api.moonshot.ai/v1/",
        canonical_backend: "kimi",
        replay_tag: Some("kimi"),
        responses_models: ModelSet::Exact(&["kimi-k3.1-pro", "kimi-k3.1-pro-highspeed", "kimi-k3"]),
        responses_effort: STANDARD_LEVELS,
        thinking_required: ModelSet::All,
        ..STANDARD_RESPONSES
    },
    ProviderSpec {
        endpoint: "https://open.bigmodel.cn/api/paas/v4/",
        canonical_backend: "glm",
        chat_reasoning: Some(ReasoningDialect::Glm),
        chat_effort: STANDARD_LEVELS,
        thinking_required: ModelSet::Exact(&["glm-5.3", "glm-5.3-flash", "glm-5.3-flashx"]),
        ..STANDARD_CHAT
    },
    ProviderSpec {
        endpoint: "https://api.minimax.cn/v1/",
        canonical_backend: "minimax",
        chat_reasoning: Some(ReasoningDialect::Minimax),
        chat_effort: Effort::Levels(
            &["low", "medium", "high", "xhigh", "max"],
            ModelSet::Exact(&["MiniMax-M3"]),
        ),
        thinking_required: ModelSet::Exact(&["MiniMax-M3.1-Flash"]),
        ..STANDARD_CHAT
    },
    ProviderSpec {
        endpoint: super::anthropic::BASE,
        compatibility_default: AnthropicMessages,
        priority: &[AnthropicMessages],
        canonical_backend: "anthropic",
        ..STANDARD_CHAT
    },
];

impl SdkProvider {
    fn spec(self) -> &'static ProviderSpec {
        &SPECS[self as usize]
    }

    pub fn recommended_protocol(self, model: &str) -> ModelProtocol {
        self.protocol_priority()
            .iter()
            .copied()
            .find(|protocol| {
                self.supports_protocol(model, *protocol)
                    && (*protocol != Responses || self.spec().responses_models.contains(model))
            })
            .unwrap_or_else(|| self.protocol())
    }

    pub fn protocol_priority(self) -> &'static [ModelProtocol] {
        self.spec().priority
    }

    pub fn supports_protocol(self, model: &str, protocol: ModelProtocol) -> bool {
        let _ = model;
        self.protocol_priority().contains(&protocol)
    }

    pub fn reasoning_dialect(self) -> Option<ReasoningDialect> {
        self.spec().chat_reasoning
    }

    pub fn protocol(self) -> ModelProtocol {
        self.spec().compatibility_default
    }

    pub fn endpoint(self) -> &'static str {
        self.spec().endpoint
    }

    pub fn matches_official_endpoint(self, endpoint: &str) -> bool {
        let Ok(actual) = reqwest::Url::parse(endpoint) else {
            return false;
        };
        let expected = reqwest::Url::parse(self.endpoint()).expect("fixed SDK URL");
        let official_path = actual.path().trim_end_matches('/')
            == expected.path().trim_end_matches('/')
            || (self.spec().responses_origin_at_root.is_some() && actual.path() == "/");
        actual.scheme() == "https"
            && actual.host_str() == expected.host_str()
            && actual.port_or_known_default() == expected.port_or_known_default()
            && actual.username().is_empty()
            && actual.password().is_none()
            && actual.query().is_none()
            && actual.fragment().is_none()
            && official_path
    }

    /// Select before freezing the exact transport. A compatibility proxy has
    /// no inferred protocol declaration just because its model name matches.
    pub fn automatic_protocol(self, model: &str, endpoint: &str) -> ModelProtocol {
        if self.matches_official_endpoint(endpoint) {
            self.recommended_protocol(model)
        } else {
            self.protocol()
        }
    }

    pub(super) fn generation_path(self, protocol: ModelProtocol) -> &'static str {
        match protocol {
            ChatCompletions => "chat/completions",
            Responses => self.spec().responses_path,
            _ => unreachable!("SDK protocol validated"),
        }
    }

    pub(super) fn allows_legacy_thinking_option(self) -> bool {
        self.spec().legacy_thinking_option
    }

    pub(super) fn normalize_responses_endpoint(self, current: &str) -> Option<&'static str> {
        (current == self.endpoint())
            .then_some(self.spec().responses_origin_at_root)
            .flatten()
    }

    pub(super) fn canonical_backend(self) -> &'static str {
        self.spec().canonical_backend
    }

    pub fn validate_reasoning(
        self,
        model: &str,
        protocol: ModelProtocol,
        policy: &ReasoningPolicy,
    ) -> Result<(), &'static str> {
        if !self.supports_protocol(model, protocol) {
            return Err("SDK protocol is not supported for this model");
        }
        if self.spec().thinking_required.contains(model) && matches!(policy, ReasoningPolicy::Off) {
            return Err("this model requires thinking; off is not supported");
        }
        let rule = if protocol == Responses {
            self.spec().responses_effort
        } else {
            self.spec().chat_effort
        };
        if policy
            .effort()
            .is_some_and(|effort| !rule.admits(model, effort))
        {
            return Err(match rule {
                Effort::Toggle => "MiMo reasoning is a toggle, not effort levels",
                Effort::Levels(_, ModelSet::Exact(_)) => {
                    "MiniMax effort levels are not supported for this model"
                }
                Effort::Levels(_, _)
                    if protocol == Responses && self.spec().responses_origin_at_root.is_some() =>
                {
                    "DeepSeek supports low/high/max reasoning effort"
                }
                _ => "this model supports low/high/max reasoning effort",
            });
        }
        Ok(())
    }

    pub(super) fn responses_scope(
        self,
        config: &ConfiguredModelConfig,
    ) -> crate::ResponsesReplayScope {
        let mut scope = config.responses_scope();
        if let Some(tag) = self.spec().replay_tag {
            scope.connection.push(':');
            scope.connection.push_str(tag);
        }
        if self.spec().responses_path != "responses" {
            scope.endpoint = reqwest::Url::parse(&config.base_url)
                .expect("validated fixed SDK base URL")
                .join(self.generation_path(config.protocol))
                .expect("fixed SDK generation path")
                .into();
        }
        scope
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ModelAuth, ModelRequest};
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn fixed_table_covers_all_sdk_transports_and_keeps_verified_protocol_boundaries() {
        let fixtures = [
            (SdkProvider::OpenAI, "gpt-4.1", Responses, "responses"),
            (
                SdkProvider::DeepSeek,
                "deepseek-v4-pro",
                Responses,
                "responses",
            ),
            (
                SdkProvider::MimoApi,
                "mimo-v2.6-flash",
                Responses,
                "responses",
            ),
            (
                SdkProvider::MimoTokenPlan,
                "mimo-v2.6-pro",
                Responses,
                "responses",
            ),
            (
                SdkProvider::OpenCodeGo,
                "arbitrary-id",
                Responses,
                "openai/v1/responses",
            ),
            (SdkProvider::Kimi, "kimi-k3", Responses, "responses"),
            (
                SdkProvider::Glm,
                "glm-5.3",
                ChatCompletions,
                "chat/completions",
            ),
            (
                SdkProvider::MiniMax,
                "MiniMax-M3",
                ChatCompletions,
                "chat/completions",
            ),
        ];
        for (provider, name, protocol, path) in fixtures {
            let actual = provider.automatic_protocol(name, provider.endpoint());
            assert_eq!(actual, protocol);
            assert_eq!(provider.generation_path(actual), path);
            assert!(provider.supports_protocol(name, protocol));
            assert!(!provider.supports_protocol(name, ModelProtocol::GeminiGenerateContent));
            assert!(provider.matches_official_endpoint(provider.endpoint()));
        }
        assert_eq!(
            SdkProvider::DeepSeek
                .automatic_protocol("deepseek-v4-pro", "https://proxy.example/v1/"),
            ChatCompletions
        );
        assert!(SdkProvider::Kimi.supports_protocol("unknown", Responses));
    }

    #[test]
    fn sdk_wire_codec_reads_the_selected_protocol_not_the_models_name() {
        let provider = SdkProvider::DeepSeek;
        let model = "deepseek-v4-pro";
        let request = ModelRequest::new("fixture".into(), vec![], vec![]);
        let automatic = provider.automatic_protocol(model, provider.endpoint());
        for protocol in [automatic, ChatCompletions] {
            let config = ConfiguredModelConfig::new(
                model,
                provider.endpoint(),
                ModelAuth::Bearer("never-sent".into()),
                Duration::from_secs(1),
                Duration::from_secs(1),
                512,
                json!({}),
            )
            .unwrap()
            .with_protocol(protocol);
            let body = super::super::sdk_stream::request_body(&request, &config, provider).unwrap();
            assert_eq!(body.get("input").is_some(), protocol == Responses);
            assert_eq!(body.get("messages").is_some(), protocol == ChatCompletions);
        }
    }
}
