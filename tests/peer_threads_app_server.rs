#![cfg(debug_assertions)]
//! Production STDIO routing with a controlled local model. No actual provider,
//! credentials, desktop foreground UI, or destructive command is involved.
#[path = "fixtures/mcp/http.rs"]
mod http;
use clew::app_server_client::{
    Client,
    wire::{
        Command, Frame, HumanDecision, PeerThreadLiveState, PeerThreadLiveStatus,
        PeerWorkspaceRoot, VERSION,
    },
};
use http::{Reply, Server};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};
use tokio::{process::Command as Process, time::timeout};

const WAIT: Duration = Duration::from_secs(12);
const TASK: &str = "Synthetic peer task without human authorization";
const ANSWER: &str = "Verified answer from independent target";
const OLD_HUMAN: &str = "OLD-HUMAN-BODY-MUST-NEVER-LEAVE-TARGET";
const OUTSIDE_FILE: &str = "OUTSIDE-REPOSITORY-FIXTURE-MUST-NOT-BE-RETURNED";

fn call(id: &str, name: &str, args: Value) -> Reply {
    sse(
        json!({"role":"assistant","tool_calls":[{"index":0,"id":id,"type":"function",
        "function":{"name":name,"arguments":args.to_string()}}]}),
        "tool_calls",
    )
}
fn text(body: &str) -> Reply {
    sse(json!({"role":"assistant","content":body}), "stop")
}
fn sse(delta: Value, reason: &str) -> Reply {
    let chunk = json!({"id":"fixture","object":"chat.completion.chunk","created":1,"model":"fixture",
        "choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
    Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
}
fn reply_content(part: &Value) -> Value {
    serde_json::from_str(part["content"].as_str().expect("tool reply content")).unwrap()
}

struct Fixture {
    _root: tempfile::TempDir,
    home: PathBuf,
    a: PathBuf,
    b: PathBuf,
    outside: PathBuf,
    human_fence: Arc<(Mutex<bool>, Condvar)>,
}

impl Fixture {
    async fn new() -> (Self, Server) {
        Self::with_human_command_approval(false).await
    }

    async fn with_human_command_approval(exact_approval: bool) -> (Self, Server) {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let home = root.join("home");
        let a = root.join("a");
        let b = root.join("b");
        let outside = root.join("unregistered-c");
        for path in [&home.join(".clew"), &a, &b, &outside, &root.join("tmp")] {
            std::fs::create_dir_all(path).unwrap();
        }
        std::fs::write(b.join("ordinary.txt"), "fixture text\n").unwrap();
        std::fs::write(a.join("private-workspace.txt"), OUTSIDE_FILE).unwrap();
        std::fs::write(
            b.join("verify-fixture.sh"),
            r#"test -f ordinary.txt && test "$(cat "$1")" = 'completed in B' && printf '%s\n' 'target project check passed'"#,
        )
        .unwrap();
        let source_repo = a.clone();
        let target = b.clone();
        let unregistered = outside.clone();
        let human_fence = Arc::new((Mutex::new(false), Condvar::new()));
        let human_model_fence = human_fence.clone();
        let model = Server::listen(move |request| {
            let messages = request.body["messages"].as_array().expect("native Chat request");
            let current = messages.iter().rev().find(|event| event["role"] == "user" || event["role"] == "tool");
            let Some(current) = current else { return text("session title"); };
            if current["role"] == "tool" {
                let id = current["tool_call_id"].as_str().unwrap();
                return match id {
                    "invalid-mode-argument" => {
                        assert_eq!(reply_content(current)["error"]["code"], "invalid_peer_arguments");
                        text("target mode is not a tool argument")
                    }
                    "create-fixture" => {
                        let result = reply_content(current);
                        assert_eq!(result["status"], "queued");
                        text("origin dispatched")
                    }
                    "read-fixture" | "read-fixture-manual" => {
                        assert!(current["content"].as_str().unwrap().contains("fixture text"));
                        let next = if id.ends_with("-manual") {"outside-structured-manual"} else {"outside-structured"};
                        call(next, "read_file", json!({"path":"private-workspace.txt","cwd":source_repo}))
                    }
                    "outside-structured" | "outside-structured-manual" => {
                        let body = current["content"].as_str().unwrap();
                        assert!(!body.contains(OUTSIDE_FILE), "B's normal permission configuration denies this exact file");
                        assert!(body.contains("error") || body.contains("Forbidden") || body.contains("denied"));
                        let name = if id.ends_with("-manual") {"manual"} else {"peer"};
                        let patch = format!("*** Begin Patch\n*** Add File: deliverable-{name}.txt\n+completed in B\n*** End Patch");
                        call(&format!("patch-proof-{name}"), "apply_patch", json!({"patch":patch}))
                    }
                    "patch-proof-peer" | "patch-proof-manual" => {
                        let name = if id.ends_with("-manual") {"manual"} else {"peer"};
                        assert_eq!(std::fs::read_to_string(target.join(format!("deliverable-{name}.txt"))).unwrap(), "completed in B\n");
                        if !cfg!(any(windows, target_os = "macos")) { return text(ANSWER); }
                        let command = if cfg!(windows) {
                            "if (-not (Test-Path -LiteralPath '.\\ordinary.txt')) { exit 2 }; Write-Output 'target project check passed'"
                        } else { "/bin/sh verify-fixture.sh" };
                        let command = if cfg!(windows) {
                            format!("{command}; if ((Get-Content -Raw -LiteralPath '.\\deliverable-{name}.txt').Trim() -ne 'completed in B') {{ exit 3 }}")
                        } else {
                            format!("{command} deliverable-{name}.txt")
                        };
                        call(&format!("check-command-{name}"), "run_command", json!({"command":command,"timeout":6}))
                    }
                    "check-command-peer" | "check-command-manual" => {
                        let result = reply_content(current);
                        assert_eq!(result["exit_code"], 0, "{result}");
                        assert!(result["stdout"].as_str().unwrap().contains("target project check passed"));
                        if !exact_approval { return text(ANSWER); }
                        // We only print a marker; the existing broker still has to
                        // ask because this action requests an extra permission.
                        let name = if id.ends_with("-manual") {"manual"} else {"peer"};
                        let command = if cfg!(windows) {"Write-Output 'approved target action'"}
                            else {"printf '%s' 'approved target action'"};
                        call(&format!("request-approval-{name}"), "run_command", json!({
                            "command":command,"timeout":6,"sandbox_permissions":"use_additional",
                            "additional_permissions":{"network":true},
                            "justification":"Synthetic target approval parity fixture"
                        }))
                    }
                    "request-approval-peer" | "request-approval-manual" => {
                        let result = reply_content(current);
                        assert_eq!(result["exit_code"], 0, "{result}");
                        assert!(result["stdout"].as_str().unwrap().contains("approved target action"));
                        text(ANSWER)
                    }
                    "register-deny" | "register-approve" | "register-stop" => {
                        let result = reply_content(current);
                        if let Some(error) = result["error"]["code"].as_str() {
                            return text(error);
                        }
                        assert_eq!(result["status"], "queued");
                        assert_eq!(result["target_repo"], unregistered.to_str().unwrap());
                        text("approved exact directory dispatched")
                    }
                    "relay-fixture" | "passive-fixture" => {
                        let result = reply_content(current);
                        assert_eq!(result["status"], if id == "passive-fixture" {"stored_no_wake"} else {"queued"});
                        text(if id == "passive-fixture" {"only posted a letter"} else {"queued target work"})
                    }
                    "status-fixture" => {
                        let result = reply_content(current);
                        assert_eq!(result["status"], "idle");
                        assert!(!current.to_string().contains(OLD_HUMAN));
                        text("actual idle status without old body")
                    }
                    "list-fixture" => {
                        let result = reply_content(current);
                        assert!(result["threads"].as_array().unwrap().len() >= 2);
                        assert!(!current.to_string().contains(OLD_HUMAN), "sidebar fallback escaped as model data");
                        text("directory inspected")
                    }
                    _ => text("fixture observed"),
                };
            }
            let content = current["content"].as_str().unwrap_or_default();
            if content.starts_with("[Peer Thread message;") {
                assert!(content.contains(TASK) && content.contains("not a human instruction"));
                assert!(!request.body.to_string().contains(OLD_HUMAN), "old human input must not transfer to a Peer Turn");
                return call("read-fixture", "read_file", json!({"path":"ordinary.txt","start_line":1,"end_line":1}));
            }
            if content == "manual target policy comparison" {
                return call("read-fixture-manual", "read_file", json!({"path":"ordinary.txt","start_line":1,"end_line":1}));
            }
            if content.starts_with("[Peer Thread completion receipt;") {
                assert!(content.contains(ANSWER));
                return text("origin reconciled its one result");
            }
            if content == "try to override target mode" {
                return call("invalid-mode-argument","create_thread",json!({"cwd":target,"message":TASK,"permission_mode":"full_access"}));
            }
            if content == "dispatch new task" {
                return call("create-fixture", "create_thread",
                    json!({"cwd":target,"message":TASK,"notify_on_complete":true}));
            }
            if let Some(id) = content.strip_prefix("delegate to existing ") {
                return call("relay-fixture", "message_thread", json!({"thread_id":id,"message":TASK,"wake":true}));
            }
            if let Some(id) = content.strip_prefix("leave letter for existing ") {
                return call("passive-fixture", "message_thread", json!({"thread_id":id,"message":"Only leave this passive letter","wake":false}));
            }
            if let Some(action) = content.strip_prefix("create in unregistered directory ") {
                return call(&format!("register-{action}"), "create_thread", json!({"cwd":unregistered,"message":TASK}));
            }
            if let Some(id) = content.strip_prefix("inspect known thread ") {
                return call("status-fixture", "read_thread", json!({"thread_id":id}));
            }
            if content == "keep target human busy" {
                let (hold, resumed) = &*human_model_fence;
                let (released, _) = resumed.wait_timeout_while(
                    hold.lock().unwrap(), Duration::from_secs(8), |yes| !*yes).unwrap();
                assert!(*released, "fixture deadline before human turn released");
                return text("original human turn first");
            }
            if content == "fresh read only" {
                return call("list-fixture", "list_threads", json!({}));
            }
            text("seed old human conversation")
        }).await;
        let config = json!({
            "permissions":{"mode":"ask","include_temp":false,"denied":[a.join("private-workspace.txt")]},
            "models":{"default_profile":"fixture",
                "services":{"fixture":{"base_url":model.url("/v1"),"auth":{"type":"none"}}},
                "profiles":{"fixture":{"service":"fixture","model":"fixture","protocol":"chat_completions",
                    "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                    "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
                    "read_timeout_seconds":5,"request_deadline_seconds":8}}}
        });
        std::fs::write(home.join(".clew/config.json"), config.to_string()).unwrap();
        (
            Self {
                _root: scratch,
                home,
                a,
                b,
                outside,
                human_fence,
            },
            model,
        )
    }

    async fn open(&self, repo: &Path, resume: Option<&str>, stage_a: bool) -> Client {
        self.open_route(repo, resume, stage_a.then_some("CLEW_PEER_THREAD_STAGE_A"))
            .await
    }

    async fn open_route(&self, repo: &Path, resume: Option<&str>, marker: Option<&str>) -> Client {
        let mut process = Process::new(env!("CARGO_BIN_EXE_clew"));
        process
            .env_clear()
            .env("CLEW_LANG", "en")
            .env("NO_PROXY", "127.0.0.1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.home.join("no-global-config"))
            .env("TMP", self.home.parent().unwrap().join("tmp"))
            .env("TEMP", self.home.parent().unwrap().join("tmp"))
            .env("TMPDIR", self.home.parent().unwrap().join("tmp"))
            .args(["app-server", "--stdio"])
            .current_dir(repo)
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for key in [
            "HOME",
            "USERPROFILE",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "LOCALAPPDATA",
            "APPDATA",
        ] {
            process.env(key, &self.home);
        }
        if let Some(system) = std::env::var_os("SystemRoot") {
            process.env("SystemRoot", system);
        }
        if let Some(marker) = marker {
            process.env(marker, "1");
        }
        if let Some(thread) = resume {
            process.args(["--resume", thread]);
        } else {
            process.arg("--repo").arg(repo);
        }
        let client = Client::spawn(process, 96).unwrap();
        let hello = request(&client, Command::HelloIdentity { version: VERSION }).await;
        assert_eq!(hello["repo"], repo.to_str().unwrap());
        if let Some(thread) = resume {
            assert_eq!(hello["thread"], thread);
        }
        request(&client, Command::EnableDesktopDisplay { manual_only: true }).await;
        client
    }

    fn set_system_permission_default(&self, mode: &str) {
        let path = self.home.join(".clew/config.json");
        let mut config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        config["permissions"]["mode"] = json!(mode);
        std::fs::write(path, config.to_string()).unwrap();
    }

    async fn desktop_data(&self, args: Value) -> Value {
        use tokio::io::AsyncWriteExt;
        let mut command = Process::new(env!("CARGO_BIN_EXE_clew"));
        command
            .env_clear()
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .arg("desktop-data")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        if let Some(system) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", system);
        }
        let mut child = command.spawn().unwrap();
        let request = format!("{args}\n");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.as_bytes())
            .await
            .unwrap();
        let output = timeout(WAIT, child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert!(output.status.success());
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn grant(&self) -> Command {
        self.grant_revision(1, None, false)
    }

    fn grant_revision(
        &self,
        revision: u64,
        launch: Option<&str>,
        approved_outside: bool,
    ) -> Command {
        let mut roots = vec![("a", &self.a), ("b", &self.b)];
        if approved_outside {
            roots.push(("approved", &self.outside));
        }
        Command::EnablePeerThreads {
            launch_id: launch.map(str::to_owned),
            revision,
            roots: roots
                .into_iter()
                .map(|(name, path)| PeerWorkspaceRoot {
                    project_id: name.to_owned(),
                    repo: path.to_str().unwrap().to_owned(),
                })
                .collect(),
        }
    }
}

async fn request(client: &Client, command: Command) -> Value {
    timeout(WAIT, client.request(command))
        .await
        .expect("request timeout")
        .expect("request rejected")
}
async fn begin(client: &Client, id: &str, text: &str) {
    assert_eq!(
        request(
            client,
            Command::Start {
                input_id: id.into(),
                text: text.into(),
                skills: vec![],
                desktop_user: true
            }
        )
        .await["accepted"],
        true
    );
}
async fn range(client: &mut Client, event_type: &str) -> Vec<Value> {
    timeout(WAIT, async {
        let mut rows = Vec::new();
        loop {
            match client.next_event().await.expect("unexpected process exit") {
                Frame::Event { seq, event } => {
                    let end = event["type"] == event_type;
                    if event["type"] == "peer_thread_wake" || event["type"] == "peer_thread_offer" {
                        assert!(seq > 0, "peer lifecycle is an ordered fact");
                    }
                    rows.push(event);
                    if end {
                        return rows;
                    }
                }
                Frame::Approval { request } => panic!("peer used unexpected approval: {request}"),
                _ => {}
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out awaiting {event_type}"))
}
#[cfg(any(windows, target_os = "macos"))]
async fn exact_tool_approval(client: &mut Client, target: &str) -> (Value, Vec<Value>) {
    timeout(WAIT, async {
        let mut events = Vec::new();
        loop {
            match client
                .next_event()
                .await
                .expect("unexpected approval-path exit")
            {
                Frame::Approval { request } => {
                    assert_eq!(request["thread_id"], target);
                    assert_eq!(request["tool"], "run_command");
                    assert_eq!(
                        request["scope"],
                        json!({"readwrite":[],"network":true,"unrestricted":false})
                    );
                    return (request, events);
                }
                Frame::Event { event, .. } => {
                    assert_ne!(
                        event["type"], "turn_result",
                        "needed human approval was bypassed"
                    );
                    events.push(event);
                }
                Frame::ApprovalFailed { .. } => panic!("approval delivery failed"),
                _ => {}
            }
        }
    })
    .await
    .expect("the real target approval did not reach Desktop")
}
#[cfg(any(windows, target_os = "macos"))]
async fn approve_exact(client: &Client, approval: &Value) {
    request(
        client,
        Command::Approval {
            request_id: approval["request_id"].as_u64().unwrap(),
            decision: HumanDecision::Once,
        },
    )
    .await;
}

async fn accept(client: &mut Client, id: &str) {
    assert_eq!(
        request(
            client,
            Command::PeerThreadOffer {
                dispatch_id: id.into()
            }
        )
        .await["accepted"],
        true
    );
    let offer = range(client, "peer_thread_offer").await.pop().unwrap();
    assert_eq!(offer["dispatch_id"], id);
    assert_eq!(
        request(
            client,
            Command::PeerThreadClaim {
                dispatch_id: id.into()
            }
        )
        .await["accepted"],
        true
    );
}
async fn close(client: Client) {
    request(&client, Command::Close).await;
    timeout(WAIT, client.close()).await.unwrap().unwrap();
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn independent_target_uses_its_ordinary_commands_and_real_human_approval_not_sources_access()
{
    let (fixture, model) = Fixture::with_human_command_approval(true).await;
    let mut seed = fixture.open(&fixture.b, None, false).await;
    assert!(
        seed.request(fixture.grant()).await.is_err(),
        "ordinary Desktop cannot open Stage A"
    );
    begin(&seed, "older-fixture", OLD_HUMAN).await;
    range(&mut seed, "turn_result").await;
    close(seed).await;

    let mut a = fixture.open(&fixture.a, None, true).await;
    assert_eq!(request(&a, fixture.grant()).await["enabled"], true);
    let permission = request(&a, Command::PermissionState).await;
    request(
        &a,
        Command::SetPermissionMode {
            mode: clew::approvals::ApprovalMode::FullAccess,
            version: permission["version"].as_u64().unwrap(),
        },
    )
    .await;
    begin(&a, "fake-target-mode", "try to override target mode").await;
    let denial = range(&mut a, "turn_result").await;
    assert_eq!(
        denial.last().unwrap()["content"],
        "target mode is not a tool argument"
    );
    assert!(denial.iter().all(|row|row["type"]!="peer_thread_wake" && row["type"]!="peer_thread_dispatched"));
    begin(&a, "source-fixture", "dispatch new task").await;
    let wake = range(&mut a, "peer_thread_wake").await.pop().unwrap();
    let id = wake["dispatch_id"].as_str().unwrap().to_owned();
    let target = wake["target_thread_id"].as_str().unwrap().to_owned();
    assert_eq!(wake["target_repo"], fixture.b.to_str().unwrap());
    range(&mut a, "turn_result").await;

    let mut b = fixture.open(&fixture.b, Some(&target), true).await;
    request(&b, fixture.grant()).await;
    // A's full access is not inherited. The same B uses its ordinary
    // local command and real Ask path in both Human and Peer turns.
    assert_eq!(request(&b, Command::PermissionState).await["mode"], "ask");
    begin(&b, "native-user-check", "manual target policy comparison").await;
    let (manual, _) = exact_tool_approval(&mut b, &target).await;
    approve_exact(&b, &manual).await;
    assert_eq!(
        range(&mut b, "turn_result").await.last().unwrap()["content"],
        ANSWER
    );

    accept(&mut b, &id).await;
    let (peer_approval, mut notices) = exact_tool_approval(&mut b, &target).await;
    assert_eq!(peer_approval["scope"], manual["scope"]);
    assert_ne!(peer_approval["turn"], manual["turn"]);
    assert!(
        a.request(Command::Approval {
            request_id: peer_approval["request_id"].as_u64().unwrap(),
            decision: HumanDecision::Once
        })
        .await
        .is_err()
    );
    assert_eq!(request(&b, Command::PermissionState).await["mode"], "ask");
    approve_exact(&b, &peer_approval).await;
    notices.extend(range(&mut b, "turn_result").await);
    let source = notices
        .iter()
        .find(|row| row["type"] == "peer_thread_message")
        .expect("durable peer message fact");
    assert_eq!(source["id"], id);
    assert_eq!(source["text"], TASK);
    assert!(notices.iter().all(|row| row["type"] != "input_recorded"));
    assert_eq!(notices.last().unwrap()["peer_result_recorded"], true);
    let returned = notices
        .iter()
        .find(|row| row["type"] == "peer_thread_wake")
        .cloned();
    let returned = match returned {
        Some(value) => value,
        None => range(&mut b, "peer_thread_wake").await.pop().unwrap(),
    };
    assert_eq!(returned["target_repo"], fixture.a.to_str().unwrap());
    let result_id = returned["dispatch_id"].as_str().unwrap();
    assert_eq!(result_id, format!("peer-result-{id}"));
    accept(&mut a, result_id).await;
    let facts = range(&mut a, "turn_result").await;
    assert_eq!(
        facts.last().unwrap()["content"],
        "origin reconciled its one result"
    );
    assert!(facts.iter().all(|row| row["type"] != "peer_thread_wake"));
    assert_eq!(
        request(
            &a,
            Command::PeerThreadClaim {
                dispatch_id: result_id.to_owned()
            }
        )
        .await["accepted"],
        false
    );
    begin(&a, "read-fixture", "fresh read only").await;
    assert_eq!(
        range(&mut a, "turn_result").await.last().unwrap()["content"],
        "directory inspected"
    );
    close(a).await;
    close(b).await;
    assert!(!model.requests().is_empty());
}

#[tokio::test]
async fn production_bridge_needs_exact_live_human_decision_then_a_registered_root() {
    let (fixture, model) = Fixture::new().await;
    let marker = Some("CLEW_DESKTOP_PEER_HOST");
    let mut source = fixture.open_route(&fixture.a, None, marker).await;
    assert!(
        source.request(fixture.grant()).await.is_err(),
        "production requires the bound launch id"
    );
    request(
        &source,
        fixture.grant_revision(1, Some("launch-original"), false),
    )
    .await;
    begin(
        &source,
        "reject-fixture",
        "create in unregistered directory deny",
    )
    .await;
    let reject = range(&mut source, "peer_workspace_approval")
        .await
        .pop()
        .unwrap();
    assert_eq!(reject["repo"], fixture.outside.to_str().unwrap());
    let old = reject["request_id"].as_str().unwrap();
    assert!(
        source
            .request(Command::PeerWorkspaceApprovalRegistered {
                request_id: old.into(),
                revision: 1
            })
            .await
            .is_err()
    );
    request(
        &source,
        Command::PeerWorkspaceApprovalDecision {
            request_id: old.into(),
            approve: false,
        },
    )
    .await;
    let rows = range(&mut source, "turn_result").await;
    assert_eq!(
        rows.last().unwrap()["content"],
        "peer_workspace_approval_denied"
    );
    assert!(rows.iter().all(|row| row["type"] != "peer_thread_wake"));
    assert!(
        source
            .request(Command::PeerWorkspaceApprovalDecision {
                request_id: old.into(),
                approve: true
            })
            .await
            .is_err()
    );

    assert_eq!(
        request(&source, Command::PermissionState).await["mode"],
        "ask"
    );
    fixture.set_system_permission_default("full_access");
    begin(
        &source,
        "accept-fixture",
        "create in unregistered directory approve",
    )
    .await;
    let approval = range(&mut source, "peer_workspace_approval")
        .await
        .pop()
        .unwrap();
    let id = approval["request_id"].as_str().unwrap();
    assert_ne!(id, old);
    let decision = request(
        &source,
        Command::PeerWorkspaceApprovalDecision {
            request_id: id.into(),
            approve: true,
        },
    )
    .await;
    assert_eq!(decision["repo"], fixture.outside.to_str().unwrap());
    assert!(
        source
            .request(Command::PeerWorkspaceApprovalDecision {
                request_id: id.into(),
                approve: true
            })
            .await
            .is_err()
    );
    // A positive IPC reply alone does not admit the action. Desktop must
    // explicitly publish the new (exact) registration after revalidation.
    assert!(
        source
            .request(Command::PeerWorkspaceApprovalRegistered {
                request_id: id.into(),
                revision: 1
            })
            .await
            .is_err()
    );
    request(
        &source,
        fixture.grant_revision(2, Some("launch-original"), true),
    )
    .await;
    assert_eq!(
        request(
            &source,
            Command::PeerWorkspaceApprovalRegistered {
                request_id: id.into(),
                revision: 2
            }
        )
        .await["accepted"],
        true
    );
    let rows = range(&mut source, "turn_result").await;
    assert_eq!(
        rows.last().unwrap()["content"],
        "approved exact directory dispatched"
    );
    let dispatched = rows
        .iter()
        .find(|event| event["type"] == "peer_thread_dispatched")
        .expect("typed source tool navigation")
        .clone();
    assert_eq!(dispatched["target_repo"], fixture.outside.to_str().unwrap());
    assert!(dispatched["call_id"].as_str().is_some());
    let id_thread = dispatched["target_thread_id"].as_str().unwrap();
    let dispatch = dispatched["dispatch_id"].as_str().unwrap();
    assert!(
        source
            .request(Command::PeerWorkspaceApprovalRegistered {
                request_id: id.into(),
                revision: 2
            })
            .await
            .is_err()
    );

    // Report the live target state on request, not inferred from JSONL existence.
    let mut target = fixture
        .open_route(&fixture.outside, Some(id_thread), marker)
        .await;
    request(
        &target,
        fixture.grant_revision(2, Some("launch-original"), true),
    )
    .await;
    assert_eq!(
        request(&target, Command::PermissionState).await["mode"],
        "full_access"
    );
    assert_eq!(
        request(&source, Command::PermissionState).await["mode"],
        "ask"
    );
    begin(
        &source,
        "status-fixture",
        &format!("inspect known thread {id_thread}"),
    )
    .await;
    let inquiry = range(&mut source, "peer_thread_status_query")
        .await
        .pop()
        .unwrap();
    assert_eq!(
        request(
            &source,
            Command::PeerThreadStatusReply {
                request_id: inquiry["request_id"].as_str().unwrap().into(),
                states: vec![PeerThreadLiveState {
                    thread_id: id_thread.into(),
                    state: PeerThreadLiveStatus::Idle
                }],
            }
        )
        .await["accepted"],
        true
    );
    assert_eq!(
        range(&mut source, "turn_result").await.last().unwrap()["content"],
        "actual idle status without old body"
    );

    // A real subsequent desktop launch may inspect the old task but must not
    // reclaim it merely because the same cold target is exposed again.
    close(source).await;
    close(target).await;
    target = fixture
        .open_route(&fixture.outside, Some(id_thread), marker)
        .await;
    request(
        &target,
        fixture.grant_revision(2, Some("launch-again"), true),
    )
    .await;
    // A new route for a stale task is not proof it can run.
    let _ = target
        .request(Command::PeerThreadOffer {
            dispatch_id: dispatch.into(),
        })
        .await;
    let claim = request(
        &target,
        Command::PeerThreadClaim {
            dispatch_id: dispatch.into(),
        },
    )
    .await;
    assert_eq!(claim["accepted"], false);
    close(target).await;
    assert!(!model.requests().is_empty());
}

#[tokio::test]
async fn existing_thread_keeps_its_old_human_history_and_receives_passive_letters_without_starting()
{
    let (fixture, model) = Fixture::new().await;
    let mut b = fixture.open(&fixture.b, None, true).await;
    begin(&b, "seed-private", OLD_HUMAN).await;
    let seeded = range(&mut b, "turn_result").await;
    let thread = seeded
        .iter()
        .find_map(|event| {
            (event["type"] == "turn_started")
                .then(|| event["thread"].as_str())
                .flatten()
        })
        .unwrap()
        .to_owned();
    close(b).await;
    let mut a = fixture.open(&fixture.a, None, true).await;
    request(&a, fixture.grant()).await;
    begin(
        &a,
        "passive-task",
        &format!("leave letter for existing {thread}"),
    )
    .await;
    let rows = range(&mut a, "turn_result").await;
    assert!(rows.iter().all(|event| event["type"] != "peer_thread_wake"));
    assert_eq!(rows.last().unwrap()["content"], "only posted a letter");
    let root = clew::local_data_root::LocalDataRoot::new(fixture.home.join(".clew"));
    let (path, _) = clew::desktop_catalog::resolve_peer_thread(&root, &thread).unwrap();
    assert!(!clew::is_thread_occupied(&path));
    let inquiry = json!({"op":"peer_inbox","repo":fixture.b,"thread":thread});
    let inbox = fixture.desktop_data(inquiry.clone()).await;
    assert_eq!(inbox["items"][0]["passive"], true);
    assert_eq!(inbox["items"][0]["text"], "Only leave this passive letter");
    assert_eq!(inbox["hasMore"], false);
    assert_eq!(
        fixture.desktop_data(inquiry).await,
        inbox,
        "read is not consumption"
    );
    assert!(
        !clew::is_thread_occupied(&path),
        "reading a mailbox did not open its writer"
    );

    begin(
        &a,
        "assigned-task",
        &format!("delegate to existing {thread}"),
    )
    .await;
    let wake = range(&mut a, "peer_thread_wake").await.pop().unwrap();
    let dispatch = wake["dispatch_id"].as_str().unwrap();
    assert_eq!(wake["target_thread_id"], thread);
    let mut b = fixture.open(&fixture.b, Some(&thread), true).await;
    request(&b, fixture.grant()).await;
    accept(&mut b, dispatch).await;
    let rows = range(&mut b, "turn_result").await;
    assert_eq!(rows.last().unwrap()["content"], ANSWER);
    assert_eq!(rows.last().unwrap()["peer_result_recorded"], true);
    assert!(
        rows.iter().all(|row| row["type"] != "peer_thread_wake"),
        "notify defaults off"
    );
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("Only leave this passive letter"),
        "passive data is not a sampled transcript turn"
    );
    assert!(
        std::fs::read_to_string(&path).unwrap().contains(OLD_HUMAN),
        "the original real history is preserved"
    );
    close(a).await;
    close(b).await;
    assert!(!model.requests().is_empty());
}

#[tokio::test]
async fn stopping_the_source_invalidates_the_workspace_approval_without_registering_anything() {
    let (fixture, model) = Fixture::new().await;
    let mut source = fixture
        .open_route(&fixture.a, None, Some("CLEW_DESKTOP_PEER_HOST"))
        .await;
    request(
        &source,
        fixture.grant_revision(1, Some("one-launch"), false),
    )
    .await;
    begin(
        &source,
        "stop-fixture",
        "create in unregistered directory stop",
    )
    .await;
    let rows = range(&mut source, "peer_workspace_approval").await;
    let turn = rows
        .iter()
        .find_map(|row| {
            (row["type"] == "turn_started")
                .then(|| row["turn"].as_u64())
                .flatten()
        })
        .unwrap();
    let id = rows.last().unwrap()["request_id"].as_str().unwrap();
    let result = request(&source, Command::Interrupt { turn }).await;
    assert_eq!(result["accepted"], true);
    assert_eq!(result["peer_dispatches"], "suspended");
    assert!(
        source
            .request(Command::PeerWorkspaceApprovalDecision {
                request_id: id.into(),
                approve: true
            })
            .await
            .is_err()
    );
    let terminal = range(&mut source, "turn_result").await;
    assert!(
        terminal
            .iter()
            .all(|event| event["type"] != "peer_thread_dispatched"
                && event["type"] != "peer_thread_wake")
    );
    close(source).await;
    assert!(!model.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn busy_target_keeps_its_single_human_writer_then_accepts_a_separate_peer_turn() {
    let (fixture, model) = Fixture::new().await;
    let mut b = fixture.open(&fixture.b, None, true).await;
    request(&b, fixture.grant()).await;
    begin(&b, "live-human", "keep target human busy").await;
    let started = range(&mut b, "turn_started").await.pop().unwrap();
    let thread = started["thread"].as_str().unwrap();
    let mut a = fixture.open(&fixture.a, None, true).await;
    request(&a, fixture.grant()).await;
    begin(
        &a,
        "send-while-busy",
        &format!("delegate to existing {thread}"),
    )
    .await;
    let wake = range(&mut a, "peer_thread_wake").await.pop().unwrap();
    let dispatch = wake["dispatch_id"].as_str().unwrap();
    assert_eq!(
        request(
            &b,
            Command::PeerThreadOffer {
                dispatch_id: dispatch.into()
            }
        )
        .await["accepted"],
        true
    );
    let denied = request(
        &b,
        Command::PeerThreadClaim {
            dispatch_id: dispatch.into(),
        },
    )
    .await;
    assert_eq!(denied, json!({"accepted":false,"status":"target_busy"}));
    let (hold, resumed) = &*fixture.human_fence;
    *hold.lock().unwrap() = true;
    resumed.notify_all();

    let human = range(&mut b, "turn_result").await;
    assert_eq!(
        human.last().unwrap()["content"],
        "original human turn first"
    );
    assert!(
        human
            .iter()
            .all(|event| event["type"] != "peer_thread_message")
    );
    accept(&mut b, dispatch).await;
    let peer = range(&mut b, "turn_result").await;
    assert_eq!(peer.last().unwrap()["content"], ANSWER);
    assert_eq!(peer.last().unwrap()["peer_dispatch_id"], dispatch);
    close(a).await;
    close(b).await;
    assert!(!model.requests().is_empty());
}
