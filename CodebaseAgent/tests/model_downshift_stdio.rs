//! Real CBA sidecar, two configured services with the same model ID, no real providers.
use codebase_agent::app_server_client::{
    Client,
    wire::{Command, Frame, VERSION},
};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

async fn start(root: &Path, profile: &str, resume: Option<&str>) -> Client {
    let home = root.join("home");
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_codebase-agent"));
    command
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("LOCALAPPDATA", &home)
        .env("XDG_DATA_HOME", &home)
        .env("XDG_CONFIG_HOME", &home)
        .env("APPDATA", &home)
        .env("CODEBASE_AGENT_LANG", "en")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", home.join("no-config"))
        .env("NO_PROXY", "127.0.0.1")
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .current_dir(root.join("repo"))
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .args(["app-server", "--stdio", "--profile", profile, "--config"])
        .arg(root.join("config.json"));
    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", dir);
    }
    if let Some(id) = resume {
        command.args(["--resume", id]);
    } else {
        command.arg("--repo").arg(root.join("repo"));
    }
    let client = Client::spawn(command, 32).unwrap();
    let hello = client
        .request(Command::HelloIdentity { version: VERSION })
        .await
        .unwrap();
    assert_eq!(hello["thread"], json!(resume));
    client
}

async fn turn(client: &mut Client, id: &str, prompt: &str) -> (String, Value) {
    assert_eq!(
        client
            .request(Command::Start {
                input_id: id.into(),
                text: prompt.into(),
                skills: vec![],
                desktop_user: false
            })
            .await
            .unwrap()["accepted"],
        true
    );
    let mut thread = None;
    while let Some(frame) = client.next_event().await {
        if let Frame::Event { event, .. } = frame {
            if let Some(id) = event["thread"].as_str() {
                thread = Some(id.to_owned());
            }
            if event["type"] == "turn_result" {
                return (thread.unwrap(), event);
            }
        }
    }
    panic!("missing real terminal event");
}
async fn close(client: Client) {
    assert_eq!(
        client.request(Command::Close).await.unwrap()["closed"],
        true
    );
    client.close().await.unwrap();
}

async fn model_request(listener: &TcpListener) -> (String, Value, tokio::net::tcp::OwnedWriteHalf) {
    let (stream, _) = listener.accept().await.unwrap();
    let (read, write) = stream.into_split();
    let mut read = BufReader::new(read);
    let mut first = String::new();
    read.read_line(&mut first).await.unwrap();
    let mut length = None;
    loop {
        let mut line = String::new();
        assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; length.unwrap()];
    read.read_exact(&mut body).await.unwrap();
    (
        first.split_ascii_whitespace().nth(1).unwrap().to_owned(),
        serde_json::from_slice(&body).unwrap(),
        write,
    )
}
async fn reply(mut target: tokio::net::tcp::OwnedWriteHalf, content: &str, usage: u64) {
    let step = json!({"id":"sample","object":"chat.completion.chunk","created":1,"model":"same-remote",
        "choices":[{"index":0,"delta":{"role":"assistant","content":content},"finish_reason":"stop"}],
        "usage":{"prompt_tokens":usage,"completion_tokens":10,"total_tokens":usage+10}});
    let body = format!("data: {step}\n\ndata: [DONE]\n\n");
    target.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
}

#[tokio::test]
async fn cold_and_live_use_exact_previous_service_with_same_remote_model_once() {
    for reopen in [false, true] {
        timeout(Duration::from_secs(25), async {
        let root = tempfile::tempdir().unwrap();
        for dir in ["home", "repo"] { std::fs::create_dir(root.path().join(dir)).unwrap(); }
        let skill = root.path().join("repo/.agents/skills/fixture-method");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: fixture-method\ndescription: loopback only\n---\nNEW_SKILL_BODY_ONLY_TARGET\n").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let service = |id| json!({"base_url":format!("http://{address}/{id}/v1"),"auth":{"type":"none"}});
        let profile = |id, capacity| json!({"service":id,"model":"same-remote","protocol":"chat_completions",
            "context_window_tokens":capacity,"max_output_tokens":512,"output_reserve_tokens":512,"compact_threshold_tokens":capacity/2,
            "connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":5,"request_deadline_seconds":10});
        std::fs::write(root.path().join("config.json"), json!({"models": {"default_profile":"old-profile",
            "services":{"old-instance":service("old"),"new-instance":service("new"),"other-instance":service("wrong")},
            "profiles":{"old-profile":profile("old-instance",800_000),"new-profile":profile("new-instance",40_000),
                "other-profile":profile("other-instance",800_000)}}}).to_string()).unwrap();
        let fixture = tokio::spawn(async move {
            let (path, body, write) = model_request(&listener).await;
            assert_eq!(path,"/old/v1/chat/completions");
            assert!(body.to_string().contains("ORIGINAL_CONTEXT"));
            reply(write,&"prior established facts ".repeat(10_000),111).await;
            let (path, body, write) = model_request(&listener).await;
            assert_eq!(path,"/old/v1/chat/completions");
            assert!(body.to_string().contains("ORIGINAL_CONTEXT"));
            assert!(!body.to_string().contains("CONTINUE_VERBATIM"));
            assert!(!body.to_string().contains("NEW_SKILL_BODY_ONLY_TARGET"));
            assert!(body.get("tools").is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)));
            reply(write,"OLD_SERVICE_SUMMARY",222).await;
            let (path, body, write) = model_request(&listener).await;
            assert_eq!(path,"/new/v1/chat/completions");
            assert!(body.to_string().contains("OLD_SERVICE_SUMMARY"));
            assert!(body.to_string().contains("NEW_SKILL_BODY_ONLY_TARGET"));
            assert_eq!(body.to_string().matches("CONTINUE_VERBATIM").count(),1);
            reply(write,"NEW_SERVICE_DONE",333).await;
        });
        let mut old = start(root.path(),"old-profile",None).await;
        let (thread, first) = turn(&mut old,"initial","ORIGINAL_CONTEXT").await;
        assert_eq!(first["outcome"],"completed", "first turn did not complete");
        let mut target = if reopen {
            close(old).await;
            start(root.path(), "new-profile", Some(&thread)).await
        } else {
            let bytes = std::fs::read(root.path().join("config.json")).unwrap();
            let revision = ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref().iter()
                .map(|byte| format!("{byte:02x}")).collect();
            let selected = old.request(Command::SelectModel { profile:"new-profile".into(), revision, reasoning: None }).await.unwrap();
            assert_eq!(selected["problem"],Value::Null,"{selected}");
            old
        };
        let (same, last) = turn(&mut target,"next","CONTINUE_VERBATIM $fixture-method").await;
        assert_eq!(same,thread);
        assert_eq!(last["outcome"],"completed", "{last}");
        close(target).await;
        fixture.await.unwrap();
        let logs = root.path().join("home/.cba/threads");
        let path = std::fs::read_dir(logs).unwrap().flatten().map(|dir| dir.path().join(format!("{thread}.jsonl")))
            .find(|path| path.is_file()).unwrap();
        let raw = std::fs::read_to_string(path).unwrap();
        let records: Vec<Value> = raw.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let sample = records.iter().find(|r| r["event"] == "downshift_usage_recorded").unwrap();
        assert_eq!(sample["sample"]["model"]["service"], "old-instance");
        assert_eq!(sample["sample"]["input_tokens"], 222);
        assert_eq!(sample["step_id"],Value::Null);
        assert!(!raw.contains(&format!("http://{address}")));
        assert_eq!(raw.matches("CONTINUE_VERBATIM").count(),1);
    }).await.unwrap();
    }
}
