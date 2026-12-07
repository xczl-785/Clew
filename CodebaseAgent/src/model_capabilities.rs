//! Reasoning metadata shared by the model catalog and selector.
#[cfg(test)]
use crate::model_runtime::ModelSnapshot;
#[cfg(test)]
use codebase_agent::{ModelAuth, TurnCancellation};
use serde_json::Value;
#[cfg(test)]
use std::time::Duration;

pub(crate) use crate::model_facts::CapabilityMetadata;
#[derive(Clone)]
pub(crate) struct CapabilityView {
    pub available: bool,
    pub levels: Vec<String>,
    pub default_level: Option<String>,
    pub source: codebase_agent::i18n::Text,
    pub note: Option<codebase_agent::i18n::Text>,
    pub google_thinking: Option<crate::models_dev::ReasoningCapability>,
}
impl CapabilityView {
    pub fn message(&self) -> codebase_agent::i18n::Message {
        use codebase_agent::i18n::{Text, messages};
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
    protocol: &str,
    responses_reasoning_levels: &[String],
    actual: Option<&crate::model_catalog::CatalogModel>,
    snapshot: Option<&crate::models_dev::ModelsDevSnapshot>,
) -> CapabilityView {
    use crate::model_metadata::Support;
    use codebase_agent::i18n::messages;
    let reference = crate::models_dev::lookup_from(snapshot, service.backend, model);
    let metadata =
        crate::model_metadata::project_with_reference(service, model, actual, reference.as_ref());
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
        google_thinking: service
            .backend
            .is_google()
            .then(|| {
                actual
                    .and_then(|entry| entry.google_thinking.clone())
                    .or_else(|| reference.as_ref().map(|(entry, _)| entry.reasoning.clone()))
            })
            .flatten(),
    };
    if view.available
        && let Some(reference) = crate::model_metadata::reference_effort_from(
            service,
            model,
            reference.as_ref().map(|(entry, _)| entry),
        )
    {
        view.levels = reference.levels;
        view.default_level = reference.default_level;
    }
    if let Some(actual) = actual
        && let Some(effort) = &actual.effort
    {
        view.available = !effort.levels.is_empty();
        view.levels = effort.levels.clone();
        view.default_level = effort.default_level.clone();
        view.source = if service.backend.is_google()
            && actual.google_thinking.is_some()
            && matches!(
                actual.metadata.thinking.origin,
                Some(crate::model_facts::EvidenceOrigin::OfficialReference { .. })
            ) {
            metadata.thinking.source_message()
        } else {
            messages::management_thinking_catalog().into()
        };
    }
    if actual
        .is_some_and(|model| model.has_issue(crate::model_catalog::CatalogField::EffortDefault))
    {
        view.default_level = None;
    }
    if actual.is_some_and(|entry| entry.metadata.thinking.state == Support::Unsupported) {
        view.available = false;
        view.levels.clear();
        view.default_level = None;
        view.google_thinking = None;
        return view;
    }
    if service.backend == crate::app_config::ServiceBackend::DeepseekSdk
        && protocol == "responses"
        && view.available
    {
        view.levels
            .retain(|level| matches!(level.as_str(), "none" | "low" | "high" | "max"));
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
    if protocol == "responses"
        && matches!(
            service.backend,
            crate::app_config::ServiceBackend::MimoApiSdk
                | crate::app_config::ServiceBackend::MimoTokenPlanSdk
        )
    {
        // MiMo accepts non-none efforts as the same on switch, not strengths.
        view.levels.clear();
        view.default_level = None;
    }
    if service.backend == crate::app_config::ServiceBackend::Custom && protocol == "responses" {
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
    } else if service.backend == crate::app_config::ServiceBackend::Custom {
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
    /// Google Levels and budget controls are different wire contracts.
    /// Pick and lower once; the adapter just serializes this value.
    pub(crate) fn native_google_thinking(
        &self,
        policy: &codebase_agent::ReasoningPolicy,
        max_output: u64,
    ) -> Result<Option<codebase_agent::GeminiThinkingConfig>, ()> {
        use codebase_agent::{GeminiThinkingConfig as Config, ReasoningPolicy as Policy};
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
                } if matches!(
                    level.as_str(),
                    "minimal" | "low" | "medium" | "high" | "xhigh"
                ) && wants(level)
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
        use codebase_agent::ReasoningPolicy as Policy;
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
    actual: Option<&crate::model_catalog::CatalogModel>,
    policy: &codebase_agent::ReasoningPolicy,
) -> bool {
    use codebase_agent::ReasoningPolicy;
    let ReasoningPolicy::Enabled { effort } = policy else {
        return true;
    };
    if actual.is_some_and(|row| {
        row.metadata.thinking.state == crate::model_metadata::Support::Unsupported
    }) {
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
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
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
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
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
    let mut builder = codebase_agent::http_client_builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10));
    if matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    ) {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|_| "能力获取HTTP初始化失败")?;
    let mut request = client.get(url.join("models").map_err(|_| "能力获取URL无法组合")?);
    if let ModelAuth::Bearer(key) = auth {
        request = request.bearer_auth(key);
    }
    let fetch = async {
        let response = request.send().await.map_err(|_| "能力获取网络失败")?;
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

    fn snapshot(url: String) -> ModelSnapshot {
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["deepseek"]["backend"] = serde_json::json!("deepseek_sdk");
        let mut model = crate::app_config::AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        model.model = "metadata-model".to_owned();
        let config = codebase_agent::ConfiguredModelConfig::new(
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
            config: codebase_agent::ProductionModelConfig::Sdk(
                codebase_agent::SdkModelConfig::new(codebase_agent::SdkProvider::DeepSeek, config)
                    .unwrap(),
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
