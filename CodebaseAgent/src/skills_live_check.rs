//! Explicit opt-in comparison; default tests never call a real provider.
use codebase_agent::skills::{SkillLimits, SkillRoot, SkillSource, SkillsSession};
use codebase_agent::{
    Agent, AgentLimits, ModelRetryPolicy, ProductionModel, RepositoryBinding, SessionIdentity,
    ToolRegistry, TurnCancellation,
};
use std::{path::PathBuf, time::Duration};

#[tokio::test]
#[ignore = "Explicit Skills comparison: two bounded turns using an explicitly authorized existing profile; no configuration changes"]
async fn live_skills_recovery_comparison() {
    let path = crate::config_store::default_config_path().expect("default config path");
    let before = std::fs::read(&path).expect("existing configured profile required");
    let settings = crate::app_config::AppConfig::load(&path).expect("configuration must be valid");
    let profile = std::env::var("CODEBASE_AGENT_SKILLS_PROFILE")
        .expect("set an explicitly authorized profile");
    let selected = settings
        .resolve_model(Some(&profile))
        .expect("existing authorized profile required")
        .with_accounts_root(crate::siwc_management::accounts_root(&path));
    let snapshot = crate::model_runtime::ModelSnapshot::prepare(selected)
        .expect("existing credentials required");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repository =
        RepositoryBinding::new(root.join("tests/fixtures/repositories/recovery-sample")).unwrap();
    let question = "请分析 recovery.rs：请求执行后进程崩溃，重新打开能否判断远端是否执行、是否会自动重放？给正常顺序、一个具体崩溃窗口和代码证据。不要修改文件。";
    let mut reports = Vec::new();
    for with_skill in [false, true] {
        let mut tools = ToolRegistry::new(repository.clone());
        if with_skill {
            tools = tools.with_skills(
                SkillsSession::new(
                    vec![SkillRoot {
                        path: root.join("tests/fixtures/skills"),
                        source: SkillSource::Extra,
                    }],
                    vec![],
                    SkillLimits::default(),
                )
                .unwrap(),
            );
        }
        let mut agent = Agent::with_tool_executor(
            ProductionModel::new(snapshot.config.clone()),
            tools,
            AgentLimits::new(2, 1024 * 1024).unwrap(),
            SessionIdentity::new(
                if with_skill {
                    "live-skills"
                } else {
                    "live-baseline"
                },
                "comparison",
            )
            .unwrap(),
        )
        .with_model_request_timing(snapshot.model.timing())
        .with_model_retry_policy(ModelRetryPolicy::new(1, Duration::from_millis(100)).unwrap())
        .unwrap();
        let token = TurnCancellation::new();
        let prompt = if with_skill {
            format!("使用 $recovery-analysis。{question}")
        } else {
            question.to_owned()
        };
        let outcome = tokio::time::timeout(
            Duration::from_secs(90),
            agent.run_turn_with_cancellation(prompt, &token),
        )
        .await;
        let (answer, failure) = match outcome {
            Ok(Ok(answer)) => (Some(answer.content().to_owned()), None),
            Ok(Err(_)) => (None, Some("turn_failed")),
            Err(_) => {
                token.cancel();
                (None, Some("timeout"))
            }
        };
        let (_, _, history) = agent.into_parts();
        let used = history.skill_usage_manifest();
        let calls: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| {
                if let codebase_agent::HistoryEntry::FunctionCallBatch(batch) = entry {
                    Some(batch.calls())
                } else {
                    None
                }
            })
            .flatten()
            .map(|call| call.tool_name())
            .collect();
        reports.push(serde_json::json!({"model":snapshot.model.model,"with_skill":with_skill,"answer":answer,"failure":failure,"tool_names":calls,"accepted_skill_count":used.items.len()}));
        if failure.is_some() {
            break;
        }
    }
    assert!(
        std::fs::read(path).unwrap() == before,
        "live comparison must not mutate configuration"
    );
    let destination = std::env::var_os("CODEBASE_AGENT_SKILLS_REPORT")
        .map(PathBuf::from)
        .expect("set an explicit report path");
    std::fs::write(destination, serde_json::to_vec_pretty(&reports).unwrap()).unwrap();
    assert_eq!(reports.len(), 2, "both comparisons must complete");
    assert!(
        reports.iter().all(|report| report["failure"].is_null()),
        "comparison failed; report contains safe status only"
    );
    assert_eq!(reports[1]["accepted_skill_count"], 1);
}

/// Owns only this probe's synthetic source tree; no real project content is submitted.
struct CatalogProbeCase(PathBuf);

impl CatalogProbeCase {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cba-skills-live-sync-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("repo")).unwrap();
        std::fs::create_dir_all(root.join("skills/sync-probe")).unwrap();
        std::fs::write(
            root.join("repo/README.txt"),
            "Synthetic Skills synchronization probe.\n",
        )
        .unwrap();
        let case = Self(root);
        case.write("S22_ALPHA");
        case
    }

    fn write(&self, marker: &str) {
        std::fs::write(self.0.join("skills/sync-probe/SKILL.md"), format!(
            "---\nname: sync-probe\ndescription: {marker}\n---\nS22_PRIVATE_BODY_DO_NOT_INJECT\n"
        )).unwrap();
    }
}

impl Drop for CatalogProbeCase {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct CatalogProbeModel {
    inner: ProductionModel,
    requests: std::sync::Arc<std::sync::Mutex<Vec<codebase_agent::ModelRequest>>>,
}

impl codebase_agent::Model for CatalogProbeModel {
    async fn sample(
        &mut self,
        request: codebase_agent::ModelRequest,
    ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
        self.requests.lock().unwrap().push(request.clone());
        self.inner.sample(request).await
    }

    async fn sample_observed(
        &mut self,
        request: codebase_agent::ModelRequest,
        observer: &mut dyn codebase_agent::ModelContentObserver,
    ) -> Result<codebase_agent::ModelSample, codebase_agent::ModelError> {
        self.requests.lock().unwrap().push(request.clone());
        self.inner.sample_observed(request, observer).await
    }

    fn estimate_request_tokens(&self, request: &codebase_agent::ModelRequest) -> Option<u64> {
        self.inner.estimate_request_tokens(request)
    }
}

/// Publish the actual host/Skills sources with no executable model tools for this probe.
struct CatalogProbeTools(ToolRegistry);

impl codebase_agent::ToolExecutor for CatalogProbeTools {
    fn world_state(&self) -> codebase_agent::world_state::WorldStateSnapshot {
        self.0.world_state()
    }
    fn skills_session(&self) -> Option<SkillsSession> {
        self.0.skills_session()
    }
    fn repository_binding(&self) -> Option<&RepositoryBinding> {
        self.0.repository_binding()
    }
    fn prepare(&mut self, _: &str, _: &str) -> codebase_agent::ToolJob {
        Box::new(|_| {
            codebase_agent::ToolResult::failure("Tools are unavailable in the catalog-only probe")
        })
    }
}

#[tokio::test]
#[ignore = "Explicit opt-in: four catalog-only turns against an authorized existing profile; no configuration changes"]
async fn live_skills_catalog_sync() {
    use codebase_agent::world_state::WorldStateSectionId;
    use codebase_agent::{HistoryEntry, ModelRequestTiming, TraceEvent};
    let path = crate::config_store::default_config_path().expect("default config path");
    let before = std::fs::read(&path).expect("existing configured profile required");
    let settings = crate::app_config::AppConfig::load(&path).expect("configuration must be valid");
    let profile = std::env::var("CODEBASE_AGENT_SKILLS_PROFILE")
        .expect("explicitly authorized profile required");
    let destination = std::env::var_os("CODEBASE_AGENT_SKILLS_REPORT")
        .map(PathBuf::from)
        .expect("explicit report path required");
    let selected = settings
        .resolve_model(Some(&profile))
        .expect("existing authorized profile required")
        .with_accounts_root(crate::siwc_management::accounts_root(&path));
    let snapshot = crate::model_runtime::ModelSnapshot::prepare(selected)
        .expect("existing credentials required");
    let case = CatalogProbeCase::new();
    let skills = SkillsSession::new(
        vec![SkillRoot {
            path: case.0.join("skills"),
            source: SkillSource::Extra,
        }],
        vec![],
        SkillLimits::default(),
    )
    .unwrap();
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let repository = RepositoryBinding::new(case.0.join("repo")).unwrap();
    let mut agent = Agent::with_tool_executor(
        CatalogProbeModel {
            inner: ProductionModel::new(snapshot.config.clone()),
            requests: requests.clone(),
        },
        CatalogProbeTools(ToolRegistry::new(repository).with_skills(skills)),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("live-skills-catalog", "sync-probe").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(10), Duration::from_secs(55)).unwrap(),
    )
    .with_model_retry_policy(ModelRetryPolicy::new(1, Duration::from_millis(100)).unwrap())
    .unwrap();
    let prompt = "Use only the latest host Skills catalog section. For the package named sync-probe, reply only with the S22_ marker in its description. If the latest catalog has no such package, reply only S22_ABSENT. Earlier catalog sections are superseded. Do not call tools or read any Skill body.";
    let mut reports = Vec::new();
    for (index, expected) in ["S22_ALPHA", "S22_ALPHA", "S22_BETA", "S22_ABSENT"]
        .into_iter()
        .enumerate()
    {
        if index == 2 {
            case.write("S22_BETA");
        }
        if index == 3 {
            std::fs::remove_file(case.0.join("skills/sync-probe/SKILL.md")).unwrap();
        }
        let token = TurnCancellation::new();
        let started = std::time::Instant::now();
        let result = tokio::time::timeout(
            Duration::from_secs(60),
            agent.run_turn_with_cancellation(prompt, &token),
        )
        .await;
        let (answer, failure) = match result {
            Ok(Ok(answer)) => (Some(answer.content().to_owned()), None),
            Ok(Err(_)) => (None, Some("turn_failed")),
            Err(_) => {
                token.cancel();
                (None, Some("timeout"))
            }
        };
        let usage = agent.trace_records().iter().filter_map(|record| match record.event() {
            TraceEvent::ModelUsageMeasured { input_tokens, cached_input_tokens, cache_write_input_tokens, output_tokens, .. } =>
                Some(serde_json::json!({"input_tokens":input_tokens,"cache_read_tokens":cached_input_tokens,"cache_write_tokens":cache_write_input_tokens,"output_tokens":output_tokens})),
            _ => None,
        }).collect::<Vec<_>>();
        reports.push(serde_json::json!({"turn":index+1,"expected":expected,"answer":answer,"failure":failure,"usage":usage,"elapsed_ms":started.elapsed().as_millis()}));
        if failure.is_some() {
            break;
        }
    }
    let (_, _, history) = agent.into_parts();
    let captured = requests.lock().unwrap();
    let catalog_counts = captured.iter().map(|request| request.history().iter().filter(|entry| matches!(entry, HistoryEntry::WorldState(update) if update.changed.contains(&WorldStateSectionId::SkillCatalog))).count()).collect::<Vec<_>>();
    let prefix_preserved = captured.windows(2).all(|pair| {
        pair[1].history().starts_with(pair[0].history())
            && pair[0].instructions() == pair[1].instructions()
    });
    let config_unchanged = std::fs::read(&path).unwrap() == before;
    let no_calls = !history
        .entries()
        .iter()
        .any(|entry| matches!(entry, HistoryEntry::FunctionCallBatch(_)));
    let body_absent = captured.iter().all(|request| {
        !format!("{:?}", request.history()).contains("S22_PRIVATE_BODY_DO_NOT_INJECT")
    });
    let report = serde_json::json!({"model":snapshot.model.model,"turns":reports,"catalog_update_counts":catalog_counts,"prefix_preserved":prefix_preserved,"configuration_unchanged":config_unchanged,"no_tool_calls":no_calls,"body_not_injected":body_absent,"cache_claim":"Provider metrics are observations only; no cache-hit-rate guarantee."});
    std::fs::write(destination, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    assert!(
        config_unchanged,
        "probe must leave configuration bytes unchanged"
    );
    assert_eq!(
        reports.len(),
        4,
        "probe stopped on the first failure; see safe report"
    );
    assert!(
        reports.iter().all(|turn| turn["failure"].is_null()),
        "live turn failed; no automatic rerun"
    );
    assert!(
        reports.iter().all(|turn| turn["answer"]
            .as_str()
            .is_some_and(|answer| answer.contains(turn["expected"].as_str().unwrap()))),
        "answer did not track latest catalog; see report"
    );
    assert_eq!(catalog_counts, [1, 1, 2, 3]);
    assert!(prefix_preserved && no_calls && body_absent);
    assert!(captured.iter().all(|request| request.tools().is_empty()));
}
