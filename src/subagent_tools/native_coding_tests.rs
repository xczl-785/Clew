//! Actual child editing plus a parent-owned MXC integration check; no external model.
use super::tests::{Fixture, http_answer, http_request};
use super::*;
use serde_json::Value;
use std::time::Duration;

async fn call<T: ToolExecutor>(
    tools: T,
    runtime: codebase_agent::ToolExecutionRuntime,
    name: &str,
    args: Value,
) -> (T, Value) {
    let (tools, result) = super::coding_tests::call(tools, "parent", name, args, runtime).await;
    (tools, serde_json::from_str(result.content()).unwrap())
}

async fn child_finished(session: &SubagentSession, id: &str) {
    tokio::time::timeout(Duration::from_secs(15), async {
        session
            .children
            .lock()
            .await
            .wait_for_turn(id)
            .await
            .unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER on a native Windows host"]
async fn native_parent_detects_child_schema_mismatch_then_delegates_repair_and_rechecks() {
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, _catalog, session, shared) =
        fixture.setup(listener.local_addr().unwrap(), 2);
    let permissions = session
        .factory
        .lock()
        .unwrap()
        .session_permissions(&fixture.0.join("state/parent.jsonl"))
        .unwrap();
    let registry = ToolRegistry::new(repository.clone())
        .with_command_execution(
            permissions,
            codebase_agent::restricted_execution::MxcExecutionAdapter::from_helper(
                std::path::PathBuf::from(
                    std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"),
                ),
            )
            .unwrap(),
        )
        .unwrap()
        .with_file_editing();
    let mut tools = SubagentTools::new(
        registry,
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let server = tokio::spawn(async move {
        let mut finals = 0;
        let mut requests = 0;
        while finals < 3 {
            requests += 1;
            assert!(requests <= 16, "bounded scripted child requests");
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = http_request(&mut stream).await;
            let text = request["messages"].to_string();
            let last = request["messages"].as_array().unwrap().last().unwrap();
            let is_tool = last["role"] == "tool";
            let output = is_tool
                .then(|| serde_json::from_str::<Value>(last["content"].as_str().unwrap()).unwrap());
            if let Some(output) = &output {
                if output["status"] == "applied" {
                    finals += 1;
                    http_answer(stream,json!({"content":"Assigned patch applied; parent must run integration checks."}),"stop").await;
                    continue;
                }
                assert!(
                    matches!(
                        output["error"]["code"].as_str(),
                        Some("ToolExecutionConflict" | "ToolExecutionCapacityExceeded")
                    ),
                    "{output}"
                );
            }
            let patch = if text.contains("fix-schema") {
                "*** Begin Patch\n*** Update File: calculate.ps1\n@@\n-    return $Count * $rates.unitPrice\n+    return $Count * $rates.unit_price\n*** End Patch"
            } else if text.contains("rates-task") {
                "*** Begin Patch\n*** Add File: rates.json\n+{\"unit_price\":4}\n*** End Patch"
            } else {
                assert!(text.contains("calculate-task"));
                "*** Begin Patch\n*** Add File: calculate.ps1\n+function Get-Total([int]$Count) {\n+    $rates = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'rates.json') | ConvertFrom-Json\n+    return $Count * $rates.unitPrice\n+}\n*** End Patch"
            };
            http_answer(stream,json!({"tool_calls":[{"index":0,"id":format!("patch-{requests}"),"type":"function","function":{"name":"apply_patch","arguments":json!({"patch":patch}).to_string()}}]}),"tool_calls").await;
        }
    });
    let (next,rates)=call(tools,shared.clone(),"spawn_agent",json!({"task_name":"rates","message":"rates-task: own rates.json only","fork_turns":"none"})).await;
    tools = next;
    let rates_id = rates["agent_id"].as_str().unwrap().to_owned();
    let (next,calculate)=call(tools,shared.clone(),"spawn_agent",json!({"task_name":"calculator","message":"calculate-task: own calculate.ps1 only","fork_turns":"none"})).await;
    tools = next;
    let calculate_id = calculate["agent_id"].as_str().unwrap().to_owned();
    child_finished(&session, &rates_id).await;
    child_finished(&session, &calculate_id).await;
    // All fixture business files were created by child apply_patch, not this test.
    let unit_check = "$rates=Get-Content -Raw -LiteralPath './rates.json'|ConvertFrom-Json; if ($rates.unit_price -ne 4) {exit 8}; . './calculate.ps1'; if ((Get-Total 0) -ne 0) {exit 9}; Write-Output 'individual-checks-ok'; exit 0";
    let integration_check = ". './calculate.ps1'; $actual=Get-Total 3; Write-Output ('integration-total='+$actual); if ($actual -ne 12) {exit 7}; exit 0";
    let (next, units) = call(
        tools,
        shared.clone(),
        "run_command",
        json!({"command":unit_check,"timeout":30}),
    )
    .await;
    tools = next;
    assert_eq!(units["exit_code"], 0, "{units}");
    assert_eq!(units["resources_reclaimed"], true);
    let (next, before) = call(
        tools,
        shared.clone(),
        "run_command",
        json!({"command":integration_check,"timeout":30}),
    )
    .await;
    tools = next;
    assert_eq!(before["exit_code"], 7, "{before}");
    assert_eq!(before["resources_reclaimed"], true);
    let (next,repair)=call(tools,shared.clone(),"followup_task",json!({"target":calculate_id,"message":"fix-schema: parent integration check exited 7; rates.json uses unit_price. Read the failure and fix only calculate.ps1 to use that field."})).await;
    tools = next;
    assert!(!repair["error"].is_object(), "{repair}");
    child_finished(&session, &calculate_id).await;
    let (next, after) = call(
        tools,
        shared.clone(),
        "run_command",
        json!({"command":integration_check,"timeout":30}),
    )
    .await;
    tools = next;
    assert_eq!(after["exit_code"], 0, "{after}");
    assert_eq!(after["resources_reclaimed"], true);
    assert!(
        after["stdout"]
            .as_str()
            .unwrap()
            .contains("integration-total=12")
    );
    let (_, parent_diff) = call(tools, shared.clone(), "get_turn_diff", json!({})).await;
    assert_eq!(parent_diff["diff"], "");
    assert_eq!(parent_diff["exact"], true);
    assert!(
        std::fs::read_to_string(repository.root().join("calculate.ps1"))
            .unwrap()
            .contains("$rates.unit_price")
    );
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    session.shutdown().await;
    assert!(shared.shutdown_and_wait(Duration::from_secs(3)).await);
}
