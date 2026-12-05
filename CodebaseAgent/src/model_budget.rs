//! Initial runtime budgets, distinct from a service's capacity limits.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CapacityOrigin {
    #[default]
    Unknown,
    Catalog,
    Official,
    Fallback,
}
impl CapacityOrigin {
    pub fn is_unknown(&self) -> bool {
        *self == Self::Unknown
    }
}
#[derive(Clone, Default)]
pub(crate) struct CapacityFacts {
    pub context: Option<u64>,
    pub output: Option<u64>,
    pub context_source: String,
    pub output_source: String,
    pub context_origin: CapacityOrigin,
    pub output_origin: CapacityOrigin,
}

pub(crate) fn capacity(
    service: &crate::app_config::ServiceSettings,
    id: &str,
    actual: Option<&crate::model_facts::CatalogModel>,
) -> CapacityFacts {
    use crate::access_diagnostics::AccessContext;
    let mut facts = actual.map_or_else(CapacityFacts::default, |model| CapacityFacts {
        context: model.context,
        output: model.output,
        context_source: model.context_source.clone(),
        output_source: model.output_source.clone(),
        context_origin: if model.context.is_some() {
            CapacityOrigin::Catalog
        } else {
            CapacityOrigin::Unknown
        },
        output_origin: if model.output.is_some() {
            CapacityOrigin::Catalog
        } else {
            CapacityOrigin::Unknown
        },
    });
    let official = match (
        AccessContext::new(service.backend, service.effective_url()),
        id,
    ) {
        (AccessContext::Openai, "gpt-5.4" | "gpt-5.4-2026-03-05") => Some((
            1_050_000,
            128_000,
            "https://developers.openai.com/api/docs/models/gpt-5.4",
        )),
        (AccessContext::Openai, "gpt-6.1-sol") => Some((
            1_050_000,
            128_000,
            "https://developers.openai.com/api/docs/models/gpt-6.1-sol",
        )),
        (AccessContext::Openai, "gpt-4.1" | "gpt-4.1-2025-04-14") => Some((
            1_047_576,
            32_768,
            "https://developers.openai.com/api/docs/models/gpt-4.1",
        )),
        (AccessContext::Deepseek, "deepseek-flash" | "deepseek-v4-pro") => Some((
            1_048_576,
            393_216,
            "https://api-docs.deepseek.com/api/list-models/",
        )),
        (
            AccessContext::MimoApi | AccessContext::MimoTokenPlan,
            "mimo-v2.6-pro" | "mimo-v2.6-flash",
        ) => Some((
            1_048_576,
            131_072,
            "https://mimo.mi.com/docs/en-US/tokenplan/integration/opencode",
        )),
        (AccessContext::Kimi, "kimi-k3.1-pro" | "kimi-k3.1-pro-highspeed" | "kimi-k3") => Some((
            1_000_000,
            1_048_576,
            "https://platform.kimi.ai/docs/api/responses",
        )),
        (AccessContext::Glm, "glm-5.3") => Some((
            1_000_000,
            131_072,
            "https://docs.bigmodel.cn/cn/guide/models/text/glm-5.3",
        )),
        (AccessContext::Glm, "glm-5.3-flash" | "glm-5.3-flashx") => Some((
            1_000_000,
            131_072,
            "https://docs.bigmodel.cn/cn/guide/models/vlm/glm-5.3-flash",
        )),
        (AccessContext::MiniMax, "MiniMax-M3.1-Flash" | "MiniMax-M3") => Some((
            1_000_000,
            524_288,
            "https://platform.minimax.cn/docs/api-reference/text-chat",
        )),
        _ => None,
    };
    let vertex = (service.backend == crate::app_config::ServiceBackend::GoogleVertex)
        .then(|| crate::model_catalog::vertex_catalog::capacity(id))
        .flatten();
    if let Some((context, output, url)) = official
        .or_else(|| vertex.map(|(context, output, url, _)| (context, output, url)))
        .or_else(|| crate::model_catalog::google_reference::capacity(service, id))
    {
        let access = AccessContext::new(service.backend, service.effective_url());
        let reviewed = if let Some((_, _, _, version)) = vertex {
            version
        } else if service.backend.is_google() {
            crate::model_catalog::google_reference::REVIEWED
        } else if matches!(
            access,
            AccessContext::Kimi | AccessContext::Glm | AccessContext::MiniMax
        ) {
            "2026-11-09"
        } else {
            "2026-10-13"
        };
        let source = format!("官方参考（核对{reviewed}；非实时API）：{url}");
        if facts.context.is_none()
            && !actual
                .is_some_and(|model| model.has_issue(crate::model_facts::CatalogField::Context))
        {
            facts.context = Some(context);
            facts.context_source = if matches!(access, AccessContext::Kimi | AccessContext::Glm) {
                format!("{source}；文档1M的保守投影1,000,000")
            } else {
                source.clone()
            };
            facts.context_origin = CapacityOrigin::Official;
        }
        if facts.output.is_none()
            && !actual
                .is_some_and(|model| model.has_issue(crate::model_facts::CatalogField::Output))
        {
            facts.output = Some(output);
            facts.output_source = source;
            facts.output_origin = CapacityOrigin::Official;
        }
    }
    facts
}

impl CapacityFacts {
    pub fn detail_rows_localized(
        &self,
        profile: &crate::app_config::ProfileSettings,
        locale: &codebase_agent::i18n::LocaleSnapshot,
    ) -> Vec<(String, String)> {
        use codebase_agent::i18n::messages;
        fn tokens(value: u64) -> String {
            if value >= 1_000_000 {
                format!("{:.2}M", value as f64 / 1_000_000.0)
            } else if value >= 1000 {
                format!("{:.0}K", value as f64 / 1000.0)
            } else {
                value.to_string()
            }
        }
        let mode = |mode: crate::app_config::BudgetMode| {
            locale.format(&if mode == crate::app_config::BudgetMode::Auto {
                messages::panel_budget_auto()
            } else {
                messages::panel_model_manual()
            })
        };
        let limit = |value: Option<u64>, origin: CapacityOrigin| {
            value.map_or_else(
                || locale.format(&messages::panel_limit_unknown()),
                |value| {
                    format!(
                        "{} · {}",
                        tokens(value),
                        locale.format(&if origin == CapacityOrigin::Catalog {
                            messages::panel_source_catalog()
                        } else {
                            messages::panel_source_official()
                        })
                    )
                },
            )
        };
        let source = locale.format(&match profile.automatic_context_origin {
            CapacityOrigin::Catalog => messages::panel_source_catalog(),
            CapacityOrigin::Official => messages::panel_source_official(),
            CapacityOrigin::Fallback => messages::panel_source_fallback(),
            CapacityOrigin::Unknown => messages::panel_limit_unknown(),
        });
        vec![
            (
                locale.format(&messages::panel_budget_context()),
                format!(
                    "{} · {}",
                    tokens(profile.context_window_tokens),
                    mode(profile.context_mode)
                ),
            ),
            (
                locale.format(&messages::panel_budget_output()),
                tokens(profile.max_output_tokens),
            ),
            (
                locale.format(&messages::panel_budget_compaction()),
                format!(
                    "{} · {}",
                    tokens(profile.compact_threshold_tokens),
                    mode(profile.compact_threshold_mode)
                ),
            ),
            (
                locale.format(&messages::panel_budget_output_limit()),
                limit(self.output, self.output_origin),
            ),
            (locale.format(&messages::panel_budget_source()), source),
            (
                locale.format(&messages::panel_budget_context_limit()),
                limit(self.context, self.context_origin),
            ),
        ]
    }
}

pub(crate) struct InitialBudget {
    pub context: u64,
    pub output: u64,
    pub compact_threshold: u64,
}

// SDK fallbacks are independent client policy, not Custom form defaults.
const SDK_FALLBACK_CONTEXT_TOKENS: u64 = 262_144;
const SDK_FALLBACK_OUTPUT_TOKENS: u64 = 8192;

#[cfg(test)]
pub(crate) fn initial_sdk(
    service: &crate::app_config::ServiceSettings,
    id: &str,
    capacity: &CapacityFacts,
) -> Result<InitialBudget, String> {
    initial_sdk_text(service, id, capacity).map_err(|error| {
        codebase_agent::i18n::LocaleSnapshot::new("en")
            .unwrap()
            .text(&error)
    })
}
pub(crate) fn initial_sdk_text(
    service: &crate::app_config::ServiceSettings,
    id: &str,
    capacity: &CapacityFacts,
) -> Result<InitialBudget, codebase_agent::i18n::Text> {
    use crate::access_diagnostics::AccessContext;
    // Initial request budgets are separate from capacity ceilings and from each
    // provider's profile reasoning default. Older references were checked 2026-10-13:
    // https://api-docs.deepseek.com/api/create-chat-completion/
    // https://mimo.mi.com/docs/en-US/api/chat/openai-api
    let output_default = match (
        AccessContext::new(service.backend, service.effective_url()),
        id,
    ) {
        (AccessContext::Deepseek, "deepseek-flash" | "deepseek-v4-pro") => 8192,
        (
            AccessContext::MimoApi | AccessContext::MimoTokenPlan,
            "mimo-v2.6-flash" | "mimo-v2.6-pro" | "mimo-v2.6-pro-ultraspeed" | "mimo-v2.5-pro",
        ) => 131_072,
        (AccessContext::MimoApi | AccessContext::MimoTokenPlan, "mimo-v2.5") => 32_768,
        (AccessContext::Kimi, "kimi-k3.1-pro" | "kimi-k3.1-pro-highspeed" | "kimi-k3")
        | (AccessContext::Glm, "glm-5.3" | "glm-5.3-flash" | "glm-5.3-flashx")
        | (AccessContext::MiniMax, "MiniMax-M3.1-Flash" | "MiniMax-M3") => 131_072,
        _ => SDK_FALLBACK_OUTPUT_TOKENS,
    };
    let context = capacity.context.unwrap_or(SDK_FALLBACK_CONTEXT_TOKENS);
    if context < 2 || capacity.output == Some(0) {
        return Err(codebase_agent::i18n::messages::budget_insufficient().into());
    }
    let output = output_default
        .min(capacity.output.unwrap_or(output_default))
        .min(context - 1);
    let available = u128::from(context - output);
    Ok(InitialBudget {
        context,
        output,
        compact_threshold: ((available * 4 / 5) as u64).max(1),
    })
}

/// Update only opt-in automatic budgets. Request output/reserve remain user policy.
pub(crate) fn synchronize(
    profile: &mut crate::app_config::ProfileSettings,
    facts: &CapacityFacts,
    scope: &str,
) -> Result<bool, codebase_agent::i18n::Text> {
    use crate::app_config::BudgetMode;
    let mut next = profile.clone();
    if next.context_mode == BudgetMode::Auto {
        if facts.context.is_some_and(|value| value < 2) {
            return Err(codebase_agent::i18n::messages::budget_insufficient().into());
        }
        let same_scope = next.automatic_context_scope.as_deref() == Some(scope);
        let keep_catalog = same_scope
            && next.automatic_context_origin == CapacityOrigin::Catalog
            && facts.context_origin != CapacityOrigin::Catalog;
        if !keep_catalog {
            if let Some(value) = facts.context {
                next.context_window_tokens = value;
                next.automatic_context_origin = facts.context_origin;
            } else if !same_scope {
                next.context_window_tokens = SDK_FALLBACK_CONTEXT_TOKENS;
                next.automatic_context_origin = CapacityOrigin::Fallback;
            }
        }
        next.automatic_context_scope = Some(scope.to_owned());
    }
    let available = next
        .context_window_tokens
        .checked_sub(next.output_reserve_tokens)
        .filter(|available| *available > 0)
        .ok_or_else(codebase_agent::i18n::messages::budget_insufficient)?;
    if next.compact_threshold_mode == BudgetMode::Auto {
        next.compact_threshold_tokens = ((u128::from(available) * 4 / 5) as u64).max(1);
    }
    codebase_agent::TokenContextPolicy::new(
        next.context_window_tokens,
        next.output_reserve_tokens,
        next.compact_threshold_tokens,
    )
    .map_err(|_| codebase_agent::i18n::messages::budget_insufficient())?;
    let changed = next != *profile;
    *profile = next;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glm_minimax_initial_request_budgets_do_not_claim_maximum_output() {
        for (backend, model, ceiling) in [
            (
                crate::app_config::ServiceBackend::GlmSdk,
                "glm-5.3",
                131_072,
            ),
            (
                crate::app_config::ServiceBackend::MinimaxSdk,
                "MiniMax-M3.1-Flash",
                524_288,
            ),
        ] {
            let service = sdk_service(backend);
            let facts = capacity(&service, model, None);
            assert_eq!(facts.context_origin, CapacityOrigin::Official);
            assert_eq!(facts.output, Some(ceiling));
            let initial = initial_sdk(&service, model, &facts).unwrap();
            assert_eq!(initial.output, 131_072);
            assert_eq!(
                initial.compact_threshold,
                (initial.context - initial.output) * 4 / 5
            );
        }
    }
    #[test]
    fn kimi_budget_keeps_request_default_distinct_from_capacity_and_uses_actual_context_first() {
        let mut service = sdk_service(crate::app_config::ServiceBackend::KimiSdk);
        let facts = capacity(&service, "kimi-k3.1-pro", None);
        assert_eq!(
            (facts.context, facts.output),
            (Some(1_000_000), Some(1_048_576))
        );
        assert_eq!(facts.context_origin, CapacityOrigin::Official);
        assert!(facts.context_source.contains("1M"));
        let budget = initial_sdk(&service, "kimi-k3.1-pro", &facts).unwrap();
        assert_eq!((budget.context, budget.output), (1_000_000, 131_072));
        let actual = crate::model_catalog::parse(
            &serde_json::json!({"data":[{"id":"kimi-k3.1-pro","context_length":1_048_576}]}),
        )
        .unwrap();
        let facts = capacity(&service, "kimi-k3.1-pro", Some(&actual[0]));
        assert_eq!(facts.context, Some(1_048_576));
        assert_eq!(facts.context_origin, CapacityOrigin::Catalog);
        service.base_url = "https://proxy.invalid/v1/".into();
        assert!(capacity(&service, "kimi-k3.1-pro", None).context.is_none());
    }
    fn sdk_service(
        backend: crate::app_config::ServiceBackend,
    ) -> crate::app_config::ServiceSettings {
        let config =
            crate::app_config::AppConfig::parse(include_str!("../config.example.json")).unwrap();
        let mut service = config
            .resolve_model(Some("deepseek"))
            .unwrap()
            .access_settings()
            .0
            .clone();
        service.backend = backend;
        service.base_url.clear();
        service
    }
    fn initial(context: Option<u64>, output: Option<u64>) -> Result<InitialBudget, String> {
        initial_sdk(
            &sdk_service(crate::app_config::ServiceBackend::DeepseekSdk),
            "deepseek-flash",
            &CapacityFacts {
                context,
                output,
                ..Default::default()
            },
        )
    }

    #[test]
    fn capacity_uses_exact_scoped_references_and_preserves_endpoint_fields() {
        let config =
            crate::app_config::AppConfig::parse(include_str!("../config.example.json")).unwrap();
        let model = config.resolve_model(Some("deepseek")).unwrap();
        let mut service = model.access_settings().0.clone();
        service.base_url.clear();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        let official = capacity(&service, "deepseek-flash", None);
        assert_eq!(
            (official.context, official.output),
            (Some(1_048_576), Some(393_216))
        );
        let catalog = crate::model_catalog::parse(&serde_json::json!({"data":[{
            "id":"deepseek-flash", "context_window":8192
        }]}))
        .unwrap();
        let mixed = capacity(&service, "deepseek-flash", Some(&catalog[0]));
        assert_eq!(mixed.context, Some(8192));
        assert!(mixed.context_source.starts_with("目录"));
        assert!(mixed.output_source.contains("2026-10-13"));
        assert!(
            capacity(&service, "deepseek-future", None)
                .context
                .is_none()
        );
        service.base_url = "https://proxy.example/v1".to_owned();
        assert!(capacity(&service, "deepseek-flash", None).context.is_none());
        service.backend = crate::app_config::ServiceBackend::Custom;
        service.base_url = "https://api.deepseek.com".to_owned();
        assert!(capacity(&service, "deepseek-flash", None).output.is_none());
        service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
        service.base_url.clear();
        assert_eq!(
            capacity(&service, "mimo-v2.6-pro", None).context,
            Some(1_048_576)
        );
        assert!(capacity(&service, "mimo-v2.5-pro", None).context.is_none());
    }

    #[test]
    fn automatic_context_tracks_metadata_preserves_last_good_and_isolates_scope() {
        use crate::app_config::{BudgetMode, ConfigFile};
        let document: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut profile = document.models.profiles["strata"].clone();
        profile.context_mode = BudgetMode::Auto;
        profile.compact_threshold_mode = BudgetMode::Auto;
        let facts = CapacityFacts {
            context: Some(900_000),
            output: Some(128_000),
            context_origin: CapacityOrigin::Catalog,
            ..Default::default()
        };
        assert!(synchronize(&mut profile, &facts, "scope-a/model").is_ok_and(|changed| changed));
        assert_eq!(profile.context_window_tokens, 900_000);
        assert_eq!(profile.max_output_tokens, 8192);
        assert_eq!(profile.output_reserve_tokens, 8192);
        assert_eq!(profile.compact_threshold_tokens, (900_000 - 8192) * 4 / 5);
        let accepted = profile.clone();
        assert!(!synchronize(&mut profile, &CapacityFacts::default(), "scope-a/model").unwrap());
        let official = CapacityFacts {
            context: Some(1_050_000),
            context_origin: CapacityOrigin::Official,
            ..Default::default()
        };
        assert!(!synchronize(&mut profile, &official, "scope-a/model").unwrap());
        assert!(profile == accepted);
        synchronize(&mut profile, &CapacityFacts::default(), "scope-b/model").unwrap();
        assert_eq!(profile.context_window_tokens, 262_144);
        assert_eq!(profile.automatic_context_origin, CapacityOrigin::Fallback);
        synchronize(&mut profile, &official, "scope-b/model").unwrap();
        assert_eq!(profile.context_window_tokens, 1_050_000);
        assert_eq!(profile.automatic_context_origin, CapacityOrigin::Official);
    }

    #[test]
    fn manual_context_and_threshold_survive_refresh_and_invalid_updates_are_atomic() {
        use crate::app_config::{BudgetMode, ConfigFile};
        let document: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut profile = document.models.profiles["strata"].clone();
        assert_eq!(profile.context_mode, BudgetMode::Manual);
        assert_eq!(profile.compact_threshold_mode, BudgetMode::Manual);
        let old = profile.clone();
        let facts = CapacityFacts {
            context: Some(50_000),
            context_origin: CapacityOrigin::Catalog,
            ..Default::default()
        };
        assert!(!synchronize(&mut profile, &facts, "scope").unwrap());
        assert!(profile == old);
        profile.context_mode = BudgetMode::Auto;
        let old = profile.clone();
        assert!(synchronize(&mut profile, &facts, "scope").is_err());
        assert!(profile == old);
        profile.compact_threshold_mode = BudgetMode::Auto;
        synchronize(&mut profile, &facts, "scope").unwrap();
        assert_eq!(profile.context_window_tokens, 50_000);
        let invalid = CapacityFacts {
            context: Some(1),
            context_origin: CapacityOrigin::Catalog,
            ..Default::default()
        };
        let old = profile.clone();
        assert!(synchronize(&mut profile, &invalid, "scope").is_err());
        assert!(profile == old);
    }

    #[test]
    fn sol_official_context_fills_missing_catalog_limits_without_changing_request_output_default() {
        let service = sdk_service(crate::app_config::ServiceBackend::OpenaiSdk);
        let facts = capacity(&service, "gpt-6.1-sol", None);
        assert_eq!(facts.context, Some(1_050_000));
        assert_eq!(facts.output, Some(128_000));
        let budget = initial_sdk(&service, "gpt-6.1-sol", &facts).unwrap();
        assert_eq!(budget.context, 1_050_000);
        assert_eq!(budget.output, 8192);
    }

    #[test]
    fn sdk_uses_full_context_and_explicit_request_default() {
        let budget = initial(Some(1_048_576), Some(393_216)).unwrap();
        assert_eq!((budget.context, budget.output), (1_048_576, 8192));
        assert_eq!(budget.compact_threshold, (1_048_576 - 8192) * 4 / 5);
    }

    #[test]
    fn missing_limits_keep_defaults_and_small_limits_constrain_them() {
        let unknown = initial(None, None).unwrap();
        assert_eq!((unknown.context, unknown.output), (262_144, 8192));
        let small = initial(Some(8192), Some(2048)).unwrap();
        assert_eq!((small.context, small.output), (8192, 2048));
        assert_eq!(small.compact_threshold, (8192 - 2048) * 4 / 5);
    }

    #[test]
    fn output_leaves_input_space_and_impossible_limits_fail() {
        for context in [2, 3, 100, 4096] {
            let budget = initial(Some(context), Some(8192)).unwrap();
            assert!(budget.output < budget.context);
            codebase_agent::TokenContextPolicy::new(
                budget.context,
                budget.output,
                budget.compact_threshold,
            )
            .unwrap();
        }
        assert!(initial(Some(1), None).is_err());
        assert!(initial(Some(0), None).is_err());
        assert!(initial(None, Some(0)).is_err());
    }

    #[test]
    fn sdk_defaults_follow_exact_model_and_endpoint_not_service_output_maximum() {
        use crate::app_config::ServiceBackend;
        let deepseek = sdk_service(ServiceBackend::DeepseekSdk);
        let facts = capacity(&deepseek, "deepseek-flash", None);
        let budget = initial_sdk(&deepseek, "deepseek-flash", &facts).unwrap();
        assert_eq!((budget.context, budget.output), (1_048_576, 8192));
        for backend in [ServiceBackend::MimoApiSdk, ServiceBackend::MimoTokenPlanSdk] {
            let service = sdk_service(backend);
            for (id, output) in [
                ("mimo-v2.6-flash", 131_072),
                ("mimo-v2.6-pro", 131_072),
                ("mimo-v2.6-pro-ultraspeed", 131_072),
                ("mimo-v2.5-pro", 131_072),
                ("mimo-v2.5", 32_768),
                ("mimo-unknown", 8192),
            ] {
                let facts = CapacityFacts {
                    context: Some(2_000_000),
                    output: Some(393_216),
                    ..Default::default()
                };
                let budget = initial_sdk(&service, id, &facts).unwrap();
                assert_eq!((budget.context, budget.output), (2_000_000, output));
            }
            let mut override_service = service;
            override_service.base_url = "https://proxy.example/v1".to_owned();
            let unknown = capacity(&override_service, "mimo-v2.6-pro", None);
            let budget = initial_sdk(&override_service, "mimo-v2.6-pro", &unknown).unwrap();
            assert_eq!((budget.context, budget.output), (262_144, 8192));
            assert!(unknown.context.is_none() && unknown.output.is_none());
        }
    }

    #[test]
    fn actual_capacity_bounds_default_and_large_context_does_not_overflow() {
        let service = sdk_service(crate::app_config::ServiceBackend::MimoApiSdk);
        let facts = CapacityFacts {
            context: Some(1_048_576),
            output: Some(4096),
            ..Default::default()
        };
        let budget = initial_sdk(&service, "mimo-v2.6-pro", &facts).unwrap();
        assert_eq!((budget.context, budget.output), (1_048_576, 4096));
        let budget = initial(Some(u64::MAX), None).unwrap();
        assert_eq!(budget.context, u64::MAX);
        assert_eq!(
            budget.compact_threshold,
            ((u128::from(u64::MAX - 8192) * 4) / 5) as u64
        );
    }
}
