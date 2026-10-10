//! Concrete managed-session preparation and commit. One frozen configuration owns both clients.

use crate::app_config::{AppConfig, ResolvedModel};
use codebase_agent::{
    Agent, ConversationCatalog, JsonlThreadStore, ModelCompactor, ModelRetryPolicy,
    ProductionModel, ProductionModelConfig, RepositoryBinding, SessionIdentity,
    ToolExecutionRuntime, ToolRegistry,
};
use std::path::{Path, PathBuf};

pub(crate) type ManagedAgent =
    Agent<ProductionModel, ToolRegistry, ModelCompactor<ProductionModel>>;

#[derive(Clone)]
pub(crate) struct ModelSnapshot {
    pub model: ResolvedModel,
    pub config: ProductionModelConfig,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Fixture {
        root: PathBuf,
        catalog: ConversationCatalog,
        factory: SessionFactory,
        model: ResolvedModel,
    }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(crate::new_runtime_id("runtime-test"));
            fs::create_dir_all(root.join("repo")).unwrap();
            let repository = RepositoryBinding::new(root.join("repo")).unwrap();
            let config = AppConfig::parse(include_str!("../config.example.json")).unwrap();
            let model = config.resolve_model(Some("strata")).unwrap();
            let catalog = ConversationCatalog::at(root.join("app"), repository.clone()).unwrap();
            let factory = SessionFactory::new(
                repository,
                config.clone(),
                config.execution_runtime(),
                false,
            );
            Self {
                root,
                catalog,
                factory,
                model,
            }
        }
        fn active(&self) -> ModelRuntime {
            let mut runtime = ModelRuntime::new(Some(self.model.clone()));
            runtime
                .start_question(&self.factory, &self.catalog)
                .unwrap();
            drop(runtime.take_prepared());
            runtime
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }

    #[test]
    fn successful_same_id_apply_publishes_only_after_same_thread_assembly() {
        let fixture = Fixture::new();
        let mut runtime = fixture.active();
        let path = runtime.thread_path.clone();
        let id = runtime.thread_id.clone();
        let mut candidate = fixture.model.clone();
        candidate.model = "new-custom-model".to_owned();
        runtime.choose(&fixture.factory, Ok(candidate)).unwrap();
        assert_eq!(runtime.current().unwrap().model, "new-custom-model");
        assert_eq!(runtime.thread_path, path);
        assert_eq!(runtime.thread_id, id);
        assert!(runtime.ready());
        drop(runtime.take_prepared());
    }

    #[test]
    fn candidate_assembly_failure_rebuilds_old_frozen_configuration_in_a_fresh_session() {
        let fixture = Fixture::new();
        let mut runtime = ModelRuntime::new(Some(fixture.model.clone()));
        runtime
            .start_question(&fixture.factory, &fixture.catalog)
            .unwrap();
        let original = runtime.take_prepared().unwrap();
        let old_session = original.session_id.clone();
        drop(original);
        fixture
            .factory
            .faults
            .borrow_mut()
            .push_back(BuildFault::Assemble);
        let mut candidate = fixture.model.clone();
        candidate.model = "must-not-publish".to_owned();
        let error = runtime
            .choose(&fixture.factory, Ok(candidate))
            .err()
            .unwrap();
        assert!(error.contains("原配置"));
        assert_eq!(runtime.current().unwrap().model, fixture.model.model);
        let fallback = runtime.take_prepared().unwrap();
        assert_ne!(fallback.session_id, old_session);
        assert_eq!(Some(&fallback.thread_id), runtime.thread_id.as_ref());
        drop(fallback);
    }

    #[test]
    fn double_failure_retains_research_identity_and_next_question_cannot_create_another_thread() {
        let fixture = Fixture::new();
        let mut runtime = fixture.active();
        let path = runtime.thread_path.clone();
        let id = runtime.thread_id.clone();
        fixture
            .factory
            .faults
            .borrow_mut()
            .extend([BuildFault::Open, BuildFault::Assemble]);
        assert!(
            runtime
                .choose(&fixture.factory, Ok(fixture.model.clone()))
                .is_err()
        );
        assert!(!runtime.ready());
        assert!(runtime.take_prepared().is_none());
        assert_eq!(runtime.thread_path, path);
        fixture
            .factory
            .faults
            .borrow_mut()
            .push_back(BuildFault::Open);
        assert!(
            runtime
                .start_question(&fixture.factory, &fixture.catalog)
                .is_err()
        );
        assert_eq!(runtime.thread_path, path);
        assert_eq!(runtime.thread_id, id);
        assert_eq!(fixture.catalog.list().unwrap().len(), 1);
        runtime
            .choose(&fixture.factory, Ok(fixture.model.clone()))
            .unwrap();
        assert!(runtime.error.is_none());
        assert_eq!(runtime.thread_path, path);
        drop(runtime.take_prepared());
    }

    #[test]
    fn credentials_are_resolved_once_and_fallback_never_reads_the_source_again() {
        struct Credentials(std::cell::Cell<u32>);
        impl crate::credentials::CredentialStore for Credentials {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                self.0.set(self.0.get() + 1);
                Ok(Some("frozen-fake-key".to_owned()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let fixture = Fixture::new();
        let text = include_str!("../config.example.json").replace(
            "\"type\": \"none\"",
            "\"type\":\"local_credential\",\"reference\":\"runtime-fake-key-not-in-system-store\"",
        );
        let model = AppConfig::parse(&text)
            .unwrap()
            .resolve_model(Some("strata"))
            .unwrap();
        let credentials = Credentials(std::cell::Cell::new(0));
        let snapshot = ModelSnapshot::prepare_with_credentials(model, &credentials).unwrap();
        assert_eq!(credentials.0.get(), 1);
        let config = snapshot.config.clone();
        let mut runtime = fixture.active();
        runtime.selection = Selection::Frozen(snapshot);
        assert!(
            runtime
                .choose(&fixture.factory, Err("expired confirmation".to_owned()))
                .is_err()
        );
        assert!(runtime.ready());
        assert_eq!(credentials.0.get(), 1);
        let Selection::Frozen(current) = &runtime.selection else {
            panic!()
        };
        assert_eq!(current.config, config);
        assert!(!format!("{:?}", current.config).contains("frozen-fake-key"));
        drop(runtime.take_prepared());
    }

    #[tokio::test]
    async fn reasoning_history_switches_between_compatible_sdk_and_custom_and_rejects_old_or_incompatible_threads()
     {
        struct Reasoned;
        impl codebase_agent::Model for Reasoned {
            async fn sample(
                &mut self,
                _: codebase_agent::ModelRequest,
            ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
                Ok(
                    codebase_agent::ModelResponse::final_text("saved answer").with_state(
                        codebase_agent::AssistantState {
                            reasoning: Some(codebase_agent::ReasoningState {
                                dialect: codebase_agent::ReasoningDialect::Mimo,
                                content: "durable private state".to_owned(),
                            }),
                            text: None,
                        },
                    ),
                )
            }
        }
        struct Fake;
        impl crate::credentials::CredentialStore for Fake {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Ok(Some("fake-reasoning-key".to_owned()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let fixture = Fixture::new();
        let store = fixture.catalog.create("reasoning-thread").unwrap();
        let path = store.path().to_path_buf();
        let mut agent = codebase_agent::Agent::new(
            Reasoned,
            codebase_agent::AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("reasoning-thread", "first").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        agent.run_turn("question").await.unwrap();
        drop(agent);
        let before = fs::read(&path).unwrap();
        let mut document: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let service = document.models.services.get_mut("strata").unwrap();
        service.reasoning = Some(codebase_agent::ReasoningDeclaration {
            dialect: codebase_agent::ReasoningDialect::Mimo,
            supported_levels: Vec::new(),
        });
        let custom = AppConfig::from_document(&document)
            .unwrap()
            .resolve_model(Some("strata"))
            .unwrap();
        let custom = ModelSnapshot::prepare(custom).unwrap();
        let session = fixture.factory.open(&path, &custom).unwrap();
        drop(session);
        let service = document.models.services.get_mut("strata").unwrap();
        service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
        service.reasoning = None;
        service.extra_body = serde_json::json!({});
        service.auth = crate::app_config::Authentication::LocalCredential {
            reference: "fake-reasoning-ref".to_owned(),
        };
        document.models.profiles.remove("strata-responses");
        document
            .models
            .profiles
            .get_mut("strata")
            .unwrap()
            .reasoning = codebase_agent::ReasoningPolicy::Enabled { effort: None };
        let sdk = AppConfig::from_document(&document)
            .unwrap()
            .resolve_model(Some("strata"))
            .unwrap();
        let sdk = ModelSnapshot::prepare_with_credentials(sdk, &Fake).unwrap();
        drop(fixture.factory.open(&path, &sdk).unwrap());
        let incompatible = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
        assert!(fixture.factory.open(&path, &incompatible).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        let store = fixture.catalog.create("old-thread").unwrap();
        let old_path = store.path().to_path_buf();
        struct Plain(std::collections::VecDeque<codebase_agent::ModelResponse>);
        impl codebase_agent::Model for Plain {
            async fn sample(
                &mut self,
                _: codebase_agent::ModelRequest,
            ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
                Ok(self.0.pop_front().unwrap())
            }
        }
        let model = Plain(std::collections::VecDeque::from([
            codebase_agent::ModelResponse::tool_call(codebase_agent::ToolCallIntent::new(
                codebase_agent::ProviderCallId::new("old-call"),
                "list_files",
                "{}",
            )),
            codebase_agent::ModelResponse::final_text("old answer"),
        ]));
        let mut plain = codebase_agent::Agent::with_tool_executor(
            model,
            codebase_agent::ToolRegistry::new(fixture.factory.repository.clone()),
            codebase_agent::AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("old-thread", "plain").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        plain.run_turn("old non-thinking turn").await.unwrap();
        drop(plain);
        let old_before = fs::read(&old_path).unwrap();
        assert!(fixture.factory.open(&old_path, &sdk).is_err());
        assert_eq!(fs::read(&old_path).unwrap(), old_before);
        assert_eq!(fixture.catalog.list().unwrap().len(), 2);
    }
    #[test]
    fn missing_model_or_missing_credentials_do_not_create_threads() {
        let fixture = Fixture::new();
        let mut runtime = ModelRuntime::new(None);
        assert!(
            runtime
                .start_question(&fixture.factory, &fixture.catalog)
                .is_err()
        );
        assert!(fixture.catalog.list().unwrap().is_empty());
        let variable = crate::new_runtime_id("ABSENT_KEY").replace('-', "_");
        let text = include_str!("../config.example.json").replace("DEEPSEEK_API_KEY", &variable);
        let model = AppConfig::parse(&text)
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        let mut runtime = ModelRuntime::new(Some(model));
        assert!(
            runtime
                .start_question(&fixture.factory, &fixture.catalog)
                .is_err()
        );
        assert!(fixture.catalog.list().unwrap().is_empty());
        assert!(runtime.thread_path.is_none());
    }

    #[tokio::test]
    #[ignore = "Explicit live MiMo check: reads existing local credential, never changes user config"]
    async fn live_mimo_sdk_custom_probes_and_same_thread_switch() {
        let run = async {
            let path = crate::config_store::default_config_path().unwrap();
            let before = fs::read(&path).unwrap();
            let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
            let mut document = store.load().unwrap().document.unwrap();
            let (id, profile) = document
                .models
                .profiles
                .iter()
                .find(|(_, profile)| profile.model.to_ascii_lowercase().starts_with("mimo"))
                .map(|(id, profile)| (id.clone(), profile.clone()))
                .expect("existing MiMo profile");
            let service_id = profile.service.clone();
            let service = document.models.services[&service_id].clone();
            assert!(
                matches!(
                    service.auth,
                    crate::app_config::Authentication::LocalCredential { .. }
                ),
                "live test requires existing protected credential"
            );
            document.models.profiles.clear();
            document.models.profiles.insert(id.clone(), profile);
            document.models.services.clear();
            document.models.services.insert(service_id.clone(), service);
            document.models.default_profile = Some(id.clone());
            document.models.profiles.get_mut(&id).unwrap().protocol = "chat_completions".to_owned();
            document
                .models
                .profiles
                .get_mut(&id)
                .unwrap()
                .max_output_tokens = 2048;
            document
                .models
                .services
                .get_mut(&service_id)
                .unwrap()
                .backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
            document
                .models
                .services
                .get_mut(&service_id)
                .unwrap()
                .extra_body = serde_json::json!({"thinking":{"type":"disabled"}});
            let sdk = AppConfig::from_document(&document)
                .unwrap()
                .resolve_model(Some(&id))
                .unwrap();
            crate::model_probe::run(
                ModelSnapshot::prepare(sdk.clone()).unwrap(),
                crate::model_probe::ProbeKind::Tools,
                codebase_agent::TurnCancellation::new(),
            )
            .await
            .expect("live SDK tool roundtrip failed (safe diagnostic)");
            println!("live MiMo SDK tool roundtrip: passed");
            document
                .models
                .services
                .get_mut(&service_id)
                .unwrap()
                .backend = crate::app_config::ServiceBackend::Custom;
            document
                .models
                .profiles
                .get_mut(&id)
                .unwrap()
                .max_output_tokens = 256;
            let custom = AppConfig::from_document(&document)
                .unwrap()
                .resolve_model(Some(&id))
                .unwrap();
            let fixture = Fixture::new();
            let mut runtime = ModelRuntime::new(Some(sdk.clone()));
            runtime
                .start_question(&fixture.factory, &fixture.catalog)
                .unwrap();
            let original_path = runtime.thread_path.clone();
            let original_id = runtime.thread_id.clone();
            for selected in [sdk, custom, runtime.current().unwrap().clone()] {
                runtime.choose(&fixture.factory, Ok(selected)).unwrap();
                let mut prepared = runtime.take_prepared().unwrap();
                let answer = prepared
                    .agent
                    .run_turn("这是接入切换测试。不要调用工具，只回答 OK。")
                    .await
                    .expect("live same-Thread question failed");
                assert!(
                    answer.content().contains("OK"),
                    "live test expected acknowledgment"
                );
                drop(prepared);
                assert_eq!(runtime.thread_path, original_path);
                assert_eq!(runtime.thread_id, original_id);
            }
            assert_eq!(fixture.catalog.list().unwrap().len(), 1);
            assert_eq!(fs::read(&path).unwrap(), before);
            println!(
                "live MiMo SDK -> custom -> SDK: same Thread, 3 fresh Sessions, user config unchanged"
            );
        };
        tokio::time::timeout(std::time::Duration::from_secs(180), run)
            .await
            .expect("live MiMo total 180s deadline exceeded");
    }
    #[test]
    fn sdk_and_custom_keep_the_same_thread_and_failed_switch_restores_the_frozen_backend() {
        struct Fake;
        impl crate::credentials::CredentialStore for Fake {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Ok(Some("frozen-sdk-test-key".to_owned()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let fixture = Fixture::new();
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["deepseek"]["backend"] = serde_json::json!("deepseek_sdk");
        document["models"]["services"]["deepseek"]["auth"] =
            serde_json::json!({"type":"local_credential","reference":"fake-sdk-reference"});
        let sdk_model = AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        let sdk = ModelSnapshot::prepare_with_credentials(sdk_model, &Fake).unwrap();
        let mut runtime = fixture.active();
        let path = runtime.thread_path.clone();
        let id = runtime.thread_id.clone();
        runtime.selection = Selection::Frozen(sdk.clone());
        runtime
            .start_question(&fixture.factory, &fixture.catalog)
            .unwrap();
        assert!(matches!(
            runtime.take_prepared().unwrap().agent.into_model(),
            ProductionModel::Sdk(_)
        ));
        fixture
            .factory
            .faults
            .borrow_mut()
            .push_back(BuildFault::Assemble);
        assert!(
            runtime
                .choose(&fixture.factory, Ok(fixture.model.clone()))
                .is_err()
        );
        let Selection::Frozen(restored) = &runtime.selection else {
            panic!("frozen rollback")
        };
        assert_eq!(restored.config, sdk.config);
        assert!(matches!(
            runtime.take_prepared().unwrap().agent.into_model(),
            ProductionModel::Sdk(_)
        ));
        runtime
            .choose(&fixture.factory, Ok(fixture.model.clone()))
            .unwrap();
        assert!(matches!(
            runtime.take_prepared().unwrap().agent.into_model(),
            ProductionModel::Custom(_)
        ));
        runtime.selection = Selection::Frozen(sdk);
        runtime
            .start_question(&fixture.factory, &fixture.catalog)
            .unwrap();
        assert!(matches!(
            runtime.take_prepared().unwrap().agent.into_model(),
            ProductionModel::Sdk(_)
        ));
        assert_eq!(runtime.thread_path, path);
        assert_eq!(runtime.thread_id, id);
        assert_eq!(fixture.catalog.list().unwrap().len(), 1);
    }
}

impl ModelSnapshot {
    pub fn prepare(model: ResolvedModel) -> Result<Self, String> {
        Self::prepare_with_credentials(model, &crate::credentials::SystemCredentials)
    }
    pub fn prepare_with_credentials(
        model: ResolvedModel,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<Self, String> {
        let config = model.model_config_with_credentials(credentials)?;
        Ok(Self { model, config })
    }
}

pub(crate) struct PreparedSession {
    pub agent: ManagedAgent,
    pub thread_id: String,
    pub session_id: String,
    pub recovery_events: Vec<codebase_agent::ThreadRecoveryEvent>,
}

pub(crate) struct SessionFactory {
    repository: RepositoryBinding,
    startup_settings: AppConfig,
    tool_runtime: ToolExecutionRuntime,
    debug_compact: bool,
    #[cfg(test)]
    faults: std::cell::RefCell<std::collections::VecDeque<BuildFault>>,
}

#[cfg(test)]
#[derive(Clone, Copy)]
enum BuildFault {
    Open,
    Assemble,
}

impl SessionFactory {
    pub fn new(
        repository: RepositoryBinding,
        startup_settings: AppConfig,
        tool_runtime: ToolExecutionRuntime,
        debug_compact: bool,
    ) -> Self {
        Self {
            repository,
            startup_settings,
            tool_runtime,
            debug_compact,
            #[cfg(test)]
            faults: Default::default(),
        }
    }

    pub fn open(&self, path: &Path, snapshot: &ModelSnapshot) -> Result<PreparedSession, String> {
        #[cfg(test)]
        let fault = self.faults.borrow_mut().pop_front();
        #[cfg(test)]
        if matches!(fault, Some(BuildFault::Open)) {
            return Err("injected thread reopen failure".to_owned());
        }
        let store = JsonlThreadStore::open(path)
            .map_err(|error| format!("thread reopen failed: {error:?}"))?;
        #[cfg(test)]
        if matches!(fault, Some(BuildFault::Assemble)) {
            return Err("injected session assembly failure".to_owned());
        }
        self.assemble(store, snapshot)
    }

    fn assemble(
        &self,
        store: JsonlThreadStore,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, String> {
        if store.repository().root() != self.repository.root() {
            return Err("thread repository binding changed".to_owned());
        }
        snapshot
            .config
            .validate_history(store.restored_history().entries(), true)
            .map_err(|_| {
                "Thread思考历史不兼容或缺少必要reasoning；原事实保留，选择兼容模型或明确/new新会话"
                    .to_owned()
            })?;
        let thread_id = store.thread_id().to_owned();
        let recovery_events = store.recovery_events().to_vec();
        let session_id = crate::new_runtime_id("session");
        let identity = SessionIdentity::new(thread_id.clone(), session_id.clone())
            .expect("generated session identity");
        let model = ProductionModel::new(snapshot.config.clone());
        let compactor = ModelCompactor::new(ProductionModel::new(snapshot.config.clone()));
        let limits = crate::execution_limits_for_model(
            &self.startup_settings,
            self.debug_compact,
            &snapshot.model,
        );
        let agent = Agent::with_tool_executor(
            model,
            ToolRegistry::new(self.repository.clone()),
            limits,
            identity,
        )
        .with_tool_execution_runtime(self.tool_runtime.clone())
        .with_auto_compactor(compactor, crate::AUTO_COMPACT_THRESHOLD_BYTES)
        .expect("validated auto compaction threshold")
        .with_model_request_timing(snapshot.model.timing())
        .with_model_retry_policy(
            ModelRetryPolicy::new(
                crate::MODEL_RETRY_ATTEMPTS,
                crate::MODEL_RETRY_INITIAL_BACKOFF,
            )
            .expect("fixed retry policy"),
        )
        .expect("model timing configured")
        .with_thread_store(store)
        .map_err(|error| format!("session restoration failed: {error:?}"))?;
        Ok(PreparedSession {
            agent,
            thread_id,
            session_id,
            recovery_events,
        })
    }
}

enum Selection {
    None,
    Unprepared(ResolvedModel),
    Frozen(ModelSnapshot),
}

pub(crate) struct ModelRuntime {
    selection: Selection,
    pub thread_path: Option<PathBuf>,
    pub thread_id: Option<String>,
    prepared: Option<PreparedSession>,
    pub error: Option<String>,
}

impl ModelRuntime {
    pub fn new(selected: Option<ResolvedModel>) -> Self {
        Self {
            selection: selected.map_or(Selection::None, Selection::Unprepared),
            thread_path: None,
            thread_id: None,
            prepared: None,
            error: None,
        }
    }
    pub fn current(&self) -> Option<&ResolvedModel> {
        match &self.selection {
            Selection::None => None,
            Selection::Unprepared(model) => Some(model),
            Selection::Frozen(snapshot) => Some(&snapshot.model),
        }
    }
    pub fn ready(&self) -> bool {
        matches!(self.selection, Selection::Frozen(_)) && self.error.is_none()
    }
    pub fn snapshot(&self) -> Option<&ModelSnapshot> {
        match &self.selection {
            Selection::Frozen(snapshot) => Some(snapshot),
            _ => None,
        }
    }
    pub fn take_prepared(&mut self) -> Option<PreparedSession> {
        self.prepared.take()
    }

    pub fn new_conversation(&mut self) {
        self.prepared = None;
        self.thread_path = None;
        self.thread_id = None;
        self.error = None;
    }

    pub fn choose_new_conversation(
        &mut self,
        candidate: Result<ResolvedModel, String>,
    ) -> Result<(), String> {
        let snapshot = candidate.and_then(ModelSnapshot::prepare)?;
        self.new_conversation();
        self.selection = Selection::Frozen(snapshot);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.prepared = None;
        self.selection = Selection::None;
        self.error = None;
    }

    pub fn start_question(
        &mut self,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
    ) -> Result<(), String> {
        let snapshot = match &self.selection {
            Selection::None => return Err("未选择模型；F4添加或选择模型".to_owned()),
            Selection::Unprepared(model) => ModelSnapshot::prepare(model.clone())?,
            Selection::Frozen(snapshot) => snapshot.clone(),
        };
        let result = if let Some(path) = &self.thread_path {
            factory.open(path, &snapshot)
        } else {
            let store = catalog
                .create(&crate::new_runtime_id("thread"))
                .map_err(|error| format!("thread creation failed: {error:?}"))?;
            self.thread_path = Some(store.path().to_owned());
            self.thread_id = Some(store.thread_id().to_owned());
            factory.assemble(store, &snapshot)
        };
        match result {
            Ok(prepared) => {
                self.thread_id = Some(prepared.thread_id.clone());
                self.prepared = Some(prepared);
                self.selection = Selection::Frozen(snapshot);
                self.error = None;
                Ok(())
            }
            Err(error) => {
                self.error = Some(error.clone());
                Err(error)
            }
        }
    }

    /// Called only after the UI released its Agent/store. Publish the candidate after assembly.
    pub fn choose(
        &mut self,
        factory: &SessionFactory,
        candidate: Result<ResolvedModel, String>,
    ) -> Result<(), String> {
        let candidate = candidate.and_then(ModelSnapshot::prepare);
        if self.thread_path.is_none() {
            let candidate = candidate?;
            self.selection = Selection::Frozen(candidate);
            self.error = None;
            return Ok(());
        }
        self.prepared = None;
        let path = self.thread_path.as_ref().unwrap().clone();
        let new_session = candidate.and_then(|candidate| {
            factory
                .open(&path, &candidate)
                .map(|prepared| (candidate, prepared))
        });
        match new_session {
            Ok((snapshot, prepared)) => {
                self.thread_id = Some(prepared.thread_id.clone());
                self.selection = Selection::Frozen(snapshot);
                self.prepared = Some(prepared);
                self.error = None;
                Ok(())
            }
            Err(candidate_error) => {
                let fallback = match &self.selection {
                    Selection::Frozen(old) => factory.open(&path, old),
                    _ => Err("没有可回退的已冻结模型".to_owned()),
                };
                match fallback {
                    Ok(prepared) => {
                        self.thread_id = Some(prepared.thread_id.clone());
                        self.prepared = Some(prepared);
                        self.error = None;
                        Err(format!(
                            "更新失败：{candidate_error}；已用原配置在同Thread重建Session"
                        ))
                    }
                    Err(fallback_error) => {
                        let error = format!(
                            "更新失败：{candidate_error}；原配置恢复也失败：{fallback_error}。Thread路径保留：{}；可选择模型重试恢复，或明确/new另开",
                            path.display()
                        );
                        self.error = Some(error.clone());
                        Err(error)
                    }
                }
            }
        }
    }

    pub fn switch_thread(&mut self, factory: &SessionFactory, path: PathBuf) -> Result<(), String> {
        self.prepared = None;
        let snapshot = match &self.selection {
            Selection::Frozen(snapshot) => Some(snapshot.clone()),
            Selection::Unprepared(model) => ModelSnapshot::prepare(model.clone()).ok(),
            Selection::None => None,
        };
        let Some(snapshot) = snapshot else {
            let store = match JsonlThreadStore::open(&path) {
                Ok(store) => store,
                Err(error) => {
                    if self.thread_path.is_none() {
                        self.thread_path = Some(path.clone());
                    }
                    let message = format!(
                        "thread recovery failed: {error:?}；Thread路径保留：{}",
                        path.display()
                    );
                    self.error = Some(message.clone());
                    return Err(message);
                }
            };
            if store.repository().root() != factory.repository.root() {
                return Err("thread repository binding changed".to_owned());
            }
            self.thread_id = Some(store.thread_id().to_owned());
            self.thread_path = Some(path);
            self.error = None;
            return Ok(());
        };
        match factory.open(&path, &snapshot) {
            Ok(prepared) => {
                self.thread_id = Some(prepared.thread_id.clone());
                self.thread_path = Some(path);
                self.selection = Selection::Frozen(snapshot);
                self.prepared = Some(prepared);
                self.error = None;
                Ok(())
            }
            Err(error) => {
                if let Some(old_path) = &self.thread_path {
                    match factory.open(old_path, &snapshot) {
                        Ok(prepared) => {
                            self.thread_id = Some(prepared.thread_id.clone());
                            self.prepared = Some(prepared);
                            self.error = None;
                            Err(format!("会话切换失败：{error}；原Thread已重新打开"))
                        }
                        Err(fallback_error) => {
                            let message = format!(
                                "会话切换失败：{error}；原Thread恢复失败：{fallback_error}。原路径保留：{}",
                                old_path.display()
                            );
                            self.error = Some(message.clone());
                            Err(message)
                        }
                    }
                } else {
                    self.thread_path = Some(path.clone());
                    let message = format!("{error}；Thread路径保留：{}", path.display());
                    self.error = Some(message.clone());
                    Err(message)
                }
            }
        }
    }
}
