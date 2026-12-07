//! Vertex exposes two different sources through the same catalog job. The Key
//! route has no published list method; the ADC route lists publisher models,
//! not the project's registered/deployed Models or all entitled models.

use super::{CatalogModel, CatalogScope, RequestFailure, fetch_google_pages, parse};
use crate::model_facts::{Evidence, EvidenceOrigin, Support};
use codebase_agent::{
    VertexAdcCredentials,
    i18n::{Text, messages},
};
use serde::Deserialize;
use serde_json::{Value, json};

const RESOURCE_PREFIX: &str = "publishers/google/models/";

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

pub(super) async fn fetch(scope: &CatalogScope) -> Result<Vec<CatalogModel>, RequestFailure> {
    let source = Reference::bundled()?;
    let Some((route, fingerprint)) = &scope.vertex else {
        return Ok(source.models("global", None)?);
    };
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
}
