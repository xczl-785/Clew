//! Account-bound settings for the native Google transport. No settings-time network.
use super::{
    GeminiModel, GeminiModelConfig, GeminiRoute, GeminiThinkingConfig, ModelAuth, ModelError,
    ModelErrorKind, ModelProtocol,
};
use std::time::Duration;

use super::{VertexAdcCredentials, gemini::VERTEX_BASE_URL};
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
    ApiKey(ModelAuth),
    Vertex(VertexAdcCredentials),
}

impl GeminiProviderConfig {
    pub fn with_image_input(mut self, input: Option<super::ImageInputFormats>) -> Self {
        self.wire.image_input = input;
        self
    }
    pub fn developer(
        service_id: impl AsRef<str>,
        model: impl AsRef<str>,
        key: String,
        connect_timeout: Duration,
        read_timeout: Duration,
        max_output_tokens: u64,
    ) -> Result<Self, &'static str> {
        Self::with_key(
            GeminiRoute::Developer,
            service_id.as_ref(),
            model.as_ref(),
            key,
            connect_timeout,
            read_timeout,
            max_output_tokens,
        )
    }

    pub fn vertex_api_key(
        service_id: impl AsRef<str>,
        model: impl AsRef<str>,
        key: String,
        connect_timeout: Duration,
        read_timeout: Duration,
        max_output_tokens: u64,
    ) -> Result<Self, &'static str> {
        Self::with_key(
            GeminiRoute::VertexApiKey,
            service_id.as_ref(),
            model.as_ref(),
            key,
            connect_timeout,
            read_timeout,
            max_output_tokens,
        )
    }

    fn with_key(
        route: GeminiRoute,
        service_id: &str,
        model: &str,
        key: String,
        connect_timeout: Duration,
        read_timeout: Duration,
        max_output_tokens: u64,
    ) -> Result<Self, &'static str> {
        let (route_identity, key_error) = match route {
            GeminiRoute::Developer => (DEVELOPER_BASE_URL, "Gemini API Key is missing or invalid"),
            GeminiRoute::VertexApiKey => (VERTEX_BASE_URL, "Vertex API Key is missing or invalid"),
            GeminiRoute::Vertex { .. } => unreachable!("ADC has its own constructor"),
        };
        if key.trim().is_empty() || reqwest::header::HeaderValue::from_str(&key).is_err() {
            return Err(key_error);
        }
        let wire = GeminiModelConfig {
            route,
            model_name: model.to_owned(),
            max_output_tokens: max_output_tokens
                .try_into()
                .map_err(|_| "invalid Gemini output budget")?,
            connect_timeout,
            read_timeout,
            replay_scope: super::hash_project_rule_route(
                service_id,
                ModelProtocol::GeminiGenerateContent,
                route_identity,
                model,
                &key,
            ),
            thinking: None,
            image_input: None,
        };
        wire.validate()
            .map_err(|_| "invalid Gemini model or request settings")?;
        Ok(Self {
            wire,
            auth: GeminiProviderAuth::ApiKey(ModelAuth::Bearer(key)),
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
            thinking: None,
            image_input: None,
        };
        wire.validate()
            .map_err(|_| "invalid Vertex model or request settings")?;
        Ok(Self {
            wire,
            auth: GeminiProviderAuth::Vertex(credentials),
        })
    }

    pub fn with_thinking(
        mut self,
        thinking: Option<GeminiThinkingConfig>,
    ) -> Result<Self, &'static str> {
        self.wire.thinking = thinking;
        self.wire
            .validate()
            .map_err(|_| "invalid Gemini thinking configuration")?;
        Ok(self)
    }

    pub(super) fn can_reopen_captured_identity(&self) -> bool {
        match &self.auth {
            GeminiProviderAuth::ApiKey(_) => true,
            GeminiProviderAuth::Vertex(adc) => adc.can_reopen_captured_identity(),
        }
    }

    /// Local selection memory uses the already prepared native key to bind
    /// the digest. Public Vertex Key discovery never uses this credential.
    pub(super) fn preference_auth(&self) -> &ModelAuth {
        match &self.auth {
            GeminiProviderAuth::ApiKey(auth) => auth,
            GeminiProviderAuth::Vertex(_) => &ModelAuth::None,
        }
    }

    pub(super) fn catalog_target(&self) -> (&str, &ModelAuth) {
        match (&self.wire.route, &self.auth) {
            (GeminiRoute::Developer, GeminiProviderAuth::ApiKey(auth)) => {
                (DEVELOPER_BASE_URL, auth)
            }
            // Neither Vertex directory uses a ModelAuth API Key.
            _ => (VERTEX_BASE_URL, &ModelAuth::None),
        }
    }

    pub(super) fn connect(self) -> Result<GeminiModel, ModelError> {
        match self.auth {
            GeminiProviderAuth::ApiKey(ModelAuth::Bearer(key)) => {
                GeminiModel::api_key(self.wire, key)
            }
            GeminiProviderAuth::ApiKey(ModelAuth::None) => Err(ModelError::new(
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
