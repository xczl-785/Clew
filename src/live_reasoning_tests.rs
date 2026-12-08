//! Explicitly ignored, bounded live checks. Never persist credentials or user configuration.
use crate::model_runtime::ModelSnapshot;
use codebase_agent::*;
use serde_json::json;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Budgeted {
    inner: ProductionModel,
    count: Arc<AtomicUsize>,
}
impl Model for Budgeted {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.sample_with_usage(request)
            .await
            .map(|sample| sample.into_parts().0)
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        self.count
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
                (count < 4).then_some(count + 1)
            })
            .map_err(|_| {
                ModelError::new(
                    ModelErrorKind::RequestRejected,
                    "live request budget exhausted",
                )
            })?;
        self.inner.sample_with_usage(request).await
    }
}
struct Echo;
impl ToolExecutor for Echo {
    fn specifications(&self) -> Vec<ToolSpec> {
        vec![ToolSpec::new(
            "probe_echo",
            "Return the fixed validation marker.",
            json!({"type":"object","properties":{"value":{"type":"string","enum":["REASONING-REPLAY-MARKER"]}},"required":["value"],"additionalProperties":false}),
        )]
    }
    fn prepare(&mut self, name: &str, args: &str) -> ToolJob {
        let valid = name == "probe_echo"
            && serde_json::from_str::<serde_json::Value>(args).ok()
                == Some(json!({"value":"REASONING-REPLAY-MARKER"}));
        Box::new(move |_| {
            if valid {
                ToolResult::success("REASONING-REPLAY-MARKER")
            } else {
                ToolResult::failure("invalid probe arguments")
            }
        })
    }
}
struct Temporary(std::path::PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn agent(
    snapshot: &ModelSnapshot,
    store: JsonlThreadStore,
    session: &str,
    count: Arc<AtomicUsize>,
    runtime: ToolExecutionRuntime,
) -> Agent<Budgeted, Echo, ModelCompactor<Budgeted>> {
    let identity = SessionIdentity::new(store.thread_id(), session).unwrap();
    let main = Budgeted {
        inner: ProductionModel::new(snapshot.config.clone()),
        count: count.clone(),
    };
    let compact = Budgeted {
        inner: ProductionModel::new(snapshot.config.clone()),
        count,
    };
    Agent::with_tool_executor(
        main,
        Echo,
        AgentLimits::new(1, crate::REQUEST_SIZE_SAFETY_LIMIT_BYTES).unwrap(),
        identity,
    )
    .with_tool_execution_runtime(runtime)
    .with_auto_compactor(
        ModelCompactor::new(compact),
        crate::AUTO_COMPACT_THRESHOLD_BYTES,
    )
    .unwrap()
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(10), Duration::from_secs(60)).unwrap(),
    )
    .with_thread_store(store)
    .unwrap()
}
#[tokio::test]
#[ignore = "Explicit live Token Plan reasoning check, at most four generation requests"]
async fn live_mimo_token_plan_reasoning_tool_and_custom_restore() {
    let check = async {
        let path = crate::config_store::default_config_path().unwrap();
        let before = fs::read(&path).unwrap();
        let mut document = crate::config_store::ConfigStore::new(&path, None)
            .unwrap()
            .load()
            .unwrap()
            .document
            .unwrap();
        let (id, profile) = document
            .models
            .profiles
            .iter()
            .find(|(_, profile)| profile.model.to_ascii_lowercase().starts_with("mimo"))
            .map(|(id, profile)| (id.clone(), profile.clone()))
            .expect("existing MiMo profile");
        let service_id = profile.service.clone();
        let service = document.models.services[&service_id].clone();
        document.models.profiles.clear();
        document.models.profiles.insert(id.clone(), profile);
        document.models.services.clear();
        document.models.services.insert(service_id.clone(), service);
        document.models.default_profile = Some(id.clone());
        let profile = document.models.profiles.get_mut(&id).unwrap();
        profile.protocol = "chat_completions".to_owned();
        profile.max_output_tokens = 4096;
        profile.output_reserve_tokens = profile.output_reserve_tokens.max(4096);
        profile.reasoning = ReasoningPolicy::Enabled { effort: None };
        let service = document.models.services.get_mut(&service_id).unwrap();
        service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
        service.reasoning = None;
        service.extra_body = json!({});
        let model = crate::app_config::AppConfig::from_document(&document)
            .unwrap()
            .resolve_model(Some(&id))
            .unwrap();
        let sdk = ModelSnapshot::prepare(model).unwrap();
        let directory =
            Temporary(std::env::temp_dir().join(crate::new_runtime_id("live-reasoning")));
        fs::create_dir_all(directory.0.join("repo")).unwrap();
        let repository = RepositoryBinding::new(directory.0.join("repo")).unwrap();
        let catalog = ConversationCatalog::at(directory.0.join("app"), repository).unwrap();
        let store = catalog.create("bounded-thinking-thread").unwrap();
        let thread_path = store.path().to_path_buf();
        let count = Arc::new(AtomicUsize::new(0));
        let runtime = ToolExecutionRuntime::new(1);
        let mut first = agent(&sdk, store, "thinking-sdk", count.clone(), runtime.clone());
        first.run_turn("这是兼容验证。必须先调用probe_echo，value必须为REASONING-REPLAY-MARKER。收到工具结果后只回答该标记。").await.expect("live thinking SDK failed (safe diagnostic)");
        drop(first);
        let store = JsonlThreadStore::open(&thread_path).unwrap();
        assert!(
            store
                .restored_history()
                .entries()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::FunctionCallBatch(_))
                    && entry
                        .assistant_state()
                        .is_some_and(|state| state.reasoning.is_some())),
            "thinking tool assistant field must be durable"
        );
        document
            .models
            .services
            .get_mut(&service_id)
            .unwrap()
            .backend = crate::app_config::ServiceBackend::Custom;
        document
            .models
            .services
            .get_mut(&service_id)
            .unwrap()
            .reasoning = Some(ReasoningDeclaration {
            dialect: ReasoningDialect::Mimo,
            supported_levels: Vec::new(),
        });
        let custom = ModelSnapshot::prepare(
            crate::app_config::AppConfig::from_document(&document)
                .unwrap()
                .resolve_model(Some(&id))
                .unwrap(),
        )
        .unwrap();
        custom
            .config
            .validate_history(store.restored_history().entries(), true)
            .unwrap();
        let mut second = agent(
            &custom,
            store,
            "thinking-custom-restored",
            count.clone(),
            runtime,
        );
        let answer = second
            .run_turn("延续上一轮：工具返回的固定标记是什么？请不要调用工具，只回答标记。")
            .await
            .expect("live thinking custom restore failed (safe diagnostic)");
        assert!(
            answer.content().contains("REASONING-REPLAY-MARKER"),
            "restored fact was not acknowledged"
        );
        drop(second);
        assert_eq!(
            JsonlThreadStore::open(&thread_path).unwrap().thread_id(),
            "bounded-thinking-thread"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        println!(
            "live MiMo Token Plan: thinking tool state persisted, compatible custom resumed same Thread; {} generation requests; user config unchanged",
            count.load(Ordering::SeqCst)
        );
    };
    tokio::time::timeout(Duration::from_secs(180), check)
        .await
        .expect("live reasoning total deadline exceeded");
}
#[tokio::test]
#[ignore = "Explicit DeepSeek GET /models only; no generation"]
async fn live_deepseek_metadata_read_only() {
    let key = std::env::var("DEEPSEEK_API_KEY")
        .ok()
        .or_else(|| {
            fs::read_to_string(".env.local").ok().and_then(|text| {
                text.lines().find_map(|line| {
                    line.strip_prefix("DEEPSEEK_API_KEY=")
                        .map(|value| value.trim().trim_matches(['\"', '\'']).to_owned())
                })
            })
        })
        .filter(|key| !key.trim().is_empty());
    let Some(key) = key else {
        println!(
            "DeepSeek metadata: local credential unavailable; official-document fallback remains"
        );
        return;
    };
    struct Memory(String);
    impl crate::credentials::CredentialStore for Memory {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            Ok(Some(self.0.clone()))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    let mut document: crate::app_config::ConfigFile =
        serde_json::from_str(include_str!("../config.example.json")).unwrap();
    let service = document.models.services.get_mut("deepseek").unwrap();
    service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
    service.auth = crate::app_config::Authentication::LocalCredential {
        reference: "in-memory-only-meta".to_owned(),
    };
    let snapshot = ModelSnapshot::prepare_with_credentials(
        crate::app_config::AppConfig::from_document(&document)
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap(),
        &Memory(key),
    )
    .unwrap();
    match crate::model_capabilities::fetch(snapshot, TurnCancellation::new()).await {
        Ok(metadata) => println!(
            "DeepSeek /models actual effort levels: {:?}, default: {:?}",
            metadata.levels, metadata.default_level
        ),
        Err(error) => println!(
            "DeepSeek /models capability unknown: {error}; official-document fallback remains"
        ),
    }
}
