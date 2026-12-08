use std::collections::VecDeque;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, ContextTokenSource, HistoryEntry,
    JsonlThreadStore, Model, ModelError, ModelRequest, ModelResponse, ModelSample, ProviderCallId,
    RepositoryBinding, ScriptedTool, SessionIdentity, TokenContextPolicy, TokenUsage,
    ToolCallIntent, ToolResult, TraceEvent,
};

struct UsageModel {
    samples: VecDeque<ModelSample>,
}

struct ReplacementCompactor;

impl Compactor for ReplacementCompactor {
    async fn compact(&mut self, _request: &ModelRequest) -> Result<String, CompactionError> {
        Ok("replacement".to_owned())
    }
}

impl Model for UsageModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        Ok(self
            .samples
            .pop_front()
            .expect("scripted sample")
            .into_parts()
            .0)
    }

    async fn sample_with_usage(
        &mut self,
        _request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        Ok(self.samples.pop_front().expect("scripted sample"))
    }

    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        Some(80 + request.history().len() as u64 * 20)
    }
}

#[tokio::test]
async fn hybrid_token_threshold_triggers_compaction_and_resets_the_anchor() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "codebase-agent-token-context-{}-{unique}",
        std::process::id()
    ));
    let repository_path = root.join("repository");
    fs::create_dir_all(&repository_path).unwrap();
    fs::write(repository_path.join("main.rs"), "fn main() {}\n").unwrap();
    let repository = RepositoryBinding::new(&repository_path).unwrap();
    let store = JsonlThreadStore::create(root.join("thread.jsonl"), "thread", &repository).unwrap();

    let first = ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("provider-call-1"),
        "read_file",
        r#"{"path":"main.rs"}"#,
    ));
    let model = UsageModel {
        samples: VecDeque::from([
            ModelSample::new(first, Some(TokenUsage::new(70, 5))),
            ModelSample::without_usage(ModelResponse::final_text("done")),
        ]),
    };
    let policy = TokenContextPolicy::new(1_000, 100, 105).unwrap();
    let limits = AgentLimits::new(1, 1024 * 1024)
        .unwrap()
        .with_token_context(policy);
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("output")),
        limits,
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_auto_compactor(ReplacementCompactor, 900 * 1024)
    .unwrap()
    .with_thread_store(store)
    .unwrap();

    agent.run_turn("question").await.unwrap();

    let sources = agent
        .trace_records()
        .iter()
        .filter_map(|record| match record.event() {
            TraceEvent::ContextTokensMeasured { source, .. } => Some(*source),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sources,
        vec![
            ContextTokenSource::Estimated,
            ContextTokenSource::Hybrid,
            ContextTokenSource::Estimated,
        ]
    );
    let (_, _, history, _) = agent.into_components();
    assert!(matches!(
        history.entries().first(),
        Some(HistoryEntry::CompactionSummary(summary)) if summary == "replacement"
    ));
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn provider_usage_anchors_the_next_preflight_estimate() {
    let first = ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("provider-call-1"),
        "read_file",
        r#"{"path":"src/lib.rs","start_line":1,"end_line":1}"#,
    ));
    let model = UsageModel {
        samples: VecDeque::from([
            ModelSample::new(first, Some(TokenUsage::new(70, 5))),
            ModelSample::without_usage(ModelResponse::final_text("done")),
        ]),
    };
    let tool = ScriptedTool::respond_with(ToolResult::success("output"));
    let policy = TokenContextPolicy::new(1_000, 100, 500).unwrap();
    let limits = AgentLimits::new(1, 1024 * 1024)
        .unwrap()
        .with_token_context(policy);
    let identity = SessionIdentity::new("thread", "session").unwrap();
    let mut agent = Agent::with_tool_executor(model, tool, limits, identity);

    agent.run_turn("question").await.unwrap();

    let measurements = agent
        .trace_records()
        .iter()
        .filter_map(|record| match record.event() {
            TraceEvent::ContextTokensMeasured { tokens, source, .. } => Some((*tokens, *source)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        measurements,
        vec![
            (100, ContextTokenSource::Estimated),
            (110, ContextTokenSource::Hybrid),
        ]
    );
}
