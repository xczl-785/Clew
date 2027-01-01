use clew::{
    Agent, AgentLimits, DownshiftSource, HistoryEntry, JsonlThreadStore, Model, ModelCompactor,
    ModelError, ModelErrorKind, ModelRequest, ModelResponse, ModelSample, PreparedTurn,
    ProviderCallId, RepositoryBinding, ScriptedTool, SessionIdentity, TokenContextPolicy,
    TokenUsage, ToolCallIntent, ToolResult, TurnError,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

const INITIAL: &str = "old input";
const NEXT: &str = "incoming input, verbatim";
const RECEIPT: &str = "prior tool receipt";
const OLD_SUMMARY: &str = "recovered state";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    OldNormal,
    OldSummary,
    Target,
    UserManual,
    UserRecovery,
}
#[derive(Clone, Copy)]
enum Summary {
    Valid,
    Oversized,
    Unavailable,
    Pending,
}
#[derive(Clone)]
struct WindowModel {
    role: Role,
    upstream: Arc<Mutex<Vec<(Role, ModelRequest)>>>,
    summary: Summary,
    borderline: bool,
}
impl Model for WindowModel {
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        if self.role == Role::Target && self.borderline
            && request.history().iter().any(|entry| matches!(entry, HistoryEntry::AssistantMessage(text) if text.starts_with("prior facts")))
        {
            return Some(if request.history().iter().any(|entry| matches!(entry, HistoryEntry::UserMessage(text) if text == NEXT)) { 2_100 } else { 2_000 });
        }
        Some(request.encoded_size_bytes().div_ceil(4) as u64)
    }
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.sample_with_usage(request)
            .await
            .map(|sample| sample.into_parts().0)
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        self.upstream
            .lock()
            .unwrap()
            .push((self.role, request.clone()));
        let reply = match self.role {
            Role::OldNormal
                if !request
                    .history()
                    .iter()
                    .any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_))) =>
            {
                ModelResponse::tool_calls([1, 2].map(|id| {
                    ToolCallIntent::new(
                        ProviderCallId::new(format!("fixture-{id}")),
                        "read_file",
                        r#"{"path":"fixture.txt"}"#,
                    )
                }))
                .unwrap()
            }
            Role::OldNormal => ModelResponse::final_text("prior facts ".repeat(4000)),
            Role::Target => ModelResponse::final_text("target continued"),
            Role::UserManual => ModelResponse::final_text("explicit compact summary"),
            Role::UserRecovery => {
                return Ok(ModelSample::without_usage(ModelResponse::final_text(
                    "wider model continued",
                )));
            }
            Role::OldSummary => match self.summary {
                Summary::Valid => ModelResponse::final_text(OLD_SUMMARY),
                Summary::Oversized => ModelResponse::final_text("cannot fit ".repeat(4000)),
                Summary::Unavailable => {
                    return Err(ModelError::transient(
                        ModelErrorKind::Unavailable,
                        "synthetic outage",
                    ));
                }
                Summary::Pending => return std::future::pending().await,
            },
        };
        Ok(ModelSample::new(reply, Some(TokenUsage::new(11, 3))))
    }
}
fn limits(capacity: u64) -> AgentLimits {
    AgentLimits::new(2, 1024 * 1024)
        .unwrap()
        .with_token_context(TokenContextPolicy::new(capacity + 128, 128, capacity * 4 / 5).unwrap())
}
fn usage(service: &str) -> clew::usage::UsageModelIdentity {
    clew::usage::UsageModelIdentity {
        service: service.into(),
        model: format!("{service}-model"),
    }
}

async fn fixture(
    reopen: bool,
    summary: Summary,
    source_capacity: Option<u64>,
    target_capacity: u64,
    cancel: bool,
    queue_collaboration: bool,
    borderline: bool,
) {
    let collab = clew::collaboration_input::CollaborationMessage {
        id: "edge-original".into(),
        source: clew::collaboration_input::CollaborationSource {
            thread_id: "child".into(),
            session_id: "child-session".into(),
            turn_id: None,
        },
        kind: clew::collaboration_input::CollaborationKind::Message,
        content: "same text as an original human input".into(),
        trigger_ids: vec![],
    };
    let initial = if queue_collaboration {
        collab.model_content()
    } else {
        INITIAL.to_owned()
    };
    let directory = tempfile::tempdir().unwrap();
    let repository = directory.path().join("project");
    std::fs::create_dir(&repository).unwrap();
    let binding = RepositoryBinding::new(repository).unwrap();
    let path = directory.path().join("thread.jsonl");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let model = |role| WindowModel {
        role,
        upstream: calls.clone(),
        summary,
        borderline,
    };
    let mut starts = 0;
    let prior_identity = |service: &str, input_capacity| clew::SampledModelContext {
        model: clew::subagent_catalog::SavedModelIdentity {
            profile_name: service.into(),
            service_id: service.into(),
            model: format!("{service}-model"),
            protocol: clew::ModelProtocol::ChatCompletions,
            reasoning: clew::ReasoningPolicy::ServiceDefault,
        },
        input_capacity,
    };
    let old_summary = model(Role::OldSummary);
    let resolve = move |previous: &clew::SampledModelContext, _| {
        assert_eq!(previous, &prior_identity("old", 32_768));
        source_capacity.map(|input_capacity| DownshiftSource {
            model: old_summary.clone(),
            identity: usage("old"),
            input_capacity,
            deadline: Duration::from_secs(10),
        })
    };
    let target = model(Role::Target);
    let mut agent = Agent::with_tool_executor(
        model(Role::OldNormal),
        ScriptedTool::from_results((0..2).map(|_| ToolResult::success(RECEIPT))),
        limits(32_768),
        SessionIdentity::new("downshift", "original").unwrap(),
    )
    .with_auto_compactor(ModelCompactor::new(model(Role::OldNormal)), 900_000)
    .unwrap()
    .with_usage_model_identity(usage("old"))
    .with_turn_preparation(move |_| {
        starts += 1;
        Ok((starts == 2).then(|| PreparedTurn {
            notice: None,
            model: target.clone(),
            compactor: ModelCompactor::new(target.clone()),
            limits: limits(target_capacity),
            model_request_timing: None,
            usage_model_identity: Some(usage("target")),
        }))
    })
    .with_thread_store(JsonlThreadStore::create(&path, "downshift", &binding).unwrap())
    .unwrap();
    let switched = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let current = switched.clone();
    agent = agent.with_downshift_source(
        move || {
            if current.load(std::sync::atomic::Ordering::SeqCst) {
                prior_identity("target", target_capacity)
            } else {
                prior_identity("old", 32_768)
            }
        },
        resolve.clone(),
    );
    agent.run_turn(&initial).await.unwrap();
    switched.store(true, std::sync::atomic::Ordering::SeqCst);
    if reopen {
        drop(agent);
        agent = Agent::with_tool_executor(
            model(Role::Target),
            ScriptedTool::from_results([]),
            limits(target_capacity),
            SessionIdentity::new("downshift", "reopened").unwrap(),
        )
        .with_auto_compactor(ModelCompactor::new(model(Role::Target)), 900_000)
        .unwrap()
        .with_usage_model_identity(usage("target"))
        .with_downshift_source(move || prior_identity("target", target_capacity), resolve)
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
    }
    if queue_collaboration {
        let inbox = clew::collaboration_input::CollaborationInbox::default();
        inbox.send(collab.clone()).unwrap();
        agent = agent.with_collaboration_inbox(inbox);
    }

    let cancellation = clew::TurnCancellation::new();
    if cancel {
        let c = cancellation.clone();
        let calls = calls.clone();
        tokio::spawn(async move {
            while calls.lock().unwrap().len() < 3 {
                tokio::task::yield_now().await;
            }
            c.cancel();
        });
    }
    let answer = agent.run_turn_with_cancellation(NEXT, &cancellation).await;
    let (_, tools, _, _) = agent.into_components();
    assert_eq!(
        tools.received_invocations().len(),
        if reopen { 0 } else { 2 }
    );
    let observed = calls.lock().unwrap();
    let over = target_capacity == 2_048;
    let attempted = over && source_capacity == Some(32_768);
    let compacted = attempted && matches!(summary, Summary::Valid) && !cancel;
    let succeeded = !over || compacted;
    assert_eq!(answer.is_ok(), succeeded, "{answer:?}");
    if cancel {
        assert!(matches!(answer, Err(TurnError::Cancelled)));
    }
    let old: Vec<_> = observed
        .iter()
        .filter(|(role, _)| *role == Role::OldSummary)
        .collect();
    assert_eq!(old.len(), usize::from(attempted));
    if let Some((_, request)) = old.first() {
        if borderline {
            let target = model(Role::Target);
            let old_history = request.history()[..request.history().len() - 1].to_vec();
            let mut with_input = old_history.clone();
            with_input.push(HistoryEntry::UserMessage(NEXT.to_owned()));
            assert_eq!(
                target.estimate_request_tokens(&ModelRequest::new(
                    String::new(),
                    old_history,
                    vec![]
                )),
                Some(2_000)
            );
            assert_eq!(
                target.estimate_request_tokens(&ModelRequest::new(
                    String::new(),
                    with_input,
                    vec![]
                )),
                Some(2_100)
            );
        }
        assert!(request.tools().is_empty());
        assert!(
            request
                .history()
                .iter()
                .any(|e| matches!(e, HistoryEntry::UserMessage(text) if text == &initial))
        );
        if queue_collaboration {
            assert_eq!(
                request
                    .history()
                    .iter()
                    .filter(|e| matches!(e, HistoryEntry::UserMessage(text) if text == &initial))
                    .count(),
                1
            );
        }
        assert!(
            !request
                .history()
                .iter()
                .any(|e| matches!(e, HistoryEntry::UserMessage(text) if text == NEXT))
        );
        assert_eq!(
            request
                .history()
                .iter()
                .filter(|e| matches!(e, HistoryEntry::FunctionCallOutput(_)))
                .count(),
            2
        );
    }
    let target: Vec<_> = observed
        .iter()
        .filter(|(role, _)| *role == Role::Target)
        .collect();
    assert_eq!(target.len(), usize::from(succeeded));
    if let Some((_, request)) = target.first() {
        assert_eq!(
            request
                .history()
                .iter()
                .filter(|e| matches!(e, HistoryEntry::UserMessage(text) if text == NEXT))
                .count(),
            1
        );
        if queue_collaboration {
            assert_eq!(
                request
                    .history()
                    .iter()
                    .filter(
                        |e| matches!(e, HistoryEntry::Collaboration(message) if message == &collab)
                    )
                    .count(),
                1
            );
        }
        if compacted {
            assert!(request.history().iter().any(
                |e| matches!(e, HistoryEntry::CompactionSummary(text) if text == OLD_SUMMARY)
            ));
        }
    }
    let records: Vec<serde_json::Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let incoming: Vec<_> = records.iter().filter(|r| r["content"] == NEXT).collect();
    assert_eq!(incoming.len(), 1);
    let scoped: Vec<_> = records
        .iter()
        .filter(|r| {
            r["session_id"] == incoming[0]["session_id"] && r["turn_id"] == incoming[0]["turn_id"]
        })
        .collect();
    assert_eq!(
        scoped
            .iter()
            .filter(|r| r["event"] == "turn_started")
            .count(),
        1
    );
    assert_eq!(
        scoped
            .iter()
            .filter(|r| r["event"] == "model_usage_recorded")
            .count(),
        usize::from(succeeded)
    );
    let metered = attempted && matches!(summary, Summary::Valid | Summary::Oversized) && !cancel;
    assert_eq!(
        scoped
            .iter()
            .filter(|r| r["event"] == "downshift_usage_recorded"
                && r["sample"]["model"]["service"] == "old"
                && r["step_id"].is_null())
            .count(),
        usize::from(metered)
    );
    if metered {
        let receipt = scoped
            .iter()
            .find(|r| r["event"] == "downshift_usage_recorded")
            .unwrap();
        let context = &receipt["context"];
        assert_eq!(context["purpose"], "downshift");
        assert_eq!(context["attempt"], 1);
        assert!(context["auto_threshold_input_tokens"].is_number());
        assert!(
            context["compactor_capacity_input_tokens"].as_u64().unwrap()
                > context["capacity_input_tokens"].as_u64().unwrap()
        );
        if succeeded {
            let checkpoint = records
                .iter()
                .find(|r| r["model_context"] == "pre_sampling_downshift")
                .unwrap();
            let normal = scoped
                .iter()
                .find(|r| r["event"] == "model_usage_recorded")
                .unwrap();
            assert_eq!(
                checkpoint["compacted_through_sequence"],
                receipt["sequence"]
            );
            assert_eq!(
                normal["after_compaction"]["checkpoint_sequence"],
                checkpoint["sequence"]
            );
            assert_ne!(
                normal["sample"]["model"]["service"],
                receipt["sample"]["model"]["service"]
            );
        }
    }
    assert_eq!(
        records
            .iter()
            .filter(|r| r["model_context"] == "pre_sampling_downshift")
            .count(),
        usize::from(compacted)
    );
    assert_eq!(
        records.iter().filter(|r| r["content"] == RECEIPT).count(),
        2
    );
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(
        reopened
            .restored_history()
            .entries()
            .iter()
            .filter(|e| matches!(e, HistoryEntry::UserMessage(text) if text == NEXT))
            .count(),
        1
    );
    assert_eq!(
        reopened.usage_snapshot().requests,
        2 + u64::from(succeeded) + u64::from(metered)
    );
    drop(observed);
    drop(reopened);
    if matches!(summary, Summary::Unavailable) {
        let mut recovery = Agent::new(
            model(Role::UserRecovery),
            limits(32_768),
            SessionIdentity::new("downshift", "user-selected-recovery").unwrap(),
        )
        .with_auto_compactor(ModelCompactor::new(model(Role::UserManual)), 900_000)
        .unwrap()
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
        recovery
            .run_turn("user selected a model that fits")
            .await
            .unwrap();
        let observed = calls.lock().unwrap();
        assert_eq!(
            observed
                .iter()
                .filter(|(role, _)| *role == Role::OldSummary)
                .count(),
            1
        );
        let (role, request) = observed.last().unwrap();
        assert_eq!(*role, Role::UserRecovery);
        assert_eq!(
            request
                .history()
                .iter()
                .filter(|e| matches!(e, HistoryEntry::UserMessage(text) if text == NEXT))
                .count(),
            1
        );
        assert_eq!(
            std::fs::read_to_string(&path)
                .unwrap()
                .matches(NEXT)
                .count(),
            1
        );
        drop(observed);
        recovery
            .run_compaction(&clew::TurnCancellation::new())
            .await
            .unwrap();
        drop(recovery);
        // Manual compaction uses the selected wider context. A valid checkpoint
        // doesn't promise its retained history will fit an arbitrary future model.
        let requests_after_manual_compact = calls.lock().unwrap().len();
        let mut too_small = Agent::new(
            model(Role::Target),
            limits(2_048),
            SessionIdentity::new("downshift", "user-chose-too-small").unwrap(),
        )
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
        assert!(matches!(
            too_small.run_turn("continue after my manual compact").await,
            Err(TurnError::ContextTokenLimitExceeded { limit_tokens: 2_048, actual_tokens })
                if actual_tokens > 2_048
        ));
        assert_eq!(calls.lock().unwrap().len(), requests_after_manual_compact);
        drop(too_small);

        let mut small = Agent::new(
            model(Role::Target),
            limits(16_384),
            SessionIdentity::new("downshift", "user-resumed-smaller").unwrap(),
        )
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
        small
            .run_turn("continue with a model that fits")
            .await
            .unwrap();
        let observed = calls.lock().unwrap();
        assert_eq!(
            observed
                .iter()
                .filter(|(role, _)| *role == Role::OldSummary)
                .count(),
            1
        );
        assert_eq!(
            observed
                .iter()
                .filter(|(role, _)| *role == Role::UserManual)
                .count(),
            1
        );
        assert_eq!(observed.len(), requests_after_manual_compact + 1);
        let (role, request) = observed.last().unwrap();
        assert_eq!(*role, Role::Target);
        assert!(request.history().iter().any(|entry| matches!(entry, HistoryEntry::CompactionSummary(summary) if summary=="explicit compact summary")));
        assert_eq!(
            request
                .history()
                .iter()
                .filter(|entry| matches!(entry, HistoryEntry::UserMessage(text) if text == NEXT))
                .count(),
            1
        );
        assert_eq!(
            std::fs::read_to_string(&path)
                .unwrap()
                .matches(RECEIPT)
                .count(),
            2,
            "the two original tool receipts remain once each in the durable facts"
        );
    }
}

#[tokio::test]
async fn downshift_continues_once_with_original_input_in_live_and_reopened_thread() {
    for reopen in [false, true] {
        fixture(
            reopen,
            Summary::Valid,
            Some(32_768),
            2_048,
            false,
            false,
            false,
        )
        .await;
    }
}

#[tokio::test]
async fn failure_or_cancel_does_not_checkpoint_or_retry_previous_model() {
    fixture(
        false,
        Summary::Unavailable,
        Some(32_768),
        2_048,
        false,
        false,
        false,
    )
    .await;
    fixture(
        true,
        Summary::Oversized,
        Some(32_768),
        2_048,
        false,
        false,
        false,
    )
    .await;
    fixture(
        false,
        Summary::Pending,
        Some(32_768),
        2_048,
        true,
        false,
        false,
    )
    .await;
}

#[tokio::test]
async fn no_old_request_for_missing_source_or_unneeded_summary() {
    fixture(false, Summary::Valid, None, 2_048, false, false, false).await;
    fixture(
        true,
        Summary::Valid,
        Some(32_768),
        24_000,
        false,
        false,
        false,
    )
    .await;
}

#[tokio::test]
async fn pending_collaboration_identity_does_not_remove_a_same_text_historical_input() {
    fixture(
        false,
        Summary::Valid,
        Some(32_768),
        2_048,
        false,
        true,
        false,
    )
    .await;
}

#[tokio::test]
async fn ordinary_request_crosses_window_only_when_current_input_is_included() {
    fixture(
        false,
        Summary::Valid,
        Some(32_768),
        2_048,
        false,
        false,
        true,
    )
    .await;
}
