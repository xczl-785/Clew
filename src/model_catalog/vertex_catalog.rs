//! Vertex exposes two different sources through the same catalog job. The Key
//! route has no Google-side list method, so it queries the public models.dev
//! `google-vertex` catalog (without sending the user's API key). The ADC route
//! lists live publisher models from Google Cloud directly.

use super::{CatalogModel, CatalogScope, RequestFailure, fetch_google_pages, parse};
use crate::model_facts::{Evidence, EvidenceOrigin, Support};
use codebase_agent::{
    ModelErrorKind, ModelFailureFacts, ModelTransportKind, VertexAdcCredentials,
    i18n::{Text, messages},
};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;
use std::time::Duration;

const RESOURCE_PREFIX: &str = "publishers/google/models/";
const MODELS_DEV_CATALOG_URL: &str = crate::models_dev::MODELS_DEV_V2_URL;
const MAX_MODELS_DEV_COMPRESSED_BYTES: usize = 16 * 1024 * 1024;
const MAX_MODELS_DEV_JSON_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
struct Reference {
    version: String,
    source: String,
    reviewed_at: Option<String>,
    models: Vec<NativeModel>,
}
#[derive(Deserialize)]
struct NativeModel {
    id: String,
    display_name: String,
    source: Option<String>,
    vertex_locations: Vec<String>,
    context_window_tokens: Option<u64>,
    max_output_tokens: Option<u64>,
}

impl Reference {
    fn bundled() -> Result<&'static Self, RequestFailure> {
        static SNAPSHOT: std::sync::OnceLock<Result<Reference, ()>> = std::sync::OnceLock::new();
        SNAPSHOT
            .get_or_init(|| {
                serde_json::from_str(include_str!("../../assets/google-vertex-key-catalog.json"))
                    .map_err(|_| ())
            })
            .as_ref()
            .map_err(|_| {
                RequestFailure::new(
                    "The bundled Vertex model directory is invalid",
                    "model_access_invalid_response",
                )
            })
    }
    fn models(
        &self,
        location: &str,
        publisher_page: Option<&Value>,
    ) -> Result<Vec<CatalogModel>, Text> {
        let mut seen = std::collections::HashSet::new();
        self.models_dedup(location, publisher_page, &mut seen)
    }

    fn models_dedup(
        &self,
        location: &str,
        publisher_page: Option<&Value>,
        seen_across_pages: &mut std::collections::HashSet<String>,
    ) -> Result<Vec<CatalogModel>, Text> {
        let Some(page) = publisher_page else {
            let entries = self
                .models
                .iter()
                .filter(|entry| {
                    entry
                        .vertex_locations
                        .iter()
                        .any(|region| region == location)
                })
                .collect::<Vec<_>>();
            let items = entries
                .iter()
                .map(|model| json!({"id": model.id, "display_name": model.display_name}))
                .collect::<Vec<_>>();
            let mut models = parse(&json!({"data": items}))?;
            for (model, entry) in models.iter_mut().zip(entries) {
                let source = entry.source.as_deref().unwrap_or(&self.source);
                let official = EvidenceOrigin::OfficialReference {
                    url: source.into(),
                    reviewed: self.reviewed_at.as_ref().unwrap_or(&self.version).clone(),
                };
                model.membership_origin = Some(official.clone());
                for field in [
                    &mut model.metadata.gemini,
                    &mut model.metadata.text_input,
                    &mut model.metadata.text_output,
                    &mut model.metadata.tools,
                ] {
                    *field =
                        Evidence::new(Support::Supported, source).with_origin(official.clone());
                }
            }
            return Ok(models);
        };

        let advertised = publisher_members(page)?;
        let by_id = self
            .models
            .iter()
            .map(|entry| (entry.id.as_str(), entry))
            .collect::<std::collections::HashMap<_, _>>();
        let mut selected: Vec<(String, String, Option<&NativeModel>)> = Vec::new();
        for id in advertised {
            let known = by_id.get(id).copied();
            if known.is_none() && !is_vertex_generative_gemini(id) {
                continue;
            }
            if !seen_across_pages.insert(id.to_owned()) {
                continue;
            }
            let display = known
                .map(|entry| entry.display_name.clone())
                .unwrap_or_else(|| format_gemini_display_name(id));
            selected.push((id.to_owned(), display, known));
        }
        let items = selected
            .iter()
            .map(|(id, display, _)| json!({"id": id, "display_name": display}))
            .collect::<Vec<_>>();
        let mut models = parse(&json!({"data": items}))?;
        let catalog_origin = EvidenceOrigin::Catalog {
            path: "/publisherModels/*/name".into(),
            valid: true,
        };
        for (model, (_, _, known)) in models.iter_mut().zip(selected) {
            let (source, cap_origin) = if let Some(entry) = known {
                let src = entry.source.as_deref().unwrap_or(&self.source);
                (
                    src,
                    EvidenceOrigin::OfficialReference {
                        url: src.into(),
                        reviewed: self.reviewed_at.as_ref().unwrap_or(&self.version).clone(),
                    },
                )
            } else {
                ("Vertex AI publisherModels", catalog_origin.clone())
            };
            model.membership_origin = Some(catalog_origin.clone());
            for field in [
                &mut model.metadata.gemini,
                &mut model.metadata.text_input,
                &mut model.metadata.text_output,
                &mut model.metadata.tools,
            ] {
                *field = Evidence::new(Support::Supported, source).with_origin(cap_origin.clone());
            }
        }
        Ok(models)
    }
}

/// Vertex Key discovery has always come from a public source rather than
/// the configured key, including already persisted rows created by old versions.
pub(crate) fn is_public_key_catalog(service: &crate::app_config::ServiceSettings) -> bool {
    service.backend == crate::app_config::ServiceBackend::GoogleVertex
        && matches!(
            service.auth,
            crate::app_config::Authentication::LocalCredential { .. }
                | crate::app_config::Authentication::BearerEnv { .. }
        )
}

pub(crate) fn membership_reference() -> EvidenceOrigin {
    EvidenceOrigin::OfficialReference {
        url: MODELS_DEV_CATALOG_URL.to_owned(),
        reviewed: "models.dev v2".to_owned(),
    }
}

pub(crate) fn capacity(id: &str) -> Option<(u64, u64, &'static str, &'static str)> {
    let reference = Reference::bundled().ok()?;
    let model = reference.models.iter().find(|entry| entry.id == id)?;
    Some((
        model.context_window_tokens?,
        model.max_output_tokens?,
        model.source.as_deref().unwrap_or(&reference.source),
        reference
            .reviewed_at
            .as_deref()
            .unwrap_or(&reference.version),
    ))
}

fn is_vertex_generative_gemini(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.starts_with("gemini-")
        && !lower.contains("embedding")
        && !lower.contains("-tts")
        && !lower.contains("-live")
        && !lower.contains("-image")
        && !lower.contains("-robotics")
        && !lower.contains("vision-001")
        && !lower.contains("bisection")
}

fn format_gemini_display_name(id: &str) -> String {
    let mut parts = Vec::new();
    for segment in id.split('-') {
        if segment.is_empty() {
            continue;
        }
        let mut chars = segment.chars();
        if let Some(first) = chars.next() {
            let mut word = String::new();
            word.extend(first.to_uppercase());
            word.push_str(chars.as_str());
            parts.push(word);
        }
    }
    if parts.is_empty() {
        id.to_owned()
    } else {
        parts.join(" ")
    }
}

fn publisher_members(body: &Value) -> Result<Vec<&str>, Text> {
    // Protobuf JSON may omit an empty repeated field.
    let entries = match body.get("publisherModels") {
        Some(Value::Array(entries)) => entries.as_slice(),
        None if body
            .as_object()
            .is_some_and(|body| body.keys().all(|key| key == "nextPageToken")) =>
        {
            &[]
        }
        _ => return Err(messages::catalog_missing_models().into()),
    };
    if entries.len() > 10000 {
        return Err(messages::catalog_too_many().into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for id in entries
        .iter()
        .filter(|entry| {
            !matches!(
                entry["launchStage"].as_str(),
                Some("EXPERIMENTAL" | "PRIVATE_PREVIEW")
            )
        })
        .filter_map(|entry| {
            let name = entry["name"].as_str()?.strip_prefix(RESOURCE_PREFIX)?;
            if let Some((id, version)) = name.split_once('@') {
                return (!version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()))
                    .then_some(id);
            }
            Some(name)
        })
        .filter(|id| crate::app_config::valid_google_resource(id))
    {
        if seen.insert(id) {
            result.push(id);
        }
    }
    Ok(result)
}

fn parse_models_dev_vertex(body: &Value) -> Result<Vec<CatalogModel>, Text> {
    let provider = body
        .get("google-vertex")
        .and_then(Value::as_object)
        .ok_or_else(messages::catalog_missing_models)?;
    let raw_models = provider
        .get("models")
        .ok_or_else(messages::catalog_missing_models)?;
    let mut entries: Vec<(&str, &Value)> = Vec::new();
    match raw_models {
        Value::Object(map) => {
            if map.len() > 10000 {
                return Err(messages::catalog_too_many().into());
            }
            for (key, value) in map {
                let id = value["id"].as_str().unwrap_or(key.as_str());
                entries.push((id, value));
            }
        }
        Value::Array(list) => {
            if list.len() > 10000 {
                return Err(messages::catalog_too_many().into());
            }
            for value in list {
                let Some(id) = value["id"].as_str() else {
                    continue;
                };
                entries.push((id, value));
            }
        }
        _ => return Err(messages::catalog_missing_models().into()),
    }

    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for (id, entry) in entries {
        if !crate::app_config::valid_google_resource(id) || !is_vertex_generative_gemini(id) {
            continue;
        }
        if entry["status"].as_str() == Some("deprecated") {
            continue;
        }
        if entry["tool_call"].as_bool() == Some(false)
            || entry["capabilities"]["tools"]["supported"].as_bool() == Some(false)
        {
            continue;
        }
        if let Some(inputs) = entry["modalities"]["input"].as_array()
            && !inputs.iter().any(|m| m.as_str() == Some("text"))
        {
            continue;
        }
        if let Some(outputs) = entry["modalities"]["output"].as_array()
            && !outputs.iter().any(|m| m.as_str() == Some("text"))
        {
            continue;
        }
        if !seen.insert(id) {
            continue;
        }
        let display_name = entry["name"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format_gemini_display_name(id));
        let mut row = json!({
            "id": id,
            "display_name": display_name,
        });
        if let Some(context) = entry["limit"]["context"].as_u64().filter(|&n| n > 0) {
            row["context_window_tokens"] = json!(context);
        }
        if let Some(output) = entry["limit"]["output"].as_u64().filter(|&n| n > 0) {
            row["max_output_tokens"] = json!(output);
        }
        items.push(row);
    }

    let mut models = parse(&json!({"data": items}))?;
    let origin = membership_reference();
    for model in &mut models {
        model.membership_origin = Some(origin.clone());
        if model.context.is_some() {
            model.context_source = "models.dev/google-vertex/limit/context".into();
        }
        if model.output.is_some() {
            model.output_source = "models.dev/google-vertex/limit/output".into();
        }
        // It is a reference to the native transport, not account capability.
        // Do not claim missing modalities or tool support were reported.
        model.metadata.gemini = Evidence::new(Support::Supported, "models.dev google-vertex")
            .with_origin(origin.clone());
    }
    Ok(models)
}

async fn fetch_models_dev_vertex(
    url: &str,
    store: Option<&crate::config_store::ConfigStore>,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    let expected = store.and_then(|store| store.model_reference_bytes());
    let parsed = reqwest::Url::parse(url).map_err(|_| messages::catalog_invalid_url())?;
    let mut builder = codebase_agent::http_client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(15));
    if matches!(
        parsed.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    ) {
        builder = builder.no_proxy();
    }
    let client = builder
        .build()
        .map_err(|_| messages::catalog_http_initialization())?;
    let mut response = client
        .get(parsed)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::ACCEPT_ENCODING, "gzip")
        .send()
        .await
        .map_err(|error| {
            RequestFailure::model(
                "Vertex model catalog could not be read from models.dev; existing models are retained",
                ModelErrorKind::Unavailable,
                Some(ModelFailureFacts::Transport(
                    ModelTransportKind::from_reqwest(&error),
                )),
            )
        })?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let kind = match status {
            429 => ModelErrorKind::RateLimited,
            400..=499 => ModelErrorKind::RequestRejected,
            _ => ModelErrorKind::Unavailable,
        };
        return Err(RequestFailure::model(
            "Vertex model catalog request to models.dev failed; existing models are retained",
            kind,
            Some(ModelFailureFacts::HttpStatus(status)),
        ));
    }
    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let is_gzip = response
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("gzip"));
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| {
        RequestFailure::new(
            "Vertex model catalog could not be read from models.dev",
            "model_access_network",
        )
    })? {
        if bytes.len() + chunk.len() > MAX_MODELS_DEV_COMPRESSED_BYTES {
            return Err(messages::catalog_too_many().into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let json_bytes = if is_gzip {
        let mut decoder = GzDecoder::new(bytes.as_slice()).take(MAX_MODELS_DEV_JSON_BYTES + 1);
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).map_err(|_| {
            RequestFailure::new(
                "Vertex model catalog response from models.dev could not be decoded",
                "model_access_invalid_response",
            )
        })?;
        if decoded.len() as u64 > MAX_MODELS_DEV_JSON_BYTES {
            return Err(messages::catalog_too_many().into());
        }
        decoded
    } else {
        bytes
    };
    let body: Value = serde_json::from_slice(&json_bytes).map_err(|_| {
        RequestFailure::new(
            "Vertex model catalog from models.dev is invalid JSON",
            "model_access_invalid_response",
        )
    })?;
    let models = parse_models_dev_vertex(&body).map_err(RequestFailure::from)?;
    if let Some(store) = store {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let snapshot = crate::models_dev::parse_v2_catalog(&body, etag, now).map_err(|_| {
            RequestFailure::new(
                "Public model reference was not updated",
                "model_access_invalid_response",
            )
        })?;
        // Publish before constructing any usable capability from this data.
        // A concurrent writer's accepted version always wins a CAS conflict.
        if !crate::models_dev::publish_reference(store, expected.as_deref(), snapshot)
            && crate::models_dev::read_reference(store.path()).is_none()
        {
            return Err(RequestFailure::new(
                "Public model reference was not accepted; previous results are kept",
                "model_access_invalid_response",
            ));
        }
    }
    Ok(models)
}

pub(super) async fn fetch(
    scope: &CatalogScope,
    store: Option<&crate::config_store::ConfigStore>,
) -> Result<Vec<CatalogModel>, RequestFailure> {
    let Some((route, fingerprint)) = &scope.vertex else {
        return fetch_models_dev_vertex(MODELS_DEV_CATALOG_URL, store).await;
    };
    let source = Reference::bundled()?;
    let failure = |error: codebase_agent::VertexAdcError| {
        let error = error.into_model_error();
        RequestFailure::model(
            super::failure_message(
                error.kind(),
                error.facts(),
                super::AccessContext::Generic,
                super::Operation::Catalog,
            ),
            error.kind(),
            error.facts(),
        )
    };
    let adc = VertexAdcCredentials::prepare_standard().map_err(failure)?;
    if adc.catalog_source() != *fingerprint {
        return Err(messages::management_catalog_stale().into());
    }
    let _lease = adc.begin_sampling_scope();
    let headers = adc.request_headers().await.map_err(failure)?;
    let endpoint =
        codebase_agent::vertex_publisher_catalog_endpoint(&route.project, &route.location)
            .ok_or_else(messages::catalog_invalid_url)?;
    let url = reqwest::Url::parse(&endpoint).map_err(|_| messages::catalog_invalid_url())?;
    let seen = std::sync::Mutex::new(std::collections::HashSet::new());
    fetch_google_pages(url, headers, |body| {
        source.models_dedup(&route.location, Some(body), &mut seen.lock().unwrap())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public_snapshot(version: &str, count: usize) -> Reference {
        let mut models = (1..=count)
            .map(|n| {
                json!({
                    "id":format!("native-fixture-{n}"),"display_name":format!("Native fixture {n}"),
                    "vertex_locations":["global","eu"],
                    "base_url":"https://invalid.example/forbidden","auth":{"token":"ignore fixture"}
                })
            })
            .collect::<Vec<_>>();
        models.push(
            json!({"id":"region-only","display_name":"Regional fixture","vertex_locations":["eu"]}),
        );
        serde_json::from_value(json!({
            "version":version,"source":"https://docs.example.invalid/fixture","models":models
        }))
        .unwrap()
    }

    #[test]
    fn public_snapshot_replacement_grows_catalog_only_for_supported_route() {
        let first = public_snapshot("1", 3).models("global", None).unwrap();
        let second = public_snapshot("2", 5).models("global", None).unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(second.len(), 5);
        assert_eq!(second[4].id, "native-fixture-5");
        assert_eq!(second[4].metadata.gemini.state, Support::Supported);
        assert_eq!(second[4].metadata.thinking.state, Support::Unknown);
        assert!(second[4].metadata.image_input.is_none());
        assert!(second[4].context.is_none());
        let serialized = serde_json::to_string(&second).unwrap();
        assert!(!serialized.contains("invalid.example/forbidden"));
        assert!(!serialized.contains("ignore fixture"));
    }

    #[tokio::test]
    async fn vertex_oauth_publisher_catalog_paginates_filters_and_keeps_no_partial_error_snapshot()
    {
        use std::io::{Read, Write};
        let snapshot = public_snapshot("test", 5);
        for second_status in [200, 403] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = format!(
                "http://{}/v1beta1/publishers/google/models",
                listener.local_addr().unwrap()
            );
            let worker = std::thread::spawn(move || {
                for page in 0..2 {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                        .unwrap();
                    let mut bytes = [0; 8192];
                    let n = stream.read(&mut bytes).unwrap();
                    let request = String::from_utf8_lossy(&bytes[..n]).to_ascii_lowercase();
                    assert!(
                        request.starts_with("get /v1beta1/publishers/google/models?pagesize=1000")
                    );
                    assert!(request.contains("authorization: bearer test-only"));
                    assert!(request.contains("x-goog-user-project: quota-project"));
                    assert!(!request.contains("x-goog-api-key"));
                    let (status, body) = if page == 0 {
                        assert!(!request.contains("pagetoken"));
                        (
                            200,
                            json!({"publisherModels":[
                            {"name":"publishers/google/models/native-fixture-1"},
                            {"name":"publishers/google/models/native-fixture-2"},
                            {"name":"publishers/google/models/native-fixture-3"},
                            {"name":"publishers/other/models/native-fixture-5"},
                            {"name":"publishers/google/models/an-embedding"},
                            {"name":"publishers/google/models/gemini-2.5-pro"},
                            {"name":"publishers/google/models/gemini-embedding-001"},
                            {"name":"publishers/google/models/gemini-2.5-flash-tts"},
                        ],"nextPageToken":"page +two"}),
                        )
                    } else {
                        assert!(request.contains("pagetoken=page+%2btwo"));
                        if second_status == 200 {
                            (
                                200,
                                json!({"publisherModels":[
                                    {"name":"publishers/google/models/native-fixture-4"},
                                    {"name":"publishers/google/models/native-fixture-5@001"},
                                    {"name":"publishers/google/models/gemini-2.5-pro@001"},
                                ]}),
                            )
                        } else {
                            (
                                403,
                                json!({"error":{"message":"provider secret text must not be copied","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"IAM_PERMISSION_DENIED"}]}}),
                            )
                        }
                    };
                    let body = body.to_string();
                    write!(stream,"HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                }
            });
            let mut headers = reqwest::header::HeaderMap::new();
            headers.insert(
                "Authorization",
                reqwest::header::HeaderValue::from_static("Bearer test-only"),
            );
            headers.insert(
                "x-goog-user-project",
                reqwest::header::HeaderValue::from_static("quota-project"),
            );
            let seen = std::sync::Mutex::new(std::collections::HashSet::new());
            let result =
                fetch_google_pages(reqwest::Url::parse(&endpoint).unwrap(), headers, |page| {
                    snapshot.models_dedup("us-central1", Some(page), &mut seen.lock().unwrap())
                })
                .await;
            if second_status == 200 {
                let rows = result.unwrap();
                assert_eq!(rows.len(), 6);
                assert!(rows.iter().any(|row| row.id == "gemini-2.5-pro"));
                assert!(rows.iter().any(|row| row.id == "native-fixture-5"));
                assert!(!rows.iter().any(|row| row.id == "gemini-embedding-001"));
                assert!(!rows.iter().any(|row| row.id == "gemini-2.5-flash-tts"));
                assert!(!rows.iter().any(|row| row.id == "an-embedding"));
                assert!(matches!(
                    rows.iter()
                        .find(|row| row.id == "gemini-2.5-pro")
                        .unwrap()
                        .membership_origin,
                    Some(EvidenceOrigin::Catalog { .. })
                ));
            } else {
                let failure = result.err().unwrap();
                assert_eq!(failure.code, "google_permission");
            }
            worker.join().unwrap();
        }
    }

    #[tokio::test]
    async fn vertex_key_catalog_fetches_models_dev_gzip_filters_non_gemini_and_deprecated() {
        use flate2::{Compression, write::GzEncoder};
        use std::io::{Read, Write};

        let payload = json!({
            "openai": { "id": "openai", "models": { "gpt-6": { "id": "gpt-6", "name": "GPT-6" } } },
            "google-vertex": {
                "id": "google-vertex",
                "models": {
                    "gemini-4-neon": {
                        "id": "gemini-4-neon",
                        "name": "Gemini 4 Neon",
                        "tool_call": true,
                        "modalities": { "input": ["text", "image"], "output": ["text"] },
                        "limit": { "context": 1048576, "output": 65536 }
                    },
                    "gemini-3.8-flash": {
                        "id": "gemini-3.8-flash",
                        "name": "Gemini 3.8 Flash",
                        "tool_call": true,
                        "modalities": { "input": ["text"], "output": ["text"] },
                        "limit": { "context": 1048576, "output": 65536 }
                    },
                    "gemini-2.5-pro": {
                        "id": "gemini-2.5-pro",
                        "name": "Gemini 2.5 Pro",
                        "status": "deprecated",
                        "tool_call": true,
                        "modalities": { "input": ["text"], "output": ["text"] }
                    },
                    "claude-opus-5": {
                        "id": "claude-opus-5",
                        "name": "Claude Opus 5",
                        "tool_call": true,
                        "modalities": { "input": ["text"], "output": ["text"] }
                    },
                    "gemini-embedding-2": {
                        "id": "gemini-embedding-2",
                        "name": "Gemini Embedding 2",
                        "tool_call": false,
                        "modalities": { "input": ["text"], "output": ["embedding"] }
                    }
                }
            }
        });
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload.to_string().as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/api.json", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut bytes = [0; 4096];
            let n = stream.read(&mut bytes).unwrap();
            let request = String::from_utf8_lossy(&bytes[..n]).to_ascii_lowercase();
            assert!(request.starts_with("get /api.json"));
            assert!(!request.contains("x-goog-api-key"));
            assert!(!request.contains("authorization:"));
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                compressed.len()
            )
            .unwrap();
            stream.write_all(&compressed).unwrap();
        });

        let fixture = tempfile::tempdir().unwrap();
        let store = crate::config_store::ConfigStore::new(fixture.path().join("config.json"), None)
            .unwrap();
        let models = fetch_models_dev_vertex(&endpoint, Some(&store))
            .await
            .unwrap();
        worker.join().unwrap();
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["gemini-4-neon", "gemini-3.8-flash"]);
        assert_eq!(models[0].label, "Gemini 4 Neon");
        assert_eq!(models[0].context, Some(1_048_576));
        assert_eq!(models[0].output, Some(65_536));
        assert!(matches!(
            models[0].membership_origin,
            Some(EvidenceOrigin::OfficialReference { .. })
        ));
        assert!(models[0].effort.is_none());
        let reference = crate::models_dev::read_reference(store.path()).unwrap();
        assert!(reference.providers["google-vertex"].contains_key("gemini-4-neon"));
    }
}
