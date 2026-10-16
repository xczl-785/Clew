//! Endpoint model catalogs, independent of complete runnable profiles.
use crate::access_diagnostics::{AccessContext, Operation, format_failure};
use crate::app_config::{Authentication, ServiceBackend, ServiceSettings};
use crate::credentials::CredentialStore;
use crate::model_capabilities::CapabilityMetadata;
use codebase_agent::{
    ModelAuth, ModelErrorKind, ModelFailureFacts, ModelTransportKind, TurnCancellation,
};
use serde_json::Value;
use std::time::Duration;
#[derive(Clone, PartialEq)]
pub(crate) struct CatalogScope {
    pub backend: ServiceBackend,
    pub endpoint: String,
    pub auth_source: Authentication,
    pub auth: ModelAuth,
    pub accounts_root: Option<std::path::PathBuf>,
}
impl CatalogScope {
    pub fn of(
        service: &ServiceSettings,
        credentials: &impl CredentialStore,
    ) -> Result<Self, String> {
        Ok(Self {
            backend: service.backend,
            endpoint: service.effective_url().to_owned(),
            auth_source: service.auth.clone(),
            auth: if service.backend == ServiceBackend::ChatgptSiwc {
                ModelAuth::None
            } else {
                service.resolve_auth(credentials)?
            },
            accounts_root: None,
        })
    }
    pub fn of_at(
        service: &ServiceSettings,
        credentials: &impl CredentialStore,
        root: std::path::PathBuf,
    ) -> Result<Self, String> {
        let mut scope = Self::of(service, credentials)?;
        if service.backend == ServiceBackend::ChatgptSiwc {
            scope.accounts_root = Some(root);
        }
        Ok(scope)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CatalogField {
    Context,
    Output,
    InputModalities,
    OutputModalities,
    DisplayName,
    Name,
    EffortLevels,
    EffortDefault,
}
impl CatalogField {
    pub fn label(self) -> &'static str {
        match self {
            Self::Context => "上下文上限",
            Self::Output => "输出上限",
            Self::InputModalities => "输入模态",
            Self::OutputModalities => "输出模态",
            Self::DisplayName => "显示名",
            Self::Name => "名称",
            Self::EffortLevels => "思考档位",
            Self::EffortDefault => "默认思考档",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FieldIssueKind {
    Invalid,
    Conflict,
    InsufficientCapacity,
    ReferenceDifference,
    Unverifiable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FieldIssue {
    pub field: CatalogField,
    pub kind: FieldIssueKind,
}
pub(crate) const MAX_FIELD_ISSUES: usize = 18;
pub(crate) const MAX_PROJECTED_FIELD_ISSUES: usize = 26;
impl FieldIssue {
    pub fn summary(self) -> String {
        let reason = match self.kind {
            FieldIssueKind::Invalid => "格式无效",
            FieldIssueKind::Conflict => "字段值冲突",
            FieldIssueKind::InsufficientCapacity => "容量不足以用于文本Agent",
            FieldIssueKind::ReferenceDifference => "与官网参考不同，采用目录",
            FieldIssueKind::Unverifiable => "缺少有效档位，默认档位未确认",
        };
        format!("{}：{reason}", self.field.label())
    }
}
pub(crate) fn add_issue(issues: &mut Vec<FieldIssue>, field: CatalogField, kind: FieldIssueKind) {
    let issue = FieldIssue { field, kind };
    if !issues.contains(&issue) && issues.len() < MAX_PROJECTED_FIELD_ISSUES {
        issues.push(issue);
    }
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct CatalogModel {
    pub id: String,
    pub label: String,
    pub context: Option<u64>,
    pub output: Option<u64>,
    pub effort: Option<CapabilityMetadata>,
    pub context_source: String,
    pub output_source: String,
    #[serde(default)]
    pub metadata: crate::model_metadata::ModelMetadata,
    #[serde(default)]
    pub issues: Vec<FieldIssue>,
}
#[derive(Clone)]
pub(crate) struct CatalogView {
    pub error: Option<String>,
    pub loading: bool,
    pub updated_at_unix_seconds: Option<u64>,
    pub insufficient_models: usize,
}
pub(crate) fn parse(body: &Value) -> Result<Vec<CatalogModel>, String> {
    let data = body
        .get("data")
        .or_else(|| body.get("models"))
        .and_then(Value::as_array)
        .ok_or("目录缺少data/models数组")?;
    if data.len() > 10000 {
        return Err("目录超过10000个模型".to_owned());
    }
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for item in data {
        let id = item["id"]
            .as_str()
            .filter(|id| {
                !id.trim().is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
            })
            .ok_or("目录模型缺少有效ID")?;
        if !seen.insert(id) {
            return Err("目录模型ID重复".to_owned());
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
            label: display_name.or(name).unwrap_or(id).to_owned(),
            context,
            output,
            effort,
            context_source,
            output_source,
            metadata: crate::model_metadata::ModelMetadata {
                text_input,
                text_output,
                ..Default::default()
            },
            issues,
        });
    }
    Ok(models)
}
/// SIWC is an account catalog: membership and display ordering come from `models`.
pub(crate) fn parse_siwc(body: &Value) -> Result<Vec<CatalogModel>, String> {
    let models = body["models"]
        .as_array()
        .ok_or("ChatGPT目录缺少models数组")?;
    if models.len() > 10000 {
        return Err("ChatGPT目录超过10000个模型".to_owned());
    }
    let mut projected = Vec::new();
    for item in models.iter().filter(|item| item["visibility"] == "list") {
        let mut item = item.clone();
        let slug = item["slug"]
            .as_str()
            .ok_or("ChatGPT目录缺少slug")?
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
impl CatalogModel {
    pub fn has_issue(&self, field: CatalogField) -> bool {
        self.issues.iter().any(|issue| issue.field == field)
    }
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
) -> crate::model_metadata::Evidence {
    use crate::model_metadata::{Evidence, Support};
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
        return Evidence::new(Support::Unknown, format!("当前端点目录/{name}无效"));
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
}
pub(crate) async fn fetch(
    scope: CatalogScope,
    cancellation: TurnCancellation,
) -> Result<Vec<CatalogModel>, String> {
    let started = std::time::Instant::now();
    tracing::info!(event = "catalog_fetch_started");
    let result = fetch_inner(scope, cancellation.clone()).await;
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
) -> Result<Vec<CatalogModel>, String> {
    let context = AccessContext::new(scope.backend, &scope.endpoint);
    let failure = |kind, facts| {
        format!(
            "{}；已有资料保留",
            format_failure(kind, facts, context, Operation::Catalog)
        )
    };
    let url = reqwest::Url::parse(&format!("{}/", scope.endpoint.trim_end_matches('/')))
        .map_err(|_| "目录URL无效")?;
    let mut builder = codebase_agent::http_client_builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10));
    if matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    ) {
        tracing::debug!(
            event = "catalog_transport_selected",
            reason = "loopback_without_proxy"
        );
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|_| "目录HTTP初始化失败")?;
    let fetch = async {
        let mut request = client.get(url.join("models").map_err(|_| "目录URL无法组合")?);
        if scope.backend == ServiceBackend::ChatgptSiwc {
            let Authentication::SiwcAccount { registration } = &scope.auth_source else {
                return Err("ChatGPT目录缺少账号注册".to_owned());
            };
            let connection = codebase_agent::siwc_auth::SiwcConnection::new(
                scope
                    .accounts_root
                    .clone()
                    .ok_or("ChatGPT目录缺少账号存储路径")?,
                registration.clone(),
            )
            .map_err(|e| e.to_string())?;
            request =
                request.bearer_auth(connection.access_token().await.map_err(|_| {
                    "ChatGPT账号需登录或开放共享额度；/configure 管理账号".to_owned()
                })?);
        } else if let ModelAuth::Bearer(key) = &scope.auth {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.map_err(|error| {
            tracing::warn!(
                event = "catalog_transport_failed",
                reason = if error.is_timeout() {
                    "timeout"
                } else {
                    "transport"
                }
            );
            let transport = ModelTransportKind::from_reqwest(&error);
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
        } else {
            parse(&body)
        }
        .map_err(|error| format!("获取模型目录失败：{error}；已有资料保留"))
    };
    tokio::select! { biased; ()=cancellation.cancelled()=>Err("目录获取已取消；原资料保留".to_owned()), result=tokio::time::timeout(Duration::from_secs(20),fetch)=>result.map_err(|_|failure(ModelErrorKind::DeadlineExceeded, None))? }
}
#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(parse_siwc(&serde_json::json!({"models":[{"slug":"m","visibility":"list"},{"slug":"m","visibility":"list"}]})).is_err());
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
            crate::model_metadata::Support::Unknown
        );
        assert_eq!(
            models[0].metadata.text_output.state,
            crate::model_metadata::Support::Unsupported
        );
        assert!(models[0].effort.is_none());
        assert_eq!(models[1].label, "empty");
        assert_eq!(
            models[1].metadata.text_input.state,
            crate::model_metadata::Support::Unsupported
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
    fn identity_and_array_failures_still_reject_whole_directory() {
        for body in [
            serde_json::json!({}),
            serde_json::json!({"data":{}}),
            serde_json::json!({"data":[{"name":"display-only"}]}),
            serde_json::json!({"data":[{"id":""}]}),
            serde_json::json!({"data":[{"id":3}]}),
            serde_json::json!({"data":[{"id":"bad\nidentity"}]}),
            serde_json::json!({"data":[{"id":"duplicate"},{"id":"duplicate"}]}),
            serde_json::json!({"data":[{"id":"x".repeat(513)}]}),
            serde_json::json!({"data":vec![serde_json::json!({"id":"m"});10001]}),
        ] {
            assert!(parse(&body).is_err());
        }
    }
    #[test]
    fn catalog_display_name_does_not_replace_execution_id() {
        let models =
            parse(&serde_json::json!({"data":[{"id":"deepseek-flash","name":"DeepSeek Flash"}]}))
                .unwrap();
        assert_eq!(models[0].id, "deepseek-flash");
        assert_eq!(models[0].label, "DeepSeek Flash");
        assert!(parse(&serde_json::json!({"data":[{"name":"DeepSeek Flash"}]})).is_err());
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
                    auth_source: Authentication::None,
                    auth: ModelAuth::None,
                    accounts_root: None,
                },
                TurnCancellation::new(),
            )
            .await
            .err()
            .expect("HTTP failure");
            worker.join().unwrap();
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
            let body = r#"{"data":[{"id":"only-id"}]}"#;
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
            auth_source: Authentication::BearerEnv {
                variable: "fake".to_owned(),
            },
            auth: ModelAuth::Bearer("fake-catalog-key".to_owned()),
            accounts_root: None,
        };
        let models = fetch(scope, TurnCancellation::new()).await.unwrap();
        assert_eq!(models[0].id, "only-id");
        assert!(models[0].context.is_none());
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
