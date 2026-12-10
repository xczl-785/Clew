//! Reviewed model facts × implemented wire roles. No requests, credentials or UI policy.
use super::{ModelProtocol, SdkProvider};
use serde::{Deserialize, Serialize};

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
        if normalized_endpoint(endpoint).is_none() {
            return Self::default();
        }
        // Application callers supply the resolved catalog/reference declaration.
        // Standalone callers retain their reviewed OpenAI default from the same bundled reference.
        let formats =
            actual.unwrap_or_else(|| Self::reference_input(provider, model).unwrap_or_default());
        Self::from_formats(protocol, formats, provider.is_some())
    }

    pub fn reference_input(
        provider: Option<SdkProvider>,
        model: &str,
    ) -> Option<ImageInputFormats> {
        if provider != Some(SdkProvider::OpenAI) {
            return None;
        }
        let record = crate::model_reference::bundled_snapshot()
            .providers
            .get("openai")?
            .get(model)?;
        // Do not use non-Agent models (e.g. moderation) as vision evidence.
        (record.tools == Some(true) && record.text_output == Some(true))
            .then_some(record.image_input)
            .flatten()
    }

    /// Role support is a wire contract, separate from model capability evidence.
    pub fn from_formats(
        protocol: ModelProtocol,
        formats: ImageInputFormats,
        tool_transport: bool,
    ) -> Self {
        if protocol == ModelProtocol::AnthropicMessages {
            return Self::default(); // Native Messages binds the roles in its own configuration.
        }
        let roles = super::ModelCapabilities::resolve(
            protocol,
            super::capabilities::CapabilityEvidence {
                user_images: formats.png && formats.jpeg,
                // This standalone helper is for the OpenAI-compatible codecs.
                // Native Gemini has its own evidence for function-response images.
                tool_images: tool_transport
                    && protocol != ModelProtocol::GeminiGenerateContent
                    && formats.png,
                ..Default::default()
            },
        );
        Self {
            user: roles.user_images,
            tool: roles.tool_images,
        }
    }
}

/// Admission reserve for bounded verified tool PNGs only, never billed usage.
pub(super) const TOOL_IMAGE_TOKEN_RESERVE: u64 = 8_192;

pub(super) fn tool_image_tokens(request: &super::ModelRequest) -> u64 {
    (request.projected_mcp_images().count() as u64).saturating_mul(TOOL_IMAGE_TOKEN_RESERVE)
}

pub(super) fn user_image_tokens(request: &super::ModelRequest) -> u64 {
    request
        .projected_user_images()
        .map(|image| {
            let reference = image.reference();
            u64::from(reference.width)
                .saturating_mul(u64::from(reference.height))
                .div_ceil(1024 * 1024)
                .saturating_mul(8192)
        })
        .sum()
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
        let models = &crate::model_reference::bundled_snapshot().providers["openai"];
        assert!(models.len() > 3);
        for (model, record) in models {
            let result = resolve(model, None);
            if result.user() || result.tool() {
                assert_eq!(record.tools, Some(true));
                assert_eq!(record.text_output, Some(true));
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
            "omni-moderation-latest",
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
        // An explicit current declaration does not require a reference-list entry.
        assert!(
            resolve(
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
    fn image_roles_follow_protocol_not_official_endpoint_identity() {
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
                if endpoint.contains('?') || endpoint.contains('#') || endpoint.contains('@') {
                    ImageCapabilities::default()
                } else {
                    ImageCapabilities {
                        user: true,
                        tool: true,
                    }
                }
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
            ImageCapabilities::resolve(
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
