//! Unified models.dev v2 capability store (bundled offline snapshot + 24h ETag background refresh).
//!
//! Never sends user credentials. Endpoint-reported catalog facts and explicit negatives always
//! take precedence over this reference layer.

use crate::app_config::ServiceBackend;
use crate::model_facts::CapabilityMetadata;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const MODELS_DEV_V2_URL: &str =
    "https://models.dev/experimental/v2.0/api.json?type=chat";
const EFFECTIVE_SNAPSHOT_FORMAT: u8 = 3;
pub(crate) const REFRESH_TTL_SECONDS: u64 = 24 * 60 * 60;
const MAX_COMPRESSED_BYTES: usize = 16 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 32 * 1024 * 1024;

pub(crate) const KNOWN_PROVIDERS: &[&str] = &[
    "deepseek",
    "google",
    "google-vertex",
    "minimax-cn",
    "moonshotai",
    "openai",
    "xiaomi",
    "xiaomi-token-plan-cn",
    "zhipuai",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BudgetRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReasoningCapability {
    pub supported: Option<bool>,
    #[serde(default)]
    pub toggle: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effort: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetRange>,
}

impl ReasoningCapability {
    /// Projects the structured capability into discrete effort levels when applicable.
    /// Pure toggle models return `None` (no fake effort gradient).
    pub fn to_capability_metadata(&self) -> Option<CapabilityMetadata> {
        if self.supported != Some(true) {
            return None;
        }
        if !self.effort.is_empty() {
            return Some(CapabilityMetadata {
                levels: self.effort.clone(),
                default_level: self.default_effort.clone(),
            });
        }
        if self.budget.is_some() {
            let mut levels = Vec::new();
            if self.toggle {
                levels.push("none".to_owned());
            }
            levels.push("high".to_owned());
            levels.push("max".to_owned());
            return Some(CapabilityMetadata {
                levels,
                default_level: None,
            });
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModelsDevModel {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    pub text_input: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_input: Option<clew::ImageInputFormats>,
    pub text_output: Option<bool>,
    pub tools: Option<bool>,
    pub reasoning: ReasoningCapability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ModelsDevSnapshot {
    pub version: u8,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub reviewed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_unix_seconds: Option<u64>,
    pub providers: BTreeMap<String, BTreeMap<String, ModelsDevModel>>,
}

pub(crate) fn provider_key(backend: ServiceBackend) -> Option<&'static str> {
    match backend {
        ServiceBackend::OpenaiSdk => Some("openai"),
        ServiceBackend::GoogleVertex => Some("google-vertex"),
        ServiceBackend::GeminiDeveloper => Some("google"),
        ServiceBackend::DeepseekSdk => Some("deepseek"),
        ServiceBackend::KimiSdk => Some("moonshotai"),
        ServiceBackend::GlmSdk => Some("zhipuai"),
        ServiceBackend::MinimaxSdk => Some("minimax-cn"),
        ServiceBackend::MimoApiSdk => Some("xiaomi"),
        ServiceBackend::MimoTokenPlanSdk => Some("xiaomi-token-plan-cn"),
        ServiceBackend::OpencodeGo | ServiceBackend::ChatgptSiwc | ServiceBackend::Custom => None,
    }
}

fn bundled_snapshot() -> &'static ModelsDevSnapshot {
    static BUNDLED: OnceLock<ModelsDevSnapshot> = OnceLock::new();
    BUNDLED.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/models-dev-v2-snapshot.json"))
            .expect("bundled models.dev v2 snapshot must be valid JSON")
    })
}

fn runtime_overlay() -> &'static RwLock<Option<ModelsDevSnapshot>> {
    static OVERLAY: OnceLock<RwLock<Option<ModelsDevSnapshot>>> = OnceLock::new();
    OVERLAY.get_or_init(|| RwLock::new(None))
}

#[cfg(test)]
pub(crate) fn cache_path_for(config_path: &Path) -> PathBuf {
    let mut name = config_path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "config.json".into());
    name.push(".models-dev-reference-v3.json");
    config_path.with_file_name(name)
}

/// Read the same accepted reference file from short-lived settings and live
/// sessions. Bad or older lossy caches do not manufacture negative facts.
pub(crate) fn read_reference(config_path: &Path) -> Option<ModelsDevSnapshot> {
    let store = crate::config_store::ConfigStore::new(config_path, None).ok()?;
    decode_reference(&store.model_reference_bytes()?)
}

fn decode_reference(bytes: &[u8]) -> Option<ModelsDevSnapshot> {
    let snapshot: ModelsDevSnapshot = serde_json::from_slice(bytes).ok()?;
    (snapshot.version == EFFECTIVE_SNAPSHOT_FORMAT && !snapshot.providers.is_empty())
        .then_some(snapshot)
}

pub(crate) fn load_persisted_cache(config_path: &Path) {
    if let Some(snapshot) = read_reference(config_path) {
        install_runtime_snapshot(snapshot);
    }
}

pub(crate) fn install_runtime_snapshot(snapshot: ModelsDevSnapshot) {
    if snapshot.version != EFFECTIVE_SNAPSHOT_FORMAT || snapshot.providers.is_empty() {
        return;
    }
    if let Ok(mut guard) = runtime_overlay().write() {
        *guard = Some(snapshot);
    }
}

/// Compatibility for ancillary capacity diagnostics. Reasoning explicitly
/// resolves a reference snapshot for the config it is preparing or displaying.
pub(crate) fn lookup(backend: ServiceBackend, model_id: &str) -> Option<(ModelsDevModel, String)> {
    let guard = runtime_overlay().read().ok();
    let reference = guard.as_deref().and_then(Option::as_ref);
    lookup_from(reference, backend, model_id)
        .or_else(|| lookup_from(reference, backend, strip_date_suffix(model_id)?))
}

pub(crate) fn lookup_from(
    reference: Option<&ModelsDevSnapshot>,
    backend: ServiceBackend,
    model_id: &str,
) -> Option<(ModelsDevModel, String)> {
    let provider = provider_key(backend)?;
    let fallback_provider = match backend {
        ServiceBackend::MimoTokenPlanSdk => Some("xiaomi"),
        _ => None,
    };
    for snapshot in reference
        .into_iter()
        .chain(std::iter::once(bundled_snapshot()))
    {
        if let Some(model) = lookup_in_snapshot(snapshot, provider, model_id).or_else(|| {
            fallback_provider.and_then(|provider| lookup_in_snapshot(snapshot, provider, model_id))
        }) {
            return Some((model.clone(), snapshot_reviewed(snapshot)));
        }
    }
    None
}

fn snapshot_reviewed(snapshot: &ModelsDevSnapshot) -> String {
    if !snapshot.reviewed_at.is_empty() {
        snapshot.reviewed_at.clone()
    } else if let Some(ts) = snapshot.updated_at_unix_seconds {
        format!("unix:{ts}")
    } else {
        "models.dev".to_owned()
    }
}

fn lookup_in_snapshot<'a>(
    snapshot: &'a ModelsDevSnapshot,
    provider: &str,
    model_id: &str,
) -> Option<&'a ModelsDevModel> {
    let models = snapshot.providers.get(provider)?;
    let reference_id = match (provider, model_id) {
        // Existing documented dated aliases, not a name or prefix heuristic.
        ("openai", "gpt-5.4-2026-03-05") => "gpt-5.4",
        ("openai", "gpt-4.1-2025-04-14") => "gpt-4.1",
        _ => model_id,
    };
    models.get(model_id).or_else(|| models.get(reference_id))
}

fn strip_date_suffix(id: &str) -> Option<&str> {
    if id.len() <= 11 {
        return None;
    }
    let split = id.len() - 11;
    let suffix = id.get(split..)?;
    let bytes = suffix.as_bytes();
    if bytes[0] == b'-'
        && bytes[1..5].iter().all(u8::is_ascii_digit)
        && bytes[5] == b'-'
        && bytes[6..8].iter().all(u8::is_ascii_digit)
        && bytes[8] == b'-'
        && bytes[9..11].iter().all(u8::is_ascii_digit)
    {
        Some(&id[..split])
    } else {
        None
    }
}

pub(crate) fn valid_effort_token(level: &str) -> bool {
    !level.is_empty()
        && level.len() <= 32
        && level != "default"
        && level
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Parses a `models.dev` v2 JSON payload, retaining only the known Clew providers and bounded fields.
pub(crate) fn parse_v2_catalog(
    body: &Value,
    etag: Option<String>,
    now_unix: u64,
) -> Result<ModelsDevSnapshot, &'static str> {
    let root = body
        .as_object()
        .ok_or("models.dev v2 root is not an object")?;
    let mut providers = BTreeMap::new();
    for &provider in KNOWN_PROVIDERS {
        let Some(models) = root.get(provider).and_then(|entry| entry.get("models")) else {
            continue;
        };
        let mut parsed_models = BTreeMap::new();
        let mut keep = |key, value: &Value| {
            if let Some(model) = parse_v2_model(key, value) {
                parsed_models.entry(model.id.clone()).or_insert(model);
            }
        };
        match models {
            Value::Object(rows) if rows.len() <= 10_000 => {
                for (key, value) in rows {
                    keep(key.as_str(), value);
                }
            }
            Value::Array(rows) if rows.len() <= 10_000 => {
                for value in rows {
                    if let Some(id) = value["id"].as_str() {
                        keep(id, value);
                    }
                }
            }
            Value::Object(_) | Value::Array(_) => {
                return Err("models.dev provider exceeds model limit");
            }
            _ => continue,
        }
        if !parsed_models.is_empty() {
            providers.insert(provider.to_owned(), parsed_models);
        }
    }
    if providers.is_empty() {
        return Err("models.dev v2 response contained no known providers");
    }
    Ok(ModelsDevSnapshot {
        version: EFFECTIVE_SNAPSHOT_FORMAT,
        source: MODELS_DEV_V2_URL.to_owned(),
        reviewed_at: String::new(),
        etag,
        updated_at_unix_seconds: Some(now_unix),
        providers,
    })
}

fn parse_v2_model(key: &str, value: &Value) -> Option<ModelsDevModel> {
    let id = value["id"].as_str().unwrap_or(key);
    if id.trim().is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
        return None;
    }
    let capabilities = &value["capabilities"];
    let name = value["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        .unwrap_or(id)
        .to_owned();
    let status = value["status"].as_str().map(ToOwned::to_owned);
    let text_input = value["modalities"]["input"]
        .as_array()
        .filter(|arr| arr.iter().all(Value::is_string))
        .map(|arr| arr.iter().any(|m| m.as_str() == Some("text")));
    let text_output = value["modalities"]["output"]
        .as_array()
        .filter(|arr| arr.iter().all(Value::is_string))
        .map(|arr| arr.iter().any(|m| m.as_str() == Some("text")));
    let tools = capabilities
        .get("tools")
        .and_then(|t| t.get("supported"))
        .and_then(Value::as_bool);
    let reasoning = capabilities
        .get("reasoning")
        .map(parse_v2_reasoning)
        .unwrap_or_default();
    let context = value["limit"]["context"].as_u64().filter(|&n| n > 0);
    let output = value["limit"]["output"].as_u64().filter(|&n| n > 0);
    Some(ModelsDevModel {
        id: id.to_owned(),
        name,
        status,
        text_input,
        image_input: value
            .pointer("/modalities/input")
            .map(clew::ImageInputFormats::from_modalities),
        text_output,
        tools,
        reasoning,
        context,
        output,
    })
}

pub(crate) fn parse_v2_reasoning(value: &Value) -> ReasoningCapability {
    let Some(obj) = value.as_object() else {
        return ReasoningCapability::default();
    };
    let supported = obj.get("supported").and_then(Value::as_bool);
    if supported != Some(true) {
        return ReasoningCapability {
            supported,
            ..Default::default()
        };
    }
    let toggle = obj.get("toggle").and_then(Value::as_bool).unwrap_or(false);
    let mut seen = HashSet::new();
    let effort = obj
        .get("effort")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|level| valid_effort_token(level) && seen.insert((*level).to_owned()))
                .take(32)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let default_effort = obj
        .get("default")
        .and_then(Value::as_object)
        .filter(|d| d.get("type").and_then(Value::as_str) == Some("effort"))
        .and_then(|d| d.get("value").and_then(Value::as_str))
        .filter(|v| effort.iter().any(|candidate| candidate == v))
        .map(ToOwned::to_owned);
    let budget = obj.get("budget").and_then(Value::as_object).and_then(|b| {
        let min = b.get("min").and_then(Value::as_u64);
        let max = b.get("max").and_then(Value::as_u64);
        (min.is_some() || max.is_some()).then_some(BudgetRange { min, max })
    });
    ReasoningCapability {
        supported,
        toggle,
        effort,
        default_effort,
        budget,
    }
}

/// Fetches the `models.dev` v2 catalog (gzip + optional ETag) without sending any credentials.
/// Returns `Ok(None)` on HTTP 304 Not Modified.
pub(crate) async fn fetch_v2_catalog(
    url: &str,
    etag: Option<&str>,
) -> Result<Option<ModelsDevSnapshot>, String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "invalid models.dev URL".to_owned())?;
    let mut builder = clew::http_client_builder()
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
        .map_err(|_| "models.dev HTTP client init failed".to_owned())?;
    let mut request = client
        .get(parsed)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::ACCEPT_ENCODING, "gzip");
    if let Some(etag) = etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let mut response = request
        .send()
        .await
        .map_err(|e| format!("models.dev transport error: {e}"))?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("models.dev HTTP {}", response.status().as_u16()));
    }
    let next_etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let is_gzip = response
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("gzip"));
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "models.dev body read failed".to_owned())?
    {
        if bytes.len() + chunk.len() > MAX_COMPRESSED_BYTES {
            return Err("models.dev response too large".to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    let json_bytes = if is_gzip {
        let mut decoder = GzDecoder::new(bytes.as_slice()).take(MAX_JSON_BYTES + 1);
        let mut decoded = Vec::new();
        decoder
            .read_to_end(&mut decoded)
            .map_err(|_| "models.dev gzip decode failed".to_owned())?;
        if decoded.len() as u64 > MAX_JSON_BYTES {
            return Err("models.dev decoded JSON too large".to_owned());
        }
        decoded
    } else {
        if bytes.len() as u64 > MAX_JSON_BYTES {
            return Err("models.dev JSON too large".to_owned());
        }
        bytes
    };
    let body: Value = serde_json::from_slice(&json_bytes)
        .map_err(|_| "models.dev JSON parse failed".to_owned())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    parse_v2_catalog(&body, next_etag, now)
        .map(Some)
        .map_err(ToOwned::to_owned)
}

/// Silently refreshes the `models.dev` v2 cache in the background if older than 24h.
pub(crate) async fn refresh_if_stale(store: crate::config_store::ConfigStore) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let previous = store.model_reference_bytes();
    let accepted = previous.as_deref().and_then(decode_reference);
    if accepted
        .as_ref()
        .and_then(|s| s.updated_at_unix_seconds)
        .is_some_and(|ts| now.saturating_sub(ts) < REFRESH_TTL_SECONDS)
    {
        return;
    }
    let etag = accepted.as_ref().and_then(|s| s.etag.as_deref());
    let Ok(fetched) = fetch_v2_catalog(MODELS_DEV_V2_URL, etag).await else {
        return;
    };
    let snapshot = match (fetched, accepted) {
        (Some(fresh), _) => fresh,
        (None, Some(mut accepted)) => {
            accepted.updated_at_unix_seconds = Some(now);
            accepted
        }
        (None, None) => return,
    };
    publish_reference(&store, previous.as_deref(), snapshot);
}

pub(crate) fn publish_reference(
    store: &crate::config_store::ConfigStore,
    expected: Option<&[u8]>,
    snapshot: ModelsDevSnapshot,
) -> bool {
    if let Ok(encoded) = serde_json::to_vec(&snapshot)
        && encoded.len() as u64 <= MAX_JSON_BYTES
        && store.publish_model_reference(expected, &encoded).is_ok()
    {
        install_runtime_snapshot(snapshot);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn image_modalities_preserve_negative_missing_and_legacy_cached_facts() {
        for (modalities, expected) in [
            (
                json!({"input":["image","text"]}),
                Some(clew::ImageInputFormats {
                    png: true,
                    jpeg: true,
                }),
            ),
            (
                json!({"input":["image/png"]}),
                Some(clew::ImageInputFormats {
                    png: true,
                    jpeg: false,
                }),
            ),
            (
                json!({"input":["text"]}),
                Some(clew::ImageInputFormats::default()),
            ),
            (
                json!({"input":["image", 3]}),
                Some(clew::ImageInputFormats::default()),
            ),
            (json!({}), None),
        ] {
            assert_eq!(
                parse_v2_model("fixture", &json!({"modalities":modalities}))
                    .unwrap()
                    .image_input,
                expected
            );
        }
        let legacy = json!({"id":"fixture","name":"fixture","text_input":true,"text_output":true,"tools":true,"reasoning": {"supported":null}});
        assert_eq!(
            serde_json::from_value::<ModelsDevModel>(legacy)
                .unwrap()
                .image_input,
            None
        );
        for (backend, id) in [
            (ServiceBackend::OpenaiSdk, "gpt-4.1"),
            (ServiceBackend::GeminiDeveloper, "gemini-2.5-flash"),
            (ServiceBackend::GlmSdk, "glm-4.5v"),
        ] {
            assert_eq!(
                lookup_from(None, backend, id).unwrap().0.image_input,
                Some(clew::ImageInputFormats {
                    png: true,
                    jpeg: true
                })
            );
        }
    }

    #[test]
    fn model_reference_publication_is_scoped_atomic_and_rejects_late_replacement() {
        let fixture = tempfile::tempdir().unwrap();
        let config = fixture.path().join("config.json");
        let store = crate::config_store::ConfigStore::new(&config, None).unwrap();
        let body = json!({"google-vertex":{"models":{
            "fixture-model":{"capabilities":{"reasoning":{"supported":true,"effort":["low"]}}}
        }}});
        let first =
            serde_json::to_vec(&parse_v2_catalog(&body, Some("first".into()), 1).unwrap()).unwrap();
        let second =
            serde_json::to_vec(&parse_v2_catalog(&body, Some("second".into()), 2).unwrap())
                .unwrap();
        store.publish_model_reference(None, &first).unwrap();
        assert_eq!(
            read_reference(&config).unwrap().etag.as_deref(),
            Some("first")
        );
        store
            .publish_model_reference(Some(&first), &second)
            .unwrap();
        assert!(store.publish_model_reference(Some(&first), &first).is_err());
        assert_eq!(
            read_reference(&config).unwrap().etag.as_deref(),
            Some("second")
        );
        assert!(read_reference(&fixture.path().join("other-config.json")).is_none());
        assert!(
            lookup_from(
                read_reference(&config).as_ref(),
                ServiceBackend::GoogleVertex,
                "fixture-model-2026-01-01"
            )
            .is_none()
        );
        // A late older process can still write its old file, but cannot
        // replace the accepted v3 snapshot (or collide with its temporary file).
        std::fs::write(
            fixture.path().join("config.json.models-dev-v2.json"),
            &first,
        )
        .unwrap();
        std::fs::write(fixture.path().join("config.json.models-dev-v2.tmp"), &first).unwrap();
        assert_eq!(
            read_reference(&config).unwrap().etag.as_deref(),
            Some("second")
        );
        assert_eq!(std::fs::read(cache_path_for(&config)).unwrap(), second);
    }

    #[test]
    fn missing_public_fields_are_not_negative_evidence() {
        use crate::model_facts::Support::{Unknown, Unsupported};
        let service = serde_json::from_value(json!({
            "backend":"openai_sdk","auth":{"type":"bearer_env","variable":"FAKE"}
        }))
        .unwrap();
        let snapshot = parse_v2_catalog(
            &json!({"openai":{"models":{
                "unreported-new-model":{"capabilities":{}},
                "excluded-model":{"modalities":{"input":["audio"],"output":["audio"]},
                    "capabilities":{"tools":{"supported":false},"reasoning":{"supported":false}}}
            }}}),
            None,
            10,
        )
        .unwrap();
        for (name, expected) in [
            ("unreported-new-model", Unknown),
            ("excluded-model", Unsupported),
        ] {
            let reference = lookup_from(Some(&snapshot), ServiceBackend::OpenaiSdk, name);
            let projected = crate::model_metadata::project_with_reference(
                &service,
                name,
                None,
                reference.as_ref(),
            );
            assert_eq!(projected.tools.state, expected);
            assert_eq!(projected.thinking.state, expected);
            assert_eq!(projected.text_input.state, expected);
            assert_eq!(projected.text_output.state, expected);
            assert_eq!(
                projected.refusal_for("responses").is_some(),
                expected == Unsupported
            );
        }
    }

    #[test]
    fn scoped_native_google_reference_drives_both_choices_and_concrete_wire_config() {
        use crate::app_config::AppConfig;
        use crate::credentials::CredentialStore;
        use clew::{
            GeminiProviderConfig, GeminiThinkingConfig, ProductionModelConfig, ReasoningPolicy,
        };
        struct FixtureKey;
        impl CredentialStore for FixtureKey {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Ok(Some("synthetic".into()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let fixture = tempfile::tempdir().unwrap();
        let d = fixture.path().join("sdk");
        let other = fixture.path().join("other");
        for root in [&d, &other] {
            std::fs::create_dir(root).unwrap();
        }
        let config = d.join("config.json");
        let other_config = other.join("config.json");
        let body = json!({"google-vertex":{"models":{
            "gemini-4-neon":{"capabilities":{"reasoning":{"supported":true,"toggle":true,"budget":{"min":512,"max":4096}}}}
        }}});
        let snapshot = parse_v2_catalog(&body, None, 10).unwrap();
        std::fs::write(
            cache_path_for(&config),
            serde_json::to_vec(&snapshot).unwrap(),
        )
        .unwrap();
        let raw = json!({"models":{"default_profile":"fixture","services":{"svc":{
                "backend":"google_vertex","auth":{"type":"local_credential","reference":"fixture"}
            }},"profiles":{"fixture":{"service":"svc","model":"gemini-4-neon",
                "protocol":"gemini_generate_content","reasoning":{"mode":"enabled","effort":"high"},
                "context_window_tokens":65536,"max_output_tokens":8192,"output_reserve_tokens":8192,"compact_threshold_tokens":40960}}}});
        std::fs::write(&config, raw.to_string()).unwrap();
        let settings = AppConfig::parse(&raw.to_string()).unwrap();
        let service = serde_json::from_value(raw["models"]["services"]["svc"].clone()).unwrap();
        // Older Vertex Key placed an unversioned public row in the service
        // cache, with an apparently explicit low-only endpoint declaration.
        let mut legacy = crate::model_catalog::parse(&json!({"data":[{
            "id":"gemini-4-neon", "input_modalities":["audio"],
            "effort":{"supported_levels":["low"],"default_level":"low"}
        }]}))
        .unwrap();
        legacy[0].metadata.thinking = crate::model_facts::Evidence::new(
            crate::model_facts::Support::Unsupported,
            "legacy public-derived row",
        );
        let store = crate::config_store::ConfigStore::new(&config, None).unwrap();
        let mut memory = crate::model_memory::ModelMemory::empty().unwrap();
        let scope = crate::model_catalog::CatalogScope::of(&service, &FixtureKey).unwrap();
        let scope = memory.catalog_scope(store.path(), "svc", &scope);
        memory.catalogs.insert(
            "svc".into(),
            crate::model_memory::Catalog {
                scope,
                models: legacy.clone(),
                updated_at_unix_seconds: None,
            },
        );
        let store_snapshot = store.load().unwrap();
        store
            .save_model_state(&store_snapshot, None, &memory.encode().unwrap())
            .unwrap();
        store
            .save_model_cache(&store_snapshot, None, &memory.encode_cache().unwrap())
            .unwrap();
        let policy = ReasoningPolicy::Enabled {
            effort: Some("high".into()),
        };
        for (path, levels, expected) in [
            (
                &config,
                vec!["none", "high", "max"],
                GeminiThinkingConfig::Budget {
                    tokens: 2048,
                    include_thoughts: true,
                },
            ),
            (
                &other_config,
                vec!["low", "medium", "high", "xhigh"],
                GeminiThinkingConfig::Level("high".into()),
            ),
        ] {
            let reference = read_reference(path);
            let capabilities = crate::model_capabilities::effective_reasoning(
                &service,
                "gemini-4-neon",
                "gemini_generate_content",
                &[],
                (path == &config).then_some(&legacy[0]),
                reference.as_ref(),
            );
            assert_eq!(capabilities.levels, levels);
            assert_eq!(
                capabilities.native_google_thinking(&policy, 8192),
                Ok(Some(expected.clone()))
            );
            let selected = settings
                .resolve_model(Some("fixture"))
                .unwrap()
                .with_config_source(path);
            let actual = selected.model_config_with_credentials(&FixtureKey).unwrap();
            let desired = GeminiProviderConfig::vertex_api_key(
                "svc",
                "gemini-4-neon",
                "synthetic".into(),
                Duration::from_secs(15),
                Duration::from_secs(300),
                8192,
            )
            .unwrap()
            .with_image_input(Some(clew::ImageInputFormats {
                png: true,
                jpeg: true,
            }))
            .with_thinking(Some(expected))
            .unwrap();
            assert_eq!(actual, ProductionModelConfig::Gemini(desired));
        }
    }

    #[test]
    fn bundled_snapshot_loads_and_resolves_all_fixed_providers() {
        let (gpt, _) = lookup(ServiceBackend::OpenaiSdk, "gpt-6.1-sol").expect("gpt-6.1-sol");
        assert_eq!(gpt.reasoning.supported, Some(true));
        assert_eq!(
            gpt.reasoning.effort,
            ["low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(gpt.context, Some(1_050_000));
        assert_eq!(gpt.output, Some(128_000));

        // Dated alias resolves via date suffix stripping.
        let (gpt54_dated, _) =
            lookup(ServiceBackend::OpenaiSdk, "gpt-5.4-2026-03-05").expect("gpt-5.4 dated");
        assert_eq!(gpt54_dated.id, "gpt-5.4");
        assert!(gpt54_dated.reasoning.effort.contains(&"none".to_owned()));

        let (gpt41, _) = lookup(ServiceBackend::OpenaiSdk, "gpt-4.1-2025-04-14").expect("gpt-4.1");
        assert_eq!(gpt41.reasoning.supported, Some(false));

        let (neon, _) =
            lookup(ServiceBackend::GoogleVertex, "gemini-4-neon").expect("gemini-4-neon");
        assert_eq!(neon.reasoning.supported, Some(true));
        assert_eq!(neon.reasoning.effort, ["low", "medium", "high", "xhigh"]);
        assert_eq!(neon.reasoning.default_effort.as_deref(), Some("high"));

        let (flash25, _) =
            lookup(ServiceBackend::GeminiDeveloper, "gemini-2.5-flash").expect("gemini-2.5-flash");
        assert_eq!(flash25.reasoning.supported, Some(true));
        assert!(flash25.reasoning.toggle);
        assert!(flash25.reasoning.budget.is_some());
        let meta = flash25.reasoning.to_capability_metadata().unwrap();
        assert_eq!(meta.levels, ["none", "high", "max"]);

        let (m4, _) = lookup(ServiceBackend::MinimaxSdk, "MiniMax-M4").expect("MiniMax-M4");
        assert_eq!(
            m4.reasoning.effort,
            ["low", "medium", "high", "xhigh", "max"]
        );
    }

    #[test]
    fn parse_v2_catalog_filters_providers_and_skips_malformed_models() {
        let body = json!({
            "unknown-provider": { "models": { "foo": { "id": "foo" } } },
            "google-vertex": {
                "models": {
                    "gemini-4-neon": {
                        "id": "gemini-4-neon",
                        "name": "Gemini 4 Neon",
                        "modalities": { "input": ["text", "image"], "output": ["text"] },
                        "capabilities": {
                            "tools": { "supported": true },
                            "reasoning": {
                                "supported": true,
                                "effort": ["default", "low", "medium", "high", "xhigh"],
                                "default": { "type": "effort", "value": "high" }
                            }
                        },
                        "limit": { "context": 1048576, "output": 65536 }
                    },
                    "bad\u{0000}id": { "id": "bad\u{0000}id" }
                }
            }
        });
        let snap = parse_v2_catalog(&body, Some("\"abc\"".into()), 12345).unwrap();
        assert_eq!(snap.providers.len(), 1);
        let neon = &snap.providers["google-vertex"]["gemini-4-neon"];
        assert_eq!(neon.reasoning.effort, ["low", "medium", "high", "xhigh"]);
        assert_eq!(neon.reasoning.default_effort.as_deref(), Some("high"));
        assert!(!snap.providers["google-vertex"].contains_key("bad\u{0000}id"));
    }

    #[test]
    fn capability_and_lowering_cover_vertex_gemini_and_new_openai_models() {
        use crate::app_config::{AppConfig, ProfileSettings, ServiceSettings};
        use crate::model_management::ModelManagement;
        use clew::ReasoningPolicy;

        let vertex_service: ServiceSettings = serde_json::from_value(json!({
            "backend": "google_vertex",
            "base_url": "",
            "auth": { "type": "bearer_env", "variable": "VERTEX_KEY" }
        }))
        .unwrap();
        let vertex_profile: ProfileSettings = serde_json::from_value(json!({
            "service": "vertex",
            "model": "gemini-4-neon",
            "protocol": "gemini_generate_content",
            "reasoning": { "mode": "service_default" },
            "context_window_tokens": 1048576,
            "max_output_tokens": 8192,
            "output_reserve_tokens": 8192,
            "compact_threshold_tokens": 800000
        }))
        .unwrap();
        let cap = ModelManagement::capability_for(&vertex_service, &vertex_profile, None);
        assert!(cap.available);
        assert_eq!(cap.levels, ["low", "medium", "high", "xhigh"]);
        assert_eq!(cap.default_level.as_deref(), Some("high"));

        let openai_service: ServiceSettings = serde_json::from_value(json!({
            "backend": "openai_sdk",
            "base_url": "",
            "auth": { "type": "bearer_env", "variable": "OPENAI_API_KEY" }
        }))
        .unwrap();
        let astra_profile: ProfileSettings = serde_json::from_value(json!({
            "service": "openai",
            "model": "gpt-6.2-astra",
            "protocol": "responses",
            "reasoning": { "mode": "service_default" },
            "context_window_tokens": 1050000,
            "max_output_tokens": 8192,
            "output_reserve_tokens": 8192,
            "compact_threshold_tokens": 800000
        }))
        .unwrap();
        let openai_cap = ModelManagement::capability_for(&openai_service, &astra_profile, None);
        assert!(openai_cap.available);
        assert_eq!(openai_cap.levels, ["low", "medium", "high", "xhigh", "max"]);

        // Config validation now accepts explicit thinking effort on Google/Vertex profiles.
        let cfg = AppConfig::parse(
            r#"{
                "models": {
                    "default_profile": "neon",
                    "services": {
                        "vertex": {
                            "backend": "google_vertex",
                            "auth": { "type": "bearer_env", "variable": "VERTEX_KEY" }
                        }
                    },
                    "profiles": {
                        "neon": {
                            "service": "vertex",
                            "model": "gemini-4-neon",
                            "protocol": "gemini_generate_content",
                            "reasoning": { "mode": "enabled", "effort": "xhigh" },
                            "context_window_tokens": 1048576,
                            "max_output_tokens": 8192,
                            "output_reserve_tokens": 8192,
                            "compact_threshold_tokens": 800000
                        }
                    }
                }
            }"#,
        )
        .expect("vertex profile with xhigh effort must parse");
        let resolved = cfg.resolve_model(Some("neon")).unwrap();
        assert_eq!(
            resolved.reasoning,
            ReasoningPolicy::Enabled {
                effort: Some("xhigh".to_owned())
            }
        );
    }
}
