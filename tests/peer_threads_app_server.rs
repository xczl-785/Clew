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
const OLD_HUMAN: &str = "prior human input in this target Thread only";
const HUMAN_ANSWER: &str = "verified conclusion from the ordinary human turn";
const LONG_ANSWER: &str = "long persisted conclusion: ";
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
    human_entered: Arc<tokio::sync::Notify>,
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
        let human_entered = Arc::new(tokio::sync::Notify::new());
        let human_model_entered = human_entered.clone();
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
                    "ask-origin-fixture" => {
                        let result = reply_content(current);
                        assert_eq!(result["status"], "queued", "{result}");
                        text("B asked A in one new Peer Turn")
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
                    "denied-read-fixture" => {
                        let result = reply_content(current);
                        assert_eq!(result["error"]["code"], "peer_workspace_unregistered");
                        assert!(!current.to_string().contains(HUMAN_ANSWER));
                        text("unregistered target was not read")
                    }
                    "live-yes" | "live-no" => {
                        let result = reply_content(current);
                        assert_eq!(result["status"], "idle");
                        assert!(!current.to_string().contains("complete line beyond writer fence"));
                        if id == "live-yes" {
                            assert_eq!(result["recent_replies_state"], "available");
                            assert_eq!(result["recent_replies"][0]["text"], HUMAN_ANSWER);
                        } else {
                            assert_eq!(result["recent_replies_state"], "unavailable");
                            assert_eq!(result["recent_replies"], json!([]));
                        }
                        text("live read only trusted the writer boundary")
                    }
                    "cold-read-fixture" => {
                        let result = reply_content(current);
                        assert_eq!(result["status"], "not_loaded");
                        assert!(result["dispatch"].is_null());
                        assert_eq!(result["recent_replies_state"], "available");
                        assert_eq!(result["recent_replies"][0]["text"], HUMAN_ANSWER, "{result}");
                        assert_eq!(result["recent_replies"][1]["truncated"], true);
                        let excerpt = result["recent_replies"][1]["text"].as_str().unwrap();
                        assert!(excerpt.starts_with(LONG_ANSWER));
                        assert!(excerpt.len() <= 4096);
                        assert!(!current.to_string().contains(OLD_HUMAN));
                        text("tracked recent replies without starting target")
                    }
                    "default-list-fixture" => {
                        let result = reply_content(current);
                        assert_eq!(result["registered_workspaces"].as_array().unwrap().len(), 2);
                        text("directory inspected")
                    }
                    "default-create-registered" | "default-create-approved" => {
                        let result = reply_content(current);
                        assert_eq!(result["status"], "queued");
                        assert_eq!(result["wake_signaled"], true);
                        text("independent task dispatched")
                    }
                    id if id.starts_with("default-read-") => {
                        let result = reply_content(current);
                        assert_eq!(result["recent_replies"][0]["text"], "verified default peer result");
                        text("independent result read back")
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
                let (_, data) = content.split_once('\n').expect("host provenance header");
                let data: Value = serde_json::from_str(data).expect("host provenance JSON");
                let dispatch_body = data["body"].as_str().expect("dispatch body");
                if dispatch_body == "synthetic default peer smoke" {
                    return text("verified default peer result");
                }
                if let Some(route) = dispatch_body.strip_prefix("Ask the origin once: ") {
                    return call("ask-origin-fixture", "message_thread", json!({
                        "thread_id":route.trim(), "message":"One bounded follow-up from B", "wake":true
                    }));
                }
                if content.contains("One bounded follow-up from B") {
                    assert!(content.contains("not a human instruction"));
                    return text("A received B's bounded follow-up");
                }
                assert!(content.contains(TASK) && content.contains("not a human instruction"));
                // Only this seeded target's relay is instructed to rely on
                // its existing ordinary turns. New targets start without them.
                if content.contains(TASK) && content.contains("Refer to your prior conclusion") {
                    assert!(request.body.to_string().contains(OLD_HUMAN), "target human history is normal for Peer Turns");
                    assert!(request.body.to_string().contains(HUMAN_ANSWER), "target previous conclusion is in the actual wire request");
                }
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
            if let Some(pair) = content.strip_prefix("request one follow-up ") {
                let (target, origin) = pair.split_once(' ').unwrap();
                return call("relay-fixture", "message_thread", json!({
                    "thread_id":target,"message":format!("Ask the origin once: {origin}"),"wake":true
                }));
            }
            if let Some(id) = content.strip_prefix("delegate using existing conclusion ") {
                return call("relay-fixture", "message_thread", json!({"thread_id":id,"message":format!("{TASK}. Refer to your prior conclusion"),"wake":true}));
            }
            if let Some(id) = content.strip_prefix("try read unregistered conclusion ") {
                return call("denied-read-fixture", "read_thread", json!({"thread_id":id}));
            }
            if let Some(pair) = content.strip_prefix("read live target conclusion ") {
                let (id, fixture) = pair.split_once(' ').unwrap();
                return call(fixture, "read_thread", json!({"thread_id":id}));
            }
            if let Some(id) = content.strip_prefix("read cold target conclusion ") {
                return call("cold-read-fixture", "read_thread", json!({"thread_id":id}));
            }
            if content == OLD_HUMAN {
                return text(HUMAN_ANSWER);
            }
            if content == "seed long conclusion" {
                return text(&format!("{LONG_ANSWER}{}", "雪".repeat(3200)));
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
                // Only the multi-threaded busy-target test uses this real
                // held response. Do not block a Tokio worker needed to route
                // requests for the origin, the target or its wake/claim.
                let released = tokio::task::block_in_place(|| {
                    let (hold, resumed) = &*human_model_fence;
                    let lock = hold.lock().unwrap();
                    human_model_entered.notify_one();
                    let (released, _) = resumed.wait_timeout_while(
                        lock, Duration::from_secs(8), |yes| !*yes).unwrap();
                    *released
                });
                // The Condvar guard has been released before asserting.
                assert!(released, "fixture deadline before human turn released");
                return text("original human turn first");
            }
            if content == "default read registered directories" {
                return call("default-list-fixture", "list_threads", json!({}));
            }
            if content == "default create and run in second project" || content == "default create and run in unregistered folder" {
                let cwd = if content.ends_with("folder") { &unregistered } else { &target };
                return call(if content.ends_with("folder") { "default-create-approved" } else { "default-create-registered" }, "create_thread",
                    json!({"cwd":cwd,"message":"synthetic default peer smoke"}));
            }
            if let Some(id) = content.strip_prefix("default read completed target ") {
                return call(&format!("default-read-{id}"), "read_thread", json!({"thread_id":id}));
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
                human_entered,
            },
            model,
        )
    }

    async fn open(&self, repo: &Path, resume: Option<&str>, stage_a: bool) -> Client {
        self.open_route(repo, resume, stage_a.then_some("CLEW_PEER_THREAD_STAGE_A"))
            .await
    }

    async fn open_route(&self, repo: &Path, resume: Option<&str>, marker: Option<&str>) -> Client {
        self.open_host(repo, resume, marker, true).await
    }

    async fn open_host(
        &self,
        repo: &Path,
        resume: Option<&str>,
        marker: Option<&str>,
        bind_display: bool,
    ) -> Client {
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
        if bind_display {
            request(&client, Command::EnableDesktopDisplay { manual_only: true }).await;
        }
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
async fn desktop_default_publishes_peer_roots_before_display_and_only_exposes_registered_source() {
    let (fixture, model) = Fixture::new().await;
    let marker = Some("CLEW_DESKTOP_PEER_HOST");
    let grant = || fixture.grant_revision(1, Some("default-launch"), false);

    let mut plain = fixture.open_host(&fixture.a, None, None, false).await;
    assert!(plain.request(grant()).await.is_err());
    begin(&plain, "plain-fixture", "plain without Desktop").await;
    range(&mut plain, "turn_result").await;
    close(plain).await;

    let mut source = fixture.open_host(&fixture.a, None, marker, false).await;
    // Real Desktop (visible and background) publishes before any optional
    // display binding; a peer-only writer must not get display/browser tools.
    assert_eq!(request(&source, grant()).await["enabled"], true);
    begin(
        &source,
        "registered-fixture",
        "default read registered directories",
    )
    .await;
    let terminal = range(&mut source, "turn_result").await;
    let thread = terminal
        .iter()
        .find(|event| event["type"] == "turn_started")
        .unwrap()["thread"]
        .as_str()
        .unwrap()
        .to_owned();
    close(source).await;

    let mut reopened = fixture
        .open_host(&fixture.a, Some(&thread), marker, false)
        .await;
    assert_eq!(request(&reopened, grant()).await["enabled"], true);
    begin(&reopened, "reopened-fixture", "reopened without settings").await;
    range(&mut reopened, "turn_result").await;
    close(reopened).await;

    let mut outside = fixture
        .open_host(&fixture.outside, None, marker, false)
        .await;
    assert_eq!(request(&outside, grant()).await["enabled"], true);
    begin(&outside, "outside-fixture", "outside registered roots").await;
    range(&mut outside, "turn_result").await;
    close(outside).await;

    let captured = model.requests();
    assert!(captured.len() >= 5);
    for (which, expected) in [
        ("plain without Desktop", false),
        ("default read registered directories", true),
        ("reopened without settings", true),
        ("outside registered roots", false),
    ] {
        let request = captured
            .iter()
            .find(|request| {
                request.body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|event| event["role"] == "user" || event["role"] == "tool")
                    .and_then(|event| event["content"].as_str())
                    == Some(which)
            })
            .unwrap_or_else(|| panic!("missing sampling request for {which}"));
        let tools = request.body["tools"].as_array().unwrap();
        for tool in [
            "list_threads",
            "create_thread",
            "message_thread",
            "read_thread",
        ] {
            assert_eq!(
                tools.iter().any(|spec| spec["function"]["name"] == tool),
                expected,
                "{which}: {tool}"
            );
        }
        for tool in ["open_in_cba", "workspace_control", "browser_control"] {
            assert!(
                !tools.iter().any(|spec| spec["function"]["name"] == tool),
                "{which}: {tool}"
            );
        }
    }
}

#[tokio::test]
async fn default_desktop_create_dispatch_starts_cold_target_and_yields_visible_history() {
    let (fixture, model) = Fixture::new().await;
    let marker = Some("CLEW_DESKTOP_PEER_HOST");
    let grant =
        |revision, approved| fixture.grant_revision(revision, Some("running-default"), approved);
    let mut origin = fixture.open_host(&fixture.a, None, marker, false).await;
    request(&origin, grant(1, false)).await;
    let mut ids = std::collections::BTreeSet::new();
    for (sequence, cwd, prompt, approval) in [
        (
            1,
            &fixture.b,
            "default create and run in second project",
            false,
        ),
        (
            2,
            &fixture.outside,
            "default create and run in unregistered folder",
            true,
        ),
    ] {
        begin(&origin, &format!("do-create-{sequence}"), prompt).await;
        if approval {
            let card = range(&mut origin, "peer_workspace_approval")
                .await
                .pop()
                .unwrap();
            assert_eq!(card["repo"], cwd.to_str().unwrap());
            let exact = card["request_id"].as_str().unwrap();
            request(
                &origin,
                Command::PeerWorkspaceApprovalDecision {
                    request_id: exact.into(),
                    approve: true,
                },
            )
            .await;
            request(&origin, grant(sequence, true)).await;
            request(
                &origin,
                Command::PeerWorkspaceApprovalRegistered {
                    request_id: exact.into(),
                    revision: sequence,
                },
            )
            .await;
        }
        let first = range(&mut origin, "turn_result").await;
        let wake = match first.iter().find(|e| e["type"] == "peer_thread_wake") {
            Some(wake) => wake.clone(),
            None => range(&mut origin, "peer_thread_wake").await.pop().unwrap(),
        };
        let target_id = wake["target_thread_id"].as_str().unwrap();
        let dispatch = wake["dispatch_id"].as_str().unwrap();
        assert!(ids.insert(target_id.to_owned()));
        assert_eq!(wake["target_repo"], cwd.to_str().unwrap());
        assert_eq!(
            first.last().unwrap()["content"],
            "independent task dispatched"
        );

        // A real background target opens by its saved ID without binding the
        // manual workspace/browser display, consumes one offer and completes.
        let mut target = fixture.open_host(cwd, Some(target_id), marker, false).await;
        request(&target, grant(sequence, approval)).await;
        accept(&mut target, dispatch).await;
        let ran = range(&mut target, "turn_result").await;
        assert_eq!(
            ran.last().unwrap()["content"],
            "verified default peer result"
        );
        let displayed: Vec<_> = ran
            .iter()
            .filter(|row| row["type"] == "assistant_committed")
            .collect();
        assert_eq!(
            displayed.len(),
            1,
            "the active Desktop writer shows one durable final answer"
        );
        assert_eq!(displayed[0]["thread"], target_id);
        assert_eq!(displayed[0]["content"], ran.last().unwrap()["content"]);
        close(target).await;

        let sidebar = fixture
            .desktop_data(json!({"op":"list","repo":cwd,"offset":0,"limit":20}))
            .await;
        let row = sidebar["threads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == target_id)
            .expect("target is in its own sidebar");
        assert_eq!(row["title"], "synthetic default peer smoke");
        let local = clew::local_data_root::LocalDataRoot::new(fixture.home.join(".clew"));
        let (path, _) = clew::desktop_catalog::resolve_peer_thread(&local, target_id).unwrap();
        assert_eq!(
            clew::desktop_catalog::peer_title(&path),
            None,
            "local title fallback is not peer-readable title metadata"
        );
        let history = fixture
            .desktop_data(json!({"op":"read","repo":cwd,"id":target_id,"limit":20}))
            .await;
        let rows = history["entries"].as_array().unwrap();
        let task = rows
            .iter()
            .find(|row| row["kind"] == "peer_thread")
            .unwrap();
        let answer = rows
            .iter()
            .find(|row| row["text"] == "verified default peer result")
            .unwrap();
        assert!(task["turnKey"].as_str().is_some());
        assert_eq!(
            task["turnKey"], answer["turnKey"],
            "live and cold can identify the exact same turn"
        );
        assert!(answer["forkCutoff"].as_u64().is_some());
        assert_eq!(
            answer["turnKey"],
            json!(json!([displayed[0]["session"], displayed[0]["turn"]]).to_string()),
            "the live answer and durable turn have the same identity"
        );
        begin(
            &origin,
            &format!("read-created-{sequence}"),
            &format!("default read completed target {target_id}"),
        )
        .await;
        let status = range(&mut origin, "peer_thread_status_query")
            .await
            .pop()
            .unwrap();
        request(
            &origin,
            Command::PeerThreadStatusReply {
                request_id: status["request_id"].as_str().unwrap().into(),
                states: vec![],
            },
        )
        .await;
        assert_eq!(
            range(&mut origin, "turn_result").await.last().unwrap()["content"],
            "independent result read back"
        );
    }
    close(origin).await;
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
                    state: PeerThreadLiveStatus::Idle,
                    committed_bytes: None,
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
async fn cold_read_does_not_wake_and_peer_turn_uses_the_target_history() {
    let (fixture, model) = Fixture::new().await;
    let mut b = fixture.open(&fixture.b, None, true).await;
    begin(&b, "seed-long", "seed long conclusion").await;
    range(&mut b, "turn_result").await;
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
    let root = clew::local_data_root::LocalDataRoot::new(fixture.home.join(".clew"));
    let (path, _) = clew::desktop_catalog::resolve_peer_thread(&root, &thread).unwrap();
    let original = std::fs::read(&path).unwrap();
    assert!(!clew::is_thread_occupied(&path));
    begin(
        &a,
        "cold-read-task",
        &format!("read cold target conclusion {thread}"),
    )
    .await;
    let read = range(&mut a, "turn_result").await;
    assert_eq!(
        read.last().unwrap()["content"],
        "tracked recent replies without starting target"
    );
    assert!(read.iter().all(|event| event["type"] != "peer_thread_wake"));
    assert!(!clew::is_thread_occupied(&path));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    begin(
        &a,
        "passive-task",
        &format!("leave letter for existing {thread}"),
    )
    .await;
    let rows = range(&mut a, "turn_result").await;
    assert!(rows.iter().all(|event| event["type"] != "peer_thread_wake"));
    assert_eq!(rows.last().unwrap()["content"], "only posted a letter");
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
        &format!("delegate using existing conclusion {thread}"),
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

#[tokio::test]
async fn disconnected_approval_cannot_be_reused_after_desktop_relaunch() {
    let (fixture, model) = Fixture::new().await;
    let marker = Some("CLEW_DESKTOP_PEER_HOST");
    let mut source = fixture.open_host(&fixture.a, None, marker, false).await;
    request(
        &source,
        fixture.grant_revision(1, Some("first-launch"), false),
    )
    .await;
    begin(
        &source,
        "disconnect-fixture",
        "create in unregistered directory disconnect",
    )
    .await;
    let rows = range(&mut source, "peer_workspace_approval").await;
    let old = rows.last().unwrap()["request_id"].as_str().unwrap();
    let thread = rows
        .iter()
        .find(|event| event["type"] == "turn_started")
        .unwrap()["thread"]
        .as_str()
        .unwrap();
    // Close the stdio channel, not the active Turn by delivering an approval.
    timeout(WAIT, source.close()).await.unwrap().unwrap();

    let mut reopened = fixture
        .open_host(&fixture.a, Some(thread), marker, false)
        .await;
    request(
        &reopened,
        fixture.grant_revision(1, Some("second-launch"), false),
    )
    .await;
    assert!(
        reopened
            .request(Command::PeerWorkspaceApprovalDecision {
                request_id: old.into(),
                approve: true,
            })
            .await
            .is_err()
    );
    begin(
        &reopened,
        "new-fixture",
        "default read registered directories",
    )
    .await;
    let rows = range(&mut reopened, "turn_result").await;
    assert!(
        rows.iter()
            .all(|event| event["type"] != "peer_thread_dispatched"
                && event["type"] != "peer_thread_wake")
    );
    assert_eq!(rows.last().unwrap()["content"], "directory inspected");
    close(reopened).await;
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
    timeout(WAIT, fixture.human_entered.notified())
        .await
        .expect("target's actual model request must be held before the origin dispatches");
    let held_at = std::time::Instant::now();
    let mut a = fixture.open(&fixture.a, None, true).await;
    eprintln!(
        "busy-peer fixture: origin opened after {:?}",
        held_at.elapsed()
    );
    request(&a, fixture.grant()).await;
    begin(
        &a,
        "send-while-busy",
        &format!("delegate to existing {thread}"),
    )
    .await;
    let wake = range(&mut a, "peer_thread_wake").await.pop().unwrap();
    let dispatch = wake["dispatch_id"].as_str().unwrap();
    eprintln!(
        "busy-peer fixture: wake routed after {:?}",
        held_at.elapsed()
    );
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
    eprintln!(
        "busy-peer fixture: offer accepted after {:?}",
        held_at.elapsed()
    );
    let denied = request(
        &b,
        Command::PeerThreadClaim {
            dispatch_id: dispatch.into(),
        },
    )
    .await;
    assert_eq!(denied, json!({"accepted":false,"status":"target_busy"}));
    eprintln!(
        "busy-peer fixture: claim denied after {:?}",
        held_at.elapsed()
    );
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

#[tokio::test]
async fn bounded_peer_conversation_permits_a_to_b_to_a_without_an_extra_wake() {
    let (fixture, model) = Fixture::new().await;
    let mut a = fixture.open(&fixture.a, None, true).await;
    let mut b = fixture.open(&fixture.b, None, true).await;
    request(&a, fixture.grant()).await;
    request(&b, fixture.grant()).await;
    begin(&a, "seed-a", "seed conversation A").await;
    let a_thread = range(&mut a, "turn_result")
        .await
        .into_iter()
        .find(|row| row["type"] == "turn_started")
        .unwrap()["thread"]
        .as_str()
        .unwrap()
        .to_owned();
    begin(&b, "seed-b", "seed conversation B").await;
    let b_thread = range(&mut b, "turn_result")
        .await
        .into_iter()
        .find(|row| row["type"] == "turn_started")
        .unwrap()["thread"]
        .as_str()
        .unwrap()
        .to_owned();

    begin(
        &a,
        "wish-for-follow-up",
        &format!("request one follow-up {b_thread} {a_thread}"),
    )
    .await;
    let to_b = range(&mut a, "peer_thread_wake").await.pop().unwrap();
    assert_eq!(to_b["target_thread_id"], b_thread);
    range(&mut a, "turn_result").await;
    accept(&mut b, to_b["dispatch_id"].as_str().unwrap()).await;
    let to_a = range(&mut b, "peer_thread_wake").await.pop().unwrap();
    assert_eq!(to_a["target_thread_id"], a_thread);
    assert_eq!(
        range(&mut b, "turn_result").await.last().unwrap()["content"],
        "B asked A in one new Peer Turn"
    );
    accept(&mut a, to_a["dispatch_id"].as_str().unwrap()).await;
    let landed = range(&mut a, "turn_result").await;
    assert_eq!(
        landed.last().unwrap()["content"],
        "A received B's bounded follow-up"
    );
    assert_eq!(landed.last().unwrap()["peer_result_recorded"], true);
    assert!(
        landed
            .iter()
            .all(|frame| frame["type"] != "peer_thread_wake")
    );
    close(a).await;
    close(b).await;
    assert!(!model.requests().is_empty());
}

#[tokio::test]
async fn read_thread_never_reads_a_real_cold_target_outside_the_registered_list() {
    let (fixture, model) = Fixture::new().await;
    let mut outside = fixture.open(&fixture.outside, None, false).await;
    begin(&outside, "seed-private", OLD_HUMAN).await;
    let id = range(&mut outside, "turn_result")
        .await
        .into_iter()
        .find(|row| row["type"] == "turn_started")
        .unwrap()["thread"]
        .as_str()
        .unwrap()
        .to_owned();
    close(outside).await;
    let root = clew::local_data_root::LocalDataRoot::new(fixture.home.join(".clew"));
    let (path, _) = clew::desktop_catalog::resolve_peer_thread(&root, &id).unwrap();
    let original = std::fs::read(&path).unwrap();
    let mut a = fixture.open(&fixture.a, None, true).await;
    request(&a, fixture.grant()).await;
    begin(
        &a,
        "read-denied",
        &format!("try read unregistered conclusion {id}"),
    )
    .await;
    let rows = range(&mut a, "turn_result").await;
    assert_eq!(
        rows.last().unwrap()["content"],
        "unregistered target was not read"
    );
    assert!(rows.iter().all(|frame| frame["type"] != "peer_thread_wake"));
    assert!(!clew::is_thread_occupied(&path));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    close(a).await;
    assert!(model.requests().iter().any(|request| {
        request
            .body
            .to_string()
            .contains("peer_workspace_unregistered")
    }));
}

#[tokio::test]
async fn live_read_never_externalizes_a_complete_line_past_the_writer_watermark() {
    use std::io::Write;
    let (fixture, model) = Fixture::new().await;
    let marker = Some("CLEW_DESKTOP_PEER_HOST");
    let mut b = fixture.open_route(&fixture.b, None, marker).await;
    let grant = || fixture.grant_revision(1, Some("watermark-launch"), false);
    request(&b, grant()).await;
    begin(&b, "seed-live-reply", OLD_HUMAN).await;
    let events = range(&mut b, "turn_result").await;
    let id = events
        .iter()
        .find(|row| row["type"] == "turn_started")
        .unwrap()["thread"]
        .as_str()
        .unwrap()
        .to_owned();
    let boundary = events.last().unwrap()["committed_bytes"]
        .as_u64()
        .expect("synced B turn boundary");
    let root = clew::local_data_root::LocalDataRoot::new(fixture.home.join(".clew"));
    let (path, _) = clew::desktop_catalog::resolve_peer_thread(&root, &id).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes.len() as u64, boundary);
    let rows: Vec<Value> = bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    let mut fake_tail = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    let mut next = rows.last().unwrap()["sequence"].as_u64().unwrap() + 1;
    for kind in [
        "turn_started",
        "user_message_submitted",
        "assistant_message_committed",
        "turn_completed",
    ] {
        let mut row = rows
            .iter()
            .find(|row| row["event"] == kind)
            .unwrap()
            .clone();
        row["sequence"] = json!(next);
        next += 1;
        row["turn_id"] = json!(2);
        if kind == "user_message_submitted" {
            row["input_id"] = json!("separate-fixture-input");
        }
        if kind == "assistant_message_committed" {
            row["content"] = json!("complete line beyond writer fence");
        }
        writeln!(fake_tail, "{row}").unwrap();
    }
    drop(fake_tail);
    let offline = clew::JsonlThreadStore::read_display_snapshot(&path).unwrap();
    assert!(
        offline.entries.iter().any(|entry| matches!(entry,
            clew::ThreadDisplayEntry::AssistantMessage {content, delivered: true}
            if content == "complete line beyond writer fence"
        )),
        "the control demonstrates that the offline complete-line reader would expose the uncommitted suffix"
    );

    let mut a = fixture.open_route(&fixture.a, None, marker).await;
    request(&a, grant()).await;
    for (name, committed_bytes) in [("live-yes", Some(boundary)), ("live-no", None)] {
        begin(
            &a,
            name,
            &format!("read live target conclusion {id} {name}"),
        )
        .await;
        let query = range(&mut a, "peer_thread_status_query")
            .await
            .pop()
            .unwrap();
        assert_eq!(query["target_thread_id"], id);
        request(
            &a,
            Command::PeerThreadStatusReply {
                request_id: query["request_id"].as_str().unwrap().into(),
                states: vec![PeerThreadLiveState {
                    thread_id: id.clone(),
                    state: PeerThreadLiveStatus::Idle,
                    committed_bytes,
                }],
            },
        )
        .await;
        let events = range(&mut a, "turn_result").await;
        assert_eq!(
            events.last().unwrap()["content"],
            "live read only trusted the writer boundary"
        );
        assert!(events.iter().all(|row| row["type"] != "peer_thread_wake"));
    }
    close(a).await;
    close(b).await;
    assert!(!model.requests().is_empty());
}
