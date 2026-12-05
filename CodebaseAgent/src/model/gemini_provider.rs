//! Account-bound settings for the native Google transport. No settings-time network.
use super::{
    GeminiModel, GeminiModelConfig, GeminiRoute, ModelAuth, ModelError, ModelErrorKind,
    ModelProtocol,
};
use std::time::Duration;

use super::VertexAdcCredentials;
use std::sync::Arc;

pub const DEVELOPER_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeminiProviderConfig {
    pub(super) wire: GeminiModelConfig,
    auth: GeminiProviderAuth,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum GeminiProviderAuth {
    // The existing controller stores protected strings as ModelAuth::Bearer.
    // Only the native sender chooses x-goog-api-key as the wire header.
    Developer(ModelAuth),
    Vertex(VertexAdcCredentials),
}

impl GeminiProviderConfig {
    pub fn developer(
        service_id: impl AsRef<str>,
        model: impl AsRef<str>,
        key: String,
        connect_timeout: Duration,
        read_timeout: Duration,
        max_output_tokens: u64,
    ) -> Result<Self, &'static str> {
        if key.trim().is_empty() || reqwest::header::HeaderValue::from_str(&key).is_err() {
            return Err("Gemini API Key is missing or invalid");
        }
        let model = model.as_ref();
        let wire = GeminiModelConfig {
            route: GeminiRoute::Developer,
            model_name: model.to_owned(),
            max_output_tokens: max_output_tokens
                .try_into()
                .map_err(|_| "invalid Gemini output budget")?,
            connect_timeout,
            read_timeout,
            replay_scope: super::hash_project_rule_route(
                service_id.as_ref(),
                ModelProtocol::GeminiGenerateContent,
                DEVELOPER_BASE_URL,
                model,
                &key,
            ),
        };
        wire.validate()
            .map_err(|_| "invalid Gemini model or request settings")?;
        Ok(Self {
            wire,
            auth: GeminiProviderAuth::Developer(ModelAuth::Bearer(key)),
        })
    }

    pub fn validate_vertex_route(project: &str, location: &str) -> bool {
        super::gemini::valid_vertex_route(project, location)
    }

    pub fn vertex(
        service_id: impl AsRef<str>,
        model: impl AsRef<str>,
        project: impl AsRef<str>,
        location: impl AsRef<str>,
        connect_timeout: Duration,
        read_timeout: Duration,
        max_output_tokens: u64,
    ) -> Result<Self, &'static str> {
        let project = project.as_ref();
        let location = location.as_ref();
        let model = model.as_ref();
        if !Self::validate_vertex_route(project, location) {
            return Err("invalid Vertex project or location");
        }
        // This is a local snapshot only. The Google SDK's token worker is not
        // allowed to start on selection, configuration/picker refresh or Save.
        let credentials = VertexAdcCredentials::prepare_standard().map_err(|error| error.code())?;
        let wire = GeminiModelConfig {
            route: GeminiRoute::Vertex {
                project: project.to_owned(),
                location: location.to_owned(),
            },
            model_name: model.to_owned(),
            max_output_tokens: max_output_tokens
                .try_into()
                .map_err(|_| "invalid Vertex output budget")?,
            connect_timeout,
            read_timeout,
            replay_scope: super::hash_project_rule_route(
                service_id.as_ref(),
                ModelProtocol::GeminiGenerateContent,
                &format!(
                    "vertex:aiplatform.googleapis.com/v1/projects/{project}/locations/{location}"
                ),
                model,
                credentials.credential_scope(),
            ),
        };
        wire.validate()
            .map_err(|_| "invalid Vertex model or request settings")?;
        Ok(Self {
            wire,
            auth: GeminiProviderAuth::Vertex(credentials),
        })
    }

    pub(super) fn can_reopen_captured_identity(&self) -> bool {
        match &self.auth {
            GeminiProviderAuth::Developer(_) => true,
            GeminiProviderAuth::Vertex(adc) => adc.can_reopen_captured_identity(),
        }
    }

    pub(super) fn catalog_target(&self) -> (&str, &ModelAuth) {
        match &self.auth {
            GeminiProviderAuth::Developer(auth) => (DEVELOPER_BASE_URL, auth),
            // Vertex may use an existing CBA profile without a catalog. Never
            // fabricate a static key/permission by asking ADC for a token here.
            GeminiProviderAuth::Vertex(_) => {
                ("https://aiplatform.googleapis.com/v1/", &ModelAuth::None)
            }
        }
    }

    pub(super) fn connect(self) -> Result<GeminiModel, ModelError> {
        match self.auth {
            GeminiProviderAuth::Developer(ModelAuth::Bearer(key)) => {
                GeminiModel::developer(self.wire, key)
            }
            GeminiProviderAuth::Developer(ModelAuth::None) => Err(ModelError::new(
                ModelErrorKind::Authentication,
                "Gemini API Key is missing",
            )),
            GeminiProviderAuth::Vertex(credentials) => {
                GeminiModel::new(self.wire, Arc::new(credentials))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_native_replay_scope_is_exact_and_credential_debug_is_redacted() {
        let configure = |service, model, key: &str| {
            GeminiProviderConfig::developer(
                service,
                model,
                key.to_owned(),
                Duration::from_secs(1),
                Duration::from_secs(1),
                128,
            )
            .unwrap()
        };
        let baseline = configure("one", "test-model", "fixture-hidden-key");
        assert_eq!(
            configure("one", "test-model", "fixture-hidden-key"),
            baseline
        );
        for other in [
            configure("two", "test-model", "fixture-hidden-key"),
            configure("one", "other-model", "fixture-hidden-key"),
            configure("one", "test-model", "fixture-changed-key"),
        ] {
            assert_ne!(other.wire.replay_scope, baseline.wire.replay_scope);
        }
        assert!(!format!("{baseline:?}").contains("fixture-hidden-key"));
    }
}
