use clew::local_data_root::LocalDataRoot;
use clew::verification::{DiffReviewer, ReviewDecision, Verification};
use clew::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, ScriptedTool,
    SessionIdentity, ToolResult, TurnCancellation,
};
use futures::future::BoxFuture;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

struct EditingModel {
    root: PathBuf,
    samples: Arc<AtomicUsize>,
    change: bool,
    pending_edit: bool,
}
impl Model for EditingModel {
    async fn sample(&mut self, r: ModelRequest) -> Result<ModelResponse, ModelError> {
        let n = self.samples.load(Ordering::SeqCst);
        if self.change && self.pending_edit {
            self.pending_edit = false;
            let patch = if self.root.join("changed.txt").exists() {
                format!(
                    "*** Begin Patch\n*** Update File: changed.txt\n@@\n-revision {}\n+revision {}\n*** End Patch",
                    n.saturating_sub(1),
                    n
                )
            } else {
                format!("*** Begin Patch\n*** Add File: changed.txt\n+revision {n}\n*** End Patch")
            };
            return Ok(ModelResponse::tool_call(clew::ToolCallIntent::new(
                clew::ProviderCallId::new(format!("edit-{n}")),
                "apply_patch",
                json!({"patch":patch}).to_string(),
            )));
        }
        self.pending_edit = true;
        self.samples.fetch_add(1, Ordering::SeqCst);
        if n > 0 {
            assert!(r.instructions().contains("verification"));
        }

        let accepted = clew::accept_responses_reply(
            clew::ResponsesReplayScope {
                connection: "offline".into(),
                endpoint: "https://example.invalid/responses".into(),
                model: "test".into(),
            },
            json!({"id":format!("r-{n}"),"status":"completed","output":[{"type":"message","id":format!("m-{n}"),"role":"assistant","status":"completed","content":[{"type":"output_text","text":"candidate delivery","annotations":[]}]}]}),
        ).unwrap();
        let (response, state) = accepted.into_assistant_parts();
        Ok(response.with_state(state))
    }
}

struct FixtureTools {
    root: PathBuf,
    checks: ScriptedTool,
}
impl FixtureTools {
    fn new(root: PathBuf, results: impl IntoIterator<Item = ToolResult>) -> Self {
        Self {
            root,
            checks: ScriptedTool::from_results(results),
        }
    }
}
impl clew::ToolExecutor for FixtureTools {
    fn prepare(&mut self, name: &str, args: &str) -> clew::ToolJob {
        if name == "apply_patch" {
            let p: serde_json::Value = serde_json::from_str(args).unwrap();
            let text = p["patch"]
                .as_str()
                .unwrap()
                .lines()
                .filter_map(|l| l.strip_prefix('+'))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            let root = self.root.clone();
            return Box::new(move |_| {
                std::fs::write(root.join("changed.txt"), text).unwrap();
                ToolResult::success("edited")
            });
        }
        self.checks.prepare(name, args)
    }
}

struct Reviewer {
    calls: Arc<AtomicUsize>,
    block_first: bool,
}
impl DiffReviewer for Reviewer {
    fn review<'a>(
        &'a self,
        goal: &'a str,
        diff: &'a str,
        _: &'a TurnCancellation,
    ) -> BoxFuture<'a, Result<ReviewDecision, String>> {
        Box::pin(async move {
            assert_eq!(goal, "fix original requirement");
            assert!(diff.contains("changed.txt"));
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(if self.block_first && n == 0 {
                ReviewDecision::BlockingDefect {
                    reason: "omitted required behavior".into(),
                }
            } else {
                ReviewDecision::NonBlockingNote {
                    reason: "optional naming preference".into(),
                }
            })
        })
    }
}
fn setup(
    enabled: bool,
    commands: bool,
    change: bool,
    review: bool,
) -> (
    tempfile::TempDir,
    Verification,
    EditingModel,
    clew::rewind::TurnCheckpoint,
    Arc<AtomicUsize>,
    SessionIdentity,
) {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    let home = d.path().join("home");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    assert!(
        std::process::Command::new("git")
            .arg("init")
            .arg(&repo)
            .output()
            .unwrap()
            .status
            .success()
    );
    std::fs::write(home.join("verify.json"),json!({"enabled":enabled,"commands":if commands {vec![json!({"command":"fixture-check"})]}else{vec![]},"review":review}).to_string()).unwrap();
    let unique = d.path().to_string_lossy().to_string();
    let identity = SessionIdentity::new(unique.clone(), "fixture").unwrap();
    let checkpoint = clew::rewind::TurnCheckpoint::begin(
        &home.join("thread.jsonl"),
        &repo,
        &unique,
        "fixture",
        1,
    )
    .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let model = EditingModel {
        root: repo.clone(),
        samples: calls.clone(),
        change,
        pending_edit: true,
    };
    (
        d,
        Verification::new(LocalDataRoot::new(home), repo, unique),
        model,
        checkpoint,
        calls,
        identity,
    )
}
fn result(exit: i32) -> ToolResult {
    ToolResult::success(json!({"exit_code":exit,"stdout":"fixture detail"}).to_string())
}
#[tokio::test]
async fn disabled_and_read_only_turns_never_run_commands_or_review() {
    for (enabled, change) in [(false, true), (true, false)] {
        let (_d, v, m, _cp, calls, id) = setup(enabled, true, change, true);
        let reviews = Arc::new(AtomicUsize::new(0));
        let v = v.with_reviewer(Arc::new(Reviewer {
            calls: reviews.clone(),
            block_first: false,
        }));
        let mut agent = Agent::with_tool_executor(
            m,
            FixtureTools::new(v.workspace().to_path_buf(), []),
            AgentLimits::new(1, 1000000).unwrap(),
            id,
        )
        .with_verification(v);
        assert_eq!(
            agent
                .run_turn("fix original requirement")
                .await
                .unwrap()
                .content(),
            "candidate delivery"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(reviews.load(Ordering::SeqCst), 0);
    }
}
#[tokio::test]
async fn failed_check_corrects_and_passes_without_replaying_user_input() {
    let (d, v, m, _cp, calls, id) = setup(true, true, true, false);
    let evidence = v.clone();
    let log = d.path().join("verification-native.jsonl");
    let binding = clew::RepositoryBinding::new(v.workspace()).unwrap();
    let store = clew::JsonlThreadStore::create(&log, id.thread_id().as_str(), &binding).unwrap();
    let mut agent = Agent::with_tool_executor(
        m,
        FixtureTools::new(v.workspace().to_path_buf(), [result(1), result(0)]),
        AgentLimits::new(1, 1000000).unwrap(),
        id,
    )
    .with_verification(v)
    .with_thread_store(store)
    .unwrap();
    let final_answer = agent.run_turn("fix original requirement").await.unwrap();
    assert!(final_answer.content().contains("Verification passed"));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(evidence.view().evidence.len(), 2);
    drop(agent);
    let restored = clew::JsonlThreadStore::open(&log).unwrap();
    assert!(format!("{:?}", restored.restored_history().entries()).contains("Verification passed"));
}
#[tokio::test]
async fn trusted_partial_project_uses_global_enable_in_actual_gate() {
    use clew::verification::VerifyAction;
    let (_d, v, m, _cp, calls, id) = setup(true, false, true, false);
    std::fs::create_dir_all(v.workspace().join(".clew")).unwrap();
    std::fs::write(
        v.workspace().join(".clew/verify.json"),
        r#"{"commands":[{"command":"project-check"}]}"#,
    )
    .unwrap();
    assert!(v.config().enabled);
    assert!(v.config().commands.is_empty());
    let project = v.sources().remove(1);
    v.change(VerifyAction::Trust {
        layer: "project".into(),
        hash: project.hash,
    })
    .unwrap();
    assert_eq!(v.config().commands[0].command, "project-check");
    let evidence = v.clone();
    let mut agent = Agent::with_tool_executor(
        m,
        FixtureTools::new(v.workspace().to_path_buf(), [result(0)]),
        AgentLimits::new(1, 1000000).unwrap(),
        id,
    )
    .with_verification(v);
    assert!(
        agent
            .run_turn("fix original requirement")
            .await
            .unwrap()
            .content()
            .contains("Verification passed")
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let reports = evidence.view().evidence;
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["passed"], true);
    assert!(reports[0].to_string().contains("project-check"));
}

#[tokio::test]
async fn exhausted_check_preserves_changes_and_failure_evidence() {
    let (_d, v, m, _cp, calls, id) = setup(true, true, true, false);
    let root = v.workspace().to_path_buf();
    let evidence = v.clone();
    let mut agent = Agent::with_tool_executor(
        m,
        FixtureTools::new(
            v.workspace().to_path_buf(),
            [result(1), result(1), result(1)],
        ),
        AgentLimits::new(1, 1000000).unwrap(),
        id,
    )
    .with_verification(v);
    let answer = agent.run_turn("fix original requirement").await.unwrap();
    assert!(answer.content().contains("Verification did not pass"));
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(
        std::fs::read_to_string(root.join("changed.txt")).unwrap(),
        "revision 2\n"
    );
    assert_eq!(evidence.view().evidence.len(), 3);
}
#[tokio::test]
async fn independent_review_blocks_once_but_style_note_never_retries() {
    for blocked in [false, true] {
        let (_d, v, m, _cp, calls, id) = setup(true, true, true, true);
        let reviews = Arc::new(AtomicUsize::new(0));
        let v = v.with_reviewer(Arc::new(Reviewer {
            calls: reviews.clone(),
            block_first: blocked,
        }));
        let mut agent = Agent::with_tool_executor(
            m,
            FixtureTools::new(v.workspace().to_path_buf(), [result(0), result(0)]),
            AgentLimits::new(1, 1000000).unwrap(),
            id,
        )
        .with_verification(v);
        assert!(
            agent
                .run_turn("fix original requirement")
                .await
                .unwrap()
                .content()
                .contains("Verification passed")
        );
        assert_eq!(calls.load(Ordering::SeqCst), if blocked { 2 } else { 1 });
        assert_eq!(reviews.load(Ordering::SeqCst), if blocked { 2 } else { 1 });
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn native_tools(root: &std::path::Path) -> clew::ToolRegistry {
    let root = root.canonicalize().unwrap();
    let permissions = clew::permissions::PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(&root, &[])
    .unwrap();
    #[cfg(windows)]
    let adapter = clew::restricted_execution::ExecutionAdapter::from_helper(
        std::env::var_os("MXC_TEST_HELPER")
            .map(PathBuf::from)
            .expect("native Windows verification tests require MXC_TEST_HELPER"),
    )
    .unwrap();
    #[cfg(target_os = "macos")]
    let adapter = clew::restricted_execution::ExecutionAdapter::installed().unwrap();
    clew::ToolRegistry::new(clew::RepositoryBinding::new(root).unwrap())
        .with_command_execution(permissions, adapter)
        .unwrap()
        .with_file_editing()
}
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
#[cfg_attr(windows, ignore = "requires MXC_TEST_HELPER on native Windows")]
async fn native_command_uses_default_turn_checkpoint_and_persists_evidence() {
    let (d, v, m, cp, calls, id) = setup(true, true, true, false);
    drop(cp);
    let root = v.workspace().to_path_buf();
    let source = v.sources()[0].clone();
    v.change(clew::verification::VerifyAction::Save {
        layer: "global".into(),
        hash: source.hash,
        content: json!({"enabled":true,"commands":[{"command":if cfg!(windows){"1..5000 | ForEach-Object { Write-Output 'native-check' }; exit 0"}else{"i=0; while [ $i -lt 5000 ]; do echo native-check; i=$((i+1)); done; exit 0"}}]})
            .to_string(),
    })
    .unwrap();
    let binding = clew::RepositoryBinding::new(&root).unwrap();
    let store = clew::JsonlThreadStore::create(
        d.path().join("home/actual.jsonl"),
        id.thread_id().as_str(),
        &binding,
    )
    .unwrap();
    let mut agent = Agent::with_tool_executor(
        m,
        native_tools(&root),
        AgentLimits::new(1, 1000000).unwrap(),
        id,
    )
    .with_thread_store(store)
    .unwrap()
    .with_verification(v.clone());
    let answer = agent.run_turn("fix original requirement").await.unwrap();
    assert!(
        answer.content().contains("Verification passed"),
        "{}",
        answer.content()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let records = v.view().evidence;
    assert_eq!(records.len(), 1);
    assert!(records[0].to_string().contains("native-check"));
    let output = records[0]["commands"][0]["outputFiles"]["stdout"]
        .as_str()
        .unwrap();
    let full = std::fs::read_to_string(output).unwrap();
    assert_eq!(full.lines().count(), 5000);
    assert!(
        records[0]["commands"][0]["result"]["stdout_truncated"]
            .as_bool()
            .unwrap()
    );
}
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
#[cfg_attr(windows, ignore = "requires MXC_TEST_HELPER on native Windows")]
async fn stop_reclaims_native_verification_tree_and_keeps_code() {
    let (_d, v, m, _cp, _calls, id) = setup(true, true, true, false);
    let root = v.workspace().to_path_buf();
    let source = v.sources()[0].clone();
    #[cfg(target_os = "macos")]
    let script = "(sleep 2; echo leaked > escaped-child) & wait";
    #[cfg(windows)]
    let script = "$p=Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 2; Set-Content escaped-child leaked' -NoNewWindow -PassThru; Wait-Process -Id $p.Id";
    v.change(clew::verification::VerifyAction::Save {
        layer: "global".into(),
        hash: source.hash,
        content: json!({"enabled":true,"commands":[{"command":script}]}).to_string(),
    })
    .unwrap();
    let mut agent = Agent::with_tool_executor(
        m,
        native_tools(&root),
        AgentLimits::new(1, 1000000).unwrap(),
        id,
    )
    .with_verification(v);
    let cancellation = TurnCancellation::new();
    let token = cancellation.clone();
    let cancel = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        token.cancel()
    });
    assert!(
        agent
            .run_turn_with_cancellation("fix original requirement", &cancellation)
            .await
            .is_err()
    );
    cancel.await.unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert!(root.join("changed.txt").exists());
    assert!(!root.join("escaped-child").exists());
}

#[tokio::test]
async fn failed_gate_status_survives_a_later_stop_hook_retry() {
    let (d, v, m, _cp, calls, id) = setup(true, true, true, false);
    #[cfg(windows)]
    let command = "if (!(Test-Path stop-once)) { [IO.File]::WriteAllText('stop-once','1'); [Console]::Error.WriteLine('one more final'); exit 2 }";
    #[cfg(not(windows))]
    let command =
        "if [ ! -f stop-once ]; then echo 1 > stop-once; echo 'one more final' >&2; exit 2; fi";
    std::fs::write(
        d.path().join("home/hooks.json"),
        json!({"hooks":{"Stop":[{"hooks":[{"command":command}]}]}}).to_string(),
    )
    .unwrap();
    let hooks =
        clew::hooks::HookManager::new(LocalDataRoot::new(d.path().join("home")), v.workspace());
    let mut agent = Agent::with_tool_executor(
        m,
        FixtureTools::new(
            v.workspace().to_path_buf(),
            [result(1), result(1), result(1)],
        ),
        AgentLimits::new(1, 1000000).unwrap(),
        id,
    )
    .with_hooks(hooks)
    .with_verification(v.clone());
    let answer = agent.run_turn("fix original requirement").await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert!(answer.content().contains("Verification did not pass"));
    assert_eq!(v.view().evidence.len(), 3);
}

struct ExternalChangeModel(PathBuf);
impl Model for ExternalChangeModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        std::fs::write(self.0.join("external.txt"), "another actor").unwrap();
        Ok(ModelResponse::final_text("read-only answer"))
    }
}
#[tokio::test]
async fn external_edits_during_a_question_do_not_trigger_verification() {
    let (_d, v, _m, _cp, _calls, id) = setup(true, true, false, true);
    let root = v.workspace().to_path_buf();
    let mut agent = Agent::with_tool_executor(
        ExternalChangeModel(root),
        ScriptedTool::from_results([]),
        AgentLimits::new(1, 1000000).unwrap(),
        id,
    )
    .with_verification(v.clone());
    assert_eq!(
        agent.run_turn("explain only").await.unwrap().content(),
        "read-only answer"
    );
    assert!(v.view().evidence.is_empty());
}

struct ReadOnlyExternalModel {
    root: PathBuf,
    read: bool,
}
impl Model for ReadOnlyExternalModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        if !self.read {
            self.read = true;
            return Ok(ModelResponse::tool_call(clew::ToolCallIntent::new(
                clew::ProviderCallId::new("read"),
                "read_file",
                json!({"path":"existing.txt","start_line":1,"end_line":1}).to_string(),
            )));
        }
        std::fs::write(self.root.join("external.txt"), "external edit").unwrap();
        Ok(ModelResponse::final_text("read only"))
    }
}
#[tokio::test]
async fn read_tool_with_concurrent_external_edit_does_not_trigger_gate() {
    let (_d, v, _m, _cp, _calls, id) = setup(true, true, false, true);
    let root = v.workspace().to_path_buf();
    std::fs::write(root.join("existing.txt"), "read me").unwrap();
    let tools = clew::ToolRegistry::new(clew::RepositoryBinding::new(&root).unwrap());
    let model = ReadOnlyExternalModel { root, read: false };
    let mut agent =
        Agent::with_tool_executor(model, tools, AgentLimits::new(1, 1000000).unwrap(), id)
            .with_verification(v.clone());
    assert_eq!(
        agent.run_turn("read only").await.unwrap().content(),
        "read only"
    );
    assert!(v.view().evidence.is_empty());
}

#[tokio::test]
async fn production_readonly_reviewer_sends_goal_diff_and_only_read_tools() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut read = BufReader::new(read);
        let mut length = 0;
        loop {
            let mut line = String::new();
            read.read_line(&mut line).await.unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut bytes = vec![0; length];
        read.read_exact(&mut bytes).await.unwrap();
        let request: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let chunk = json!({"id":"review","object":"chat.completion.chunk","created":1,"model":"fixture-model","choices":[{"index":0,"delta":{"role":"assistant","content":"{\"kind\":\"non_blocking_note\",\"reason\":\"optional style\"}"},"finish_reason":"stop"}]});
        let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
        write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        request
    });
    let config = clew::ConfiguredModelConfig::new(
        "fixture-model",
        format!("http://{address}/v1/"),
        clew::ModelAuth::None,
        std::time::Duration::from_secs(2),
        std::time::Duration::from_secs(5),
        1024,
        json!({}),
    )
    .unwrap();
    let reviewer = clew::verification::ProductionDiffReviewer {
        config: Arc::new(move || clew::ProductionModelConfig::Custom(config.clone())),
        binding: clew::RepositoryBinding::new(&root).unwrap(),
        permissions: clew::permissions::PermissionSettings::default()
            .resolve(&root, &[])
            .unwrap(),
        runtime: clew::ToolExecutionRuntime::new(2),
    };
    let result = reviewer
        .review(
            "original goal marker",
            "diff marker",
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    assert!(matches!(result, ReviewDecision::NonBlockingNote { .. }));
    let request = server.await.unwrap();
    let serialized = request.to_string();
    assert!(serialized.contains("original goal marker") && serialized.contains("diff marker"));
    let names: Vec<_> = request["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"read_file"));
    for forbidden in [
        "run_command",
        "apply_patch",
        "write_file",
        "spawn_agent",
        "web_fetch",
    ] {
        assert!(!names.contains(&forbidden), "{names:?}");
    }
}
