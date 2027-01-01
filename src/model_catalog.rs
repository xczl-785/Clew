//! Endpoint model catalogs, independent of complete runnable profiles.
use crate::access_diagnostics::{AccessContext, Operation, RequestFailure, failure_message};
use crate::app_config::{Authentication, ServiceBackend, ServiceSettings};
use crate::credentials::CredentialStore;
pub(crate) use crate::model_facts::{
    CatalogField, CatalogModel, FieldIssue, FieldIssueKind, MAX_FIELD_ISSUES, add_issue,
};
use clew::VertexAdcCredentials;
use clew::i18n::{Text, messages};
use clew::{
    ModelAuth, ModelErrorKind, ModelFailureFacts, ModelProtocol, ModelTransportKind,
    TurnCancellation,
};
use serde_json::Value;
use std::time::Duration;
#[derive(Clone, PartialEq)]
pub(crate) struct CatalogScope {
    pub backend: ServiceBackend,
    pub endpoint: String,
    /// Explicit catalog protocol for Custom; fixed SDKs are scoped by backend.
    pub protocol: Option<ModelProtocol>,
    pub auth_source: Authentication,
    pub auth: ModelAuth,
    pub accounts_root: Option<std::path::PathBuf>,
    pub vertex: Option<(crate::app_config::VertexSettings, String)>,
}
impl CatalogScope {
    pub fn of(service: &ServiceSettings, credentials: &impl CredentialStore) -> Result<Self, Text> {
        Self::of_with_resolved_auth(service, credentials, None)
    }

    pub(crate) fn of_with_resolved_auth(
        service: &ServiceSettings,
        credentials: &impl CredentialStore,
        resolved_auth: Option<&ModelAuth>,
    ) -> Result<Self, Text> {
        let vertex = if service.auth == Authentication::GoogleAdc {
            let route = service
                .vertex
                .as_ref()
                .ok_or_else(messages::catalog_invalid_url)?;
            let adc = VertexAdcCredentials::prepare_standard()
                .map_err(|error| Text::from(error.code()))?;
            Some((route.clone(), adc.catalog_source()))
        } else {
            None
        };
        Ok(Self {
            backend: service.backend,
            endpoint: service.effective_url().to_owned(),
            protocol: None,
            auth_source: service.auth.clone(),
            // Vertex Key's bundled directory is public, independent of the
            // key value. Do not resolve the secret (or touch Keychain) for it.
            auth: if matches!(
                service.backend,
                ServiceBackend::ChatgptSiwc | ServiceBackend::GoogleVertex
            ) {
                ModelAuth::None
            } else if let Some(auth) = resolved_auth {
                auth.clone()
            } else {
                service.resolve_auth_text(credentials)?
            },
            accounts_root: None,
            vertex,
        })
    }
    pub fn of_at(
        service: &ServiceSettings,
        credentials: &impl CredentialStore,
        root: std::path::PathBuf,
    ) -> Result<Self, Text> {
        let mut scope = Self::of(service, credentials)?;
        if service.backend == ServiceBackend::ChatgptSiwc {
            scope.accounts_root = Some(root);
        }
        Ok(scope)
    }
}
mod anthropic;
pub(crate) mod vertex_catalog;

#[derive(Clone)]
pub(crate) struct CatalogView {
    pub candidates: Option<Vec<(String, String)>>,
    pub error: Option<Text>,
    pub loading: bool,
    pub updated_at_unix_seconds: Option<u64>,
    pub insufficient_models: usize,
}
fn catalog_id(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|id| !id.trim().is_empty() && id.len() <= 512 && !id.chars().any(char::is_control))
}

pub(crate) fn parse(body: &Value) -> Result<Vec<CatalogModel>, Text> {
    parse_compatible(body, false)
}

pub(crate) fn parse_custom(body: &Value) -> Result<Vec<CatalogModel>, Text> {
    parse_compatible(body, true)
}

fn parse_compatible(
    body: &Value,
    custom_router_modalities: bool,
) -> Result<Vec<CatalogModel>, Text> {
    let data = body
        .get("data")
        .or_else(|| body.get("models"))
        .and_then(Value::as_array)
        .ok_or_else(messages::catalog_missing_models)?;
    if data.len() > 10000 {
        return Err(messages::catalog_too_many().into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for item in data {
        let Some(id) = catalog_id(&item["id"]) else {
            tracing::warn!(event = "catalog_row_skipped", reason = "invalid_id");
            continue;
        };
        if !seen.insert(id) {
            tracing::warn!(event = "catalog_row_skipped", reason = "duplicate_id");
            continue;
        }
        let mut issues = Vec::new();
        let (context, context_source) = number(
            item,
            &[
                "/context_length",
                "/context_window_tokens",
                "/context_window",
                "/top_provider/context_length",
            ],
            CatalogField::Context,
            &mut issues,
        );
        let (output, output_source) = number(
            item,
            &[
                "/max_output_tokens",
                "/max_completion_tokens",
                "/output_token_limit",
                "/top_provider/max_completion_tokens",
            ],
            CatalogField::Output,
            &mut issues,
        );
        if context == Some(1) {
            add_issue(
                &mut issues,
                CatalogField::Context,
                FieldIssueKind::InsufficientCapacity,
            );
        }
        let effort = crate::model_capabilities::parse_catalog_effort(item, &mut issues);
        let display_name = label(item, "display_name", CatalogField::DisplayName, &mut issues);
        let name = label(item, "name", CatalogField::Name, &mut issues);
        let text_input = modality(
            item,
            "input_modalities",
            CatalogField::InputModalities,
            &mut issues,
        );
        let text_output = modality(
            item,
            "output_modalities",
            CatalogField::OutputModalities,
            &mut issues,
        );
        models.push(CatalogModel {
            id: id.to_owned(),
            membership_origin: None,
            label: display_name.or(name).unwrap_or(id).to_owned(),
            context,
            output,
            effort,
            context_source,
            output_source,
            metadata: crate::model_facts::ModelMetadata {
                text_input,
                // Routers such as OpenRouter report this under architecture.
                // Null is absent; a meaningful top-level declaration takes precedence.
                image_input: item
                    .get("input_modalities")
                    .filter(|value| !value.is_null())
                    .or_else(|| {
                        custom_router_modalities
                            .then(|| item.pointer("/architecture/input_modalities"))
                            .flatten()
                    })
                    .map(clew::ImageInputFormats::from_modalities),
                text_output,
                ..Default::default()
            },
            issues,
        });
    }
    Ok(models)
}

fn parse_kimi(body: &Value) -> Result<Vec<CatalogModel>, Text> {
    let mut models = parse(body)?;
    let items = body
        .get("data")
        .or_else(|| body.get("models"))
        .and_then(Value::as_array)
        .expect("validated catalog");
    let mut source_rows = items.iter();
    for model in &mut models {
        let item = source_rows
            .find(|item| item["id"].as_str() == Some(model.id.as_str()))
            .expect("accepted model has source row");
        model.metadata.thinking = catalog_support(item, "/supports_reasoning");
    }
    Ok(models)
}

fn glm_reference_catalog(scope: &CatalogScope) -> Vec<CatalogModel> {
    let service = ServiceSettings {
        additional_tools: false,
        display_name: None,
        visible: true,
        backend: scope.backend,
        base_url: scope.endpoint.clone(),
        auth: Authentication::None,
        extra_body: serde_json::json!({}),
        reasoning: None,
        vertex: None,
    };
    ["glm-5.3", "glm-5.3-flash", "glm-5.3-flashx"]
        .into_iter()
        .map(|id| {
            let metadata = crate::model_metadata::project(&service, id, None);
            CatalogModel {
                id: id.to_owned(),
                label: id.to_owned(),
                membership_origin: metadata.chat.origin.clone(),
                // Capacity and effort remain official-reference projections downstream,
                // rather than being relabeled as endpoint facts by catalog consumers.
                context: None,
                output: None,
                effort: None,
                context_source: String::new(),
                output_source: String::new(),
                metadata,
                issues: Vec::new(),
            }
        })
        .collect()
}

pub(crate) fn parse_go(body: &Value) -> Result<Vec<CatalogModel>, Text> {
    let items = body["data"]
        .as_array()
        .ok_or_else(messages::catalog_missing_models)?;
    // Reuse membership/label validation without interpreting foreign flat keys.
    let labels = items
        .iter()
        .map(|item| {
            serde_json::json!({
                "id":item["id"], "name":item["name"], "display_name":item["display_name"]
            })
        })
        .collect::<Vec<_>>();
    let mut models = parse(&serde_json::json!({"data":labels}))?;
    let mut source_rows = items.iter();
    for model in &mut models {
        let item = source_rows
            .find(|item| item["id"].as_str() == Some(model.id.as_str()))
            .expect("accepted model has source row");
        (model.context, model.context_source) = number(
            item,
            &["/limit/context"],
            CatalogField::Context,
            &mut model.issues,
        );
        (model.output, model.output_source) = number(
            item,
            &["/limit/output"],
            CatalogField::Output,
            &mut model.issues,
        );
        if item
            .get("limit")
            .is_some_and(|value| !value.is_null() && !value.is_object())
        {
            add_issue(
                &mut model.issues,
                CatalogField::Context,
                FieldIssueKind::Invalid,
            );
            add_issue(
                &mut model.issues,
                CatalogField::Output,
                FieldIssueKind::Invalid,
            );
        }
        if model.context == Some(1) {
            add_issue(
                &mut model.issues,
                CatalogField::Context,
                FieldIssueKind::InsufficientCapacity,
            );
        }
        model.metadata.image_input = item
            .pointer("/modalities/input")
            .map(clew::ImageInputFormats::from_modalities);
        model.metadata.text_input = go_modality(
            item,
            "/modalities/input",
            CatalogField::InputModalities,
            &mut model.issues,
        );
        model.metadata.text_output = go_modality(
            item,
            "/modalities/output",
            CatalogField::OutputModalities,
            &mut model.issues,
        );
        model.metadata.tools = catalog_support(item, "/capabilities/tools/supported");
        model.metadata.thinking = catalog_support(item, "/capabilities/reasoning/supported");
        if let Some(effort) = item
            .pointer("/capabilities/reasoning/effort")
            .filter(|value| !value.is_null())
        {
            // Go declares an ordered level array, without an implied default.
            model.effort = crate::model_capabilities::parse_catalog_effort(
                &serde_json::json!({"effort":{"supported_levels":effort}}),
                &mut model.issues,
            );
        }
    }
    Ok(models)
}

fn catalog_support(item: &Value, path: &str) -> crate::model_facts::Evidence {
    use crate::model_facts::{Evidence, EvidenceOrigin, Support};
    let Some(value) = item.pointer(path).filter(|value| !value.is_null()) else {
        return Evidence::default();
    };
    Evidence::new(
        match value.as_bool() {
            Some(true) => Support::Supported,
            Some(false) => Support::Unsupported,
            None => Support::Unknown,
        },
        format!("当前端点目录{path}"),
    )
    .with_origin(EvidenceOrigin::Catalog {
        path: path.to_owned(),
        valid: value.is_boolean(),
    })
}

fn go_modality(
    item: &Value,
    path: &str,
    field: CatalogField,
    issues: &mut Vec<FieldIssue>,
) -> crate::model_facts::Evidence {
    use crate::model_facts::{Evidence, EvidenceOrigin, Support};
    let Some(value) = item.pointer(path).filter(|value| !value.is_null()) else {
        return Evidence::default();
    };
    // Go uses MIME names such as image/jpeg; other provider parsing stays unchanged.
    let modalities = value.as_array().filter(|values| {
        values.len() <= 64
            && values.iter().all(|value| {
                value.as_str().is_some_and(|token| {
                    !token.is_empty()
                        && token.len() <= 128
                        && token.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric()
                                || matches!(byte, b'_' | b'-' | b'/' | b'.' | b'+')
                        })
                })
            })
    });
    if modalities.is_none() {
        add_issue(issues, field, FieldIssueKind::Invalid);
    }
    Evidence::new(
        match modalities {
            Some(values) if values.iter().any(|value| value.as_str() == Some("text")) => {
                Support::Supported
            }
            Some(_) => Support::Unsupported,
            None => Support::Unknown,
        },
        format!("当前端点目录{path}"),
    )
    .with_origin(EvidenceOrigin::Catalog {
        path: path.to_owned(),
        valid: modalities.is_some(),
    })
}
/// SIWC is an account catalog: membership and display ordering come from `models`.
pub(crate) fn parse_siwc(body: &Value) -> Result<Vec<CatalogModel>, Text> {
    let models = body["models"]
        .as_array()
        .ok_or_else(messages::catalog_siwc_missing_models)?;
    if models.len() > 10000 {
        return Err(messages::catalog_siwc_too_many().into());
    }
    let mut projected = Vec::new();
    for item in models.iter().filter(|item| item["visibility"] == "list") {
        let mut item = item.clone();
        let slug = item["slug"]
            .as_str()
            .ok_or_else(messages::catalog_siwc_missing_slug)?
            .to_owned();
        item["id"] = Value::String(slug);
        // Some catalogs use Codex model-list metadata names. Preserve the actual
        // values and validate them with the same bounded capability parser.
        if item.get("effort").is_none() {
            if let Some(levels) = item
                .get("supported_reasoning_levels")
                .and_then(Value::as_array)
            {
                let levels = levels
                    .iter()
                    .map(|level| {
                        level
                            .as_str()
                            .map(Value::from)
                            .unwrap_or_else(|| level["effort"].clone())
                    })
                    .collect::<Vec<_>>();
                item["effort"] = serde_json::json!({"supported_levels":levels,"default_level":item["default_reasoning_level"]});
            } else if let Some(levels) = item.get("supported_reasoning_efforts").cloned() {
                item["effort"] = serde_json::json!({"supported_levels":levels,"default_level":item["default_reasoning_effort"]});
            }
        }
        projected.push(item);
    }
    parse(&serde_json::json!({"data":projected}))
}
fn number(
    item: &Value,
    paths: &[&str],
    field: CatalogField,
    issues: &mut Vec<FieldIssue>,
) -> (Option<u64>, String) {
    let mut actual = None;
    let mut source = "未提供；服务上限未确认".to_owned();
    let mut conflict = false;
    if item
        .get("top_provider")
        .is_some_and(|value| !value.is_null() && !value.is_object())
    {
        add_issue(issues, field, FieldIssueKind::Invalid);
    }
    for path in paths {
        let Some(value) = item.pointer(path).filter(|value| !value.is_null()) else {
            continue;
        };
        if let Some(number) = value.as_u64().filter(|number| *number > 0) {
            if actual.is_some_and(|actual| actual != number) {
                conflict = true;
            } else if actual.is_none() {
                actual = Some(number);
                source = format!("目录{path}");
            }
        } else {
            add_issue(issues, field, FieldIssueKind::Invalid);
        }
    }
    if conflict {
        add_issue(issues, field, FieldIssueKind::Conflict);
        (None, "目录字段冲突；服务上限未确认".to_owned())
    } else if actual.is_none() && issues.iter().any(|issue| issue.field == field) {
        (None, "目录字段无效；服务上限未确认".to_owned())
    } else {
        (actual, source)
    }
}
fn label<'a>(
    item: &'a Value,
    name: &str,
    field: CatalogField,
    issues: &mut Vec<FieldIssue>,
) -> Option<&'a str> {
    let value = item.get(name).filter(|value| !value.is_null())?;
    if let Some(label) = value.as_str().filter(|label| {
        !label.trim().is_empty() && label.len() <= 512 && !label.chars().any(char::is_control)
    }) {
        Some(label)
    } else {
        add_issue(issues, field, FieldIssueKind::Invalid);
        None
    }
}
fn modality(
    item: &Value,
    name: &str,
    field: CatalogField,
    issues: &mut Vec<FieldIssue>,
) -> crate::model_facts::Evidence {
    use crate::model_facts::{Evidence, EvidenceOrigin, Support};
    let Some(value) = item.get(name).filter(|value| !value.is_null()) else {
        return Evidence::default();
    };
    let valid = value.as_array().filter(|values| {
        values.len() <= 64
            && values.iter().all(|value| {
                value.as_str().is_some_and(|token| {
                    !token.is_empty()
                        && token.len() <= 64
                        && token
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
                })
            })
    });
    let Some(modalities) = valid else {
        add_issue(issues, field, FieldIssueKind::Invalid);
        return Evidence::new(Support::Unknown, format!("当前端点目录/{name}无效")).with_origin(
            EvidenceOrigin::Catalog {
                path: format!("/{name}"),
                valid: false,
            },
        );
    };
    Evidence::new(
        if modalities
            .iter()
            .any(|value| value.as_str() == Some("text"))
        {
            Support::Supported
        } else {
            Support::Unsupported
        },
        format!("当前端点目录/{name}"),
    )
    .with_origin(EvidenceOrigin::Catalog {
        path: format!("/{name}"),
        valid: true,
    })
}
#[cfg(test)]
pub(crate) async fn fetch(
    scope: CatalogScope,
    cancellation: TurnCancellation,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    fetch_with_transport(scope, cancellation, false, None).await
}

/// Production discovery publishes public Vertex references to the same
/// accepted store read by settings and Turn preparation.
pub(crate) async fn fetch_managed(
    scope: CatalogScope,
    cancellation: TurnCancellation,
    desktop: bool,
    store: crate::config_store::ConfigStore,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    fetch_with_transport(scope, cancellation, desktop, Some(&store)).await
}
async fn fetch_with_transport(
    scope: CatalogScope,
    cancellation: TurnCancellation,
    desktop: bool,
    store: Option<&crate::config_store::ConfigStore>,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    let started = std::time::Instant::now();
    tracing::info!(event = "catalog_fetch_started");
    let result = fetch_inner(scope, cancellation.clone(), desktop, store).await;
    let elapsed_ms = started.elapsed().as_millis() as u64;
    match &result {
        Ok(models) => tracing::info!(
            event = "catalog_fetch_finished",
            result = "success",
            count = models.len() as u64,
            elapsed_ms
        ),
        Err(_) if cancellation.is_cancelled() => tracing::info!(
            event = "catalog_fetch_finished",
            result = "cancelled",
            elapsed_ms
        ),
        Err(_) => tracing::error!(
            event = "catalog_fetch_finished",
            result = "failed",
            reason = "catalog_unavailable",
            elapsed_ms
        ),
    }
    result
}

async fn fetch_inner(
    scope: CatalogScope,
    cancellation: TurnCancellation,
    desktop: bool,
    store: Option<&crate::config_store::ConfigStore>,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    let context = AccessContext::new(scope.backend, &scope.endpoint);
    if scope.backend == ServiceBackend::AnthropicSdk
        || (scope.backend == ServiceBackend::Custom
            && scope.protocol == Some(ModelProtocol::AnthropicMessages))
    {
        return tokio::select! { biased;
            () = cancellation.cancelled() => Err(messages::catalog_cancelled().into()),
            result = tokio::time::timeout(Duration::from_secs(20), anthropic::fetch(&scope)) => {
                result.map_err(|_| anthropic::timeout())?
            }
        };
    }
    if scope.backend.is_google() {
        return tokio::select! { biased;
            () = cancellation.cancelled() => Err(messages::catalog_cancelled().into()),
            result = tokio::time::timeout(Duration::from_secs(20), async {
                match scope.backend {
                    ServiceBackend::GeminiDeveloper if scope.endpoint == "https://generativelanguage.googleapis.com/v1beta/" =>
                        fetch_google_models(&scope.endpoint, &scope.auth).await,
                    ServiceBackend::GoogleVertex => vertex_catalog::fetch(&scope, store).await,
                    _ => Err(messages::catalog_invalid_url().into()),
                }
            }) => result.map_err(|_| RequestFailure::new("Google model list timed out; existing models are retained", "model_access_timeout"))?,
        };
    }
    if scope.backend == ServiceBackend::GlmSdk {
        return if context == AccessContext::Glm {
            Ok(glm_reference_catalog(&scope))
        } else {
            Err(messages::catalog_glm_reference_endpoint().into())
        };
    }
    let failure = |kind, facts| -> RequestFailure {
        RequestFailure::model(
            messages::catalog_failure_retained(failure_message(
                kind,
                facts,
                context,
                Operation::Catalog,
            )),
            kind,
            facts,
        )
    };
    let url = reqwest::Url::parse(&format!("{}/", scope.endpoint.trim_end_matches('/')))
        .map_err(|_| messages::catalog_invalid_url())?;
    let mut builder = clew::http_client_builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10));
    if desktop {
        builder = builder.no_redirects();
    }
    let client = builder
        .build()
        .map_err(|_| messages::catalog_http_initialization())?;
    let fetch = async {
        let mut request = client.get(
            url.join(if scope.backend == ServiceBackend::OpencodeGo {
                "v1/models"
            } else {
                "models"
            })
            .map_err(|_| messages::catalog_join_url())?,
        );
        if scope.backend == ServiceBackend::OpencodeGo {
            request = request.header(
                reqwest::header::USER_AGENT,
                concat!("clew/", env!("CARGO_PKG_VERSION")),
            );
        }
        if scope.backend == ServiceBackend::ChatgptSiwc {
            let Authentication::SiwcAccount { registration } = &scope.auth_source else {
                return Err(messages::catalog_missing_account().into());
            };
            let connection = clew::siwc_auth::SiwcConnection::new(
                scope
                    .accounts_root
                    .clone()
                    .ok_or_else(messages::catalog_missing_store)?,
                registration.clone(),
            )
            .map_err(|e| messages::catalog_account_unavailable(e.to_string()))?;
            request =
                request.bearer_auth(connection.access_token().await.map_err(|e| match e.kind {
                    clew::siwc_auth::AuthErrorKind::Proxy(fact) => failure(
                        ModelErrorKind::Unavailable,
                        Some(ModelFailureFacts::Transport(fact)),
                    ),
                    _ => messages::catalog_account_required().into(),
                })?);
        } else if let ModelAuth::Bearer(key) = &scope.auth {
            request = request.bearer_auth(key);
        }
        let response = client.send(request).await.map_err(|error| {
            tracing::warn!(
                event = "catalog_transport_failed",
                reason = if error.is_timeout() {
                    "timeout"
                } else {
                    "transport"
                }
            );
            let transport = ModelTransportKind::from_http(&error);
            failure(
                ModelErrorKind::Unavailable,
                Some(ModelFailureFacts::Transport(transport)),
            )
        })?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            tracing::warn!(event = "catalog_http_rejected", status_code = status as u64);
            let kind = match status {
                401 | 403 => ModelErrorKind::Authentication,
                429 => ModelErrorKind::RateLimited,
                400..=499 => ModelErrorKind::RequestRejected,
                _ => ModelErrorKind::Unavailable,
            };
            return Err(failure(kind, Some(ModelFailureFacts::HttpStatus(status))));
        }
        let body = response.json::<Value>().await.map_err(|error| {
            if error.is_timeout() {
                failure(
                    ModelErrorKind::DeadlineExceeded,
                    Some(ModelFailureFacts::Transport(ModelTransportKind::Timeout)),
                )
            } else {
                failure(ModelErrorKind::InvalidResponse, None)
            }
        })?;
        if scope.backend == ServiceBackend::ChatgptSiwc {
            parse_siwc(&body)
        } else if scope.backend == ServiceBackend::KimiSdk {
            parse_kimi(&body)
        } else if scope.backend == ServiceBackend::OpencodeGo {
            parse_go(&body)
        } else if scope.backend.is_custom() {
            parse_custom(&body)
        } else {
            parse(&body)
        }
        .map_err(|error| messages::catalog_parse_failed(error).into())
    };
    tokio::select! { biased; ()=cancellation.cancelled()=>Err(messages::catalog_cancelled().into()), result=tokio::time::timeout(Duration::from_secs(20),fetch)=>result.map_err(|_|failure(ModelErrorKind::DeadlineExceeded, None))? }
}
fn parse_google_models(body: &Value) -> Result<Vec<CatalogModel>, Text> {
    let items = body
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(messages::catalog_missing_models)?;
    if items.len() > 10000 {
        return Err(messages::catalog_too_many().into());
    }
    let mut mapped = Vec::new();
    for item in items {
        // This endpoint also lists embedding and other non-conversation APIs.
        if !item["supportedGenerationMethods"]
            .as_array()
            .is_some_and(|methods| methods.iter().any(|m| m == "generateContent"))
        {
            continue;
        }
        let Some(id) = item["name"]
            .as_str()
            .and_then(|name| name.strip_prefix("models/"))
            .filter(|id| crate::app_config::valid_google_resource(id))
        else {
            tracing::warn!(event = "google_catalog_row_skipped", reason = "invalid_id");
            continue;
        };
        mapped.push(serde_json::json!({"id":id,"display_name":item["displayName"],"context_window_tokens":item["inputTokenLimit"],"max_output_tokens":item["outputTokenLimit"]}));
    }
    let mut result = parse(&serde_json::json!({"data":mapped}))?;
    for model in &mut result {
        model.context_source = if model.context.is_some() {
            "/inputTokenLimit (conservative local context bound, not a combined window)".into()
        } else {
            String::new()
        };
        model.output_source = if model.output.is_some() {
            "/outputTokenLimit".into()
        } else {
            String::new()
        };
        model.metadata.gemini = crate::model_facts::Evidence::new(
            crate::model_facts::Support::Supported,
            "Google models.list supportedGenerationMethods",
        )
        .with_origin(crate::model_facts::EvidenceOrigin::Catalog {
            path: "/supportedGenerationMethods".into(),
            valid: true,
        });
        // No inference from the model name or native generation method into
        // image/tool/thinking capabilities; this version exposes text+tools only.
    }
    Ok(result)
}

async fn fetch_google_models(
    endpoint: &str,
    auth: &ModelAuth,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    let ModelAuth::Bearer(key) = auth else {
        return Err(RequestFailure::new(
            "A Gemini Developer API key is required",
            "model_access_authentication",
        ));
    };
    let url = reqwest::Url::parse(endpoint)
        .and_then(|url| url.join("models"))
        .map_err(|_| messages::catalog_invalid_url())?;
    let mut key = reqwest::header::HeaderValue::from_str(key).map_err(|_| {
        RequestFailure::new(
            "Invalid Google authentication header",
            "model_access_authentication",
        )
    })?;
    key.set_sensitive(true);
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-goog-api-key", key);
    fetch_google_pages(url, headers, parse_google_models).await
}

async fn fetch_google_pages(
    url: reqwest::Url,
    headers: reqwest::header::HeaderMap,
    parse_page: impl Fn(&Value) -> Result<Vec<CatalogModel>, Text>,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    let client = clew::http_client_builder()
        .no_redirects()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| messages::catalog_http_initialization())?;
    let mut models = Vec::new();
    let mut names = std::collections::HashSet::new();
    let mut tokens = std::collections::HashSet::new();
    let mut page_token: Option<String> = None;
    loop {
        let mut page_url = url.clone();
        page_url.query_pairs_mut().append_pair("pageSize", "1000");
        if let Some(token) = &page_token {
            page_url.query_pairs_mut().append_pair("pageToken", token);
        }
        let request = client.get(page_url).headers(headers.clone());
        let mut response = client.send(request).await.map_err(|e| {
            let facts = Some(ModelFailureFacts::Transport(ModelTransportKind::from_http(
                &e,
            )));
            RequestFailure::model(
                messages::catalog_failure_retained(failure_message(
                    ModelErrorKind::Unavailable,
                    facts,
                    AccessContext::Generic,
                    Operation::Catalog,
                )),
                ModelErrorKind::Unavailable,
                facts,
            )
        })?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            // Parse only bounded structured reasons. Never forward upstream prose,
            // and never retain the body in a cache, trace or user-visible failure.
            let mut body = Vec::new();
            while let Ok(Some(chunk)) = response.chunk().await {
                if body.len() + chunk.len() > 16 * 1024 {
                    body.clear();
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            if status == 404 {
                return Err(RequestFailure::new(
                    "Google model directory is unavailable; existing models are retained",
                    "google_catalog_unavailable",
                ));
            }
            let error = clew::gemini_request_error(status, &body);
            return Err(RequestFailure::model(
                failure_message(
                    error.kind(),
                    error.facts(),
                    AccessContext::Generic,
                    Operation::Catalog,
                ),
                error.kind(),
                error.facts(),
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| {
            RequestFailure::new(
                "Google model list could not be read",
                "model_access_network",
            )
        })? {
            if bytes.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err(messages::catalog_too_many().into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| {
            RequestFailure::new(
                "Google returned an invalid model list; existing models are retained",
                "model_access_invalid_response",
            )
        })?;
        for model in parse_page(&body).map_err(RequestFailure::from)? {
            if !names.insert(model.id.clone()) {
                tracing::warn!(
                    event = "google_catalog_row_skipped",
                    reason = "duplicate_id"
                );
                continue;
            }
            models.push(model);
        }
        if models.len() > 10000 {
            return Err(messages::catalog_too_many().into());
        }
        page_token = match body.get("nextPageToken") {
            None | Some(Value::Null) => None,
            Some(Value::String(value)) if value.is_empty() => None,
            Some(Value::String(value))
                if value.len() <= 4096 && !value.chars().any(char::is_control) =>
            {
                Some(value.clone())
            }
            _ => return Err(messages::catalog_invalid_id().into()),
        };
        let Some(token) = &page_token else {
            return Ok(models);
        };
        if tokens.len() >= 100 || !tokens.insert(token.clone()) {
            return Err(messages::catalog_too_many().into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn google_catalog_filters_by_generation_method_not_model_name() {
        let body = serde_json::json!({"models":[
            {"name":"models/future-text","displayName":"Future text","supportedGenerationMethods":["generateContent"],"inputTokenLimit":8192,"outputTokenLimit":1024},
            {"name":"models/gemini-looking-embedding","supportedGenerationMethods":["embedContent"]},
            {"name":"models/unknown-method"}
        ]});
        let models = parse_google_models(&body).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "future-text");
        assert_eq!(models[0].context, Some(8192));
        assert_eq!(
            models[0].metadata.gemini.state,
            crate::model_facts::Support::Supported
        );
        assert_eq!(
            models[0].metadata.tools.state,
            crate::model_facts::Support::Unknown
        );
        assert!(models[0].metadata.image_input.is_none());
        assert!(parse_google_models(&serde_json::json!({"models":[{"name":"models/../bad","supportedGenerationMethods":["generateContent"]}]})).unwrap().is_empty());
    }

    #[tokio::test]
    async fn google_catalog_pages_are_get_only_key_header_and_all_or_nothing() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/v1beta/", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut bytes = [0; 8192];
                let n = stream.read(&mut bytes).unwrap();
                let request = String::from_utf8_lossy(&bytes[..n]).to_lowercase();
                assert!(request.starts_with("get /v1beta/models?pagesize=1000"));
                assert!(request.contains("x-goog-api-key: fixture-google-key"));
                assert!(!request.contains("authorization:"));
                assert!(
                    !request
                        .lines()
                        .next()
                        .unwrap()
                        .contains("fixture-google-key")
                );
                let body = if index == 0 {
                    assert!(!request.contains("pagetoken="));
                    serde_json::json!({"models":[{"name":"models/first","supportedGenerationMethods":["generateContent"]}],"nextPageToken":"page + two"})
                } else {
                    assert!(request.contains("pagetoken=page+%2b+two"));
                    serde_json::json!({"models":[{"name":"models/first","displayName":"duplicate","supportedGenerationMethods":["generateContent"]},{"name":"models/../bad","supportedGenerationMethods":["generateContent"]},{"name":"models/second","supportedGenerationMethods":["generateContent"]}]})
                }.to_string();
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
            }
        });
        let models =
            fetch_google_models(&endpoint, &ModelAuth::Bearer("fixture-google-key".into()))
                .await
                .unwrap();
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["first", "second"]
        );
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn google_catalog_rejects_runtime_endpoint_override_before_request() {
        let scope = CatalogScope {
            backend: ServiceBackend::GeminiDeveloper,
            endpoint: "http://127.0.0.1:9/v1beta/".into(),
            protocol: None,
            auth_source: Authentication::None,
            auth: ModelAuth::Bearer("fixture-only".into()),
            accounts_root: None,
            vertex: None,
        };
        assert!(fetch(scope, TurnCancellation::new()).await.is_err());
    }

    #[tokio::test]
    async fn glm_override_catalog_is_a_localized_error_without_guessing_a_route() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let scope = CatalogScope {
            backend: ServiceBackend::GlmSdk,
            endpoint: format!("http://{}/custom/", listener.local_addr().unwrap()),
            protocol: None,
            auth_source: Authentication::None,
            auth: ModelAuth::None,
            accounts_root: None,
            vertex: None,
        };
        let error = tokio::time::timeout(
            Duration::from_secs(1),
            fetch(scope, TurnCancellation::new()),
        )
        .await
        .unwrap()
        .err()
        .unwrap();
        for (language, expected) in [
            ("en", "official endpoint"),
            ("zh-Hans", "官方参考目录"),
            ("zh-Hant", "官方參考目錄"),
        ] {
            let rendered = clew::i18n::LocaleSnapshot::new(language)
                .unwrap()
                .text(&error);
            assert!(rendered.contains(expected), "{rendered}");
        }
        assert!(
            matches!(listener.accept(),Err(error) if error.kind()==std::io::ErrorKind::WouldBlock)
        );
    }
    #[test]
    fn glm_documented_membership_is_explicit_and_legacy_membership_stays_unknown() {
        use crate::model_facts::{EvidenceOrigin, Support};
        let scope = CatalogScope {
            backend: ServiceBackend::GlmSdk,
            endpoint: "https://open.bigmodel.cn/api/paas/v4/".to_owned(),
            protocol: None,
            auth_source: Authentication::None,
            auth: ModelAuth::None,
            accounts_root: None,
            vertex: None,
        };
        let models = glm_reference_catalog(&scope);
        assert_eq!(
            models
                .iter()
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>(),
            ["glm-5.3", "glm-5.3-flash", "glm-5.3-flashx"]
        );
        for model in models {
            assert!(matches!(
                model.membership_origin,
                Some(EvidenceOrigin::OfficialReference { .. })
            ));
            assert_eq!(
                model.metadata.applicability_for("chat_completions"),
                Support::Supported
            );
            assert!(
                model.context.is_none() && model.output.is_none() && model.effort.is_none(),
                "reference capacities/levels use official fallback, not endpoint facts"
            );
        }
        let parsed = parse(&serde_json::json!({"data":[{"id":"legacy-member"}]})).unwrap();
        let mut cached = serde_json::to_value(&parsed[0]).unwrap();
        cached.as_object_mut().unwrap().remove("membership_origin");
        let old: CatalogModel = serde_json::from_value(cached).unwrap();
        assert!(old.membership_origin.is_none());
    }
    #[test]
    fn kimi_directory_reasoning_flag_is_actual_evidence_without_inferred_modalities() {
        use crate::model_facts::{EvidenceOrigin, Support};
        let body = serde_json::json!({"data":[
            {"id":"kimi-k3.1-pro","context_length":1048576,"supports_image_in":true,"supports_reasoning":false},
            {"id":"future-model","supports_reasoning":true},
            {"id":"invalid","supports_reasoning":"yes"}
        ]});
        let models = parse_kimi(&body).unwrap();
        assert_eq!(models[0].context, Some(1048576));
        assert_eq!(models[0].metadata.thinking.state, Support::Unsupported);
        assert!(
            matches!(&models[0].metadata.thinking.origin, Some(EvidenceOrigin::Catalog {path,valid:true}) if path == "/supports_reasoning")
        );
        assert_eq!(models[1].metadata.thinking.state, Support::Supported);
        assert_eq!(models[1].metadata.text_input.state, Support::Unknown);
        assert_eq!(models[1].metadata.tools.state, Support::Unknown);
        assert_eq!(models[2].metadata.thinking.state, Support::Unknown);
        assert!(matches!(
            &models[2].metadata.thinking.origin,
            Some(EvidenceOrigin::Catalog { valid: false, .. })
        ));
        assert_eq!(
            parse(&body).unwrap()[0].metadata.thinking.state,
            Support::Unknown
        );
    }
    #[tokio::test]
    async fn go_catalog_uses_gateway_root_route_and_own_ua_without_conversation() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/gateway", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 2048];
            while !bytes.windows(4).any(|chunk| chunk == b"\r\n\r\n") {
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
            }
            let headers = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
            assert!(headers.starts_with("get /gateway/v1/models "));
            assert!(headers.contains(concat!("user-agent: clew/", env!("CARGO_PKG_VERSION"))));
            assert!(headers.contains("authorization: bearer fixture-go-key"));
            assert!(!headers.contains("x-opencode-session"));
            let body = r#"{"data":[{"id":"fixture-member","limit":{"context":1000000},"capabilities":{"tools":{"supported":true}}}]}"#;
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let models = fetch(
            CatalogScope {
                backend: ServiceBackend::OpencodeGo,
                endpoint,
                protocol: None,
                auth_source: Authentication::BearerEnv {
                    variable: "fixture".to_owned(),
                },
                auth: ModelAuth::Bearer("fixture-go-key".to_owned()),
                accounts_root: None,
                vertex: None,
            },
            TurnCancellation::new(),
        )
        .await
        .unwrap();
        worker.join().unwrap();
        assert_eq!(models[0].context, Some(1000000));
        assert_eq!(
            models[0].metadata.tools.state,
            crate::model_facts::Support::Supported
        );
    }

    #[test]
    fn go_catalog_preserves_nested_facts_without_inventing_gateway_protocols_or_defaults() {
        use crate::model_facts::{EvidenceOrigin, Support};
        let fixture = serde_json::json!({"object":"list","data":[{
            "id":"deepseek-v4.1-flash",
            "limit":{"context":1000000,"output":384000},
            "modalities":{"input":["text","image/jpeg","image/png"],"output":["text"]},
            "capabilities":{"tools":{"supported":true},"reasoning":{"supported":true,"effort":["low","high","max"]}},
            "api":{"chat-completions":{"base_url":"https://opencode.ai/inference/go/openai/v1"}}
        },{
            "id":"nontext", "limit":{"context":"invalid","output":8192},
            "modalities":{"input":["audio/wav"],"output":["audio/wav"]},
            "capabilities":{"tools":{"supported":false},"reasoning":{"supported":false}}
        },{"id":"id-only"}]});
        let models = parse_go(&fixture).unwrap();
        assert_eq!(models[0].context, Some(1000000));
        assert_eq!(models[0].output, Some(384000));
        assert_eq!(models[0].context_source, "目录/limit/context");
        assert_eq!(models[0].metadata.text_input.state, Support::Supported);
        assert!(
            matches!(&models[0].metadata.text_input.origin, Some(EvidenceOrigin::Catalog {path,valid:true}) if path == "/modalities/input")
        );
        assert_eq!(models[0].metadata.tools.state, Support::Supported);
        assert_eq!(models[0].metadata.thinking.state, Support::Supported);
        assert_eq!(
            models[0].effort.as_ref().unwrap().levels,
            ["low", "high", "max"]
        );
        assert!(models[0].effort.as_ref().unwrap().default_level.is_none());
        assert_eq!(models[0].metadata.responses.state, Support::Unknown);
        assert_eq!(models[0].metadata.chat.state, Support::Unknown);
        assert!(models[1].context.is_none() && models[1].has_issue(CatalogField::Context));
        assert_eq!(models[1].output, Some(8192));
        assert_eq!(models[1].metadata.text_input.state, Support::Unsupported);
        assert_eq!(models[1].metadata.tools.state, Support::Unsupported);
        assert_eq!(models[1].metadata.thinking.state, Support::Unsupported);
        assert_eq!(models[2].metadata.text_input.state, Support::Unknown);
        assert!(models[2].context.is_none() && models[2].effort.is_none());
        // Nested Go keys must not change another provider's catalog semantics.
        assert!(parse(&fixture).unwrap()[0].context.is_none());
        let invalid = parse_go(&serde_json::json!({"data":[{"id":"bad","modalities":{"input":["text",5]},"capabilities":{"tools":{"supported":"yes"},"reasoning":{"effort":["low","low"]}}}]})).unwrap();
        assert_eq!(invalid[0].metadata.text_input.state, Support::Unknown);
        assert!(invalid[0].has_issue(CatalogField::InputModalities));
        assert_eq!(invalid[0].metadata.tools.state, Support::Unknown);
        assert!(invalid[0].effort.is_none() && invalid[0].has_issue(CatalogField::EffortLevels));
    }
    #[test]
    fn siwc_catalog_uses_only_visible_slugs_in_server_order_and_actual_effort() {
        let models = parse_siwc(&serde_json::json!({"models":[
            {"slug":"second","display_name":"Second","visibility":"list","supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}],"default_reasoning_level":"low"},
            {"slug":"hidden","visibility":"hidden"},
            {"slug":"first","id":"wrong-id","display_name":"First","visibility":"list"}
        ]})).unwrap();
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["second", "first"]
        );
        assert_eq!(models[0].label, "Second");
        assert_eq!(models[0].effort.as_ref().unwrap().levels, ["low", "high"]);
        assert!(models[1].effort.is_none());
        assert!(parse_siwc(&serde_json::json!({"data":[{"id":"api-model"}]})).is_err());
        assert_eq!(parse_siwc(&serde_json::json!({"models":[{"slug":"m","visibility":"list"},{"slug":"m","visibility":"list"}]})).unwrap().len(), 1);
    }
    #[test]
    fn optional_catalog_damage_does_not_discard_valid_members_or_fields() {
        let models = parse(&serde_json::json!({"data":[
            {"id":"broken-optional", "context_window":"fake-secret", "max_output_tokens":8192, "input_modalities":["text", 3], "effort":{"supported_levels":["low"],"default_level":"invalid"}},
            {"id":"valid", "context_window":90000}
        ]})).unwrap();
        assert_eq!(models.len(), 2);
        assert!(models[0].context.is_none());
        assert_eq!(models[0].output, Some(8192));
        assert_eq!(models[0].effort.as_ref().unwrap().levels, ["low"]);
        assert!(models[0].effort.as_ref().unwrap().default_level.is_none());
    }
    #[test]
    fn all_capacity_aliases_are_checked_and_invalid_values_do_not_mask_valid_ones() {
        for (field, paths) in [
            (
                CatalogField::Context,
                [
                    "context_length",
                    "context_window_tokens",
                    "context_window",
                    "context_length",
                ],
            ),
            (
                CatalogField::Output,
                [
                    "max_output_tokens",
                    "max_completion_tokens",
                    "output_token_limit",
                    "max_completion_tokens",
                ],
            ),
        ] {
            let mut item = serde_json::json!({"id":"model", "top_provider":{}});
            for key in &paths[..3] {
                item[*key] = serde_json::json!(90000);
            }
            item["top_provider"][paths[3]] = serde_json::json!(90000);
            let parsed = parse(&serde_json::json!({"data":[item.clone()]})).unwrap();
            assert!(parsed[0].issues.is_empty());
            item[paths[1]] = serde_json::json!("fake-secret");
            let parsed = parse(&serde_json::json!({"data":[item.clone()]})).unwrap();
            assert_eq!(
                if field == CatalogField::Context {
                    parsed[0].context
                } else {
                    parsed[0].output
                },
                Some(90000)
            );
            assert_eq!(
                parsed[0].issues,
                [FieldIssue {
                    field,
                    kind: FieldIssueKind::Invalid
                }]
            );
            item["top_provider"][paths[3]] = serde_json::json!(80000);
            let parsed = parse(&serde_json::json!({"data":[item]})).unwrap();
            assert_eq!(
                if field == CatalogField::Context {
                    parsed[0].context
                } else {
                    parsed[0].output
                },
                None
            );
            assert!(parsed[0].issues.contains(&FieldIssue {
                field,
                kind: FieldIssueKind::Conflict
            }));
        }
        for invalid in [
            serde_json::json!(0),
            serde_json::json!(-1),
            serde_json::json!(1.5),
            serde_json::json!(1.0),
            serde_json::json!(true),
            serde_json::json!({}),
            serde_json::json!([]),
        ] {
            let parsed =
                parse(&serde_json::json!({"data":[{"id":"m", "context_window":invalid}]})).unwrap();
            assert!(parsed[0].context.is_none());
            assert_eq!(parsed[0].issues.len(), 1);
        }
        let parsed = parse(&serde_json::json!({"data":[{"id":"m", "context_window":null, "max_output_tokens":null}]})).unwrap();
        assert!(parsed[0].issues.is_empty());
    }
    #[test]
    fn modalities_effort_and_labels_are_isolated_without_saving_bad_values() {
        let models = parse(&serde_json::json!({"data":[
            {"id":"m", "display_name":"\u{001b}fake-secret", "name":"Good name", "input_modalities":["text",null], "output_modalities":["audio"], "effort":{"supported_levels":["low","low"],"default_level":3}},
            {"id":"empty", "display_name":"  ", "name":3, "input_modalities":[], "effort":{"supported_levels":[]}},
            {"id":"small", "context_window":1, "max_output_tokens":100}
        ]})).unwrap();
        assert_eq!(models[0].label, "Good name");
        assert_eq!(
            models[0].metadata.text_input.state,
            crate::model_facts::Support::Unknown
        );
        assert_eq!(
            models[0].metadata.text_output.state,
            crate::model_facts::Support::Unsupported
        );
        assert!(models[0].effort.is_none());
        assert_eq!(models[1].label, "empty");
        assert_eq!(
            models[1].metadata.text_input.state,
            crate::model_facts::Support::Unsupported
        );
        assert!(models[1].effort.is_none());
        assert_eq!(models[2].context, Some(1));
        assert!(models[2].issues.contains(&FieldIssue {
            field: CatalogField::Context,
            kind: FieldIssueKind::InsufficientCapacity
        }));
        assert!(
            !serde_json::to_string(&models)
                .unwrap()
                .contains("fake-secret")
        );
        for item in [
            serde_json::json!({"id":"m","name":"x".repeat(513)}),
            serde_json::json!({"id":"m","input_modalities":vec!["text";65]}),
            serde_json::json!({"id":"m","effort":{"supported_levels":vec!["low";33]}}),
        ] {
            assert!(
                !parse(&serde_json::json!({"data":[item]})).unwrap()[0]
                    .issues
                    .is_empty()
            );
        }
    }
    #[test]
    fn image_modalities_preserve_top_level_precedence_and_unknowns() {
        use clew::ImageInputFormats;
        use serde_json::json;
        let yes = ImageInputFormats {
            png: true,
            jpeg: true,
        };
        let no = ImageInputFormats::default();
        let (cases, expected) = (
            json!({"data":[
                {"id":"nested", "architecture":{"input_modalities":["text","image"]}},
                {"id":"partial", "architecture":{"input_modalities":["image/png"]}},
                {"id":"explicit-top-no", "input_modalities":["text"], "architecture":{"input_modalities":["image"]}},
                {"id":"explicit-top-yes", "input_modalities":["text","image"], "architecture":{"input_modalities":["text"]}},
                {"id":"invalid-top", "input_modalities":["image",null], "architecture":{"input_modalities":["image"]}},
                {"id":"null-top", "input_modalities":null, "architecture":{"input_modalities":["image"]}},
                {"id":"empty-top", "input_modalities":[], "architecture":{"input_modalities":["image"]}},
                {"id":"invalid-nested", "architecture":{"input_modalities":"image"}},
                {"id":"unknown", "architecture":{"modality":"text+image->text","output_modalities":["image"]}},
            ]}),
            [
                Some(yes),
                Some(ImageInputFormats {
                    png: true,
                    jpeg: false,
                }),
                Some(no),
                Some(yes),
                Some(no),
                Some(yes),
                Some(no),
                Some(no),
                None,
            ],
        );
        let rows = parse_custom(&cases).unwrap();
        assert_eq!(rows.len(), expected.len());
        for (row, expected) in rows.into_iter().zip(expected) {
            assert_eq!(row.metadata.image_input, expected, "{}", row.id);
        }
    }

    #[test]
    fn array_failures_reject_but_invalid_and_duplicate_rows_are_skipped() {
        for body in [
            serde_json::json!({}),
            serde_json::json!({"data":{}}),
            serde_json::json!({"data":vec![serde_json::json!({"id":"m"});10001]}),
        ] {
            assert!(parse(&body).is_err());
        }
        let rows = parse(&serde_json::json!({"data":[{"name":"no-id"},{"id":""},{"id":3},
            {"id":"bad\nidentity"},{"id":"ok","display_name":"First"},{"id":"ok","display_name":"Second"},{"id":"next"}]})).unwrap();
        assert_eq!(
            rows.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["ok", "next"]
        );
        assert_eq!(rows[0].label, "First");
        let kimi = parse_kimi(
            &serde_json::json!({"data":[{"id":null},{"id":"valid","supports_reasoning":true}]}),
        )
        .unwrap();
        assert_eq!(
            kimi[0].metadata.thinking.state,
            crate::model_facts::Support::Supported
        );
    }
    #[test]
    fn catalog_display_name_does_not_replace_execution_id() {
        let models =
            parse(&serde_json::json!({"data":[{"id":"deepseek-flash","name":"DeepSeek Flash"}]}))
                .unwrap();
        assert_eq!(models[0].id, "deepseek-flash");
        assert_eq!(models[0].label, "DeepSeek Flash");
        assert!(
            parse(&serde_json::json!({"data":[{"name":"DeepSeek Flash"}]}))
                .unwrap()
                .is_empty()
        );
    }
    #[tokio::test]
    async fn catalog_http_failure_preserves_status_and_safe_repair_guidance() {
        use std::io::{Read, Write};
        for status in [401, 404, 429, 503] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
            let worker = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.windows(4).any(|part| part == b"\r\n\r\n") {
                    let count = stream.read(&mut buffer).unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&buffer[..count]);
                }
                let body = r#"{"error":{"message":"fake-secret user-question http://user:pass@host/?key=secret"}}"#;
                write!(stream, "HTTP/1.1 {status} Failure\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            });
            let error = fetch(
                CatalogScope {
                    backend: ServiceBackend::MimoTokenPlanSdk,
                    endpoint,
                    protocol: None,
                    auth_source: Authentication::None,
                    auth: ModelAuth::None,
                    accounts_root: None,
                    vertex: None,
                },
                TurnCancellation::new(),
            )
            .await
            .err()
            .expect("HTTP failure");
            worker.join().unwrap();
            let error = clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&error);
            assert!(error.contains(&format!("HTTP {status}")), "{error}");
            assert!(error.contains("目录") && error.contains("获取"), "{error}");
            assert!(
                !error.contains("fake-secret")
                    && !error.contains("user-question")
                    && !error.contains("user:pass"),
                "{error}"
            );
            assert!(
                !error.contains("套餐额度"),
                "覆盖地址不能套官方语义：{error}"
            );
            if status == 404 {
                assert!(
                    error.contains("地址") && !error.contains("失败：模型不存在"),
                    "{error}"
                );
            }
        }
    }
    #[tokio::test]
    async fn compatible_catalog_wire_is_get_only_and_does_not_need_a_profile() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 2048];
            while !bytes.windows(4).any(|chunk| chunk == b"\r\n\r\n") {
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
            }
            let headers = String::from_utf8(bytes).unwrap();
            assert!(headers.starts_with("GET /v1/models "));
            assert!(
                headers
                    .to_ascii_lowercase()
                    .contains("authorization: bearer fake-catalog-key")
            );
            let body = r#"{"data":[{"id":"only-id"},{"id":"vision-fixture","architecture":{"input_modalities":["text","image"]}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });
        let scope = CatalogScope {
            backend: ServiceBackend::Custom,
            endpoint,
            protocol: None,
            auth_source: Authentication::BearerEnv {
                variable: "fake".to_owned(),
            },
            auth: ModelAuth::Bearer("fake-catalog-key".to_owned()),
            accounts_root: None,
            vertex: None,
        };
        let models = fetch(scope, TurnCancellation::new()).await.unwrap();
        assert_eq!(models[0].id, "only-id");
        assert!(models[0].context.is_none());
        assert!(models[0].metadata.image_input.is_none());
        assert_eq!(models[1].id, "vision-fixture");
        assert_eq!(
            models[1].metadata.image_input,
            Some(clew::ImageInputFormats {
                png: true,
                jpeg: true,
            }),
        );
        worker.join().unwrap();
    }
    #[test]
    fn rich_and_id_only_catalogs_keep_only_real_capacity_and_effort() {
        let models=parse(&serde_json::json!({"data":[{"id":"rich","context_length":100000,"max_output_tokens":4096,"effort":{"supported_levels":["max","low"],"default_level":"low"}},{"id":"mimo-id-only"}]})).unwrap();
        assert_eq!(models[0].context, Some(100000));
        assert_eq!(models[0].effort.as_ref().unwrap().levels, ["max", "low"]);
        assert!(
            models[1].context.is_none() && models[1].output.is_none() && models[1].effort.is_none()
        );
        let bad =
            parse(&serde_json::json!({"data":[{"id":"bad","context_length":"fake"}]})).unwrap();
        assert!(bad[0].context.is_none() && bad[0].has_issue(CatalogField::Context));
        assert!(parse(&serde_json::json!({"data":[]})).unwrap().is_empty());
    }
}
