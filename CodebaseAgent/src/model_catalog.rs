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
            auth: service.resolve_auth(credentials)?,
        })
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
}
#[derive(Clone)]
pub(crate) struct CatalogView {
    pub error: Option<String>,
    pub loading: bool,
    pub updated_at_unix_seconds: Option<u64>,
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
            .filter(|id| !id.trim().is_empty() && id.len() <= 512)
            .ok_or("目录模型缺少有效ID")?;
        if !seen.insert(id) {
            return Err("目录模型ID重复".to_owned());
        }
        let number = |paths: &[&str]| -> Result<(Option<u64>, String), String> {
            for path in paths {
                if let Some(value) = item.pointer(path) {
                    if value.is_null() {
                        continue;
                    }
                    let number = value
                        .as_u64()
                        .filter(|number| *number > 0)
                        .ok_or_else(|| format!("目录数值字段{path}无效"))?;
                    return Ok((Some(number), format!("目录{path}")));
                }
            }
            Ok((None, "未提供；服务上限未确认".to_owned()))
        };
        let (context, context_source) = number(&[
            "/context_length",
            "/context_window_tokens",
            "/context_window",
            "/top_provider/context_length",
        ])?;
        let (output, output_source) = number(&[
            "/max_output_tokens",
            "/max_completion_tokens",
            "/output_token_limit",
            "/top_provider/max_completion_tokens",
        ])?;
        let effort = if item.get("effort").is_some_and(|value| !value.is_null()) {
            Some(crate::model_capabilities::parse(
                &serde_json::json!({"data":[item]}),
                id,
            )?)
        } else {
            None
        };
        models.push(CatalogModel {
            id: id.to_owned(),
            label: item["display_name"]
                .as_str()
                .or_else(|| item["name"].as_str())
                .unwrap_or(id)
                .to_owned(),
            context,
            output,
            effort,
            context_source,
            output_source,
            metadata: crate::model_metadata::ModelMetadata {
                text_input: modality(item, "input_modalities")?,
                text_output: modality(item, "output_modalities")?,
                ..Default::default()
            },
        });
    }
    Ok(models)
}
fn modality(item: &Value, field: &str) -> Result<crate::model_metadata::Evidence, String> {
    use crate::model_metadata::{Evidence, Support};
    let Some(value) = item.get(field).filter(|value| !value.is_null()) else {
        return Ok(Evidence::default());
    };
    let modalities = value
        .as_array()
        .filter(|values| values.len() <= 64)
        .ok_or_else(|| format!("目录{field}无效"))?;
    if modalities.iter().any(|value| {
        value
            .as_str()
            .is_none_or(|value| value.is_empty() || value.len() > 64)
    }) {
        return Err(format!("目录{field}无效"));
    }
    Ok(Evidence::new(
        if modalities
            .iter()
            .any(|value| value.as_str() == Some("text"))
        {
            Support::Supported
        } else {
            Support::Unsupported
        },
        format!("当前端点目录/{field}"),
    ))
}
pub(crate) async fn fetch(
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
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(10));
    if matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    ) {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|_| "目录HTTP初始化失败")?;
    let mut request = client.get(url.join("models").map_err(|_| "目录URL无法组合")?);
    if let ModelAuth::Bearer(key) = &scope.auth {
        request = request.bearer_auth(key);
    }
    let fetch = async {
        let response = request.send().await.map_err(|error| {
            let transport = ModelTransportKind::from_reqwest(&error);
            failure(
                ModelErrorKind::Unavailable,
                Some(ModelFailureFacts::Transport(transport)),
            )
        })?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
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
        parse(&body).map_err(|error| format!("获取模型目录失败：{error}；已有资料保留"))
    };
    tokio::select! { biased; ()=cancellation.cancelled()=>Err("目录获取已取消；原资料保留".to_owned()), result=tokio::time::timeout(Duration::from_secs(20),fetch)=>result.map_err(|_|failure(ModelErrorKind::DeadlineExceeded, None))? }
}
#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(
            parse(&serde_json::json!({"data":[{"id":"bad","context_length":"fake"}]})).is_err()
        );
        assert!(parse(&serde_json::json!({"data":[]})).unwrap().is_empty());
    }
}
