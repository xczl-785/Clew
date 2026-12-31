use super::*;
use std::fs;
fn fixture() -> (tempfile::TempDir, HookManager) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("home");
    let workspace = dir.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(workspace.join(".clew")).unwrap();
    (dir, HookManager::new(LocalDataRoot::new(root), workspace))
}
fn write(manager: &HookManager, layer: &str, value: Value) {
    let path = manager
        .sources()
        .into_iter()
        .find(|s| s.layer == layer)
        .unwrap()
        .path;
    fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}
#[tokio::test]
async fn empty_configuration_has_no_process_or_notice() {
    let (_dir, manager) = fixture();
    let result = manager
        .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
        .await;
    assert_eq!(result.decision, HookDecision::Continue);
    assert!(manager.drain_notices().is_empty());
}
#[tokio::test]
async fn trust_is_content_bound_and_live_revoke_is_immediate() {
    let (_dir, manager) = fixture();
    let config = json!({"hooks":{"PreToolUse":[{"matcher":"^apply_patch$","hooks":[{"command":shell(r#"echo blocked >&2; exit 2"#, r#"[Console]::Error.WriteLine('blocked'); exit 2"#)}]}]}});
    write(&manager, "project", config.clone());
    let cancel = TurnCancellation::new();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Continue
    );
    let source = manager.sources().remove(1);
    manager
        .change(HookAction::Trust {
            layer: "project".into(),
            hash: source.hash.clone(),
        })
        .unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Deny
    );
    manager
        .change(HookAction::Revoke {
            layer: "project".into(),
        })
        .unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Continue
    );
    manager
        .change(HookAction::Trust {
            layer: "project".into(),
            hash: source.hash.clone(),
        })
        .unwrap();
    fs::write(
        &source.path,
        format!("{}\n", serde_json::to_string(&config).unwrap()),
    )
    .unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Continue
    );
    assert_eq!(
        manager
            .change(HookAction::Trust {
                layer: "project".into(),
                hash: source.hash
            })
            .unwrap_err(),
        "version_conflict"
    );
}
#[tokio::test]
async fn global_is_trusted_and_nonblocking_errors_do_not_stop() {
    let (_dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"Stop":[{"hooks":[{"command":shell(r#"echo ordinary-error >&2; exit 7"#, r#"[Console]::Error.WriteLine('ordinary-error'); exit 7"#)}]}]}}),
    );
    let result = manager
        .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
        .await;
    assert_eq!(result.decision, HookDecision::Continue);
    assert!(!result.diagnostics.is_empty());
    assert!(manager.sources()[0].trusted);
    manager
        .change(HookAction::Enable {
            layer: "global".into(),
            enabled: false,
        })
        .unwrap();
    assert!(
        manager
            .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
            .await
            .diagnostics
            .is_empty()
    );
}
#[test]
fn decisions_only_tighten_and_credentials_are_scrubbed() {
    assert_eq!(
        HookOutcome::from_json(&json!({"decision":"allow","bypassSandbox":true})).decision,
        HookDecision::Continue
    );
    assert_eq!(
        HookOutcome::from_json(&json!({"hookSpecificOutput":{"permissionDecision":"ask"}}))
            .decision,
        HookDecision::Ask
    );
    let value = sanitize(
        json!({"api_key":"not-real","other":"Authorization=abc123 password=secret321","nested":{"token":"another-fake"}}),
    );
    assert!(!value.to_string().contains("not-real"));
    assert!(!value.to_string().contains("secret321"));
    assert!(!value.to_string().contains("another-fake"));
    let text = scrub_text(
        "curl -H 'Authorization: Bearer do-not-leak' --api-key another-secret --password hunter2",
    );
    for secret in ["do-not-leak", "another-secret", "hunter2"] {
        assert!(!text.contains(secret), "{text}");
    }
}
#[tokio::test]
async fn invalid_source_and_matcher_do_not_disable_good_global_hook() {
    let (_dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"PreToolUse":[{"matcher":"[","hooks":[{"command":"exit 2"}]},{"matcher":"read_file|apply_patch","hooks":[{"command":"exit 2"}]}]}}),
    );
    fs::write(manager.sources()[1].path.clone(), "{").unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("read_file"),
                json!({}),
                &TurnCancellation::new()
            )
            .await
            .decision,
        HookDecision::Deny
    );
}
#[test]
fn default_timeout_and_stop_budget_are_real_development_sized() {
    let hook: config::HookCommand =
        serde_json::from_value(json!({"command":"cargo check"})).unwrap();
    assert_eq!(hook.timeout, 600);
    let (_dir, manager) = fixture();
    assert_eq!(manager.stop_limit(), 5);
}

#[tokio::test]
async fn background_completion_notifies_without_another_turn() {
    let (_dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"Stop":[{"hooks":[{"command":shell(r#"sleep 0.05; echo background-failure >&2; exit 7"#, r#"Start-Sleep -Milliseconds 50; [Console]::Error.WriteLine('background-failure'); exit 7"#),"async":true}]}]}}),
    );
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    manager.with_notice_observer(Arc::new(move |notice| {
        let _ = sender.send(notice);
    }));
    let started = std::time::Instant::now();
    assert_eq!(
        manager
            .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
            .await
            .decision,
        HookDecision::Continue
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if receiver
                .recv()
                .await
                .unwrap()
                .message
                .contains("background-failure")
            {
                break;
            }
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn async_limit_and_cancellation_reclaim_descendants() {
    let (dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"asyncLimit":1,"hooks":{"Stop":[{"hooks":[{"command":descendant_command("child.pid"),"async":true}]}]}}),
    );
    let cancel = TurnCancellation::new();
    manager.run(HookEvent::Stop, None, json!({}), &cancel).await;
    manager.run(HookEvent::Stop, None, json!({}), &cancel).await;
    assert!(
        manager
            .drain_notices()
            .iter()
            .any(|n| n.message.contains("capacity"))
    );
    let path = dir.path().join("repo/child.pid");
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !path.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let pid = fs::read_to_string(path)
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while manager.inner.active.load(Ordering::SeqCst) != 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    // The descendant cannot finish its 30-second job after the owning turn stops.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!process_alive(pid));
}
#[tokio::test]
async fn timeout_does_not_stall_on_inherited_output_pipes() {
    let (dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"Stop":[{"hooks":[{"command":descendant_command("timeout-child.pid"),"timeout":3}]}]}}),
    );
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(12),
        manager.run(HookEvent::Stop, None, json!({}), &TurnCancellation::new()),
    )
    .await
    .unwrap();
    assert_eq!(result.decision, HookDecision::Continue);
    assert!(result.diagnostics.iter().any(|s| s.contains("timed out")));
    let pid = fs::read_to_string(dir.path().join("repo/timeout-child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while process_alive(pid) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn dropping_last_session_owner_stops_background_tree() {
    let (dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"Stop":[{"hooks":[{"command":descendant_command("drop-child.pid"),"async":true}]}]}}),
    );
    manager
        .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
        .await;
    let path = dir.path().join("repo/drop-child.pid");
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !path.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let pid = fs::read_to_string(path)
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    drop(manager);
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while process_alive(pid) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn layered_budgets_only_explicit_trusted_enabled_values_override() {
    let (_dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"stopHookMaxRetries":12,"asyncLimit":2,"hooks":{"Stop":[{"hooks":[{"command":shell(r#"sleep 30"#, r#"Start-Sleep -Seconds 30"#),"async":true}]}]}}),
    );
    write(
        &manager,
        "project",
        json!({"hooks":{"Stop":[{"hooks":vec![json!({"command":shell(r#"sleep 30"#, r#"Start-Sleep -Seconds 30"#),"async":true}); 10]}]}}),
    );
    write(
        &manager,
        "local",
        json!({"stopHookMaxRetries":1,"asyncLimit":16}),
    );
    let trust = |index: usize| {
        let source = manager.sources().remove(index);
        manager
            .change(HookAction::Trust {
                layer: source.layer,
                hash: source.hash,
            })
            .unwrap();
    };
    trust(1);
    assert_eq!(manager.stop_limit(), 12);
    let cancel = TurnCancellation::new();
    manager.run(HookEvent::Stop, None, json!({}), &cancel).await;
    assert_eq!(manager.inner.active.load(Ordering::SeqCst), 2);
    assert!(
        manager
            .drain_notices()
            .iter()
            .any(|n| n.message.contains("capacity"))
    );
    cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while manager.inner.active.load(Ordering::SeqCst) != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();

    trust(2);
    assert_eq!(manager.stop_limit(), 2); // explicit override clamped at minimum
    let cancel = TurnCancellation::new();
    manager.run(HookEvent::Stop, None, json!({}), &cancel).await;
    assert_eq!(manager.inner.active.load(Ordering::SeqCst), 11);
    cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while manager.inner.active.load(Ordering::SeqCst) != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    manager
        .change(HookAction::Enable {
            layer: "local".into(),
            enabled: false,
        })
        .unwrap();
    assert_eq!(manager.stop_limit(), 12);
    manager
        .change(HookAction::Enable {
            layer: "local".into(),
            enabled: true,
        })
        .unwrap();
    write(
        &manager,
        "local",
        json!({"stopHookMaxRetries":9,"asyncLimit":4}),
    );
    assert_eq!(manager.stop_limit(), 12); // changed hash loses override
}

// Exercise the platform's real Hook shell, not a mock command runner.
fn shell(unix: &'static str, windows: &'static str) -> &'static str {
    if cfg!(windows) { windows } else { unix }
}

fn descendant_command(file: &str) -> String {
    if cfg!(windows) {
        format!(
            "$p = Start-Process powershell.exe -ArgumentList '-NoLogo -NoProfile -NonInteractive -Command Start-Sleep -Seconds 30' -NoNewWindow -PassThru; [IO.File]::WriteAllText('{file}', [string]$p.Id, (New-Object Text.UTF8Encoding($false))); $p.WaitForExit()"
        )
    } else {
        format!("sleep 30 & echo $! > {file}; wait")
    }
}
fn process_alive(pid: i32) -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::kill(pid, 0) == 0 }
    }
    #[cfg(windows)]
    {
        std::process::Command::new("powershell.exe").args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ exit 0 }} else {{ exit 1 }}")]).status().unwrap().success()
    }
}
#[tokio::test]
async fn unicode_stdin_stdout_json_and_stderr_exit_two_round_trip() {
    let (_dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"PreToolUse":[{"hooks":[{"command":shell("cat", "[Console]::Out.Write(([Console]::In.ReadToEnd() | ConvertFrom-Json | ConvertTo-Json -Compress -Depth 20))")}]}]}}),
    );
    let input = json!({"decision":"deny", "reason":"中文路径：项目/文件.txt", "additionalContext":"中文提问与工具输出：你好"});
    let outcome = manager
        .run(
            HookEvent::PreToolUse,
            Some("read_file"),
            input.clone(),
            &TurnCancellation::new(),
        )
        .await;
    assert_eq!(outcome.decision, HookDecision::Deny);
    assert!(outcome.diagnostics.is_empty(), "{outcome:?}");
    assert_eq!(
        outcome.feedback,
        vec![
            input["reason"].as_str().unwrap(),
            input["additionalContext"].as_str().unwrap()
        ]
    );
    write(
        &manager,
        "global",
        json!({"hooks":{"PreToolUse":[{"hooks":[{"command":shell("printf '请先修复中文文件\n' >&2; exit 2", "[Console]::Error.WriteLine('请先修复中文文件'); exit 2")}]}]}}),
    );
    let outcome = manager
        .run(
            HookEvent::PreToolUse,
            Some("read_file"),
            json!({}),
            &TurnCancellation::new(),
        )
        .await;
    assert_eq!(outcome.decision, HookDecision::Deny);
    assert_eq!(outcome.message().trim(), "请先修复中文文件");
}
