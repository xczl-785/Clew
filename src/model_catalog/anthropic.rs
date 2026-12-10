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

const PAGE_SIZE: usize = 100;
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
    let loopback = matches!(
        base.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    );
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
    let mut client = clew::http_client_builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never());
    if loopback {
        client = client.no_proxy();
    }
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
        let response = request.send().await.map_err(transport_failure)?;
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
                return Err(invalid_response());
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
        .filter(|rows| rows.len() <= PAGE_SIZE)
        .ok_or_else(invalid_response)?;
    let has_more = body
        .get("has_more")
        .and_then(Value::as_bool)
        .ok_or_else(invalid_response)?;
    let models = rows.iter().map(parse_row).collect::<Result<Vec<_>, _>>()?;
    let edge =
        |name: &str, actual: Option<&CatalogModel>| -> Result<Option<String>, RequestFailure> {
            let Some(value) = body.get(name).filter(|value| !value.is_null()) else {
                return Ok(None);
            };
            let id = catalog_id(value)
                .filter(|id| actual.is_some_and(|model| *id == model.id))
                .ok_or_else(invalid_response)?;
            Ok(Some(id.to_owned()))
        };
    edge("first_id", models.first())?;
    let last = edge("last_id", models.last())?;
    let after = if has_more {
        Some(last.ok_or_else(invalid_response)?)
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
    let mut denied = 0;
    let tiers = ["low", "medium", "high", "xhigh", "max"];
    for tier in tiers {
        match supported(field.get(tier)) {
            Ok(Some(true)) => levels.push(tier.to_owned()),
            Ok(Some(false)) => denied += 1,
            Ok(None) => {}
            Err(()) => invalid(issues),
        }
    }
    if overall == Ok(Some(false)) {
        if !levels.is_empty() {
            invalid(issues);
        }
        levels.clear();
    } else if levels.is_empty() && denied != tiers.len() {
        return None; // A parent yes or an omitted tier does not name an allowed effort.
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

fn transport_failure(error: reqwest::Error) -> RequestFailure {
    let transport = ModelTransportKind::from_reqwest(&error);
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
