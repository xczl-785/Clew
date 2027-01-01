//! Resolve an existing profile at the boundary of a new Turn, never during its Steps.
use crate::app_config::AppConfig;
use crate::credentials::{CredentialStore, SystemCredentials};
use crate::model_runtime::ModelSnapshot;
use clew::i18n::{Text, messages};
use clew::{ModelCompactor, ModelError, ModelErrorKind, PreparedTurn, ProductionModel};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct TurnModelState {
    pub snapshot: Arc<Mutex<ModelSnapshot>>,
    pub error: Arc<Mutex<Option<Text>>>,
    pub previous: Arc<Mutex<Option<crate::app_config::ResolvedModel>>>,
}

impl TurnModelState {
    pub fn new(snapshot: ModelSnapshot) -> Self {
        Self {
            snapshot: Arc::new(Mutex::new(snapshot)),
            error: Arc::default(),
            previous: Arc::default(),
        }
    }
}

pub(crate) struct TurnModelSource {
    path: PathBuf,
    profile: String,
    file_reasoning: Option<clew::ReasoningPolicy>,
    working_reasoning: clew::ReasoningPolicy,
    thread_choice: Option<clew::subagent_catalog::SavedModelIdentity>,
    debug_compact: bool,
    pub state: TurnModelState,
}

pub(crate) fn read_settings(path: &Path) -> Result<AppConfig, Text> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| Text::from(messages::management_unreadable_draft()))?;
    AppConfig::parse_text(&text)
}

impl TurnModelSource {
    pub fn new(path: PathBuf, initial: &ModelSnapshot, debug_compact: bool) -> Self {
        let file_reasoning = Some(initial.model.configured_reasoning.clone());
        Self {
            path,
            profile: initial.model.profile_name.clone(),
            file_reasoning,
            working_reasoning: initial.model.reasoning.clone(),
            thread_choice: None,
            debug_compact,
            state: TurnModelState::new(initial.clone()),
        }
    }

    pub fn with_thread_choice(mut self, initial: &ModelSnapshot) -> Self {
        self.thread_choice = Some(initial.saved_identity());
        self
    }

    fn resolve(&mut self, credentials: &impl CredentialStore) -> Result<ModelSnapshot, Text> {
        let settings = read_settings(&self.path)?;
        if let Some(choice) = &self.thread_choice {
            // Re-read this profile; validate history before installing an edited
            // model/protocol. A different service still requires reselection.
            let model = crate::model_runtime::resolve_thread_working_model(
                &settings,
                Some(&self.path),
                choice,
            )?;
            return ModelSnapshot::prepare_with_credentials(
                crate::apply_debug_model(model, self.debug_compact),
                credentials,
            );
        }
        let saved = settings.resolve_model_text(Some(&self.profile))?;
        let file_reasoning = saved.reasoning.clone();
        let reasoning = if self.file_reasoning.as_ref() == Some(&file_reasoning) {
            self.working_reasoning.clone()
        } else {
            file_reasoning.clone()
        };
        let model = settings
            .resolve_model_with_reasoning_text(&self.profile, &reasoning)?
            .with_config_source(&self.path);
        let model = crate::apply_debug_model(model, self.debug_compact);
        let snapshot = ModelSnapshot::prepare_with_credentials(model, credentials)?;
        self.file_reasoning = Some(file_reasoning);
        self.working_reasoning = reasoning;
        Ok(snapshot)
    }

    pub fn prepare(
        &mut self,
        startup_settings: &AppConfig,
        history: &[clew::HistoryEntry],
    ) -> Result<Option<PreparedTurn<ProductionModel, ModelCompactor<ProductionModel>>>, ModelError>
    {
        self.prepare_validated(startup_settings, &SystemCredentials, history)
    }

    #[cfg(test)]
    fn prepare_with_credentials(
        &mut self,
        startup_settings: &AppConfig,
        credentials: &impl CredentialStore,
    ) -> Result<Option<PreparedTurn<ProductionModel, ModelCompactor<ProductionModel>>>, ModelError>
    {
        self.prepare_validated(startup_settings, credentials, &[])
    }

    fn prepare_validated(
        &mut self,
        startup_settings: &AppConfig,
        credentials: &impl CredentialStore,
        history: &[clew::HistoryEntry],
    ) -> Result<Option<PreparedTurn<ProductionModel, ModelCompactor<ProductionModel>>>, ModelError>
    {
        let snapshot = self.resolve(credentials).map_err(|error| {
            *self
                .state
                .error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(error.clone());
            ModelError::new(
                ModelErrorKind::LocalRejected,
                clew::i18n::LocaleSnapshot::new("en")
                    .map(|locale| locale.text(&error))
                    .unwrap_or_else(|| format!("{error:?}")),
            )
        })?;
        let mut current = self
            .state
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = !snapshot.model.same_runtime_settings(&current.model)
            || snapshot.config != current.config;
        // Only model replacement needs an extra pre-installation projection.
        // Ordinary sampling already validates history; do not clone/project the
        // full transcript again on every unchanged turn.
        if changed {
            snapshot
                .config
                .validate_history(history, true)
                .map_err(|error| {
                    *self
                        .state
                        .error
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(messages::runtime_thread_model_reselect().into());
                    error
                })?;
        }
        *self
            .state
            .error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let usage_identity = clew::usage::UsageModelIdentity {
            service: snapshot.model.service_id.clone(),
            model: snapshot.model.model.clone(),
        };
        let notice = (snapshot.model.model != current.model.model
            || snapshot.model.access_settings().1 != current.model.access_settings().1)
            .then(|| format!("This conversation now follows the updated model profile: {} ({}). History compatibility was checked.", snapshot.model.display_name, snapshot.model.model));
        let result = changed.then(|| PreparedTurn {
            notice,
            model: ProductionModel::new(snapshot.config.clone()),
            compactor: ModelCompactor::new(ProductionModel::new(snapshot.config.clone()))
                .with_usage_model_identity(usage_identity.clone()),
            limits: crate::execution_limits_for_model(
                startup_settings,
                self.debug_compact,
                &snapshot.model,
            )
            .with_auto_compact_threshold(crate::AUTO_COMPACT_THRESHOLD_BYTES)
            .expect("fixed compaction byte threshold"),
            model_request_timing: Some(snapshot.model.timing()),
            usage_model_identity: Some(usage_identity),
        });
        *current = snapshot;
        Ok(result)
    }
}

/// Resolve precisely the existing previously used instance, not a model-label
/// search or global preference. Never recover a removed account or cached key.
pub(crate) fn resolve_downshift_source(
    path: &Path,
    old: &clew::SampledModelContext,
    selected: &ModelSnapshot,
    known_old: Option<&crate::app_config::ResolvedModel>,
    startup: &AppConfig,
    debug_compact: bool,
    credentials: &impl CredentialStore,
) -> Option<clew::DownshiftSource<ProductionModel>> {
    if old.model.profile_name == selected.model.profile_name {
        return None;
    }
    let settings = read_settings(path).ok()?;
    let model = settings
        .resolve_model_with_reasoning_text(&old.model.profile_name, &old.model.reasoning)
        .ok()?
        .with_config_source(path);
    let model = crate::apply_debug_model(model, debug_compact);
    let validated = ModelSnapshot::prepare_with_credentials(model, credentials).ok()?;
    if validated.saved_identity() != old.model {
        return None;
    }
    if let Some(old_runtime) =
        known_old.filter(|known| known.profile_name == old.model.profile_name)
        && !old_runtime.same_runtime_settings(&validated.model)
    {
        return None;
    }
    let capacity = crate::execution_limits_for_model(startup, debug_compact, &validated.model)
        .input_capacity_tokens()?;
    // Don't reinterpret the previous route with a changed budget as though it
    // were demonstrated by its earlier normal sample.
    if capacity != old.input_capacity {
        return None;
    }
    Some(clew::DownshiftSource {
        model: ProductionModel::new_fixed_target(validated.config),
        identity: clew::usage::UsageModelIdentity {
            service: old.model.service_id.clone(),
            model: old.model.model.clone(),
        },
        input_capacity: capacity,
        deadline: validated.model.timing().deadline(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Keys(Mutex<String>);
    impl CredentialStore for Keys {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            Ok(Some(self.0.lock().unwrap().clone()))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    #[test]
    fn downshift_reuses_the_exact_instance_and_never_a_same_named_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let mut config = json!({"models":{"default_profile":"other", "services":{
            "old": {"base_url":"http://127.0.0.1:18401/v1", "auth":{"type":"local_credential","reference":"fixture-key"}},
            "other": {"base_url":"http://127.0.0.1:18402/v1", "auth":{"type":"none"}}},
            "profiles":{"prior":{"service":"old","model":"same-model", "context_window_tokens":65536,
                "max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152},
                "other":{"service":"other","model":"same-model", "context_window_tokens":8192,
                "max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":4096}}}});
        let save = |config: &serde_json::Value| std::fs::write(&path, config.to_string()).unwrap();
        save(&config);
        let settings = read_settings(&path).unwrap();
        let keys = Keys(Mutex::new("synthetic-old-key".into()));
        let prepare = |profile| {
            ModelSnapshot::prepare_with_credentials(
                settings
                    .resolve_model(Some(profile))
                    .unwrap()
                    .with_accounts_root(crate::siwc_management::accounts_root(&path)),
                &keys,
            )
            .unwrap()
        };
        let prior = prepare("prior");
        let selected = prepare("other");
        let sampled = clew::SampledModelContext {
            model: prior.saved_identity(),
            input_capacity: 64512,
        };
        let resolve = |known| {
            resolve_downshift_source(&path, &sampled, &selected, known, &settings, false, &keys)
        };
        assert_eq!(resolve(Some(&prior.model)).unwrap().identity.service, "old");
        assert_eq!(resolve(None).unwrap().identity.service, "old");
        config["models"]["services"]["old"]["base_url"] = json!("http://127.0.0.1:18403/v1");
        save(&config);
        assert!(
            resolve(Some(&prior.model)).is_none(),
            "live snapshot knows the original endpoint"
        );
        config["models"]["profiles"]["prior"]["service"] = json!("other");
        save(&config);
        assert!(
            resolve(None).is_none(),
            "never use a different service instance with the same model ID"
        );
        config["models"]["profiles"]["prior"]["service"] = json!("old");
        save(&config);
        *keys.0.lock().unwrap() = String::new();
        assert!(
            resolve(None).is_none(),
            "never fall back on a revoked local credential"
        );
        config["models"]["profiles"]
            .as_object_mut()
            .unwrap()
            .remove("prior");
        save(&config);
        assert!(
            resolve(None).is_none(),
            "missing prior profile cannot fall back to the default"
        );
    }

    #[test]
    fn native_google_and_siwc_are_eligible_exact_downshift_sources_without_sampling() {
        // Isolate ambient ADC lookup, even on a developer machine with a real
        // login. The child assembles routes only; it never samples or fetches tokens.
        const CHILD: &str = "CLEW_DOWNSHIFT_OFFLINE_FIXTURE";
        let directory = tempfile::tempdir().unwrap();
        if std::env::var_os(CHILD).is_none() {
            let adc = directory.path().join("adc.json");
            std::fs::write(&adc, json!({
                "type":"authorized_user", "client_id":"synthetic-client", "client_secret":"synthetic-secret",
                "refresh_token":"synthetic-refresh"
            }).to_string()).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg("turn_model::tests::native_google_and_siwc_are_eligible_exact_downshift_sources_without_sampling")
                .env(CHILD, "1")
                .env("GOOGLE_APPLICATION_CREDENTIALS", &adc)
                .env("HOME", directory.path())
                .env("APPDATA", directory.path())
                .env_remove("GOOGLE_CLOUD_QUOTA_PROJECT")
                .env_remove("CLOUDSDK_CONFIG")
                .output().unwrap();
            assert!(
                output.status.success(),
                "offline route fixture: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("1 passed"),
                "child must run the targeted regression"
            );
            return;
        }
        let path = directory.path().join("config.json");
        let keys = Keys(Mutex::new("synthetic-key".to_owned()));
        let mut doc = json!({"models":{"services":{
            "selected":{"base_url":"http://127.0.0.1:9/v1","auth":{"type":"none"}}
        },"profiles":{
            "old":{"service":"native","model":"fixture","protocol":"gemini_generate_content",
                "reasoning":{"mode":"service_default"},"context_window_tokens":65536,
                "max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152},
            "new":{"service":"selected","model":"fixture","context_window_tokens":8192,
                "max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":4096}
        }}});
        for (service, protocol) in [
            (
                json!({"backend":"gemini_developer","auth":{"type":"local_credential","reference":"test-key"}}),
                "gemini_generate_content",
            ),
            (
                json!({"backend":"google_vertex","auth":{"type":"local_credential","reference":"test-key"}}),
                "gemini_generate_content",
            ),
            (
                json!({"backend":"google_vertex","auth":{"type":"google_adc"}, "vertex":{"project":"fixture-project","location":"us-central1"}}),
                "gemini_generate_content",
            ),
            (
                json!({"backend":"chatgpt_siwc","auth":{"type":"siwc_account","registration":"fixture-registration"}}),
                "responses",
            ),
        ] {
            doc["models"]["services"]["native"] = service;
            doc["models"]["profiles"]["old"]["protocol"] = json!(protocol);
            std::fs::write(&path, doc.to_string()).unwrap();
            let settings = read_settings(&path).unwrap();
            let old = ModelSnapshot::prepare_with_credentials(
                settings
                    .resolve_model(Some("old"))
                    .unwrap()
                    .with_config_source(&path),
                &keys,
            )
            .unwrap();
            let selected = ModelSnapshot::prepare_with_credentials(
                settings
                    .resolve_model(Some("new"))
                    .unwrap()
                    .with_config_source(&path),
                &keys,
            )
            .unwrap();
            let previous = clew::SampledModelContext {
                model: old.saved_identity(),
                input_capacity: 64512,
            };
            let resolved = resolve_downshift_source(
                &path, &previous, &selected, None, &settings, false, &keys,
            )
            .expect("the exact saved native route must not be categorically excluded");
            assert_eq!(resolved.identity.service, "native");
            assert_eq!(resolved.identity.model, "fixture");
            assert_eq!(resolved.input_capacity, 64512);
            if protocol == "responses" {
                assert!(matches!(resolved.model, ProductionModel::Siwc(_)));
            } else {
                assert!(matches!(resolved.model, ProductionModel::Gemini(Ok(_))));
            }
            let wrong_capacity = clew::SampledModelContext {
                input_capacity: 64511,
                ..previous
            };
            assert!(
                resolve_downshift_source(
                    &path,
                    &wrong_capacity,
                    &selected,
                    None,
                    &settings,
                    false,
                    &keys
                )
                .is_none()
            );
        }
    }

    #[test]
    fn thread_choice_follows_profile_model_edits_but_not_another_service() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["strata"]["reasoning"] =
            json!({"dialect":"glm","supported_levels":["high"]});
        document["models"]["profiles"]["strata"]["reasoning"] =
            json!({"mode":"enabled","effort":"high"});
        let save =
            |document: &serde_json::Value| std::fs::write(&path, document.to_string()).unwrap();
        save(&document);
        let keys = Keys(Mutex::new("synthetic-key".to_owned()));
        let configured = read_settings(&path)
            .unwrap()
            .resolve_model(Some("strata"))
            .unwrap();
        let initial = ModelSnapshot::prepare_with_credentials(configured, &keys).unwrap();
        let mut source =
            TurnModelSource::new(path.clone(), &initial, false).with_thread_choice(&initial);
        document["models"]["profiles"]["strata"]["reasoning"] = json!({"mode":"service_default"});
        document["models"]["profiles"]["strata"]["display_name"] = json!("Updated title");
        save(&document);
        let current = source.resolve(&keys).unwrap();
        assert_eq!(current.model.reasoning, initial.model.reasoning);
        assert_eq!(current.model.display_name, "Updated title");
        document["models"]["profiles"]["strata"]["model"] = json!("different-model");
        save(&document);
        let current = source.resolve(&keys).unwrap();
        assert_eq!(current.model.model, "different-model");
        document["models"]["services"]["replacement"] =
            document["models"]["services"]["strata"].clone();
        document["models"]["profiles"]["strata"]["service"] = json!("replacement");
        save(&document);
        assert!(source.resolve(&keys).is_err());
    }

    #[test]
    fn changed_profile_validates_history_before_installing_and_notifies_once() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        std::fs::write(&path, document.to_string()).unwrap();
        let settings = read_settings(&path).unwrap();
        let keys = Keys(Mutex::new("fixture-key".into()));
        let initial = ModelSnapshot::prepare_with_credentials(
            settings.resolve_model(Some("strata")).unwrap(),
            &keys,
        )
        .unwrap();
        let mut source =
            TurnModelSource::new(path.clone(), &initial, false).with_thread_choice(&initial);
        document["models"]["profiles"]["strata"]["model"] = json!("new-model");
        document["models"]["profiles"]["strata"]["protocol"] = json!("responses");
        std::fs::write(&path, document.to_string()).unwrap();
        let invalid = vec![clew::HistoryEntry::AssistantMessageWithState {
            content: "fixture".into(),
            state: serde_json::from_value(json!({
                "chat": {
                    "scope": {"connection":"fixture", "endpoint":"http://localhost/v1", "model":"fixture"},
                    "message": null,
                    "calls": [["orphan-call", null]]
                }
            })).unwrap(),
        }];
        assert!(
            source
                .prepare_validated(&settings, &keys, &invalid)
                .is_err()
        );
        assert_eq!(
            source.state.snapshot.lock().unwrap().model.model,
            initial.model.model
        );
        let prepared = source
            .prepare_validated(
                &settings,
                &keys,
                &[clew::HistoryEntry::UserMessage("hi".into())],
            )
            .unwrap()
            .unwrap();
        assert!(prepared.notice.is_some());
        assert!(
            source
                .prepare_validated(&settings, &keys, &[])
                .unwrap()
                .is_none()
        );
        // Malformed synthetic history proves the unchanged boundary does not
        // eagerly run projection again. The production request still checks it.
        assert!(
            source
                .prepare_validated(&settings, &keys, &invalid)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn new_turn_reads_changed_key_even_with_identical_file_and_never_falls_back_on_invalid_config()
    {
        let directory = std::env::temp_dir().join(crate::new_runtime_id("turn-model"));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.json");
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["strata"]["auth"] =
            json!({"type":"local_credential","reference":"test-key"});
        std::fs::write(&path, document.to_string()).unwrap();
        let settings = read_settings(&path).unwrap();
        let keys = Keys(Mutex::new("first-key".into()));
        let initial = ModelSnapshot::prepare_with_credentials(
            settings
                .resolve_model(Some("strata"))
                .unwrap()
                .with_accounts_root(crate::siwc_management::accounts_root(&path)),
            &keys,
        )
        .unwrap();
        let mut source = TurnModelSource::new(path.clone(), &initial, false);
        assert!(
            source
                .prepare_with_credentials(&settings, &keys)
                .unwrap()
                .is_none()
        );
        *keys.0.lock().unwrap() = "second-key".into();
        assert!(
            source
                .prepare_with_credentials(&settings, &keys)
                .unwrap()
                .is_some()
        );
        assert_ne!(initial.config, source.state.snapshot.lock().unwrap().config);
        std::fs::write(&path, "invalid").unwrap();
        assert!(source.prepare_with_credentials(&settings, &keys).is_err());
        assert!(source.state.error.lock().unwrap().is_some());
        document["models"]["services"]["strata"]["visible"] = json!(false);
        document["models"]["profiles"]["strata"]["model"] = json!("updated-model");
        std::fs::write(&path, document.to_string()).unwrap();
        assert!(
            source
                .prepare_with_credentials(&settings, &keys)
                .unwrap()
                .is_some()
        );
        assert!(source.state.error.lock().unwrap().is_none());
        assert_eq!(
            source.state.snapshot.lock().unwrap().model.model,
            "updated-model"
        );
        assert_eq!(
            source.state.snapshot.lock().unwrap().model.profile_name,
            "strata"
        );
        document["models"]["profiles"]
            .as_object_mut()
            .unwrap()
            .remove("strata");
        std::fs::write(&path, document.to_string()).unwrap();
        assert!(source.prepare_with_credentials(&settings, &keys).is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
