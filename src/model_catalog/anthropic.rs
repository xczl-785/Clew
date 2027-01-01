//! Anthropic Messages catalog, not a generation probe.
//! https://platform.claude.com/docs/en/api/models/list (2026-10-21)
//! Wire reference: anthropics/anthropic-sdk-typescript@b81ed663, resources/models.ts.
use super::{
    CatalogField, CatalogModel, CatalogScope, FieldIssue, FieldIssueKind, RequestFailure,
    add_issue, catalog_id, label,
};
use crate::access_diagnostics::{AccessContext, Operation, failure_message};
use crate::app_config::ServiceBackend;
use crate::model_facts::{
    AnthropicThinkingModes, CapabilityMetadata, Evidence, EvidenceOrigin, ModelMetadata, Support,
};
use clew::i18n::messages;
use clew::{
    ANTHROPIC_API_VERSION, ModelAuth, ModelErrorKind, ModelFailureFacts, ModelTransportKind,
    SdkProvider,
};
use reqwest::{Url, header::HeaderValue};
use serde_json::Value;
use std::{collections::HashSet, time::Duration};

const PAGE_SIZE: usize = 1000;
const MAX_PAGES: usize = 100;
const MAX_MODELS: usize = 10_000;
const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;

struct Page {
    models: Vec<CatalogModel>,
    after: Option<String>,
}

pub(super) async fn fetch(scope: &CatalogScope) -> Result<Vec<CatalogModel>, RequestFailure> {
    let endpoint = format!("{}/", scope.endpoint.trim_end_matches('/'));
    if scope.backend == ServiceBackend::AnthropicSdk
        && endpoint != SdkProvider::Anthropic.endpoint()
    {
        return Err(messages::catalog_invalid_url().into());
    }
    let base = Url::parse(&endpoint).map_err(|_| messages::catalog_invalid_url())?;
    if !base.has_host()
        || !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
        || !matches!(base.scheme(), "http" | "https")
    {
        return Err(messages::catalog_invalid_url().into());
    }
    let url = base
        .join("models")
        .map_err(|_| messages::catalog_join_url())?;
    let key = match &scope.auth {
        ModelAuth::Bearer(key) if !key.trim().is_empty() => {
            let mut key = HeaderValue::from_str(key)
                .map_err(|_| failure(ModelErrorKind::Authentication, None))?;
            key.set_sensitive(true);
            Some(key)
        }
        ModelAuth::None if scope.backend == ServiceBackend::Custom => None,
        _ => return Err(failure(ModelErrorKind::Authentication, None)),
    };
    let client = clew::http_client_builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10))
        .no_redirects()
        .no_retries();
    let client = client
        .build()
        .map_err(|_| messages::catalog_http_initialization())?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut cursor = None::<String>;
    for _ in 0..MAX_PAGES {
        let mut target = url.clone();
        target
            .query_pairs_mut()
            .append_pair("limit", &PAGE_SIZE.to_string());
        if let Some(cursor) = &cursor {
            // A cursor is opaque data, never a redirect or relative URL.
            target.query_pairs_mut().append_pair("after_id", cursor);
        }
        let mut request = client
            .get(target)
            .header("anthropic-version", ANTHROPIC_API_VERSION)
            .header(reqwest::header::ACCEPT, "application/json");
        if let Some(key) = &key {
            request = request.header("x-api-key", key.clone());
        }
        let response = client.send(request).await.map_err(transport_failure)?;
        let status = response.status().as_u16();
        if !response.status().is_success() {
            let kind = match status {
                401 | 403 => ModelErrorKind::Authentication,
                408 => ModelErrorKind::DeadlineExceeded,
                429 => ModelErrorKind::RateLimited,
                300..=499 => ModelErrorKind::RequestRejected,
                _ => ModelErrorKind::Unavailable,
            };
            return Err(failure(kind, Some(ModelFailureFacts::HttpStatus(status))));
        }
        let Page {
            models: page,
            after,
        } = parse_page(&read_page(response).await?)?;
        if models.len() + page.len() > MAX_MODELS {
            return Err(invalid_response());
        }
        // Accumulate privately. No result can be accepted until all pages are
        // valid and a final has_more=false is reached.
        for model in page {
            if !seen.insert(model.id.clone()) {
                tracing::warn!(
                    event = "anthropic_catalog_row_skipped",
                    reason = "duplicate_id"
                );
                continue;
            }
            models.push(model);
        }
        match after {
            None => return Ok(models),
            Some(after) if cursor.as_deref() != Some(after.as_str()) => {
                cursor = Some(after);
            }
            Some(_) => return Err(invalid_response()),
        }
    }
    Err(invalid_response())
}

async fn read_page(mut response: reqwest::Response) -> Result<Value, RequestFailure> {
    if response
        .content_length()
        .is_some_and(|size| size > MAX_PAGE_BYTES as u64)
    {
        return Err(invalid_response());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_failure)? {
        if chunk.len() > MAX_PAGE_BYTES - bytes.len() {
            return Err(invalid_response());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| invalid_response())
}

fn parse_page(body: &Value) -> Result<Page, RequestFailure> {
    let rows = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(invalid_response)?;
    let has_more = match body.get("has_more") {
        None | Some(Value::Null) => false,
        Some(value) => value.as_bool().ok_or_else(invalid_response)?,
    };
    let models = rows
        .iter()
        .filter_map(|row| match parse_row(row) {
            Ok(model) => Some(model),
            Err(_) => {
                tracing::warn!(
                    event = "anthropic_catalog_row_skipped",
                    reason = "invalid_row"
                );
                None
            }
        })
        .collect();
    let after = if has_more {
        Some(
            catalog_id(&body["last_id"])
                .ok_or_else(invalid_response)?
                .to_owned(),
        )
    } else {
        None
    };
    Ok(Page { models, after })
}

fn parse_row(item: &Value) -> Result<CatalogModel, RequestFailure> {
    let id = catalog_id(&item["id"]).ok_or_else(invalid_response)?;
    if item["type"] != "model" {
        return Err(invalid_response());
    }
    let mut issues = Vec::new();
    let label = label(item, "display_name", CatalogField::DisplayName, &mut issues)
        .unwrap_or(id)
        .to_owned();
    let (context, context_source) =
        capacity(item, "max_input_tokens", CatalogField::Context, &mut issues);
    let (output, output_source) = capacity(item, "max_tokens", CatalogField::Output, &mut issues);
    if context == Some(1) {
        add_issue(
            &mut issues,
            CatalogField::Context,
            FieldIssueKind::InsufficientCapacity,
        );
    }
    let capabilities = &item["capabilities"];
    let image_input = match supported(capabilities.get("image_input")) {
        Ok(value) => value.map(|flag| clew::ImageInputFormats {
            png: flag,
            jpeg: flag,
        }),
        Err(()) => {
            add_issue(
                &mut issues,
                CatalogField::InputModalities,
                FieldIssueKind::Invalid,
            );
            None
        }
    };
    let thinking = capabilities.get("thinking");
    let thinking_supported = supported(thinking);
    let mode = |name: &str| {
        supported(
            thinking
                .and_then(|value| value.get("types"))
                .and_then(|types| types.get(name)),
        )
        .ok()
        .flatten()
    };
    let allow_thinking = |actual| match (thinking_supported, actual) {
        // An affirmative sub-mode contradicting an explicit umbrella refusal
        // cannot establish eligibility. A separately allowed disabled is valid.
        (Ok(Some(false)), Some(true)) => None,
        _ => actual,
    };
    let (adaptive, enabled, disabled) = (
        allow_thinking(mode("adaptive")),
        allow_thinking(mode("enabled")),
        mode("disabled"),
    );
    let modes = (adaptive.is_some() || enabled.is_some() || disabled.is_some()).then_some(
        AnthropicThinkingModes {
            adaptive,
            enabled,
            disabled,
        },
    );
    let effort = effort(capabilities.get("effort"), &mut issues);
    Ok(CatalogModel {
        id: id.to_owned(),
        // This proves membership at the selected endpoint, not a live model call.
        membership_origin: Some(EvidenceOrigin::Catalog {
            path: "/data/*/id".to_owned(),
            valid: true,
        }),
        label,
        context,
        output,
        effort,
        context_source,
        output_source,
        metadata: ModelMetadata {
            image_input,
            anthropic: evidence("/type", Ok(Some(true))),
            thinking: evidence("/capabilities/thinking/supported", thinking_supported),
            anthropic_thinking_modes: modes,
            // The catalog's server_tools capability is not client tool eligibility.
            ..Default::default()
        },
        issues,
    })
}

fn supported(field: Option<&Value>) -> Result<Option<bool>, ()> {
    match field.filter(|value| !value.is_null()) {
        None => Ok(None),
        Some(field) if field.is_object() => match field.get("supported") {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value.as_bool().map(Some).ok_or(()),
        },
        _ => Err(()),
    }
}

fn evidence(path: &str, reported: Result<Option<bool>, ()>) -> Evidence {
    match reported {
        Ok(Some(value)) => Evidence::new(
            if value {
                Support::Supported
            } else {
                Support::Unsupported
            },
            format!("目录{path}"),
        )
        .with_origin(EvidenceOrigin::Catalog {
            path: path.to_owned(),
            valid: true,
        }),
        Ok(None) => Evidence::default(),
        Err(()) => Evidence::new(Support::Unknown, format!("目录{path}无效")).with_origin(
            EvidenceOrigin::Catalog {
                path: path.to_owned(),
                valid: false,
            },
        ),
    }
}

fn capacity(
    item: &Value,
    name: &str,
    field: CatalogField,
    issues: &mut Vec<FieldIssue>,
) -> (Option<u64>, String) {
    let Some(value) = item.get(name).filter(|value| !value.is_null()) else {
        return (None, "未提供；服务上限未确认".to_owned());
    };
    match value.as_u64().filter(|&value| value > 0) {
        Some(value) => (Some(value), format!("目录/{name}")),
        None => {
            add_issue(issues, field, FieldIssueKind::Invalid);
            (None, "目录字段无效；服务上限未确认".to_owned())
        }
    }
}

fn effort(field: Option<&Value>, issues: &mut Vec<FieldIssue>) -> Option<CapabilityMetadata> {
    let field = field.filter(|value| !value.is_null())?;
    let invalid = |issues: &mut Vec<FieldIssue>| {
        add_issue(issues, CatalogField::EffortLevels, FieldIssueKind::Invalid);
    };
    let overall = supported(Some(field));
    if overall.is_err() {
        invalid(issues);
    }
    let mut levels = Vec::new();
    let mut reported = false;
    if let Some(fields) = field.as_object() {
        for (tier, value) in fields {
            if tier == "supported" {
                continue;
            }
            if !crate::models_dev::valid_effort_token(tier) {
                invalid(issues);
                continue;
            }
            match supported(Some(value)) {
                Ok(Some(true)) => {
                    levels.push(tier.clone());
                    reported = true;
                }
                Ok(Some(false)) => {
                    reported = true;
                }
                Ok(None) => {}
                Err(()) => invalid(issues),
            }
        }
    }
    if overall == Ok(Some(false)) {
        if !levels.is_empty() {
            invalid(issues);
        }
        levels.clear();
    } else if !reported {
        return None;
    }
    Some(CapabilityMetadata {
        levels,
        default_level: None, // This endpoint does not report a default.
    })
}

fn invalid_response() -> RequestFailure {
    failure(ModelErrorKind::InvalidResponse, None)
}

pub(super) fn timeout() -> RequestFailure {
    failure(ModelErrorKind::DeadlineExceeded, None)
}

fn transport_failure(error: impl Into<clew::HttpError>) -> RequestFailure {
    let transport = ModelTransportKind::from_http(&error.into());
    failure(
        if transport == ModelTransportKind::Timeout {
            ModelErrorKind::DeadlineExceeded
        } else {
            ModelErrorKind::Unavailable
        },
        Some(ModelFailureFacts::Transport(transport)),
    )
}

fn failure(kind: ModelErrorKind, facts: Option<ModelFailureFacts>) -> RequestFailure {
    RequestFailure::model(
        messages::catalog_failure_retained(failure_message(
            kind,
            facts,
            AccessContext::Generic,
            Operation::Catalog,
        )),
        kind,
        facts,
    )
}

#[cfg(test)]
#[path = "anthropic_tests.rs"]
mod tests;
