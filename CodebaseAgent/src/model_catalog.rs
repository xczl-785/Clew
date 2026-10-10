//! Endpoint model catalogs, independent of complete runnable profiles.
use crate::app_config::{Authentication, ServiceBackend, ServiceSettings};
use crate::credentials::CredentialStore;
use crate::model_capabilities::CapabilityMetadata;
use codebase_agent::{ModelAuth, TurnCancellation};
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
}
#[derive(Clone)]
pub(crate) struct CatalogView {
    pub models: Vec<CatalogModel>,
    pub source: String,
    pub error: Option<String>,
    pub loading: bool,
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
            .or_else(|| item["name"].as_str())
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
            Ok((None, "未提供；须手动填写".to_owned()))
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
            label: item["display_name"].as_str().unwrap_or(id).to_owned(),
            context,
            output,
            effort,
            context_source,
            output_source,
        });
    }
    Ok(models)
}
pub(crate) async fn fetch(
    scope: CatalogScope,
    cancellation: TurnCancellation,
) -> Result<Vec<CatalogModel>, String> {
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
        let response = request.send().await.map_err(|_| "目录网络失败")?;
        if !response.status().is_success() {
            return Err(format!(
                "目录HTTP {}；已有资料保留",
                response.status().as_u16()
            ));
        }
        let body = response.json::<Value>().await.map_err(|_| "目录JSON无效")?;
        parse(&body)
    };
    tokio::select! { biased; ()=cancellation.cancelled()=>Err("目录获取已取消；原资料保留".to_owned()), result=tokio::time::timeout(Duration::from_secs(20),fetch)=>result.map_err(|_|"目录获取超时；原资料保留".to_owned())? }
}
#[cfg(test)]
mod tests {
    use super::*;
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
