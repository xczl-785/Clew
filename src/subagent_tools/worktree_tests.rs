//! Real local ProductionModel + actual spawn/edit/result/merge path. No vendor calls.
use super::coding_tests::call;
use super::tests::{Fixture, http_answer, http_request};
use super::*;
use std::{path::Path, process::Command, time::Duration};
fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dunce::simplified(path))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn init(fixture: &Fixture) {
    let repo = fixture.0.join("repo");
    git(&repo, &["init"]);
    git(&repo, &["config", "user.name", "fixture"]);
    git(&repo, &["config", "user.email", "fixture@localhost"]);
    std::fs::write(repo.join("user.txt"), "initial\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "fixture"]);
    std::fs::write(repo.join("user.txt"), "user dirty\n").unwrap();
}
async fn idle(session: &SubagentSession) {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if session.children.lock().await.list().iter().all(|c| {
                matches!(
                    c.state,
                    clew::subagents::SubagentState::Idle | clew::subagents::SubagentState::Failed
                )
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn isolated_spawn_edit_result_parent_merge_and_history_binding() {
    #[cfg(windows)]
    {
        let helper = std::env::var_os("MXC_TEST_HELPER")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_exe()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .join("mxc/0.1.0/mxc-helper.exe")
            });
        assert!(
            helper.is_file(),
            "Windows worktree command test requires the restricted command helper: set MXC_TEST_HELPER to the built mxc-helper.exe (missing {})",
            helper.display()
        );
    }
    let fixture = Fixture::new();
    init(&fixture);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repo, catalog, session, runtime) =
        fixture.setup(listener.local_addr().unwrap(), 2);
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = http_request(&mut stream).await;
        assert!(!request["tools"].to_string().contains("spawn_agent"));
        http_answer(stream,json!({"tool_calls":[{"index":0,"id":"edit","type":"function","function":{"name":"apply_patch","arguments":json!({"patch":"*** Begin Patch\n*** Add File: child.txt\n+isolated result\n*** End Patch"}).to_string()}}]}),"tool_calls").await;
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = http_request(&mut stream).await;
        assert!(
            request["messages"].to_string().contains("applied"),
            "{request}"
        );
        let command = if cfg!(windows) {
            "[IO.File]::WriteAllText((Join-Path (Get-Location).Path 'command-cwd.txt'),(Get-Location).Path,(New-Object Text.UTF8Encoding($false))); Write-Output 'worktree-command-ok'"
        } else {
            "pwd > command-cwd.txt; printf worktree-command-ok"
        };
        http_answer(stream,json!({"tool_calls":[{"index":0,"id":"command","type":"function","function":{"name":"run_command","arguments":json!({"command":command,"timeout":10,"yield_time_ms":1000}).to_string()}}]}),"tool_calls").await;
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = http_request(&mut stream).await;
        let output = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["tool_call_id"] == "command")
            .unwrap();
        let output: serde_json::Value =
            serde_json::from_str(output["content"].as_str().unwrap()).unwrap();
        assert_eq!(output["exit_code"], 0, "{output}");
        assert!(
            output["stdout"]
                .as_str()
                .unwrap()
                .contains("worktree-command-ok")
        );
        http_answer(stream, json!({"content":"completed isolated edit"}), "stop").await;
    });
    let permissions = settings.permissions().resolve(repo.root(), &[]).unwrap();
    {
        let mut factory = session.factory.lock().unwrap();
        *factory = factory
            .clone()
            .with_parent_permissions(Some(permissions.clone()));
    }
    let tools = SubagentTools::new(
        ToolRegistry::new(repo.clone())
            .with_permissions(permissions)
            .unwrap()
            .with_file_editing(),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let (tools, ack) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"isolated","message":"Create child.txt","isolation":"worktree"}),
        runtime.clone(),
    )
    .await;
    assert!(!ack.is_error(), "{}", ack.content());
    let ack: serde_json::Value = serde_json::from_str(ack.content()).unwrap();
    let path = std::path::PathBuf::from(ack["worktree"]["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read(path.join("user.txt")).unwrap(),
        b"user dirty\n"
    );
    tokio::time::timeout(Duration::from_secs(20), server)
        .await
        .unwrap()
        .unwrap();
    idle(&session).await;
    assert!(!repo.root().join("child.txt").exists());
    assert!(path.join("child.txt").exists());
    let command_cwd = std::fs::read_to_string(path.join("command-cwd.txt")).unwrap();
    assert_eq!(dunce::canonicalize(command_cwd.trim()).unwrap(), path);
    assert!(!repo.root().join("command-cwd.txt").exists());
    let record = SubagentCatalog::new(&catalog)
        .lookup("parent", ack["agent_id"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        dunce::simplified(
            clew::JsonlThreadStore::inspect(&record.path)
                .unwrap()
                .repository()
                .root()
        ),
        path
    );
    let (_tools, merged) = call(
        tools,
        "parent",
        "manage_worktree",
        json!({"action":"merge","id":ack["worktree"]["id"]}),
        runtime,
    )
    .await;
    assert!(!merged.is_error(), "{}", merged.content());
    assert!(
        serde_json::from_str::<serde_json::Value>(merged.content()).unwrap()["merged"]
            .as_bool()
            .unwrap()
    );
    assert_eq!(
        std::fs::read(repo.root().join("child.txt")).unwrap(),
        b"isolated result\n"
    );
    assert!(!path.exists());
    assert!(clew::JsonlThreadStore::read_display_snapshot(&record.path).is_ok());
    session.shutdown().await;
}
#[tokio::test]
async fn readonly_isolated_child_cleans_then_followup_restores_same_binding() {
    let fixture = Fixture::new();
    init(&fixture);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repo, catalog, session, runtime) =
        fixture.setup(listener.local_addr().unwrap(), 1);
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = http_request(&mut stream).await;
            http_answer(stream, json!({"content":"Read-only work complete"}), "stop").await;
        }
    });
    let tools = SubagentTools::new(
        ToolRegistry::new(repo),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let (tools, ack) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"reader","message":"read-only","isolation":"worktree"}),
        runtime.clone(),
    )
    .await;
    assert!(!ack.is_error(), "{}", ack.content());
    let ack: serde_json::Value = serde_json::from_str(ack.content()).unwrap();
    idle(&session).await;
    let path = Path::new(ack["worktree"]["path"].as_str().unwrap());
    assert!(!path.exists());
    let child = ack["agent_id"].as_str().unwrap();
    assert!(
        SubagentCatalog::new(&catalog)
            .lookup("parent", child)
            .is_ok()
    );
    let (_tools, receipt) = call(
        tools,
        "parent",
        "followup_task",
        json!({"target":child,"message":"read-only followup"}),
        runtime,
    )
    .await;
    assert!(!receipt.is_error(), "{}", receipt.content());
    tokio::time::timeout(Duration::from_secs(20), server)
        .await
        .unwrap()
        .unwrap();
    idle(&session).await;
    assert!(!path.exists());
    session.shutdown().await;
}
#[tokio::test]
async fn non_git_isolation_explains_failure_without_model_call() {
    let fixture = Fixture::new();
    let (settings, snapshot, repo, _, session, runtime) =
        fixture.setup("127.0.0.1:9".parse().unwrap(), 1);
    let tools = SubagentTools::new(
        ToolRegistry::new(repo),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let (_, reply) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"bad","message":"test","isolation":"worktree"}),
        runtime,
    )
    .await;
    assert!(reply.is_error());
    assert!(
        reply.content().contains("Git repository"),
        "{}",
        reply.content()
    );
    session.shutdown().await;
}
