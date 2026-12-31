//! Production executable + SessionFactory + real Hook processes, loopback model only.
use clew::app_server_client::{
    Client,
    wire::{Command, Frame, VERSION},
};
use serde_json::{Value, json};
use std::{fs, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command as Process,
};
async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(15), future)
        .await
        .expect("native Hook fixture deadline")
}
async fn query(home: &std::path::Path, repo: &std::path::Path, change: Option<Value>) -> Value {
    let mut child = Process::new(env!("CARGO_BIN_EXE_clew"))
        .arg("desktop-data")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            json!({"op":"hooks","repo":repo,"change":change})
                .to_string()
                .as_bytes(),
        )
        .await
        .unwrap();
    let out = child.wait_with_output().await.unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        reply.is_object(),
        "desktop-data transport requires an object"
    );
    assert_eq!(reply["sources"].as_array().unwrap().len(), 3);
    reply["sources"].clone()
}
async fn start(client: &mut Client, id: &str) {
    assert_eq!(
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: id.into(),
            text: "完成中文项目/文件.txt; fixture-only-token=hook-environment-canary-917".into()
        }))
        .await
        .unwrap()["accepted"],
        true
    );
}
async fn completed(client: &mut Client) {
    bounded(async {
        loop {
            if let Some(Frame::Event { event, .. }) = client.next_event().await {
                if event["type"] == "turn_result" {
                    assert_eq!(event["outcome"], "completed", "{event}");
                    break;
                }
                assert_ne!(event["type"], "turn_failed", "{event}");
            }
        }
    })
    .await;
}
#[tokio::test]
async fn production_hooks_stop_corrections_idle_async_notice_and_live_hash_management() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let repo = dir.path().join("repo");
    fs::create_dir_all(home.join(".clew")).unwrap();
    fs::create_dir_all(repo.join(".clew")).unwrap();
    fs::write(home.join(".clew/hooks.json"),json!({"hooks":{"Stop":[{"hooks":[{"command":shell(r#"n=$(cat rounds 2>/dev/null || echo 0); n=$((n+1)); echo $n > rounds; if [ $n -lt 3 ]; then echo native-fix-again >&2; exit 2; fi"#, r#"$n=0; if(Test-Path rounds){$n=[int](Get-Content -Raw rounds)}; $n++; [IO.File]::WriteAllText('rounds',[string]$n,(New-Object Text.UTF8Encoding($false))); if($n -lt 3){[Console]::Error.WriteLine('native-fix-again'); exit 2}"#)},{"command":shell(r#"sleep 0.3; echo late-native-failure >&2; exit 7"#, r#"Start-Sleep -Milliseconds 300; [Console]::Error.WriteLine('late-native-failure'); exit 7"#),"async":true}]}]}}).to_string()).unwrap();
    // A trusted notification/test Hook may need its own inherited environment.
    // The canary is synthetic, never a real credential.
    let global_path = home.join(".clew/hooks.json");
    let mut global: Value = serde_json::from_slice(&fs::read(&global_path).unwrap()).unwrap();
    global["hooks"]["UserPromptSubmit"] = json!([{"hooks":[{"command":shell(r#"cat > hook-stdin.json; printf '%s' "$CLEW_HOOK_TEST_TOKEN" > env-canary; printf '{"additionalContext":"environment observed: %s"}' "$CLEW_HOOK_TEST_TOKEN""#, r#"[IO.File]::WriteAllText('hook-stdin.json',[Console]::In.ReadToEnd(),(New-Object Text.UTF8Encoding($false))); [IO.File]::WriteAllText('env-canary',$env:CLEW_HOOK_TEST_TOKEN,(New-Object Text.UTF8Encoding($false))); [Console]::Out.Write((@{additionalContext="environment observed: $env:CLEW_HOOK_TEST_TOKEN"}|ConvertTo-Json -Compress))"#)}]}]);
    fs::write(global_path, global.to_string()).unwrap();
    let project_path = repo.join(".clew/hooks.json");
    fs::write(&project_path,json!({"hooks":{"UserPromptSubmit":[{"hooks":[{"command":shell(r#"echo project-fired >> project-marker"#, r#"[IO.File]::AppendAllText('project-marker', "project-fired`n", (New-Object Text.UTF8Encoding($false)))"#)}]}]}}).to_string()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let config = dir.path().join("config.json");
    fs::write(&config,json!({"models":{"default_profile":"fixture","services":{"fixture":{"base_url":format!("http://{addr}/v1"),"auth":{"type":"none"}}},"profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":8,"request_deadline_seconds":12}}}}).to_string()).unwrap();
    let model = tokio::spawn(async move {
        let mut bodies = Vec::new();
        for _ in 0..6 {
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
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            read.read_exact(&mut body).await.unwrap();
            bodies.push(String::from_utf8(body).unwrap());
            let body = "data: {\"id\":\"fixture\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"fixture-model\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"candidate\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
            write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
        bodies
    });
    let mut process = Process::new(env!("CARGO_BIN_EXE_clew"));
    process
        .args(["app-server", "--stdio", "--repo"])
        .arg(&repo)
        .arg("--config")
        .arg(&config)
        .current_dir(&repo)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("CLEW_LANG", "en")
        .env("CLEW_HOOK_TEST_TOKEN", "hook-environment-canary-917")
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for key in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        process.env_remove(key);
    }
    let mut client = Client::spawn(process, 8).unwrap();
    bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    start(&mut client, "first").await;
    completed(&mut client).await;
    assert!(!repo.join("project-marker").exists());
    assert_eq!(
        fs::read_to_string(repo.join("env-canary")).unwrap(),
        "hook-environment-canary-917"
    );
    let stdin = fs::read_to_string(repo.join("hook-stdin.json")).unwrap();
    assert!(!stdin.contains("hook-environment-canary-917"));
    assert!(stdin.contains("完成中文项目/文件.txt"));
    assert!(stdin.contains("[redacted]"));
    assert_eq!(fs::read_to_string(repo.join("rounds")).unwrap().trim(), "3");
    bounded(async {
        loop {
            if let Some(Frame::Event { event, .. }) = client.next_event().await {
                if event["type"] == "hook_notice"
                    && event["message"]
                        .as_str()
                        .is_some_and(|s| s.contains("late-native-failure"))
                {
                    break;
                }
            }
        }
    })
    .await;
    assert_eq!(
        bounded(client.request(Command::Ping)).await.unwrap()["busy"],
        false
    );
    let sources = query(&home, &repo, None).await;
    let hash = sources[1]["hash"].clone();
    query(
        &home,
        &repo,
        Some(json!({"action":"trust","layer":"project","hash":hash})),
    )
    .await;
    start(&mut client, "trusted").await;
    completed(&mut client).await;
    assert_eq!(
        fs::read_to_string(repo.join("project-marker"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    use std::io::Write;
    writeln!(
        fs::OpenOptions::new()
            .append(true)
            .open(&project_path)
            .unwrap()
    )
    .unwrap();
    start(&mut client, "changed").await;
    completed(&mut client).await;
    assert_eq!(
        fs::read_to_string(repo.join("project-marker"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let sources = query(&home, &repo, None).await;
    assert_eq!(sources[1]["trusted"], false);
    query(
        &home,
        &repo,
        Some(json!({"action":"trust","layer":"project","hash":sources[1]["hash"]})),
    )
    .await;
    query(
        &home,
        &repo,
        Some(json!({"action":"revoke","layer":"project"})),
    )
    .await;
    start(&mut client, "revoked").await;
    completed(&mut client).await;
    assert_eq!(
        fs::read_to_string(repo.join("project-marker"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let bodies = bounded(model).await.unwrap();
    assert_eq!(bodies.len(), 6);
    let first: Value = serde_json::from_str(&bodies[0]).unwrap();
    let instructions = first["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["role"] == "system" || message["role"] == "developer")
        .map(|message| message["content"].to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        instructions.contains("[redacted]"),
        "Hook feedback should reach the model after redaction"
    );
    assert!(!instructions.contains("hook-environment-canary-917"));
    assert!(bodies[1].contains("native-fix-again"));
    assert!(bodies[2].contains("native-fix-again"));
    bounded(client.request(Command::Close)).await.unwrap();
}

// Exercise the platform's real Hook shell, not a mock command runner.
fn shell(unix: &'static str, windows: &'static str) -> &'static str {
    if cfg!(windows) { windows } else { unix }
}
