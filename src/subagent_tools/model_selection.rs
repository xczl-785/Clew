//! Model-list output and explicit child-model selection.
use super::{AppConfig, ForkHistory, ToolResult, failed};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpawnArguments {
    pub(super) task_name: String,
    pub(super) isolation: Option<String>,
    pub(super) message: String,
    #[serde(default)]
    pub(super) fork_turns: ForkHistory,
    pub(super) model_profile: Option<String>,
    pub(super) reasoning_effort: Option<String>,
}

/// Deliberately excludes endpoint hints, authentication and service options.
#[derive(Serialize)]
struct ModelChoice<'a> {
    profile_id: &'a str,
    service_id: &'a str,
    service_name: &'a str,
    model: &'a str,
    display_name: Option<&'a str>,
    default_reasoning: &'a clew::ReasoningPolicy,
}

fn model_choices(settings: &AppConfig) -> Vec<ModelChoice<'_>> {
    let models = settings.models();
    models
        .profiles
        .iter()
        .map(|(id, profile)| {
            let service = &models.services[&profile.service];
            ModelChoice {
                profile_id: id,
                service_id: &profile.service,
                service_name: service.display_name.as_deref().unwrap_or(&profile.service),
                model: &profile.model,
                display_name: profile.display_name.as_deref(),
                default_reasoning: &profile.reasoning,
            }
        })
        .collect()
}

fn normalized_model_name(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

impl ModelChoice<'_> {
    fn matches_model(&self, normalized: &str) -> bool {
        normalized_model_name(self.model) == normalized
            || self
                .display_name
                .is_some_and(|name| normalized_model_name(name) == normalized)
    }

    fn contains(&self, query: &str) -> bool {
        [
            self.profile_id,
            self.service_id,
            self.service_name,
            self.model,
            self.display_name.unwrap_or(""),
        ]
        .iter()
        .any(|field| field.to_lowercase().contains(query))
    }
}

// Bound both the number of entries and their serialized bytes, including errors.
fn bounded_model_choices(
    choices: &[ModelChoice<'_>],
    limit: usize,
) -> (Vec<serde_json::Value>, bool) {
    const MAX_BYTES: usize = 32 * 1024;
    let mut entries = Vec::new();
    let mut bytes = 2;
    for choice in choices.iter().take(limit) {
        let value = serde_json::to_value(choice).expect("model choice serializes");
        let size = value.to_string().len() + usize::from(!entries.is_empty());
        if bytes + size > MAX_BYTES {
            break;
        }
        bytes += size;
        entries.push(value);
    }
    let truncated = entries.len() < choices.len();
    (entries, truncated)
}

pub(super) fn resolve_subagent_profile(
    settings: &AppConfig,
    selection: &str,
) -> Result<String, ToolResult> {
    if settings.models().profiles.contains_key(selection) {
        return Ok(selection.to_owned());
    }
    let normalized = normalized_model_name(selection);
    let qualified = selection
        .split_once('/')
        .map(|(service, model)| (normalized_model_name(service), normalized_model_name(model)));
    // Each profile is visited once, even if several aliases match it.
    let choices = model_choices(settings);
    let mut matches: Vec<_> = choices
        .into_iter()
        .filter(|choice| {
            choice.matches_model(&normalized)
                || qualified.as_ref().is_some_and(|(service, model)| {
                    (normalized_model_name(choice.service_id) == *service
                        || normalized_model_name(choice.service_name) == *service)
                        && choice.matches_model(model)
                })
        })
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0].profile_id.to_owned());
    }
    let (code, limit) = if matches.is_empty() {
        // Suggestions are deliberately simple substring hints, never an implicit choice.
        matches = model_choices(settings)
            .into_iter()
            .filter(|choice| {
                !normalized.is_empty()
                    && [
                        Some(choice.model),
                        choice.display_name,
                        Some(choice.profile_id),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|name| {
                        let name = normalized_model_name(name);
                        name.contains(&normalized) || normalized.contains(&name)
                    })
            })
            .collect();
        ("InvalidSubagentModel", 10)
    } else {
        ("AmbiguousSubagentModel", 20)
    };
    let (candidates, truncated) = bounded_model_choices(&matches, limit);
    Err(ToolResult::failure(
        json!({"error":{"code":code,"candidates":candidates,"truncated":truncated}}).to_string(),
    ))
}

pub(super) const REASONING_EFFORTS: &[&str] = &[
    "off",
    "service_default",
    "enabled",
    "minimal",
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
];

pub(super) fn reasoning_policy(value: &str) -> Result<clew::ReasoningPolicy, ToolResult> {
    use clew::ReasoningPolicy;
    match value {
        "off" => Ok(ReasoningPolicy::Off),
        "service_default" => Ok(ReasoningPolicy::ServiceDefault),
        "enabled" => Ok(ReasoningPolicy::Enabled { effort: None }),
        effort if REASONING_EFFORTS.contains(&effort) => Ok(ReasoningPolicy::Enabled {
            effort: Some(effort.to_owned()),
        }),
        _ => Err(failed("InvalidSubagentReasoning")),
    }
}

pub(super) fn resolve_subagent_model(
    settings: &AppConfig,
    previous_settings: &AppConfig,
    parent: &crate::app_config::ResolvedModel,
    args: &SpawnArguments,
) -> Result<crate::app_config::ResolvedModel, ToolResult> {
    let profile = match args.model_profile.as_deref() {
        Some(selection) => resolve_subagent_profile(settings, selection)?,
        None => parent.profile_name.clone(),
    };
    let current = settings
        .resolve_model_text(Some(&profile))
        .map_err(|_| failed("InvalidSubagentModel"))?;
    if let Some(value) = args.reasoning_effort.as_deref() {
        return settings
            .resolve_model_with_reasoning_text(&profile, &reasoning_policy(value)?)
            .map_err(|_| failed("InvalidSubagentReasoning"));
    }
    if args.model_profile.is_none()
        && previous_settings
            .resolve_model_text(Some(&profile))
            .is_ok_and(|previous| previous.reasoning == current.reasoning)
    {
        settings
            .resolve_model_with_reasoning_text(&profile, &parent.reasoning)
            .map_err(|_| failed("InvalidSubagentModel"))
    } else {
        Ok(current)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListModelsArguments {
    pub(super) query: Option<String>,
    pub(super) limit: Option<usize>,
}

pub(super) fn list_models(settings: &AppConfig, args: ListModelsArguments) -> ToolResult {
    let query = args.query.unwrap_or_default().to_lowercase();
    let matches: Vec<_> = model_choices(settings)
        .into_iter()
        .filter(|choice| choice.contains(&query))
        .collect();
    let (models, truncated) = bounded_model_choices(&matches, args.limit.unwrap_or(30).min(100));
    ToolResult::success(
        json!({"models":models,"total_matches":matches.len(),"truncated":truncated}).to_string(),
    )
}
