//! Reasoning metadata shared by the model catalog and selector.
#[cfg(test)]
use crate::model_runtime::ModelSnapshot;
#[cfg(test)]
use clew::{ModelAuth, TurnCancellation};
use serde_json::Value;
#[cfg(test)]
use std::time::Duration;

pub(crate) use crate::model_facts::CapabilityMetadata;

/// Resolve evidence once in the application layer; wire adapters only intersect roles.
pub(crate) fn effective_image_input(
    policy: crate::app_config::ImageInputPolicy,
    service: &crate::app_config::ServiceSettings,
    model: &str,
    actual: Option<clew::ImageInputFormats>,
    snapshot: Option<&crate::models_dev::ModelsDevSnapshot>,
) -> Option<clew::ImageInputFormats> {
    use crate::app_config::ImageInputPolicy;
    match policy {
        ImageInputPolicy::Enabled => Some(clew::ImageInputFormats {
            png: true,
            jpeg: true,
        }),
        ImageInputPolicy::Disabled => Some(clew::ImageInputFormats::default()),
        ImageInputPolicy::Auto => actual
            .or_else(|| {
                crate::models_dev::lookup_from(snapshot, service.backend, model)
                    .and_then(|(entry, _)| entry.image_input)
            })
            .or_else(|| {
                // Older accepted reference caches omitted images; absence is not denial.
                crate::models_dev::lookup_from(None, service.backend, model)
                    .and_then(|(entry, _)| entry.image_input)
            }),
    }
}

#[cfg(test)]
mod image_policy_tests {
    use super::*;
    use crate::app_config::{AppConfig, ImageInputPolicy as Policy};
    use clew::{ImageInputFormats as Formats, Model};
    use serde_json::json;

    #[test]
    fn siwc_cold_desktop_projection_uses_the_exact_account_model_slug() {
        for (slug, policy, expected) in [
            ("gpt-6.1-sol", "auto", true),
            ("gpt-6.1-sol", "disabled", false),
            ("unlisted-siwc-model", "enabled", false),
            ("GPT-6.1-Sol", "auto", false),
        ] {
            let config = AppConfig::parse_text(&json!({
                "models":{"default_profile":"p",
                    "services":{"s":{"backend":"chatgpt_siwc","auth":{"type":"siwc_account","registration":"fixture-never-open"}}},
                    "profiles":{"p":{"service":"s","model":slug,"image_input":policy,"protocol":"responses","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}
                }
            }).to_string()).unwrap();
            let model = config.resolve_model(Some("p")).unwrap();
            assert_eq!(
                crate::model_management::desktop_working_model(&model)["userImagesPending"] == true,
                expected,
            );
        }
    }

    #[test]
    fn image_policy_managed_and_standalone_share_bundled_openai_agent_formats() {
        let config = AppConfig::parse_text(&json!({"models":{"services":{"s":{"backend":"openai_sdk","auth":{"type":"bearer_env","variable":"FIXTURE_KEY"}}},"profiles":{"p":{"service":"s","model":"gpt-4.1","protocol":"responses","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}}).to_string()).unwrap();
        let service = &config.models().services["s"];
        let models = &clew::model_reference::bundled_snapshot().providers["openai"];
        for (id, entry) in models {
            if entry.text_output != Some(true) || entry.tools != Some(true) {
                continue;
            }
            assert_eq!(
                effective_image_input(Policy::Auto, service, id, None, None),
                clew::ImageCapabilities::reference_input(Some(clew::SdkProvider::OpenAI), id),
                "{id}",
            );
        }
    }

    #[test]
    fn image_policy_precedence_preserves_absence_denial_and_custom_models() {
        let config = AppConfig::parse_text(&json!({"models":{"services":{"s":{"backend":"openai_sdk","auth":{"type":"bearer_env","variable":"FIXTURE_KEY"}}},"profiles":{"p":{"service":"s","model":"gpt-4.1","protocol":"responses","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}}).to_string()).unwrap();
        let service = &config.models().services["s"];
        let yes = Formats {
            png: true,
            jpeg: true,
        };
        let no = Formats::default();
        assert_eq!(
            effective_image_input(Policy::Auto, service, "gpt-4.1", None, None),
            Some(yes)
        );
        assert_eq!(
            effective_image_input(Policy::Auto, service, "gpt-4.1", Some(no), None),
            Some(no)
        );
        assert_eq!(
            effective_image_input(Policy::Enabled, service, "gpt-4.1", Some(no), None),
            Some(yes)
        );
        assert_eq!(
            effective_image_input(Policy::Disabled, service, "gpt-4.1", Some(yes), None),
            Some(no)
        );
        assert_eq!(
            effective_image_input(Policy::Auto, service, "not-in-reference", Some(yes), None),
            Some(yes)
        );
        assert_eq!(
            effective_image_input(Policy::Auto, service, "not-in-reference", None, None),
            None
        );
        let mut reference = crate::models_dev::ModelsDevSnapshot::default();
        let mut entry = crate::models_dev::lookup_from(None, service.backend, "gpt-4.1")
            .unwrap()
            .0;
        entry.image_input = Some(no);
        reference
            .providers
            .entry("openai".into())
            .or_default()
            .insert(entry.id.clone(), entry.clone());
        assert_eq!(
            effective_image_input(Policy::Auto, service, "gpt-4.1", None, Some(&reference)),
            Some(no)
        );
        assert_eq!(
            effective_image_input(
                Policy::Auto,
                service,
                "gpt-4.1",
                Some(yes),
                Some(&reference)
            ),
            Some(yes)
        );
        entry.image_input = None;
        reference
            .providers
            .get_mut("openai")
            .unwrap()
            .insert(entry.id.clone(), entry);
        assert_eq!(
            effective_image_input(Policy::Auto, service, "gpt-4.1", None, Some(&reference)),
            Some(yes)
        );
    }

    #[test]
    fn image_policy_config_round_trip_custom_runtime_and_desktop_stay_aligned() {
        let mut document = json!({"models":{"default_profile":"p","services":{"s":{"base_url":"https://proxy.example/v1","auth":{"type":"none"}}},"profiles":{"p":{"service":"s","model":"unknown-vision","protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}});
        for (policy, expected) in [
            (None, false),
            (Some("auto"), false),
            (Some("enabled"), true),
            (Some("disabled"), false),
        ] {
            if let Some(policy) = policy {
                document["models"]["profiles"]["p"]["image_input"] = json!(policy);
            }
            let config = AppConfig::parse_text(&document.to_string()).unwrap();
            let profile = &config.models().profiles["p"];
            let round_trip: crate::app_config::ProfileSettings =
                serde_json::from_value(serde_json::to_value(profile).unwrap()).unwrap();
            assert!(round_trip == *profile);
            let model = config.resolve_model(Some("p")).unwrap();
            let snapshot = crate::model_runtime::ModelSnapshot::prepare(model).unwrap();
            assert_eq!(snapshot.config.supports_user_images(), expected);
            assert!(!snapshot.config.supports_tool_images());
            assert_eq!(
                crate::model_management::desktop_working_model(&snapshot.model)["userImages"]
                    == true,
                expected
            );
            assert_eq!(
                clew::ProductionModel::new(snapshot.config).supports_user_images(),
                expected
            );
        }
    }

    #[test]
    fn gemini_image_policy_is_frozen_in_config_runtime_and_desktop_projection() {
        struct Key;
        impl crate::credentials::CredentialStore for Key {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Ok(Some("fixture-never-sent".into()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let mut document = json!({"models":{"default_profile":"p","services":{"s":{"backend":"gemini_developer","auth":{"type":"local_credential","reference":"fixture"}}},"profiles":{"p":{"service":"s","model":"gemini-2.5-flash","protocol":"gemini_generate_content","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}});
        for (policy, expected) in [("auto", true), ("disabled", false), ("enabled", true)] {
            document["models"]["profiles"]["p"]["image_input"] = json!(policy);
            let model = AppConfig::parse_text(&document.to_string())
                .unwrap()
                .resolve_model(Some("p"))
                .unwrap();
            let snapshot =
                crate::model_runtime::ModelSnapshot::prepare_with_credentials(model, &Key).unwrap();
            assert_eq!(snapshot.config.supports_user_images(), expected);
            assert!(!snapshot.config.supports_tool_images());
            assert_eq!(
                crate::model_management::desktop_working_model(&snapshot.model)["userImages"]
                    == true,
                expected
            );
            let runtime = clew::ProductionModel::new(snapshot.config);
            assert_eq!(runtime.supports_user_images(), expected);
            assert!(!runtime.supports_tool_images());
        }
    }
}
#[derive(Clone)]
pub(crate) struct CapabilityView {
    pub available: bool,
    pub levels: Vec<String>,
    pub default_level: Option<String>,
    pub source: clew::i18n::Text,
    pub note: Option<clew::i18n::Text>,
    pub google_thinking: Option<crate::models_dev::ReasoningCapability>,
    pub catalog_denies_thinking: bool,
    pub anthropic_thinking: Option<crate::model_facts::AnthropicThinkingModes>,
}
impl CapabilityView {
    pub fn message(&self) -> clew::i18n::Message {
        use clew::i18n::{Text, messages};
        if !self.available {
            return messages::panel_capability_unavailable(&self.source);
        }
        let levels: Text = if self.levels.is_empty() {
            messages::panel_levels_unknown().into()
        } else {
            self.levels.join("/").into()
        };
        let default: Text = self.default_level.as_ref().map_or_else(
            || messages::panel_level_undeclared().into(),
            |level| level.into(),
        );
        messages::panel_capability_summary(
            default,
            levels,
            self.note.as_ref().map_or_else(
                || Text::from(""),
                |note| messages::management_note_suffix(note).into(),
            ),
            &self.source,
        )
    }
}

/// The same selected route and exact model facts drive both selectors and
/// execution. This function never discovers, changes, or upgrades a service.
pub(crate) fn effective_reasoning(
    service: &crate::app_config::ServiceSettings,
    model: &str,
    protocol: Option<clew::ModelProtocol>,
    responses_reasoning_levels: &[String],
    actual: Option<&crate::model_catalog::CatalogModel>,
    snapshot: Option<&crate::models_dev::ModelsDevSnapshot>,
) -> CapabilityView {
    use crate::model_metadata::Support;
    use clew::{ModelProtocol, ReasoningEncoding, i18n::messages};
    let encoding = protocol
        .map(ModelProtocol::reasoning_encoding)
        .unwrap_or_default();
    let reference = crate::models_dev::lookup_from(snapshot, service.backend, model);
    let actual =
        actual.filter(|_| !crate::model_catalog::vertex_catalog::is_public_key_catalog(service));
    let metadata =
        crate::model_metadata::project_with_reference(service, model, actual, reference.as_ref());
    let explicit_denial =
        actual.is_some_and(|entry| entry.metadata.thinking.state == Support::Unsupported);
    let mut view = CapabilityView {
        available: metadata.thinking.state == Support::Supported,
        levels: Vec::new(),
        default_level: None,
        source: if metadata.thinking.source.is_empty() {
            messages::management_thinking_unknown().into()
        } else {
            metadata.thinking.source_message()
        },
        note: None,
        google_thinking: if encoding == ReasoningEncoding::GeminiThinking
            && service.backend.is_google()
        {
            reference.as_ref().map(|(entry, _)| entry.reasoning.clone())
        } else {
            None
        },
        catalog_denies_thinking: explicit_denial,
        anthropic_thinking: None,
    };
    if encoding == ReasoningEncoding::AnthropicThinking {
        view.available = false;
        if let Some(record) = actual {
            view.anthropic_thinking = record.metadata.anthropic_thinking_modes.clone();
            if let Some(modes) = &mut view.anthropic_thinking {
                if explicit_denial {
                    modes.adaptive = Some(false);
                    modes.enabled = Some(false);
                }
                view.available = modes.adaptive == Some(true)
                    || modes.enabled == Some(true)
                    || modes.disabled == Some(true);
                if modes.adaptive == Some(true) {
                    view.levels = record
                        .effort
                        .as_ref()
                        .map(|effort| effort.levels.clone())
                        .unwrap_or_default();
                }
                if modes.disabled == Some(true) && !view.levels.is_empty() {
                    view.levels.insert(0, "none".to_owned());
                }
            }
        }
        return view;
    }
    if encoding == ReasoningEncoding::Unspecified {
        view.available = false;
        view.source = messages::management_thinking_unknown().into();
        return view;
    }
    if view.available
        && let Some(projected) = crate::model_metadata::reference_effort_from(
            service,
            model,
            reference.as_ref().map(|(entry, _)| entry),
        )
    {
        view.levels = projected.levels;
        view.default_level = projected.default_level;
    }
    if let Some(actual) = actual
        && let Some(effort) = &actual.effort
    {
        view.available = !effort.levels.is_empty();
        view.levels = effort.levels.clone();
        view.default_level = effort.default_level.clone();
        view.source = messages::management_thinking_catalog().into();
    }
    if actual
        .is_some_and(|model| model.has_issue(crate::model_catalog::CatalogField::EffortDefault))
    {
        view.default_level = None;
    }
    if explicit_denial {
        view.available = false;
        view.levels.clear();
        view.default_level = None;
        view.google_thinking = None;
        return view;
    }
    if service.backend == crate::app_config::ServiceBackend::DeepseekSdk
        && encoding == ReasoningEncoding::ResponsesEffort
        && view.available
    {
        if crate::access_diagnostics::AccessContext::new(service.backend, service.effective_url())
            == crate::access_diagnostics::AccessContext::Deepseek
            && !view.levels.iter().any(|level| level == "none")
        {
            view.levels.insert(0, "none".to_owned());
        }
        if view
            .default_level
            .as_ref()
            .is_some_and(|level| !view.levels.contains(level))
        {
            view.default_level = None;
        }
    }
    if service.backend == crate::app_config::ServiceBackend::Custom
        && encoding == ReasoningEncoding::ResponsesEffort
    {
        // The Responses wire contract is explicit; a Chat dialect is irrelevant.
        view.available = metadata.thinking.state != Support::Unsupported;
        if actual
            .and_then(|model| model.effort.as_ref())
            .is_none_or(|effort| effort.levels.is_empty())
            && !responses_reasoning_levels.is_empty()
        {
            view.levels = responses_reasoning_levels.to_vec();
            view.default_level = None;
            view.source = messages::management_thinking_responses_declared().into();
            view.available = true;
        }
        if view.levels.is_empty() && view.available {
            view.note = Some(messages::management_thinking_responses_unverified().into());
        }
    } else if service.backend == crate::app_config::ServiceBackend::Custom
        && encoding == ReasoningEncoding::ChatDialect
    {
        let declaration = service.reasoning.as_ref();
        if let Some(declaration) = declaration {
            view.available = true;
            view.levels = declaration.supported_levels.clone();
            view.default_level = None;
            view.source =
                messages::management_thinking_declared(format!("{:?}", declaration.dialect)).into();
        } else {
            // Metadata does not supply the custom wire dialect needed for execution.
            view.available = false;
            view.source = messages::management_thinking_custom_unknown().into();
        }
    }
    view
}

impl CapabilityView {
    pub(crate) fn native_anthropic_policies(&self, max_output: u64) -> Vec<clew::ReasoningPolicy> {
        use clew::ReasoningPolicy::*;
        let mut choices = vec![ServiceDefault, Off, Enabled { effort: None }];
        choices.extend(
            self.levels
                .iter()
                .filter(|value| value.as_str() != "none")
                .map(|value| Enabled {
                    effort: Some(value.clone()),
                }),
        );
        choices.retain(|policy| self.native_anthropic_thinking(policy, max_output).is_some());
        choices
    }

    pub(crate) fn native_anthropic_thinking(
        &self,
        policy: &clew::ReasoningPolicy,
        max_output: u64,
    ) -> Option<clew::AnthropicThinking> {
        use clew::{AnthropicEffort as Effort, AnthropicThinking as Thinking, ReasoningPolicy};
        if matches!(policy, ReasoningPolicy::ServiceDefault) {
            return Some(Thinking::ServiceDefault);
        }
        let modes = self.anthropic_thinking.as_ref()?;
        match policy {
            ReasoningPolicy::Off if modes.disabled == Some(true) => Some(Thinking::Disabled),
            ReasoningPolicy::Enabled { effort } if modes.adaptive == Some(true) => {
                let effort = match effort.as_deref() {
                    None => None,
                    Some(value) if self.levels.iter().any(|level| level == value) => {
                        Some(Effort::from_token(value)?)
                    }
                    _ => return None,
                };
                Some(Thinking::Adaptive { effort })
            }
            ReasoningPolicy::Enabled { effort: None }
                if modes.enabled == Some(true) && max_output > 1024 =>
            {
                Some(Thinking::Enabled {
                    budget_tokens: 1024,
                })
            }
            _ => None,
        }
    }

    /// Google Levels and budget controls are different wire contracts.
    /// Pick and lower once; the adapter just serializes this value.
    pub(crate) fn native_google_thinking(
        &self,
        policy: &clew::ReasoningPolicy,
        max_output: u64,
    ) -> Result<Option<clew::GeminiThinkingConfig>, ()> {
        use clew::{GeminiThinkingConfig as Config, ReasoningPolicy as Policy};
        if *policy == Policy::ServiceDefault {
            return Ok(None);
        }
        let cap = self
            .google_thinking
            .as_ref()
            .filter(|c| c.supported == Some(true))
            .ok_or(())?;
        let wants = |value: &str| self.levels.iter().any(|level| level == value);
        if !cap.effort.is_empty() {
            // GenerateContent's enum has no NONE; Off is only represented
            // by a zero budget on a declared toggle-capable budget model.
            return match policy {
                Policy::Enabled {
                    effort: Some(level),
                } if crate::models_dev::valid_effort_token(level)
                    && wants(level)
                    && cap.effort.contains(level) =>
                {
                    Ok(Some(Config::Level(level.clone())))
                }
                _ => Err(()),
            };
        }
        if let Some(budget) = &cap.budget {
            let ceiling = max_output.saturating_sub(1).min(i32::MAX as u64);
            let max = budget.max.unwrap_or(ceiling).min(ceiling);
            let min = budget.min.unwrap_or(1).max(1);
            return match policy {
                Policy::Off if wants("none") => Ok(Some(Config::Budget {
                    tokens: 0,
                    include_thoughts: false,
                })),
                Policy::Enabled { effort: None } => Ok(Some(Config::Budget {
                    tokens: -1,
                    include_thoughts: true,
                })),
                Policy::Enabled {
                    effort: Some(level),
                } if min <= max && wants(level) => {
                    let tokens = match level.as_str() {
                        "high" => max.div_ceil(2).max(min),
                        "max" => max,
                        _ => return Err(()),
                    };
                    Ok(Some(Config::Budget {
                        tokens: tokens as i32,
                        include_thoughts: true,
                    }))
                }
                _ => Err(()),
            };
        }
        // A boolean or a missing shape alone does not identify a Gemini field.
        Err(())
    }
    pub(crate) fn google_has_controls(&self, max_output: u64) -> bool {
        use clew::ReasoningPolicy as Policy;
        self.levels.iter().any(|effort| {
            self.native_google_thinking(
                &if effort == "none" {
                    Policy::Off
                } else {
                    Policy::Enabled {
                        effort: Some(effort.clone()),
                    }
                },
                max_output,
            )
            .is_ok()
        })
    }
}

/// A catalog omission is not an explicit refusal. A declared current list,
/// however, cannot be interpreted as a request to send obsolete settings.
pub(crate) fn admits_reasoning(
    capability: &CapabilityView,
    policy: &clew::ReasoningPolicy,
) -> bool {
    use clew::ReasoningPolicy;
    let ReasoningPolicy::Enabled { effort } = policy else {
        return true;
    };
    if capability.catalog_denies_thinking {
        return false;
    }
    effort
        .as_ref()
        .is_none_or(|effort| capability.levels.is_empty() || capability.levels.contains(effort))
}
#[cfg(test)]
pub(crate) fn parse(body: &Value, model: &str) -> Result<CapabilityMetadata, String> {
    let item = body["data"]
        .as_array()
        .ok_or("元数据缺少data数组")?
        .iter()
        .find(|item| item["id"].as_str() == Some(model))
        .ok_or("元数据没有所选模型")?;
    let levels = item["effort"]["supported_levels"]
        .as_array()
        .ok_or("所选模型缺少effort.supported_levels；保持原有效资料或文档回退")?;
    if levels.is_empty() || levels.len() > 32 {
        return Err("effort.supported_levels长度无效".to_owned());
    }
    let mut unique = std::collections::HashSet::new();
    let mut parsed = Vec::new();
    for level in levels {
        let level = level
            .as_str()
            .filter(|level| {
                !level.is_empty()
                    && level.len() <= 32
                    && level
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            })
            .ok_or("effort档位格式无效")?;
        if !unique.insert(level) {
            return Err("effort档位重复".to_owned());
        }
        parsed.push(level.to_owned());
    }
    let default_level = match item["effort"].get("default_level") {
        None | Some(Value::Null) => None,
        Some(Value::String(level)) if parsed.contains(level) => Some(level.clone()),
        _ => return Err("effort.default_level不属于supported_levels".to_owned()),
    };
    Ok(CapabilityMetadata {
        levels: parsed,
        default_level,
    })
}
pub(crate) fn parse_catalog_effort(
    item: &Value,
    issues: &mut Vec<crate::model_facts::FieldIssue>,
) -> Option<CapabilityMetadata> {
    use crate::model_facts::{CatalogField, FieldIssueKind, add_issue};
    let effort = item.get("effort").filter(|value| !value.is_null())?;
    let Some(effort) = effort.as_object() else {
        add_issue(issues, CatalogField::EffortLevels, FieldIssueKind::Invalid);
        return None;
    };
    let levels = effort
        .get("supported_levels")
        .filter(|value| !value.is_null());
    let parsed = levels.and_then(|value| {
        let levels = value
            .as_array()
            .filter(|levels| !levels.is_empty() && levels.len() <= 32)?;
        let mut unique = std::collections::HashSet::new();
        let mut parsed = Vec::new();
        for level in levels {
            let level = level.as_str().filter(|level| valid_level(level))?;
            if !unique.insert(level) {
                return None;
            }
            parsed.push(level.to_owned());
        }
        Some(parsed)
    });
    if levels.is_some() && parsed.is_none() {
        add_issue(issues, CatalogField::EffortLevels, FieldIssueKind::Invalid);
    }
    let default_level = match effort.get("default_level").filter(|value| !value.is_null()) {
        None => None,
        Some(value) => {
            let level = value.as_str().filter(|level| valid_level(level));
            if let Some(level) = level
                && parsed
                    .as_ref()
                    .is_some_and(|levels| levels.iter().any(|candidate| candidate == level))
            {
                Some(level.to_owned())
            } else {
                // A syntactically valid default without declared levels cannot
                // establish its membership; it remains unknown without a false conflict.
                if level.is_none()
                    || parsed.as_ref().is_some_and(|levels| {
                        !levels
                            .iter()
                            .any(|candidate| Some(candidate.as_str()) == level)
                    })
                {
                    add_issue(issues, CatalogField::EffortDefault, FieldIssueKind::Invalid);
                } else if parsed.is_none() {
                    add_issue(
                        issues,
                        CatalogField::EffortDefault,
                        FieldIssueKind::Unverifiable,
                    );
                }
                None
            }
        }
    };
    parsed.map(|levels| CapabilityMetadata {
        levels,
        default_level,
    })
}
fn valid_level(level: &str) -> bool {
    !level.is_empty()
        && level.len() <= 32
        && level
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}
#[cfg(test)]
pub(crate) async fn fetch(
    snapshot: ModelSnapshot,
    cancellation: TurnCancellation,
) -> Result<CapabilityMetadata, String> {
    fetch_with_deadline(snapshot, cancellation, Duration::from_secs(20)).await
}
#[cfg(test)]
async fn fetch_with_deadline(
    snapshot: ModelSnapshot,
    cancellation: TurnCancellation,
    deadline: Duration,
) -> Result<CapabilityMetadata, String> {
    let (endpoint, auth) = snapshot.config.catalog_target();
    let url = reqwest::Url::parse(endpoint).map_err(|_| "能力获取URL无效")?;
    let builder = clew::http_client_builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10));
    let client = builder.build().map_err(|_| "能力获取HTTP初始化失败")?;
    let mut request = client.get(url.join("models").map_err(|_| "能力获取URL无法组合")?);
    if let ModelAuth::Bearer(key) = auth {
        request = request.bearer_auth(key);
    }
    let fetch = async {
        let response = client.send(request).await.map_err(|error| {
            crate::access_diagnostics::format_failure(
                clew::ModelErrorKind::Unavailable,
                Some(clew::ModelFailureFacts::Transport(
                    clew::ModelTransportKind::from_http(&error),
                )),
                crate::access_diagnostics::AccessContext::Generic,
                crate::access_diagnostics::Operation::Catalog,
            )
        })?;
        if !response.status().is_success() {
            return Err(format!(
                "能力获取HTTP {}；原有效资料保留",
                response.status().as_u16()
            ));
        }
        let body = response
            .json::<Value>()
            .await
            .map_err(|_| "能力获取JSON无效")?;
        parse(&body, &snapshot.model.model)
    };
    tokio::select! {
        biased;
        () = cancellation.cancelled() => Err("能力获取已取消；原有效资料保留".to_owned()),
        result = tokio::time::timeout(deadline, fetch) => result.map_err(|_| "能力获取超时；原有效资料保留".to_owned())?,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_catalog_efforts_survive_provider_projection_and_native_encoding() {
        use crate::app_config::{AppConfig, ServiceBackend};
        let config = AppConfig::parse(include_str!("../config.example.json")).unwrap();
        let mut service = config.models().services["deepseek"].clone();
        let row = crate::model_catalog::parse(&serde_json::json!({"data":[{
            "id":"fixture", "effort":{"supported_levels":["ultra-fast", "adaptive_v2"]}
        }]}))
        .unwrap()
        .remove(0);
        for backend in [
            ServiceBackend::DeepseekSdk,
            ServiceBackend::MimoApiSdk,
            ServiceBackend::MimoTokenPlanSdk,
        ] {
            service.backend = backend;
            service.base_url.clear();
            let cap = effective_reasoning(
                &service,
                "fixture",
                Some(clew::ModelProtocol::Responses),
                &[],
                Some(&row),
                None,
            );
            assert!(cap.levels.contains(&"ultra-fast".into()));
            assert!(cap.levels.contains(&"adaptive_v2".into()));
        }
        let cap = CapabilityView {
            available: true,
            levels: vec!["ultra-fast".into()],
            anthropic_thinking: Some(crate::model_facts::AnthropicThinkingModes {
                adaptive: Some(true),
                enabled: Some(false),
                disabled: Some(true),
            }),
            default_level: None,
            source: "fixture".into(),
            note: None,
            google_thinking: None,
            catalog_denies_thinking: false,
        };
        assert_eq!(
            cap.native_anthropic_thinking(
                &clew::ReasoningPolicy::Enabled {
                    effort: Some("ultra-fast".into())
                },
                1024
            ),
            Some(clew::AnthropicThinking::Adaptive {
                effort: clew::AnthropicEffort::from_token("ultra-fast")
            })
        );
    }

    fn snapshot(url: String) -> ModelSnapshot {
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["deepseek"]["backend"] = serde_json::json!("deepseek_sdk");
        let mut model = crate::app_config::AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        model.model = "metadata-model".to_owned();
        let config = clew::ConfiguredModelConfig::new(
            "metadata-model",
            url,
            ModelAuth::Bearer("fake-metadata-key".to_owned()),
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            serde_json::json!({}),
        )
        .unwrap();
        ModelSnapshot {
            model,
            config: clew::ProductionModelConfig::Sdk(
                clew::SdkModelConfig::new(clew::SdkProvider::DeepSeek, config).unwrap(),
            ),
        }
    }
    fn server(delay: Duration) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 2048];
            while !bytes.windows(4).any(|value| value == b"\r\n\r\n") {
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
            }
            let headers = String::from_utf8(bytes).unwrap();
            assert!(headers.starts_with("GET /v1/models "));
            assert!(
                headers
                    .to_ascii_lowercase()
                    .contains("authorization: bearer fake-metadata-key")
            );
            std::thread::sleep(delay);
            let body = serde_json::json!({"data":[{"id":"metadata-model","effort":{"supported_levels":["max","low"],"default_level":"low"}}]}).to_string();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        });
        (url, worker)
    }
    #[tokio::test]
    async fn metadata_is_get_only_with_frozen_auth_and_bounded_cancel_and_deadline() {
        let (url, worker) = server(Duration::ZERO);
        let metadata = fetch(snapshot(url), TurnCancellation::new()).await.unwrap();
        assert_eq!(metadata.levels, ["max", "low"]);
        worker.join().unwrap();
        for cancel in [true, false] {
            let (url, worker) = server(Duration::from_millis(160));
            let token = TurnCancellation::new();
            if cancel {
                let cloned = token.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    cloned.cancel();
                });
            }
            let error = fetch_with_deadline(
                snapshot(url),
                token,
                if cancel {
                    Duration::from_secs(2)
                } else {
                    Duration::from_millis(50)
                },
            )
            .await
            .unwrap_err();
            assert!(error.contains(if cancel { "取消" } else { "超时" }));
            worker.join().unwrap();
        }
    }
    #[test]
    fn metadata_uses_exact_model_effort_fields_and_preserves_order() {
        let metadata = parse(&serde_json::json!({"data":[{"id":"m","effort":{"supported_levels":["max","low","high"],"default_level":"high"}}]}), "m").unwrap();
        assert_eq!(metadata.levels, ["max", "low", "high"]);
        assert_eq!(metadata.default_level.as_deref(), Some("high"));
        for body in [
            serde_json::json!({"data":[{"id":"m"}]}),
            serde_json::json!({"data":[{"id":"m","effort":{"supported_levels":["low","low"]}}]}),
            serde_json::json!({"data":[{"id":"m","effort":{"supported_levels":["low"],"default_level":"high"}}]}),
        ] {
            assert!(parse(&body, "m").is_err());
        }
    }
}
