//! Reviewed model facts × implemented wire roles. No requests, credentials or UI policy.
use super::{ModelProtocol, SdkProvider};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::LazyLock};

/// Exact formats the current catalog actually declared. None at the caller
/// means absent; Some(default()) means a negative/invalid declaration, not a fallback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageInputFormats {
    pub png: bool,
    pub jpeg: bool,
}
impl ImageInputFormats {
    pub fn from_modalities(value: &serde_json::Value) -> Self {
        let Some(values) = value.as_array().filter(|values| values.len() <= 64) else {
            return Self::default();
        };
        if !values.iter().all(|v| {
            v.as_str().is_some_and(|s| {
                !s.is_empty()
                    && s.len() <= 128
                    && s.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b'.' | b'+')
                    })
            })
        }) {
            return Self::default();
        }
        let has = |mime| {
            values
                .iter()
                .any(|v| v.as_str() == Some("image") || v.as_str() == Some(mime))
        };
        Self {
            png: has("image/png"),
            jpeg: has("image/jpeg"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageCapabilities {
    user: bool,
    tool: bool,
}
impl ImageCapabilities {
    pub fn user(self) -> bool {
        self.user
    }
    pub fn tool(self) -> bool {
        self.tool
    }

    pub fn resolve(
        provider: Option<SdkProvider>,
        protocol: ModelProtocol,
        endpoint: &str,
        model: &str,
        actual: Option<ImageInputFormats>,
    ) -> Self {
        if provider != Some(SdkProvider::OpenAI) || protocol != ModelProtocol::Responses {
            return Self::default();
        }
        let Some(url) = normalized_endpoint(endpoint) else {
            return Self::default();
        };
        if url != "https://api.openai.com/v1/" {
            return Self::default();
        }
        let Some(record) = SNAPSHOT.models.get(model) else {
            return Self::default();
        };
        // Images alone do not turn an embedding/generation/audio model into an Agent model.
        if record.r#type != "chat"
            || record.tools != Some(true)
            || !record.text_output
            || record
                .responses_endpoint
                .as_deref()
                .and_then(normalized_endpoint)
                .as_deref()
                != Some(&url)
        {
            return Self::default();
        }
        let formats = actual.unwrap_or_else(|| {
            record
                .input
                .as_ref()
                .map(ImageInputFormats::from_modalities)
                .unwrap_or_default()
        });
        Self {
            // Separate roles: user content supports prepared PNG/JPEG; a tool result is PNG only.
            user: formats.png && formats.jpeg,
            tool: formats.png,
        }
    }
}
fn normalized_endpoint(endpoint: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(endpoint).ok()?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Some(url.into())
}
#[derive(Deserialize)]
struct Snapshot {
    version: u8,
    provider: String,
    models: BTreeMap<String, Record>,
}
#[derive(Deserialize)]
struct Record {
    responses_endpoint: Option<String>,
    input: Option<serde_json::Value>,
    r#type: String,
    tools: Option<bool>,
    text_output: bool,
}
static SNAPSHOT: LazyLock<Snapshot> = LazyLock::new(|| {
    let value: Snapshot = serde_json::from_str(include_str!(
        "../../third_party/models-dev/openai-image-input.json"
    ))
    .expect("reviewed embedded model facts");
    assert_eq!(value.version, 1);
    assert_eq!(value.provider, "openai");
    value
});

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn resolve(model: &str, actual: Option<ImageInputFormats>) -> ImageCapabilities {
        ImageCapabilities::resolve(
            Some(SdkProvider::OpenAI),
            ModelProtocol::Responses,
            "https://api.openai.com/v1",
            model,
            actual,
        )
    }
    #[test]
    fn all_records_are_model_facts_and_unrelated_model_types_do_not_gain_roles() {
        assert!(SNAPSHOT.models.len() > 3);
        for (model, record) in &SNAPSHOT.models {
            let result = resolve(model, None);
            if result.user() || result.tool() {
                assert_eq!(record.r#type, "chat");
                assert_eq!(record.tools, Some(true));
                assert!(record.text_output);
            }
        }
        for id in [
            "gpt-5.4",
            "gpt-6.2-sol",
            "gpt-6.2-astra",
            "gpt-4.1",
            "gpt-6.1-sol",
        ] {
            assert!(resolve(id, None).user(), "{id}");
            assert!(resolve(id, None).tool(), "{id}");
        }
        for id in [
            "gpt-3.5-turbo",
            "gpt-image-1",
            "text-embedding-3-small",
            "not-listed",
            "GPT-4.1",
            "gpt-4.1-proxy",
        ] {
            assert_eq!(resolve(id, None), ImageCapabilities::default(), "{id}");
        }
    }
    #[test]
    fn current_declaration_overrides_snapshot_and_does_not_confuse_roles() {
        for value in [
            json!(["text"]),
            json!([]),
            json!(["image", 3]),
            json!("image"),
            json!(null),
        ] {
            assert_eq!(
                resolve("gpt-4.1", Some(ImageInputFormats::from_modalities(&value))),
                ImageCapabilities::default()
            );
        }
        // Modalities alone cannot establish text/tools/Responses for a new unknown ID.
        assert!(
            !resolve(
                "future-unknown-model",
                Some(ImageInputFormats {
                    png: true,
                    jpeg: true
                })
            )
            .user()
        );
        let png = resolve(
            "gpt-4.1",
            Some(ImageInputFormats::from_modalities(&json!(["image/png"]))),
        );
        assert!(png.tool());
        assert!(!png.user());
        assert!(
            resolve(
                "gpt-4.1",
                Some(ImageInputFormats::from_modalities(&json!(["image"])))
            )
            .user()
        );
    }
    #[test]
    fn route_backend_protocol_are_not_inferred_from_model_names_or_supplied_facts() {
        for endpoint in [
            "https://proxy.example/v1",
            "http://api.openai.com/v1",
            "https://api.openai.com/v1?x=1",
            "https://api.openai.com/v1#x",
            "https://api.openai.com/v1/extra",
            "https://user@api.openai.com/v1",
        ] {
            assert_eq!(
                ImageCapabilities::resolve(
                    Some(SdkProvider::OpenAI),
                    ModelProtocol::Responses,
                    endpoint,
                    "gpt-4.1",
                    Some(ImageInputFormats {
                        png: true,
                        jpeg: true
                    })
                ),
                ImageCapabilities::default()
            );
        }
        assert!(
            !ImageCapabilities::resolve(
                None,
                ModelProtocol::Responses,
                "https://api.openai.com/v1",
                "gpt-4.1",
                None
            )
            .user()
        );
        assert!(
            !ImageCapabilities::resolve(
                Some(SdkProvider::OpenAI),
                ModelProtocol::ChatCompletions,
                "https://api.openai.com/v1",
                "gpt-4.1",
                None
            )
            .user()
        );
    }
}
