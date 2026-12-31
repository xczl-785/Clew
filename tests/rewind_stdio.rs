//! Actual app-server/session/editing lifecycle, synthetic loopback model only.
use clew::app_server_client::{
    Client,
    wire::{Command, Frame, VERSION},
};
use clew::rewind::service::{RewindCommand, RewindMode};
use serde_json::{Value, json};
use std::{fs, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command as Process,
};
async fn bounded<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(40), f)
        .await
        .expect("rewind fixture timeout")
}
// Exercise the packaged lookup without teaching production code to accept a
// test-only environment override or modifying the shared Cargo target directory.
fn fixture_executable(root: &std::path::Path, commands: bool) -> std::path::PathBuf {
    let executable = std::path::PathBuf::from(env!("CARGO_BIN_EXE_clew"));
    #[cfg(windows)]
    if commands {
        let helper = std::env::var_os("MXC_TEST_HELPER")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                executable
                    .parent()
                    .unwrap()
                    .join("mxc/0.1.0/mxc-helper.exe")
            });
        assert!(
            helper.is_file(),
            "Windows command tests need MXC_TEST_HELPER pointing to a built mxc-helper.exe, or the packaged sibling mxc/0.1.0/mxc-helper.exe"
        );
        let stage = root.join("application");
        let helper_dir = stage.join("mxc/0.1.0");
        fs::create_dir_all(&helper_dir).unwrap();
        fs::copy(helper, helper_dir.join("mxc-helper.exe")).unwrap();
        let staged = stage.join("clew.exe");
        fs::copy(executable, &staged).unwrap();
        return staged;
    }
    let _ = (root, commands);
    executable
}
async fn exercise(git: bool) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let repo = dir.path().join("repo");
    fs::create_dir_all(home.join(".clew")).unwrap();
    fs::create_dir(&repo).unwrap();
    if git {
        assert!(
            std::process::Command::new("git")
                .arg("init")
                .arg(&repo)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    fs::write(repo.join("A.txt"), "before\n").unwrap();
    fs::write(repo.join("U.txt"), "user uncommitted\n").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let config = dir.path().join("config.json");
    fs::write(&config,json!({"models":{"default_profile":"fixture","services":{"fixture":{"base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},"profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":12,"request_deadline_seconds":25}}}}).to_string()).unwrap();
    let server = tokio::spawn(async move {
        let mut bodies = vec![];
        for step in 0..(if git { 5 } else { 4 }) {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut reader = BufReader::new(read);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(l) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = l.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).await.unwrap();
            bodies.push(serde_json::from_slice::<Value>(&bytes).unwrap());
            let (delta, finish) = if step == 0 {
                (
                    json!({"role":"assistant","tool_calls":[{"index":0,"id":"patch-one","type":"function","function":{"name":"apply_patch","arguments":json!({"patch":"*** Begin Patch\n*** Update File: A.txt\n@@\n-before\n+after\n*** Add File: C.txt\n+created\n*** End Patch"}).to_string()}}]}),
                    "tool_calls",
                )
            } else if step == 1 && git {
                let command = if cfg!(windows) {
                    "[IO.File]::WriteAllText((Join-Path (Get-Location).Path 'B.txt'),'shell generated',(New-Object Text.UTF8Encoding($false)))"
                } else {
                    "printf 'shell generated' > B.txt"
                };
                (
                    json!({"role":"assistant","tool_calls":[{"index":0,"id":"command-two","type":"function","function":{"name":"run_command","arguments":json!({"command":command,"timeout":10}).to_string()}}]}),
                    "tool_calls",
                )
            } else {
                (json!({"role":"assistant","content":"finished"}), "stop")
            };
            let chunk = json!({"id":format!("rewind-{step}"),"object":"chat.completion.chunk","created":1,"model":"fixture-model","choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
            let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
        bodies
    });
    let executable = fixture_executable(dir.path(), git);
    let mut process = Process::new(executable);
    process
        .args(["app-server", "--stdio", "--repo"])
        .arg(&repo)
        .arg("--config")
        .arg(config)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("CLEW_LANG", "en")
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .current_dir(&repo)
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for name in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        process.env_remove(name);
    }
    let mut client = Client::spawn(process, 8).unwrap();
    let _identity = bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    bounded(client.request(Command::Start {
        desktop_user: false,
        input_id: "rewind-fixture".into(),
        text: "Modify A and create C; generate B via shell when requested.".into(),
        skills: vec![],
    }))
    .await
    .unwrap();
    bounded(async {
        loop {
            if let Some(Frame::Event { event, .. }) = client.next_event().await {
                if event["type"] == "turn_result" {
                    assert_eq!(event["outcome"], "completed", "{event}");
                    break;
                }
            }
        }
    })
    .await;
    assert_eq!(fs::read_to_string(repo.join("A.txt")).unwrap(), "after\n");
    assert!(repo.join("C.txt").exists());
    if git {
        assert!(repo.join("B.txt").exists());
    }
    let list = bounded(client.request(Command::Rewind {
        request: RewindCommand::List,
    }))
    .await
    .unwrap();
    let id = list["points"][0]["id"].as_str().unwrap().to_string();
    let p = bounded(client.request(Command::Rewind {
        request: RewindCommand::Preview {
            id: id.clone(),
            diff_offset: 0,
        },
    }))
    .await
    .unwrap();
    assert!(p["diff"].as_str().unwrap().contains("before"));
    let result = bounded(client.request(Command::Rewind {
        request: RewindCommand::Confirm {
            id,
            token: p["token"].as_str().unwrap().into(),
            mode: RewindMode::Code,
            overwrite: false,
            target_id: "fork-unused".into(),
        },
    }))
    .await
    .unwrap();
    assert_eq!(result["restored"], true);
    assert_eq!(fs::read_to_string(repo.join("A.txt")).unwrap(), "before\n");
    assert!(!repo.join("C.txt").exists());
    assert!(!repo.join("B.txt").exists());
    assert_eq!(
        fs::read_to_string(repo.join("U.txt")).unwrap(),
        "user uncommitted\n"
    );
    for turn in 0..2 {
        bounded(client.request(Command::Start {
            desktop_user: false,
            input_id: format!("after-restore-{turn}"),
            text: "Describe the current state without changing files.".into(),
            skills: vec![],
        }))
        .await
        .unwrap();
        bounded(async {
            loop {
                if let Some(Frame::Event { event, .. }) = client.next_event().await {
                    if event["type"] == "turn_result" {
                        assert_eq!(event["outcome"], "completed", "{event}");
                        break;
                    }
                }
            }
        })
        .await;
    }
    bounded(client.request(Command::Close)).await.unwrap();
    bounded(client.close()).await.unwrap();
    let requests = bounded(server).await.unwrap();
    let reminder = "User explicitly restored workspace code";
    assert!(requests[requests.len() - 2].to_string().contains(reminder));
    assert!(!requests[requests.len() - 1].to_string().contains(reminder));
    if !git {
        async fn cold(
            home: &std::path::Path,
            repo: &std::path::Path,
            thread: &str,
            request: Value,
        ) -> Value {
            let mut process = Process::new(env!("CARGO_BIN_EXE_clew"));
            process
                .arg("desktop-data")
                .env("HOME", home)
                .env("USERPROFILE", home)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let mut child = process.spawn().unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(
                    json!({"op":"rewind","repo":repo,"id":thread,"request":request})
                        .to_string()
                        .as_bytes(),
                )
                .await
                .unwrap();
            let out = bounded(child.wait_with_output()).await.unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stdout)
            );
            serde_json::from_slice(&out.stdout).unwrap()
        }
        let thread = list["threadId"].as_str().unwrap();
        let undo = result["undoId"].as_str().unwrap();
        let p = cold(&home, &repo, thread, json!({"op":"preview","id":undo})).await;
        let r=cold(&home,&repo,thread,json!({"op":"confirm","id":undo,"token":p["token"],"mode":"code","overwrite":false,"target_id":"fork-unused"})).await;
        assert_eq!(r["restored"], true);
        assert_eq!(fs::read_to_string(repo.join("A.txt")).unwrap(), "after\n");
        assert!(repo.join("C.txt").exists());
    }
}
#[tokio::test]
async fn production_rewind_git_edit_and_command() {
    exercise(true).await;
}
#[tokio::test]
async fn production_rewind_plain_editing() {
    exercise(false).await;
}
