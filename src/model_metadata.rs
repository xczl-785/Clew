//! Field-level model evidence; official references never grant catalog membership.
use crate::access_diagnostics::AccessContext;
use crate::app_config::ServiceSettings;
use crate::model_facts::CatalogModel;

use crate::model_facts::EvidenceOrigin;
pub(crate) use crate::model_facts::{Evidence, ModelMetadata, Support};
use clew::i18n::{Text, messages};
impl ModelMetadata {
    fn protocol(&self, protocol: &str) -> &Evidence {
        match protocol {
            "responses" => &self.responses,
            "gemini_generate_content" => &self.gemini,
            "anthropic_messages" => &self.anthropic,
            _ => &self.chat,
        }
    }
    #[cfg(test)]
    pub fn applicability(&self) -> Support {
        self.applicability_for("chat_completions")
    }
    pub fn applicability_for(&self, protocol: &str) -> Support {
        let fields = [
            &self.text_input,
            &self.text_output,
            &self.tools,
            self.protocol(protocol),
        ];
        if fields
            .iter()
            .any(|field| field.state == Support::Unsupported)
        {
            Support::Unsupported
        } else if fields.iter().all(|field| field.state == Support::Supported) {
            Support::Supported
        } else {
            Support::Unknown
        }
    }
    #[cfg(test)]
    pub fn refusal(&self) -> Option<String> {
        self.refusal_for("chat_completions").map(|text| {
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&text)
        })
    }
    pub fn refusal_for(&self, protocol: &str) -> Option<Text> {
        [
            (&self.text_input, messages::catalog_feature_text_input()),
            (&self.text_output, messages::catalog_feature_text_output()),
            (&self.tools, messages::catalog_feature_tools()),
            (
                self.protocol(protocol),
                match protocol {
                    "responses" => messages::catalog_feature_responses(),
                    "gemini_generate_content" => messages::catalog_feature_gemini(),
                    "anthropic_messages" => messages::catalog_feature_anthropic(),
                    _ => messages::catalog_feature_chat(),
                },
            ),
        ]
        .into_iter()
        .find(|(field, _)| field.state == Support::Unsupported)
        .map(|(field, feature)| messages::catalog_refusal(feature, field.source_message()).into())
    }
}

pub(crate) fn project(
    service: &ServiceSettings,
    id: &str,
    actual: Option<&CatalogModel>,
) -> ModelMetadata {
    let reference = crate::models_dev::lookup(service.backend, id);
    project_with_reference(service, id, actual, reference.as_ref())
}

pub(crate) fn project_with_reference(
    service: &ServiceSettings,
    id: &str,
    actual: Option<&CatalogModel>,
    reference: Option<&(crate::models_dev::ModelsDevModel, String)>,
) -> ModelMetadata {
    fn support(value: Option<bool>) -> Support {
        match value {
            Some(true) => Support::Supported,
            Some(false) => Support::Unsupported,
            None => Support::Unknown,
        }
    }
    use Support::{Supported, Unknown, Unsupported};
    let actual =
        actual.filter(|_| !crate::model_catalog::vertex_catalog::is_public_key_catalog(service));
    let mut result = actual
        .map(|model| model.metadata.clone())
        .unwrap_or_default();
    if service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
        let source = "SIWC官方协议：Responses及functions命名空间；账号可用性以实际目录和请求为准";
        result.responses =
            Evidence::new(Supported, source).with_origin(EvidenceOrigin::SiwcProtocol);
        result.chat = Evidence::new(Unsupported, source).with_origin(EvidenceOrigin::SiwcProtocol);
        result.tools = Evidence::new(Supported, source).with_origin(EvidenceOrigin::SiwcProtocol);
        if let Some(effort) = actual.and_then(|model| model.effort.as_ref()) {
            result.thinking = Evidence::new(
                if effort.levels.iter().any(|level| level != "none") {
                    Supported
                } else {
                    Unsupported
                },
                "当前ChatGPT账号目录思考档位",
            )
            .with_origin(EvidenceOrigin::SiwcReasoning);
        }
        return result;
    }
    if service.backend.is_google() {
        if let Some((entry, reviewed)) = reference {
            let url = crate::models_dev::MODELS_DEV_V2_URL;
            let source = format!("models.dev 参考（{reviewed}）：{url}");
            let origin = EvidenceOrigin::OfficialReference {
                url: url.to_owned(),
                reviewed: reviewed.clone(),
            };
            let thinking_state = support(entry.reasoning.supported);
            if thinking_state != Unknown
                && result.thinking.state == Unknown
                && !actual.is_some_and(|model| {
                    model.has_issue(crate::model_facts::CatalogField::EffortLevels)
                })
            {
                result.thinking = Evidence::new(thinking_state, source).with_origin(origin);
            }
        }
        return result;
    }
    let context = AccessContext::new(service.backend, service.effective_url());
    let go = service.backend == crate::app_config::ServiceBackend::OpencodeGo;
    let official_context = !matches!(
        context,
        AccessContext::Generic | AccessContext::Siwc | AccessContext::OpenCodeGo
    );
    if official_context && let Some((entry, reviewed)) = reference {
        let url = crate::models_dev::MODELS_DEV_V2_URL;
        let source = format!("models.dev 参考（{reviewed}）：{url}");
        let origin = EvidenceOrigin::OfficialReference {
            url: url.to_owned(),
            reviewed: reviewed.clone(),
        };
        let protocol_supported = if context == AccessContext::Openai {
            &mut result.responses
        } else {
            &mut result.chat
        };
        let states = [
            support(entry.text_input),
            support(entry.text_output),
            support(entry.tools),
            support(entry.reasoning.supported),
            Supported,
        ];
        for ((field, catalog_field), supported) in [
            (
                &mut result.text_input,
                Some(crate::model_facts::CatalogField::InputModalities),
            ),
            (
                &mut result.text_output,
                Some(crate::model_facts::CatalogField::OutputModalities),
            ),
            (&mut result.tools, None),
            (
                &mut result.thinking,
                Some(crate::model_facts::CatalogField::EffortLevels),
            ),
            (protocol_supported, None),
        ]
        .into_iter()
        .zip(states)
        {
            if supported != Unknown
                && field.state == Support::Unknown
                && !matches!(
                    field.origin,
                    Some(EvidenceOrigin::Catalog { valid: false, .. })
                )
                && !catalog_field.is_some_and(|f| actual.is_some_and(|model| model.has_issue(f)))
            {
                *field = Evidence::new(supported, source.clone()).with_origin(origin.clone());
            }
        }
    }
    // Non-chat / legacy entries omitted from the chat-only models.dev v2 slice.
    let reference = match (context, id) {
        (AccessContext::Openai, "text-embedding-3-small") => Some((
            [
                Supported,
                Unsupported,
                Unsupported,
                Unsupported,
                Unsupported,
            ],
            "https://developers.openai.com/api/docs/models/text-embedding-3-small",
        )),
        (AccessContext::MimoApi | AccessContext::MimoTokenPlan, "mimo-v2.5" | "mimo-v2.5-pro") => {
            Some((
                [Supported, Supported, Supported, Supported, Supported],
                "https://mimo.mi.com/docs/en-US/quick-start/summary/model",
            ))
        }
        (AccessContext::MimoApi | AccessContext::MimoTokenPlan, "mimo-v2.5-asr") => Some((
            [Unsupported, Supported, Unknown, Unknown, Supported],
            "https://mimo.mi.com/docs/en-US/api/audio/Speech-Recognition",
        )),
        (
            AccessContext::MimoApi | AccessContext::MimoTokenPlan,
            "mimo-v2.5-tts" | "mimo-v2.5-tts-voiceclone" | "mimo-v2.5-tts-voicedesign",
        ) => Some((
            [Supported, Unsupported, Unknown, Unknown, Supported],
            "https://mimo.mi.com/docs/en-US/quick-start/summary/model",
        )),
        _ => None,
    };
    if let Some((states, url)) = reference {
        let reviewed = if matches!(
            context,
            AccessContext::Deepseek
                | AccessContext::Kimi
                | AccessContext::Glm
                | AccessContext::MiniMax
        ) {
            "2026-11-09"
        } else if id == "gpt-6.1-sol" {
            "2026-11-04"
        } else {
            "2026-10-13"
        };
        let source = format!("官方文档回退（非实时API；核对{reviewed}）：{url}");
        for ((field, protocol_field, catalog_field), supported) in [
            (
                &mut result.text_input,
                false,
                Some(crate::model_facts::CatalogField::InputModalities),
            ),
            (
                &mut result.text_output,
                false,
                Some(crate::model_facts::CatalogField::OutputModalities),
            ),
            (&mut result.tools, true, None),
            (
                &mut result.thinking,
                true,
                Some(crate::model_facts::CatalogField::EffortLevels),
            ),
            (
                if context == AccessContext::Openai {
                    &mut result.responses
                } else {
                    &mut result.chat
                },
                true,
                None,
            ),
        ]
        .into_iter()
        .zip(states)
        {
            if field.state == Support::Unknown
                && !matches!(
                    field.origin,
                    Some(EvidenceOrigin::Catalog { valid: false, .. })
                )
                && supported != Support::Unknown
                && !catalog_field
                    .is_some_and(|field| actual.is_some_and(|model| model.has_issue(field)))
            {
                let field_source = if protocol_field
                    && states[0] == Support::Supported
                    && states[1] == Support::Supported
                    && matches!(
                        context,
                        AccessContext::MimoApi | AccessContext::MimoTokenPlan
                    ) {
                    "官方文档回退（非实时API；核对2026-10-13）：https://mimo.mi.com/docs/en-US/api/chat/openai-api".to_owned()
                } else {
                    source.clone()
                };
                let reference_url = if protocol_field
                    && states[0] == Support::Supported
                    && states[1] == Support::Supported
                    && matches!(
                        context,
                        AccessContext::MimoApi | AccessContext::MimoTokenPlan
                    ) {
                    "https://mimo.mi.com/docs/en-US/api/chat/openai-api"
                } else {
                    url
                };
                *field = Evidence::new(supported, field_source).with_origin(
                    EvidenceOrigin::OfficialReference {
                        url: reference_url.to_owned(),
                        reviewed: reviewed.to_owned(),
                    },
                );
            }
        }
    }
    // ProviderSpec owns these exact model/schema facts. AccessContext still
    // enforces the original issuer boundary and this projection only fills gaps.
    let sdk_documents_responses = service
        .backend
        .provider()
        .is_some_and(|provider| provider.has_documented_responses(id));
    if context == AccessContext::Kimi
        && sdk_documents_responses
        && result.responses.state == Unknown
    {
        let url = "https://platform.kimi.ai/docs/api/responses";
        result.responses = Evidence::new(
            Supported,
            format!("官方文档回退（非实时API；核对2026-11-09）：{url}"),
        )
        .with_origin(EvidenceOrigin::OfficialReference {
            url: url.to_owned(),
            reviewed: "2026-11-09".to_owned(),
        });
    }
    // Responses is separately documented; Chat support does not imply it.
    if context == AccessContext::Deepseek
        && sdk_documents_responses
        && result.responses.state == Support::Unknown
    {
        let url = "https://api-docs.deepseek.com/guides/responses_api/";
        result.responses = Evidence::new(
            Supported,
            format!("官方文档回退（非实时API；核对2026-11-09）：{url}"),
        )
        .with_origin(EvidenceOrigin::OfficialReference {
            url: url.to_owned(),
            reviewed: "2026-11-09".to_owned(),
        });
    }
    if matches!(
        context,
        AccessContext::MimoApi | AccessContext::MimoTokenPlan
    ) && sdk_documents_responses
        && result.responses.state == Support::Unknown
    {
        let schema = "https://mimo.mi.com/docs/en-US/api/chat/responses";
        // The shared wire schema does not establish Token Plan identity by itself.
        let url = if context == AccessContext::MimoTokenPlan {
            "https://mimo.mi.com/docs/en-US/tokenplan/integration/codex-configuration"
        } else {
            schema
        };
        result.responses = Evidence::new(
            Supported,
            format!("官方文档回退（非实时API；核对2026-11-09）：{url}；Responses字段：{schema}"),
        )
        .with_origin(EvidenceOrigin::OfficialReference {
            url: url.to_owned(),
            reviewed: "2026-11-09".to_owned(),
        });
    }
    // Gateway compatibility applies to actual text members, not guessed model IDs
    // or the upstream-native API names returned in Go's catalog.
    if context == AccessContext::OpenCodeGo
        && actual.is_some()
        && result.text_input.state == Supported
        && result.text_output.state == Supported
        && result.responses.state == Unknown
    {
        let url = "https://opencode.ai/docs/console/harnesses/";
        result.responses = Evidence::new(
            Supported,
            format!("官方Go网关文本模型Responses兼容（核对2026-11-09）：{url}"),
        )
        .with_origin(EvidenceOrigin::OfficialReference {
            url: url.to_owned(),
            reviewed: "2026-11-09".to_owned(),
        });
    }
    // Effort is current endpoint evidence, including previously unknown model IDs.
    if let Some(model) = actual
        && let Some(effort) = &model.effort
        && result.thinking.state != Unsupported
        && (!go || result.thinking.state == Unknown)
    {
        result.thinking = Evidence::new(
            if effort.levels.is_empty() {
                Support::Unknown
            } else {
                Support::Supported
            },
            if go {
                "当前端点目录/capabilities/reasoning/effort"
            } else {
                "当前端点目录/effort"
            },
        )
        .with_origin(EvidenceOrigin::Catalog {
            path: if go {
                "/capabilities/reasoning/effort"
            } else {
                "/effort"
            }
            .to_owned(),
            valid: true,
        });
    }
    result
}

pub(crate) fn reference_effort(
    service: &ServiceSettings,
    id: &str,
) -> Option<crate::model_facts::CapabilityMetadata> {
    let reference = crate::models_dev::lookup(service.backend, id);
    reference_effort_from(service, id, reference.as_ref().map(|entry| &entry.0))
}

pub(crate) fn reference_effort_from(
    service: &ServiceSettings,
    id: &str,
    reference: Option<&crate::models_dev::ModelsDevModel>,
) -> Option<crate::model_facts::CapabilityMetadata> {
    let context = AccessContext::new(service.backend, service.effective_url());
    let allowed = service.backend.is_google()
        || !matches!(
            context,
            AccessContext::Generic | AccessContext::Siwc | AccessContext::OpenCodeGo
        );
    if allowed && let Some(entry) = reference {
        if let Some(mut meta) = crate::models_dev::to_capability_metadata(&entry.reasoning) {
            // Preserve OpenAI gpt-5.4 documented default when models.dev omits it.
            if context == AccessContext::Openai
                && meta.default_level.is_none()
                && matches!(id, "gpt-5.4" | "gpt-5.4-2026-03-05")
                && meta.levels.iter().any(|l| l == "none")
            {
                meta.default_level = Some("none".to_owned());
            }
            return Some(meta);
        }
        return None;
    }
    None
}

pub(crate) fn field_issues(
    service: &ServiceSettings,
    id: &str,
    actual: Option<&CatalogModel>,
) -> Vec<crate::model_facts::FieldIssue> {
    use crate::model_facts::{CatalogField, FieldIssueKind, add_issue};
    let Some(actual) = actual else {
        return Vec::new();
    };
    let mut issues = actual.issues.clone();
    let reference = project(service, id, None);
    for (field, actual, official) in [
        (
            CatalogField::InputModalities,
            &actual.metadata.text_input,
            &reference.text_input,
        ),
        (
            CatalogField::OutputModalities,
            &actual.metadata.text_output,
            &reference.text_output,
        ),
    ] {
        if actual.state != Support::Unknown
            && official.state != Support::Unknown
            && actual.state != official.state
        {
            add_issue(&mut issues, field, FieldIssueKind::ReferenceDifference);
        }
    }
    let limits = crate::model_budget::capacity(service, id, None);
    for (field, actual, official) in [
        (CatalogField::Context, actual.context, limits.context),
        (CatalogField::Output, actual.output, limits.output),
    ] {
        if let (Some(actual), Some(official)) = (actual, official)
            && actual != official
        {
            add_issue(&mut issues, field, FieldIssueKind::ReferenceDifference);
        }
    }
    if let Some(effort) = &actual.effort
        && let Some(official) = reference_effort(service, id)
    {
        let actual_levels = effort
            .levels
            .iter()
            .collect::<std::collections::BTreeSet<_>>();
        let official_levels = official
            .levels
            .iter()
            .collect::<std::collections::BTreeSet<_>>();
        if actual_levels != official_levels {
            add_issue(
                &mut issues,
                CatalogField::EffortLevels,
                FieldIssueKind::ReferenceDifference,
            );
        }
        if let (Some(actual), Some(official)) = (&effort.default_level, &official.default_level)
            && actual != official
        {
            add_issue(
                &mut issues,
                CatalogField::EffortDefault,
                FieldIssueKind::ReferenceDifference,
            );
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_standard_provider_references_are_exact_and_keep_actual_negatives() {
        for (backend, models, protocol, levels) in [
            (
                "kimi_sdk",
                vec!["kimi-k3.1-pro", "kimi-k3.1-pro-highspeed", "kimi-k3"],
                "responses",
                vec!["low", "high", "max"],
            ),
            (
                "glm_sdk",
                vec!["glm-5.3", "glm-5.3-flash", "glm-5.3-flashx"],
                "chat_completions",
                vec!["low", "high", "max"],
            ),
            (
                "minimax_sdk",
                vec!["MiniMax-M3.1-Flash", "MiniMax-M3"],
                "chat_completions",
                vec!["low", "medium", "high", "xhigh", "max"],
            ),
        ] {
            let mut service: ServiceSettings = serde_json::from_value(
                serde_json::json!({"backend":backend,"base_url":"","auth":{"type":"none"}}),
            )
            .unwrap();
            let known_model = models[0];
            for id in models {
                let metadata = project(&service, id, None);
                assert_eq!(
                    metadata.applicability_for(protocol),
                    Support::Supported,
                    "{backend} {id}"
                );
                assert_eq!(metadata.thinking.state, Support::Supported);
                if id == "MiniMax-M3" {
                    assert!(reference_effort(&service, id).is_none());
                } else {
                    let effort = reference_effort(&service, id).unwrap();
                    assert_eq!(effort.levels, levels);
                    assert_eq!(effort.default_level.as_deref(), Some("max"));
                }
                let mut catalog =
                    crate::model_catalog::parse(&serde_json::json!({"data":[{"id":id}]})).unwrap();
                catalog[0].metadata.thinking =
                    Evidence::new(Support::Unsupported, "actual endpoint");
                catalog[0].metadata.tools = Evidence::new(Support::Unsupported, "actual endpoint");
                catalog[0].effort = Some(crate::model_facts::CapabilityMetadata {
                    levels: vec!["high".to_owned()],
                    default_level: None,
                });
                let actual = project(&service, id, Some(&catalog[0]));
                assert_eq!(actual.thinking.state, Support::Unsupported);
                assert_eq!(actual.tools.state, Support::Unsupported);
                catalog[0].effort = None;
                catalog[0].metadata.thinking =
                    Evidence::new(Support::Unknown, "invalid actual flag").with_origin(
                        EvidenceOrigin::Catalog {
                            path: "/supports_reasoning".to_owned(),
                            valid: false,
                        },
                    );
                assert_eq!(
                    project(&service, id, Some(&catalog[0])).thinking.state,
                    Support::Unknown
                );
            }
            assert_eq!(
                project(&service, "future-model", None).applicability_for(protocol),
                Support::Unknown
            );
            service.base_url = "https://proxy.example/v1/".to_owned();
            assert_eq!(
                project(&service, known_model, None).applicability_for(protocol),
                Support::Unknown
            );
            assert!(reference_effort(&service, known_model).is_none());
        }
    }

    #[test]
    fn go_gateway_reference_requires_actual_text_member_and_keeps_negative_facts() {
        let config: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut service = config.models.services["deepseek"].clone();
        service.backend = crate::app_config::ServiceBackend::OpencodeGo;
        service.base_url.clear();
        let mut catalog = crate::model_catalog::parse_go(&serde_json::json!({"data":[{
            "id":"arbitrary-current-model", "modalities":{"input":["text","image/jpeg"],"output":["text"]},
            "capabilities":{"tools":{"supported":true},"reasoning":{"supported":false,"effort":["high"]}},
            "api":{"chat-completions":{}}
        },{"id":"audio-model", "modalities":{"input":["audio/wav"],"output":["audio/wav"]}}]})).unwrap();
        let metadata = project(&service, &catalog[0].id, Some(&catalog[0]));
        assert_eq!(metadata.applicability_for("responses"), Support::Supported);
        assert_eq!(metadata.thinking.state, Support::Unsupported);
        assert!(
            matches!(metadata.responses.origin, Some(EvidenceOrigin::OfficialReference { url, .. }) if url == "https://opencode.ai/docs/console/harnesses/")
        );
        assert_eq!(
            project(&service, &catalog[0].id, None).responses.state,
            Support::Unknown
        );
        assert_eq!(
            project(&service, &catalog[1].id, Some(&catalog[1])).applicability_for("responses"),
            Support::Unsupported
        );
        catalog[0].metadata.responses = Evidence::new(Support::Unsupported, "actual catalog");
        assert_eq!(
            project(&service, &catalog[0].id, Some(&catalog[0]))
                .responses
                .state,
            Support::Unsupported
        );
        catalog[0].metadata.responses = Evidence::default();
        for endpoint in [
            "https://opencode.ai/inference/",
            "https://opencode.ai/zen/go/",
            "https://proxy.example/",
        ] {
            service.base_url = endpoint.to_owned();
            assert_eq!(
                project(&service, &catalog[0].id, Some(&catalog[0]))
                    .responses
                    .state,
                Support::Unknown
            );
        }
    }

    #[test]
    fn mimo_responses_references_keep_product_and_model_scope_without_fake_effort_levels() {
        use crate::app_config::ServiceBackend;
        let config: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut service = config.models.services["deepseek"].clone();
        for (backend, url, other_endpoint) in [
            (
                ServiceBackend::MimoApiSdk,
                "https://mimo.mi.com/docs/en-US/api/chat/responses",
                "https://token-plan-cn.xiaomimimo.com/v1/",
            ),
            (
                ServiceBackend::MimoTokenPlanSdk,
                "https://mimo.mi.com/docs/en-US/tokenplan/integration/codex-configuration",
                "https://api.xiaomimimo.com/v1/",
            ),
        ] {
            service.backend = backend;
            service.base_url.clear();
            for id in [
                "mimo-v2.6-flash",
                "mimo-v2.6-pro",
                "mimo-v2.6-pro-ultraspeed",
            ] {
                let metadata = project(&service, id, None);
                assert_eq!(metadata.applicability_for("responses"), Support::Supported);
                assert_eq!(
                    metadata.applicability_for("chat_completions"),
                    Support::Supported
                );
                assert!(matches!(
                    metadata.responses.origin,
                    Some(EvidenceOrigin::OfficialReference { url: reference, reviewed })
                        if reference == url && reviewed == "2026-11-09"
                ));
                assert!(reference_effort(&service, id).is_none());
                let mut catalog =
                    crate::model_catalog::parse(&serde_json::json!({"data":[{"id":id}]})).unwrap();
                catalog[0].metadata.responses =
                    Evidence::new(Support::Unsupported, "actual catalog");
                assert_eq!(
                    project(&service, id, Some(&catalog[0])).responses.state,
                    Support::Unsupported
                );
            }
            for id in ["mimo-v2.5", "mimo-v2.5-pro", "mimo-future"] {
                assert_eq!(
                    project(&service, id, None).responses.state,
                    Support::Unknown
                );
            }
            for endpoint in [other_endpoint, "https://proxy.example/v1/"] {
                service.base_url = endpoint.to_owned();
                assert_eq!(
                    project(&service, "mimo-v2.6-pro", None).responses.state,
                    Support::Unknown
                );
            }
        }
    }

    #[test]
    fn deepseek_responses_evidence_is_exact_endpoint_scoped_and_preserves_catalog_facts() {
        let config: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut service = config.models.services["deepseek"].clone();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url.clear();
        for id in ["deepseek-flash", "deepseek-v4-pro"] {
            let metadata = project(&service, id, None);
            assert_eq!(metadata.applicability_for("responses"), Support::Supported);
            assert_eq!(
                metadata.applicability_for("chat_completions"),
                Support::Supported
            );
            assert!(matches!(
                metadata.responses.origin,
                Some(EvidenceOrigin::OfficialReference { url, reviewed })
                    if url == "https://api-docs.deepseek.com/guides/responses_api/"
                        && reviewed == "2026-11-09"
            ));
            let effort = reference_effort(&service, id).unwrap();
            assert_eq!(effort.levels, ["low", "high", "max"]);
            assert_eq!(effort.default_level.as_deref(), Some("high"));
        }
        let catalog = crate::model_catalog::parse(&serde_json::json!({"data":[{
            "id":"deepseek-flash"
        }]}))
        .unwrap();
        let mut actual = catalog[0].clone();
        actual.metadata.responses = Evidence::new(Support::Unsupported, "actual catalog");
        assert_eq!(
            project(&service, "deepseek-flash", Some(&actual))
                .responses
                .state,
            Support::Unsupported
        );
        assert_eq!(
            project(&service, "deepseek-future", None).responses.state,
            Support::Unknown
        );
        let mut future = crate::model_catalog::parse(&serde_json::json!({
            "data":[{"id":"deepseek-future"}]
        }))
        .unwrap();
        future[0].metadata.responses = Evidence::new(Support::Supported, "actual catalog");
        assert_eq!(
            project(&service, "deepseek-future", Some(&future[0]))
                .responses
                .state,
            Support::Supported
        );
        service.base_url = "https://api.deepseek.com/".to_owned();
        assert_eq!(
            project(&service, "deepseek-flash", None).responses.state,
            Support::Supported
        );
        service.base_url = "https://proxy.example/v1".to_owned();
        assert_eq!(
            project(&service, "deepseek-flash", None).responses.state,
            Support::Unknown
        );
    }

    #[test]
    fn damaged_fields_block_only_their_own_official_fallback_and_valid_fields_stay_actual() {
        use crate::model_catalog::{CatalogField, FieldIssueKind};
        let config =
            crate::app_config::AppConfig::parse(include_str!("../config.example.json")).unwrap();
        let mut service = config
            .resolve_model(Some("deepseek"))
            .unwrap()
            .access_settings()
            .0
            .clone();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url.clear();
        let catalog = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"deepseek-flash","context_window":"fake-secret","max_output_tokens":8192,"input_modalities":["text",3],"effort":{"supported_levels":[]}},
            {"id":"deepseek-v4-pro","context_window":8192,"input_modalities":["audio"],"effort":{"supported_levels":["low"],"default_level":"low"}}
        ]})).unwrap();
        let broken = project(&service, &catalog[0].id, Some(&catalog[0]));
        assert_eq!(broken.text_input.state, Support::Unknown);
        assert_eq!(broken.text_output.state, Support::Supported);
        assert_eq!(broken.tools.state, Support::Supported);
        assert_eq!(broken.thinking.state, Support::Unknown);
        let capacity = crate::model_budget::capacity(&service, &catalog[0].id, Some(&catalog[0]));
        assert!(capacity.context.is_none());
        assert_eq!(capacity.output, Some(8192));
        let actual = project(&service, &catalog[1].id, Some(&catalog[1]));
        assert_eq!(actual.text_input.state, Support::Unsupported);
        let issues = field_issues(&service, &catalog[1].id, Some(&catalog[1]));
        for field in [
            CatalogField::Context,
            CatalogField::InputModalities,
            CatalogField::EffortLevels,
            CatalogField::EffortDefault,
        ] {
            assert!(issues.contains(&crate::model_catalog::FieldIssue {
                field,
                kind: FieldIssueKind::ReferenceDifference
            }));
        }
        assert!(catalog[1].issues.is_empty());
        assert_eq!(
            crate::model_budget::capacity(&service, &catalog[1].id, Some(&catalog[1])).context,
            Some(8192)
        );
        service.base_url = "https://proxy.example/v1".to_owned();
        assert!(field_issues(&service, &catalog[1].id, Some(&catalog[1])).is_empty());
        assert_eq!(
            project(&service, &catalog[0].id, Some(&catalog[0]))
                .text_output
                .state,
            Support::Unknown
        );
    }
    #[test]
    fn exact_reference_and_actual_modalities_keep_unknown_and_overrides_honest() {
        let document =
            crate::app_config::AppConfig::parse(include_str!("../config.example.json")).unwrap();
        let model = document.resolve_model(Some("deepseek")).unwrap();
        let mut service = model.access_settings().0.clone();
        service.base_url.clear();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        assert_eq!(
            project(&service, "deepseek-flash", None).applicability(),
            Support::Supported
        );
        assert_eq!(
            project(&service, "deepseek-future", None).applicability(),
            Support::Unknown
        );
        let actual = crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"deepseek-flash", "input_modalities":["audio"],"output_modalities":["text"]}]})).unwrap();
        assert_eq!(
            project(&service, "deepseek-flash", Some(&actual[0])).applicability(),
            Support::Unsupported
        );
        service.backend = crate::app_config::ServiceBackend::Custom;
        assert_eq!(
            project(&service, "deepseek-flash", None).applicability(),
            Support::Unknown
        );
    }

    #[test]
    fn endpoint_override_and_audio_evidence_are_field_specific() {
        let config =
            crate::app_config::AppConfig::parse(include_str!("../config.example.json")).unwrap();
        let model = config.resolve_model(Some("deepseek")).unwrap();
        let mut service = model.access_settings().0.clone();
        service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
        service.base_url.clear();
        let asr = project(&service, "mimo-v2.5-asr", None);
        assert_eq!(asr.text_input.state, Support::Unsupported);
        assert_eq!(asr.text_output.state, Support::Supported);
        assert_eq!(asr.chat.state, Support::Supported);
        assert_eq!(asr.tools.state, Support::Unknown);
        assert_eq!(asr.thinking.state, Support::Unknown);
        assert!(asr.refusal().is_some());
        let tts = project(&service, "mimo-v2.5-tts", None);
        assert_eq!(tts.text_input.state, Support::Supported);
        assert_eq!(tts.text_output.state, Support::Unsupported);
        assert_eq!(tts.tools.state, Support::Unknown);
        assert_eq!(tts.thinking.state, Support::Unknown);
        service.base_url = "https://proxy.example/v1".to_owned();
        assert_eq!(
            project(&service, "mimo-v2.5-asr", None).applicability(),
            Support::Unknown
        );
        let actual = crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"new-id", "input_modalities":["text","image"],"output_modalities":["text"],"effort":{"supported_levels":["low"],"default_level":"low"}}]})).unwrap();
        let projected = project(&service, "new-id", Some(&actual[0]));
        assert_eq!(projected.text_input.state, Support::Supported);
        assert_eq!(projected.thinking.state, Support::Supported);
        assert_eq!(projected.tools.state, Support::Unknown);
        assert!(projected.refusal().is_none());
    }

    #[test]
    fn openai_reasoning_reference_has_model_specific_levels() {
        let config: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut service = config.models.services["deepseek"].clone();
        service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
        service.base_url.clear();
        assert_eq!(
            project(&service, "gpt-6.1-sol", None).thinking.state,
            Support::Supported
        );
        let levels = reference_effort(&service, "gpt-6.1-sol").unwrap().levels;
        assert_eq!(levels, ["low", "medium", "high", "xhigh", "max"]);
        assert!(!levels.iter().any(|level| level == "none"));
        assert_eq!(
            reference_effort(&service, "gpt-5.4").unwrap().levels,
            ["none", "low", "medium", "high", "xhigh"]
        );
        service.base_url = "https://proxy.example/v1/".to_owned();
        assert!(reference_effort(&service, "gpt-6.1-sol").is_none());
    }

    #[test]
    fn openai_evidence_is_protocol_specific_exact_and_endpoint_scoped() {
        let config: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut service = config.models.services["deepseek"].clone();
        service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
        service.base_url.clear();
        let known = project(&service, "gpt-5.4", None);
        assert_eq!(known.applicability_for("responses"), Support::Supported);
        assert_eq!(known.applicability(), Support::Unknown);
        assert_eq!(
            project(&service, "gpt-4.1", None).thinking.state,
            Support::Unsupported
        );
        assert!(
            project(&service, "text-embedding-3-small", None)
                .refusal_for("responses")
                .is_some()
        );
        assert_eq!(
            project(&service, "gpt-future", None).applicability_for("responses"),
            Support::Unknown
        );
        service.base_url = "https://proxy.example/v1/".to_owned();
        assert_eq!(
            project(&service, "gpt-5.4", None).applicability_for("responses"),
            Support::Unknown
        );
        let old: ModelMetadata = serde_json::from_value(
            serde_json::json!({"chat":{"state":"Supported","source":"old cache"}}),
        )
        .unwrap();
        assert_eq!(old.responses.state, Support::Unknown);
    }

    #[test]
    fn old_catalog_cache_preserves_preferences_and_last_selection() {
        let mut memory = crate::model_memory::ModelMemory::empty().unwrap();
        memory.preferences.insert(
            "profile".to_owned(),
            crate::model_memory::Preference {
                scope: "scope".to_owned(),
                policy: clew::ReasoningPolicy::Off,
            },
        );
        memory.last_selection = Some(crate::model_memory::LastSelection {
            profile: "profile".to_owned(),
            scope: "scope".to_owned(),
        });
        memory.catalogs.insert(
            "service".to_owned(),
            crate::model_memory::Catalog {
                updated_at_unix_seconds: None,
                scope: "scope".to_owned(),
                models: crate::model_catalog::parse(
                    &serde_json::json!({"data":[{"id":"old-model"}]}),
                )
                .unwrap(),
            },
        );
        let mut old: serde_json::Value =
            serde_json::from_slice(&memory.encode_cache().unwrap()).unwrap();
        old["catalogs"]["service"]["models"][0]
            .as_object_mut()
            .unwrap()
            .remove("metadata");
        old["catalogs"]["service"]["models"][0]
            .as_object_mut()
            .unwrap()
            .remove("issues");
        old["catalogs"]["service"]
            .as_object_mut()
            .unwrap()
            .remove("updated_at_unix_seconds");
        let mut decoded =
            crate::model_memory::ModelMemory::decode(&memory.encode().unwrap()).unwrap();
        decoded
            .restore_cache(&serde_json::to_vec(&old).unwrap())
            .unwrap();
        assert_eq!(decoded.preferences.len(), 1);
        assert!(decoded.catalogs["service"].models[0].issues.is_empty());
        assert!(
            decoded.catalogs["service"]
                .updated_at_unix_seconds
                .is_none()
        );
        assert_eq!(decoded.last_selection.unwrap().profile, "profile");
        assert_eq!(
            decoded.catalogs["service"].models[0]
                .metadata
                .applicability(),
            Support::Unknown
        );
    }
}
