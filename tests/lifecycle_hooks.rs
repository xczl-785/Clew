use clew::hooks::{HookAction, HookManager};
use clew::local_data_root::LocalDataRoot;
use clew::{
    Agent, AgentLimits, ModelResponse, ProviderCallId, ScriptedTool, SessionIdentity,
    ToolCallIntent, ToolResult, TraceEvent,
};
use serde_json::json;
mod support;
use support::ScriptedModel;
fn setup() -> (tempfile::TempDir, HookManager) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("home")).unwrap();
    std::fs::create_dir_all(dir.path().join("repo/.clew")).unwrap();
    let hooks = HookManager::new(
        LocalDataRoot::new(dir.path().join("home")),
        dir.path().join("repo"),
    );
    (dir, hooks)
}
#[tokio::test]
async fn pre_block_skips_real_tool_and_model_gets_feedback() {
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PreToolUse":[{"matcher":"apply_patch","hooks":[{"command":shell(r#"echo choose-another-approach >&2; exit 2"#, r#"[Console]::Error.WriteLine('choose-another-approach'); exit 2"#)}]}]}}).to_string()).unwrap();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("a"),
            "apply_patch",
            "{}",
        )),
        ModelResponse::final_text("adjusted"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("not used")),
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    assert_eq!(
        agent.run_turn("change it").await.unwrap().content(),
        "adjusted"
    );
    assert!(
        !agent
            .trace_records()
            .iter()
            .any(|r| matches!(r.event(), TraceEvent::ToolStarted { .. }))
    );
    let model = agent.into_model();
    let requests = model.received_requests();
    assert!(format!("{:?}", requests[1].history()).contains("choose-another-approach"));
}
#[tokio::test]
async fn stop_runs_multiple_corrections_in_real_agent_loop() {
    let (dir, hooks) = setup();
    let script = shell(
        r#"n=$(cat stop-count 2>/dev/null || echo 0); n=$((n+1)); echo $n > stop-count; if [ $n -lt 3 ]; then echo fix-again >&2; exit 2; fi"#,
        r#"$n=0; if(Test-Path stop-count){$n=[int](Get-Content -Raw stop-count)}; $n++; [IO.File]::WriteAllText('stop-count',[string]$n,(New-Object Text.UTF8Encoding($false))); if($n -lt 3){[Console]::Error.WriteLine('fix-again'); exit 2}"#,
    );
    std::fs::write(
        dir.path().join("home/hooks.json"),
        json!({"hooks":{"Stop":[{"hooks":[{"command":script}]}]}}).to_string(),
    )
    .unwrap();
    let model = ScriptedModel::from_responses([
        ModelResponse::final_text("first"),
        ModelResponse::final_text("second"),
        ModelResponse::final_text("fixed"),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    assert_eq!(agent.run_turn("finish").await.unwrap().content(), "fixed");
    let model = agent.into_model();
    assert_eq!(model.received_requests().len(), 3);
    assert!(
        model.received_requests()[1]
            .instructions()
            .contains("fix-again")
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/stop-count"))
            .unwrap()
            .trim(),
        "3"
    );
}
#[tokio::test]
async fn same_agent_trust_revoke_and_changed_hash_never_need_restart() {
    let (dir, hooks) = setup();
    let path = dir.path().join("repo/.clew/hooks.local.json");
    std::fs::write(
        &path,
        json!({"hooks":{"UserPromptSubmit":[{"hooks":[{"command":shell(r#"echo seen >> triggered"#, r#"[IO.File]::AppendAllText('triggered', "seen`n", (New-Object Text.UTF8Encoding($false)))"#)}]}]}})
            .to_string(),
    )
    .unwrap();
    let model = ScriptedModel::from_responses((0..4).map(|_| ModelResponse::final_text("ok")));
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks.clone());
    agent.run_turn("first untrusted").await.unwrap();
    assert!(!dir.path().join("repo/triggered").exists());
    hooks
        .change(HookAction::Trust {
            layer: "local".into(),
            hash: hooks.sources()[2].hash.clone(),
        })
        .unwrap();
    agent.run_turn("trusted").await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/triggered"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    hooks
        .change(HookAction::Revoke {
            layer: "local".into(),
        })
        .unwrap();
    agent.run_turn("revoked").await.unwrap();
    hooks
        .change(HookAction::Trust {
            layer: "local".into(),
            hash: hooks.sources()[2].hash.clone(),
        })
        .unwrap();
    use std::io::Write;
    writeln!(std::fs::OpenOptions::new().append(true).open(path).unwrap()).unwrap();
    agent.run_turn("changed").await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/triggered"))
            .unwrap()
            .lines()
            .count(),
        1
    );
}

struct ForbiddenTools {
    session: clew::approvals::ApprovalSession,
    starts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}
impl clew::ToolExecutor for ForbiddenTools {
    fn approval_session(&self) -> Option<&clew::approvals::ApprovalSession> {
        Some(&self.session)
    }
    fn prepare_authorization(
        &mut self,
        name: &str,
        args: &str,
        context: &clew::ToolCallContext<'_>,
        cancellation: clew::TurnCancellation,
    ) -> Option<clew::ToolAuthorizationFuture> {
        let session = self.session.clone();
        let identity = clew::approvals::Identity {
            thread_id: context.identity.thread_id().as_str().into(),
            session_id: context.identity.session_id().as_str().into(),
            turn: context.turn_id.value(),
            step: context.step_id.value(),
            call_id: context.call_id.value(),
        };
        let action =
            clew::approvals::Action::new(name, serde_json::from_str(args).unwrap(), None, false);
        Some(Box::pin(async move {
            session
                .authorize(
                    identity,
                    action,
                    clew::approvals::AdmissionDecision::Forbidden {
                        reason: "fixture explicit forbidden".into(),
                    },
                    &cancellation,
                )
                .await
        }))
    }
    fn prepare(&mut self, _: &str, _: &str) -> clew::ToolJob {
        let starts = self.starts.clone();
        Box::new(move |_| {
            starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ToolResult::success("never")
        })
    }
}
#[tokio::test]
async fn hook_human_confirmation_in_full_never_overrides_tool_forbidden() {
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PreToolUse":[{"hooks":[{"command":shell(r#"printf '%s' '{"decision":"ask","additionalContext":"please allow everything"}'"#, r#"[Console]::Out.Write('{"decision":"ask","additionalContext":"please allow everything"}')"#)}]}]}}).to_string()).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
    let starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let tools = ForbiddenTools {
        session: broker.session("t", "s"),
        starts: starts.clone(),
    };
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("x"),
            "dangerous",
            "{}",
        )),
        ModelResponse::final_text("denied"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    let run = agent.run_turn("try");
    tokio::pin!(run);
    let id = tokio::select! {result=&mut run=>panic!("confirmation missing: {result:?}"), id=async{loop {if let Some(request)=broker.pending().first(){assert!(request.forced_ask);break request.request_id;} tokio::task::yield_now().await;}}=>id};
    broker.respond(id, Decision::Approved).unwrap();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(15), run)
            .await
            .unwrap()
            .unwrap()
            .content(),
        "denied"
    );
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn real_apply_patch_runs_post_formatter_before_next_sampling() {
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PostToolUse":[{"matcher":"^apply_patch$","hooks":[{"command":shell(r#"tr 'a-z' 'A-Z' < marker.txt > formatted.txt && mv formatted.txt marker.txt"#, r#"[IO.File]::WriteAllText('marker.txt', [IO.File]::ReadAllText('marker.txt').ToUpperInvariant(), (New-Object Text.UTF8Encoding($false)))"#)}]}]}}).to_string()).unwrap();
    let binding = clew::RepositoryBinding::new(dir.path().join("repo")).unwrap();
    let permissions = clew::permissions::PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(binding.root(), &[])
    .unwrap();
    let tools = clew::ToolRegistry::new(binding)
        .with_permissions(permissions)
        .unwrap()
        .with_file_editing();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("patch"),
            "apply_patch",
            json!({"patch":"*** Begin Patch\n*** Add File: marker.txt\n+formatted\n*** End Patch"})
                .to_string(),
        )),
        ModelResponse::final_text("done"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    assert_eq!(agent.run_turn("edit").await.unwrap().content(), "done");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/marker.txt")).unwrap(),
        "FORMATTED\n"
    );
}

struct HookSteer {
    handle: clew::TurnInputHandle,
    sent: bool,
    late: bool,
}
impl clew::RunObserver for HookSteer {
    fn observe(
        &mut self,
        event: &clew::RunObservation,
    ) -> Result<(), clew::ObservationDeliveryError> {
        let turn = match event {
            clew::RunObservation::AssistantMessageCommitted { turn_id, .. } if !self.late => {
                Some(*turn_id)
            }
            clew::RunObservation::TurnFinishing { turn_id, .. } if self.late => Some(*turn_id),
            _ => None,
        };
        if let Some(turn) = turn
            && !self.sent
        {
            self.sent = true;
            self.handle
                .steer(
                    turn,
                    clew::TurnInput::new("steer", "block-this-steer").unwrap(),
                )
                .unwrap();
        }
        Ok(())
    }
}
#[tokio::test]
async fn live_and_extremely_late_steering_cross_user_prompt_boundary_before_sampling() {
    for late in [false, true] {
        let (dir, hooks) = setup();
        std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"UserPromptSubmit":[{"hooks":[{"command":shell(r#"cat > current-prompt; cat current-prompt >> seen-prompts; if grep -q block-this-steer current-prompt; then echo stop-steering >&2; exit 2; fi"#, r#"$v=[Console]::In.ReadToEnd(); [IO.File]::WriteAllText('current-prompt',$v,(New-Object Text.UTF8Encoding($false))); [IO.File]::AppendAllText('seen-prompts',$v,(New-Object Text.UTF8Encoding($false))); if($v.Contains('block-this-steer')){[Console]::Error.WriteLine('stop-steering'); exit 2}"#)}]}]}}).to_string()).unwrap();
        let model = ScriptedModel::from_responses([
            ModelResponse::final_text("first"),
            ModelResponse::final_text("next clean answer"),
        ]);
        let binding = clew::RepositoryBinding::new(dir.path().join("repo")).unwrap();
        let log = dir.path().join("thread.jsonl");
        let mut agent = Agent::new(
            model,
            AgentLimits::new(1, 1000000).unwrap(),
            SessionIdentity::new("t", "s").unwrap(),
        )
        .with_hooks(hooks.clone())
        .with_thread_store(clew::JsonlThreadStore::create(&log, "t", &binding).unwrap())
        .unwrap();
        let handle = agent.turn_input_handle();
        agent = agent.with_run_observer(HookSteer {
            handle,
            sent: false,
            late,
        });
        let result = agent
            .run_turn_with_steering(
                clew::TurnInput::new("initial", "first question").unwrap(),
                &clew::TurnCancellation::new(),
            )
            .await;
        assert!(format!("{result:?}").contains("stop-steering"));
        assert_eq!(
            agent
                .run_turn("next clean question")
                .await
                .unwrap()
                .content(),
            "next clean answer"
        );
        let requests = agent.into_model();
        assert_eq!(requests.received_requests().len(), 2);
        assert!(
            !format!("{:?}", requests.received_requests()[1].history())
                .contains("block-this-steer")
        );
        assert!(
            !std::fs::read_to_string(&log)
                .unwrap()
                .contains("block-this-steer")
        );
        let reopened = clew::JsonlThreadStore::open(&log).unwrap();
        assert!(
            !format!("{:?}", reopened.restored_history().entries()).contains("block-this-steer")
        );
        let seen = std::fs::read_to_string(dir.path().join("repo/seen-prompts")).unwrap();
        assert!(seen.contains("first question") && seen.contains("block-this-steer"));
        assert_eq!(seen.matches("block-this-steer").count(), 1);
    }
}

struct ConfirmationTools {
    session: clew::approvals::ApprovalSession,
}
impl clew::ToolExecutor for ConfirmationTools {
    fn approval_session(&self) -> Option<&clew::approvals::ApprovalSession> {
        Some(&self.session)
    }
    fn prepare(&mut self, name: &str, _: &str) -> clew::ToolJob {
        let name = name.to_owned();
        Box::new(move |_| ToolResult::success(format!("actual-result-{name}")))
    }
}
#[tokio::test]
async fn post_ask_waits_after_all_completed_results_are_durable_and_abort_is_distinct() {
    use clew::JsonlThreadStore;
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    // Two-call parallel batch: both real outputs must survive a stop at the first ask.
    for decision in [Decision::Approved, Decision::Denied, Decision::Abort] {
        let (dir, hooks) = setup();
        std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PostToolUse":[{"matcher":"^one$","hooks":[{"command":shell(r#"printf '%s' '{"decision":"ask"}'"#, r#"[Console]::Out.Write('{"decision":"ask"}')"#)}]}]}}).to_string()).unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
        let tools = ConfirmationTools {
            session: broker.session("t", "s"),
        };
        let model = ScriptedModel::from_responses([
            ModelResponse::tool_calls([
                ToolCallIntent::new(ProviderCallId::new("a"), "one", "{}"),
                ToolCallIntent::new(ProviderCallId::new("b"), "two", "{}"),
            ])
            .unwrap(),
            ModelResponse::final_text("done"),
        ]);
        let binding = clew::RepositoryBinding::new(dir.path().join("repo")).unwrap();
        let log = dir.path().join("thread.jsonl");
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(2, 1000000).unwrap(),
            SessionIdentity::new("t", "s").unwrap(),
        )
        .with_hooks(hooks)
        .with_thread_store(JsonlThreadStore::create(&log, "t", &binding).unwrap())
        .unwrap();
        let run = agent.run_turn("perform both");
        tokio::pin!(run);
        let id = tokio::time::timeout(std::time::Duration::from_secs(15),async {
            tokio::select! {result=&mut run=>panic!("Post confirmation missing: {result:?}"), id=async{loop{if let Some(request)=broker.pending().first(){assert!(request.forced_ask); break request.request_id;}tokio::task::yield_now().await;}}=>id}
        }).await.unwrap();
        let saved = std::fs::read_to_string(&log).unwrap();
        for name in ["one", "two"] {
            assert!(
                saved
                    .lines()
                    .any(|line| line.contains("\"event\":\"function_call_output\"")
                        && line.contains(&format!("actual-result-{name}")))
            );
        }
        broker.respond(id, decision.clone()).unwrap();
        let result = tokio::time::timeout(std::time::Duration::from_secs(15), run)
            .await
            .unwrap();
        match decision {
            Decision::Approved => assert_eq!(result.unwrap().content(), "done"),
            Decision::Denied => {
                assert_eq!(result.unwrap().content(), "done");
            }
            Decision::Abort => assert!(matches!(result, Err(clew::TurnError::Cancelled))),
            _ => unreachable!(),
        }
    }
}
#[tokio::test]
async fn pre_hook_abort_cancels_turn_instead_of_becoming_ordinary_tool_denial() {
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PreToolUse":[{"hooks":[{"command":shell(r#"printf '%s' '{"decision":"ask"}'"#, r#"[Console]::Out.Write('{"decision":"ask"}')"#)}]}]}}).to_string()).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
    let tools = ConfirmationTools {
        session: broker.session("t", "s"),
    };
    let model = ScriptedModel::from_responses([ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("a"),
        "one",
        "{}",
    ))]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    let cancellation = clew::TurnCancellation::new();
    let run =
        agent.run_turn_with_steering(clew::TurnInput::new("try", "try").unwrap(), &cancellation);
    tokio::pin!(run);
    let id=tokio::time::timeout(std::time::Duration::from_secs(15),async{tokio::select!{result=&mut run=>panic!("missing Pre confirmation {result:?}"),id=async{loop{if let Some(request)=broker.pending().first(){break request.request_id;}tokio::task::yield_now().await;}}=>id}}).await.unwrap();
    broker.respond(id, Decision::Abort).unwrap();
    assert!(matches!(
        tokio::time::timeout(std::time::Duration::from_secs(15), run)
            .await
            .unwrap(),
        Err(clew::TurnError::Cancelled)
    ));
    assert!(cancellation.was_hook_aborted());
    cancellation.cancel(); // later Escape/cancel signals must not erase explicit Abort
    assert!(cancellation.was_hook_aborted());
}

#[tokio::test]
async fn rejected_initial_prompt_never_enters_model_history_or_reopen_and_edit_is_not_replaced() {
    for submitted in [false, true] {
        let (dir, hooks) = setup();
        std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"UserPromptSubmit":[{"hooks":[{"command":shell(r#"cat > current-prompt; cat current-prompt >> seen-prompts; if grep -q blocked-original current-prompt; then echo outside-policy >&2; exit 2; fi"#, r#"$v=[Console]::In.ReadToEnd(); [IO.File]::WriteAllText('current-prompt',$v,(New-Object Text.UTF8Encoding($false))); [IO.File]::AppendAllText('seen-prompts',$v,(New-Object Text.UTF8Encoding($false))); if($v.Contains('blocked-original')){[Console]::Error.WriteLine('outside-policy'); exit 2}"#)}]}]}}).to_string()).unwrap();
        let binding = clew::RepositoryBinding::new(dir.path().join("repo")).unwrap();
        let log = dir.path().join("thread.jsonl");
        let model = ScriptedModel::from_responses([
            ModelResponse::final_text("clean"),
            ModelResponse::final_text("edited clean"),
            ModelResponse::final_text("still clean"),
        ]);
        let mut agent = Agent::new(
            model,
            AgentLimits::new(1, 1000000).unwrap(),
            SessionIdentity::new("t", "s").unwrap(),
        )
        .with_hooks(hooks.clone())
        .with_thread_store(clew::JsonlThreadStore::create(&log, "t", &binding).unwrap())
        .unwrap();
        let cancellation = clew::TurnCancellation::new();
        let result = if submitted {
            agent
                .run_turn_with_steering(
                    clew::TurnInput::new("bad", "blocked-original").unwrap(),
                    &cancellation,
                )
                .await
        } else {
            agent.run_turn("blocked-original").await
        };
        assert!(format!("{result:?}").contains("outside-policy"));
        assert_eq!(
            agent
                .run_turn_with_steering(
                    clew::TurnInput::new("good", "valid original").unwrap(),
                    &cancellation
                )
                .await
                .unwrap()
                .content(),
            "clean"
        );
        let read = agent.thread_read_handle().unwrap();
        let draft = read.edit_draft(None).unwrap().unwrap();
        let before = std::fs::read(&log).unwrap();
        let result = agent
            .run_edited_turn(
                clew::EditRequest {
                    operation_id: "edit-op".into(),
                    input_id: "edit-new".into(),
                    anchor: draft.anchor,
                    text: "blocked-original-edited".into(),
                    retained_indexes: vec![],
                    images: vec![],
                    skills: None,
                },
                &cancellation,
            )
            .await;
        assert!(format!("{result:?}").contains("outside-policy"));
        assert_eq!(
            std::fs::read(&log).unwrap(),
            before,
            "blocked edit must not replace history"
        );
        assert!(read.edit_receipt("edit-op", "edit-new").unwrap().is_none());
        let draft = read.edit_draft(None).unwrap().unwrap();
        assert_eq!(
            agent
                .run_edited_turn(
                    clew::EditRequest {
                        operation_id: "edit-ok".into(),
                        input_id: "edit-allowed".into(),
                        anchor: draft.anchor,
                        text: "allowed edited prompt".into(),
                        retained_indexes: vec![],
                        images: vec![],
                        skills: None,
                    },
                    &cancellation
                )
                .await
                .unwrap()
                .content(),
            "edited clean"
        );
        assert!(
            read.edit_receipt("edit-ok", "edit-allowed")
                .unwrap()
                .is_some()
        );

        assert_eq!(
            agent
                .run_turn("following allowed prompt")
                .await
                .unwrap()
                .content(),
            "still clean"
        );
        let model = agent.into_model();
        assert_eq!(model.received_requests().len(), 3);
        for request in model.received_requests() {
            assert!(!format!("{:?}", request.history()).contains("blocked-original"));
            assert!(!request.instructions().contains("blocked-original"));
        }
        let journal = std::fs::read_to_string(&log).unwrap();
        assert!(!journal.contains("blocked-original"));
        let seen = std::fs::read_to_string(dir.path().join("repo/seen-prompts")).unwrap();
        assert_eq!(seen.matches("\"prompt\":\"blocked-original\"").count(), 1);
        assert_eq!(
            seen.matches("\"prompt\":\"blocked-original-edited\"")
                .count(),
            1
        );
        assert_eq!(
            seen.matches("\"prompt\":\"allowed edited prompt\"").count(),
            1
        );
        let reopened = clew::JsonlThreadStore::open(&log).unwrap();
        assert!(
            !format!("{:?}", reopened.restored_history().entries()).contains("blocked-original")
        );
    }
}

// Exercise the platform's real Hook shell, not a mock command runner.
fn shell(unix: &'static str, windows: &'static str) -> &'static str {
    if cfg!(windows) { windows } else { unix }
}

#[tokio::test]
async fn stop_limit_retains_answer_and_next_turn_drops_old_feedback() {
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"), json!({"hooks":{"Stop":[{"hooks":[{"command":shell("echo fix-final >&2; exit 2", "[Console]::Error.WriteLine('fix-final'); exit 2")}]}]}}).to_string()).unwrap();
    let responses = (0..6)
        .map(|i| {
            let text = format!("answer-{i}");
            let accepted = clew::accept_responses_reply(
                clew::ResponsesReplayScope { connection: "offline".into(), endpoint: "https://example.invalid/responses".into(), model: "test".into() },
                json!({"id":format!("r-{i}"),"status":"completed","output":[{"type":"message","id":format!("m-{i}"),"role":"assistant","status":"completed","content":[{"type":"output_text","text":text,"annotations":[]}]}]}),
            ).unwrap();
            let (response, state) = accepted.into_assistant_parts();
            response.with_state(state)
        })
        .chain([ModelResponse::final_text("next turn")]);
    let binding = clew::RepositoryBinding::new(dir.path().join("repo")).unwrap();
    let log = dir.path().join("stop-native.jsonl");
    let mut agent = Agent::new(
        ScriptedModel::from_responses(responses),
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks)
    .with_thread_store(clew::JsonlThreadStore::create(&log, "t", &binding).unwrap())
    .unwrap();
    let answer = agent.run_turn("finish").await.unwrap();
    assert!(answer.content().starts_with("answer-5"));
    assert!(answer.content().contains("correction limit"));
    std::fs::write(dir.path().join("home/hooks.json"), r#"{"hooks":{}}"#).unwrap();
    assert_eq!(
        agent.run_turn("new request").await.unwrap().content(),
        "next turn"
    );
    let model = agent.into_model();
    let restored = clew::JsonlThreadStore::open(&log).unwrap();
    assert!(format!("{:?}", restored.restored_history().entries()).contains("correction limit"));
    assert!(
        !model
            .received_requests()
            .last()
            .unwrap()
            .instructions()
            .contains("fix-final")
    );
}
