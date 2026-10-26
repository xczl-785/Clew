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
