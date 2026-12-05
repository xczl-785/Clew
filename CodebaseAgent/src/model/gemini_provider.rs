//! Account-bound settings for the native Google transport. No settings-time network.
use super::{
    GeminiModel, GeminiModelConfig, GeminiRoute, ModelAuth, ModelError, ModelErrorKind,
    ModelProtocol,
};
use std::time::Duration;

pub const DEVELOPER_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeminiProviderConfig {
    pub(super) wire: GeminiModelConfig,
    // The existing application credentials store transports protected strings as
    // ModelAuth::Bearer. The native Google sender uses x-goog-api-key instead.
    auth: ModelAuth,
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
            auth: ModelAuth::Bearer(key),
        })
    }

    pub(super) fn catalog_target(&self) -> (&str, &ModelAuth) {
        (DEVELOPER_BASE_URL, &self.auth)
    }

    pub(super) fn connect(self) -> Result<GeminiModel, ModelError> {
        let ModelAuth::Bearer(key) = self.auth else {
            return Err(ModelError::new(
                ModelErrorKind::Authentication,
                "Gemini API Key is missing",
            ));
        };
        GeminiModel::developer(self.wire, key)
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
