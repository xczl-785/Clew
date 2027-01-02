//! Real executable with private stdio and a loopback-only synthetic provider.
use clew::app_server_client::{
    Client,
    wire::{Command, Frame, MAX_FRAME, Request, SkillReference, VERSION, read_frame, write_frame},
};
use clew::approvals::ApprovalMode;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command as Process,
    sync::oneshot,
    time::timeout,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "cba-stdio-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("home")).unwrap();
        fs::create_dir(root.join("repo")).unwrap();
        fs::write(root.join("config.json"), "{}").unwrap();
        Self(root)
    }

    fn has_thread(&self) -> bool {
        fn has_jsonl(dir: &std::path::Path) -> bool {
            std::fs::read_dir(dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    let path = entry.path();
                    if path.is_dir() {
                        has_jsonl(&path)
                    } else {
                        path.extension().is_some_and(|suffix| suffix == "jsonl")
                    }
                })
        }
        has_jsonl(&self.0.join("home/.clew/threads"))
    }

    fn process(&self) -> Process {
        self.process_for(None)
    }

    fn process_for(&self, thread: Option<&str>) -> Process {
        let mut cmd = self.command();
        cmd.args(["app-server", "--stdio"]);
        if let Some(id) = thread {
            cmd.args(["--resume", id]).current_dir(self.0.join("home"));
        } else {
            cmd.arg("--repo")
                .arg(self.0.join("repo"))
                .current_dir(self.0.join("repo"));
        }
        cmd.arg("--config")
            .arg(self.0.join("config.json"))
            .stderr(Stdio::null());
        cmd
    }
    fn command(&self) -> Process {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_clew"));
        cmd.current_dir(self.0.join("home"))
            .env("CLEW_LANG", "en")
            .env_remove("HTTP_PROXY")
            .env_remove("HTTPS_PROXY")
            .env_remove("ALL_PROXY")
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("all_proxy")
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env("HOME", self.0.join("home"))
            .env("USERPROFILE", self.0.join("home"))
            .env("LOCALAPPDATA", self.0.join("home"))
            .env("XDG_DATA_HOME", self.0.join("home"))
            .kill_on_drop(true);
        cmd
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    timeout(Duration::from_secs(7), future)
        .await
        .expect("app-server fixture deadline")
}

#[tokio::test]
async fn desktop_selected_skill_rejects_stale_choice_and_loads_exact_same_named_package() {
    use clew::skills::{SkillCatalog, SkillRoot, SkillSelection, SkillSource};

    let fixture = Fixture::new();
    let root = fixture.0.join("repo/.agents/skills");
    for (directory, body) in [
        ("first", "EXACT_SELECTED_BODY"),
        ("other", "UNSELECTED_BODY"),
    ] {
        let package = root.join(directory);
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("SKILL.md"),
            format!("---\nname: matched\ndescription: {directory} choice\n---\n{body}\n"),
        )
        .unwrap();
    }
    let catalog = SkillCatalog::discover(
        &[SkillRoot {
            path: root,
            source: SkillSource::Project,
        }],
        &[],
        Default::default(),
        &clew::TurnCancellation::new(),
    )
    .unwrap();
    let reference = |description| {
        let entry = catalog
            .entries()
            .iter()
            .find(|entry| entry.package.description() == description)
            .unwrap();
        SkillReference {
            id: SkillSelection::from_entry(entry).reference_id(),
            name: "matched".into(),
        }
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    fs::write(
        fixture.0.join("config.json"),
        json!({"models":{"default_profile":"fixture","services":{"fixture":{"base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},"profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":8,"request_deadline_seconds":12}}}}).to_string(),
    ).unwrap();
    let mut client = Client::spawn(fixture.process(), 8).unwrap();
    bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    assert_eq!(
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![SkillReference {
                id: "0".repeat(64),
                name: "matched".into()
            }],
            input_id: "invalid".into(),
            text: "Use $matched".into(),
        }))
        .await
        .unwrap_err(),
        "skill_selection_unavailable",
    );
    assert_eq!(
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![reference("first choice")],
            input_id: "missing-visible-reference".into(),
            text: "Use `$matched` only as an example".into(),
        }))
        .await
        .unwrap_err(),
        "invalid_skill_selection",
    );
    assert!(!fixture.has_thread());

    async fn model_request(listener: &TcpListener) -> (String, tokio::net::tcp::OwnedWriteHalf) {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, write) = stream.into_split();
        let mut read = BufReader::new(read);
        let mut length = None;
        loop {
            let mut header = String::new();
            assert_ne!(read.read_line(&mut header).await.unwrap(), 0);
            if header == "\r\n" {
                break;
            }
            if let Some(size) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                length = Some(size.trim().parse::<usize>().unwrap());
            }
        }
        let mut body = vec![0; length.unwrap()];
        read.read_exact(&mut body).await.unwrap();
        (String::from_utf8(body).unwrap(), write)
    }
    async fn answer(mut write: tokio::net::tcp::OwnedWriteHalf) {
        let body = "data: {\"id\":\"fixture\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"fixture-model\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Done\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    }
    let (arrived, waiting) = oneshot::channel();
    let (release, held) = oneshot::channel();
    let model = tokio::spawn(async move {
        let (body, write) = model_request(&listener).await;
        assert!(body.contains("EXACT_SELECTED_BODY"));
        assert!(!body.contains("UNSELECTED_BODY"));
        arrived.send(()).unwrap();
        held.await.unwrap();
        answer(write).await;
        let (body, write) = model_request(&listener).await;
        assert!(body.contains("now use $matched"));
        assert!(body.contains("UNSELECTED_BODY"));
        answer(write).await;
    });
    let response = bounded(client.request(Command::Start {
        desktop_user: false,
        skills: vec![reference("first choice")],
        input_id: "valid".into(),
        text: "Use $matched".into(),
    }))
    .await
    .unwrap();
    assert_eq!(response["accepted"], true);
    let turn = bounded(async {
        while let Some(frame) = client.next_event().await {
            if let Frame::Event { event, .. } = frame {
                if event["type"] == "turn_started" {
                    return event["turn"].as_u64().unwrap();
                }
            }
        }
        panic!("missing turn start");
    })
    .await;
    bounded(waiting).await.unwrap();
    assert_eq!(
        bounded(client.request(Command::Steer {
            turn,
            skills: vec![reference("other choice")],
            input_id: "steer".into(),
            text: "now use $matched".into(),
        }))
        .await
        .unwrap()["accepted"],
        true
    );
    release.send(()).unwrap();
    bounded(model).await.unwrap();
    bounded(async {
        while let Some(frame) = client.next_event().await {
            if let Frame::Event { event, .. } = frame {
                if event["type"] == "turn_result" {
                    assert_eq!(event["outcome"], "completed");
                    return;
                }
            }
        }
        panic!("missing turn result");
    })
    .await;
    bounded(client.close()).await.unwrap();
    assert!(fixture.has_thread());
}

#[tokio::test]
async fn subprocess_request_correlation_and_stale_commands_without_a_model() {
    let fixture = Fixture::new();
    let client = Client::spawn(fixture.process(), 3).unwrap();
    assert!(bounded(client.request(Command::Ping)).await.is_err());
    let hello = bounded(client.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
    assert_eq!(hello["version"], VERSION);
    assert_eq!(
        hello["repo"],
        fixture
            .0
            .join("repo")
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert!(hello["thread"].is_null());
    let status = bounded(client.request(Command::PermissionState))
        .await
        .unwrap();
    assert_eq!(status["mode"], "ask");
    assert_eq!(status["autoAvailable"], false);
    let version = status["version"].as_u64().unwrap();
    let chosen = bounded(client.request(Command::SetPermissionMode {
        mode: ApprovalMode::FullAccess,
        version,
    }))
    .await
    .unwrap();
    assert_eq!(chosen["mode"], "full_access");
    assert_ne!(chosen["version"], version);
    assert!(
        bounded(client.request(Command::SetPermissionMode {
            mode: ApprovalMode::Ask,
            version,
        }))
        .await
        .is_err()
    );
    assert_eq!(
        bounded(client.request(Command::PermissionState))
            .await
            .unwrap(),
        chosen
    );
    let handle = client.handle();
    let (a, b) = bounded(async {
        tokio::join!(client.request(Command::Ping), handle.request(Command::Ping))
    })
    .await;
    assert_eq!(a.unwrap()["busy"], false);
    assert_eq!(b.unwrap()["busy"], false);
    assert!(
        bounded(client.request(Command::Approval {
            request_id: 1,
            decision: clew::app_server_client::wire::HumanDecision::Once
        }))
        .await
        .is_err()
    );
    assert!(
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "synthetic".into(),
            text: "not sent".into()
        }))
        .await
        .is_err()
    );
    assert_eq!(
        bounded(client.request(Command::Close)).await.unwrap()["closed"],
        true
    );
    bounded(client.close()).await.unwrap();
    assert!(!fixture.has_thread());
}

#[tokio::test]
async fn slow_presentation_over_real_subprocess_preserves_replies_and_committed_order() {
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let config = json!({"models":{"default_profile":"fixture","services":{"fixture":{
        "base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
        "profiles":{"fixture":{"service":"fixture","model":"fixture-model",
            "protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,
            "output_reserve_tokens":1024,"compact_threshold_tokens":40960,
            "connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":8,"request_deadline_seconds":12}}}});
    fs::write(fixture.0.join("config.json"), config.to_string()).unwrap();
    let (arrived, arrival) = oneshot::channel();
    let (release, held) = oneshot::channel();
    let fake_model = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (r, mut w) = stream.into_split();
        let mut r = BufReader::new(r);
        let mut line = String::new();
        r.read_line(&mut line).await.unwrap();
        assert!(line.contains("/v1/chat/completions"), "{line:?}");
        let mut len = None;
        loop {
            line.clear();
            r.read_line(&mut line).await.unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                assert!(
                    !name.eq_ignore_ascii_case("authorization"),
                    "synthetic fixture requires no credentials"
                );
                if name.eq_ignore_ascii_case("content-length") {
                    len = Some(value.trim().parse().unwrap());
                }
            }
        }
        let mut body = vec![0; len.unwrap()];
        r.read_exact(&mut body).await.unwrap();
        let request: Value = serde_json::from_slice(&body).unwrap();
        assert!(
            request["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["content"] == "fixture question")
        );
        arrived.send(()).unwrap();
        held.await.unwrap();
        let delta = json!({"id":"fixture","object":"chat.completion.chunk","created":1,"model":"fixture-model",
            "choices":[{"index":0,"delta":{"role":"assistant","content":"fixture response"},"finish_reason":"stop"}]});
        let body = format!("data: {delta}\n\ndata: [DONE]\n\n");
        w.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    });
    let mut process = fixture.process();
    process.args(["--permission-mode", "auto"]);
    let mut client = Client::spawn(process, 2).unwrap();
    bounded(client.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
    let draft = bounded(client.request(Command::PermissionState))
        .await
        .unwrap();
    assert_eq!(draft["mode"], "auto");
    assert_eq!(draft["autoAvailable"], true);
    assert!(!fixture.has_thread());
    bounded(client.request(Command::FileCandidates {
        query: "editing".into(),
        include_ignored: false,
    }))
    .await
    .unwrap();
    bounded(client.request(Command::Start {
        desktop_user: false,
        skills: vec![],
        input_id: "fixture-id".into(),
        text: "fixture question".into(),
    }))
    .await
    .unwrap();
    bounded(arrival).await.unwrap();
    let active = bounded(client.request(Command::PermissionState))
        .await
        .unwrap();
    assert_eq!(active["mode"], "auto");
    assert_eq!(active["autoAvailable"], true);
    assert_ne!(active["version"], draft["version"]);
    let active_version = active["version"].as_u64().unwrap();
    let changed = bounded(client.request(Command::SetPermissionMode {
        mode: ApprovalMode::FullAccess,
        version: active_version,
    }))
    .await
    .unwrap();
    assert_eq!(changed["mode"], "full_access");
    assert_eq!(
        bounded(client.request(Command::FileCandidates {
            query: "inside-turn".into(),
            include_ignored: false
        }))
        .await
        .unwrap(),
        json!({"status":"deferred","items":[]})
    );
    // Deliberately don't call next_event until after the foreground requests.
    assert_eq!(
        bounded(client.request(Command::Ping)).await.unwrap()["busy"],
        true
    );
    assert!(
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "other".into(),
            text: "must not start".into()
        }))
        .await
        .is_err()
    );
    release.send(()).unwrap();
    bounded(async {
        loop {
            if client.request(Command::Ping).await.unwrap()["busy"] == false {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    let mut reliable = Vec::new();
    bounded(async {
        loop {
            if let Some(Frame::Event { seq, event }) = client.next_event().await {
                if seq > 0 {
                    reliable.push((seq, event.clone()));
                }
                if event["type"] == "turn_result" {
                    break;
                }
            }
        }
    })
    .await;
    assert_eq!(
        reliable.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(),
        (1..=reliable.len() as u64).collect::<Vec<_>>()
    );
    let find = |kind: &str| {
        reliable
            .iter()
            .position(|(_, event)| event["type"] == kind)
            .unwrap()
    };
    let input = find("input_recorded");
    let answer = find("assistant_committed");
    assert!(
        input < answer
            && answer < find("turn_completed")
            && find("turn_completed") < find("turn_result")
    );
    assert_eq!(reliable[input].1["input_id"], "fixture-id");
    assert_eq!(reliable[answer].1["content"], "fixture response");
    assert_eq!(
        bounded(client.request(Command::PermissionState))
            .await
            .unwrap(),
        changed
    );
    let thread = reliable[answer].1["thread"].as_str().unwrap();
    let mut data = fixture
        .command()
        .arg("desktop-data")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let query = json!({"op":"threadPermission","repo":fixture.0.join("repo"),"id":thread});
    data.stdin
        .take()
        .unwrap()
        .write_all(query.to_string().as_bytes())
        .await
        .unwrap();
    let output = bounded(data.wait_with_output()).await.unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"mode":"full_access"})
    );
    bounded(client.request(Command::Close)).await.unwrap();
    bounded(client.close()).await.unwrap();
    bounded(fake_model).await.unwrap();
    let restored = Client::spawn(fixture.process_for(Some(thread)), 2).unwrap();
    let reply = bounded(restored.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
    assert_eq!(
        bounded(restored.request(Command::PermissionState))
            .await
            .unwrap()["mode"],
        "full_access"
    );
    let history = reply["restored"]["conversation"].as_array().unwrap();
    assert_eq!(
        history
            .iter()
            .filter(|entry| entry["text"] == "fixture response")
            .count(),
        1
    );
    assert_eq!(
        history
            .iter()
            .filter(|entry| entry["text"] == "fixture question")
            .count(),
        1
    );
    bounded(restored.request(Command::Close)).await.unwrap();
    bounded(restored.close()).await.unwrap();
    let metadata = Client::spawn(fixture.process_for(Some(thread)), 2).unwrap();
    let identity = bounded(metadata.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    assert_eq!(identity["thread"], thread);
    assert_eq!(
        identity["repo"],
        fixture
            .0
            .join("repo")
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert!(
        identity["restored"].is_null(),
        "desktop history is read separately"
    );
    bounded(metadata.request(Command::Close)).await.unwrap();
    bounded(metadata.close()).await.unwrap();
}

#[tokio::test]
async fn archived_managed_id_is_hidden_and_never_resumes_until_explicit_restore() {
    use clew::{ConversationCatalog, JsonlThreadStore, local_data_root::LocalDataRoot};

    let f = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    fs::write(
        f.0.join("config.json"),
        json!({
            "models": {"default_profile":"fixture","services":{"fixture":{
                "base_url":format!("http://{address}/v1"),
                "auth":{"type":"none"}
            }},"profiles":{"fixture":{"service":"fixture","model":"fixture-model",
                "protocol":"chat_completions","context_window_tokens":65536,
                "max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960,"connect_timeout_seconds":2,
                "wait_notice_seconds":1,"read_timeout_seconds":8,"request_deadline_seconds":12}}}
        })
        .to_string(),
    )
    .unwrap();
    let model = tokio::spawn(async move {
        for (question, answer) in [
            ("first question", "first answer"),
            ("after restore", "second answer"),
        ] {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            let mut read = BufReader::new(read);
            let mut line = String::new();
            read.read_line(&mut line).await.unwrap();
            assert!(line.contains("/v1/chat/completions"), "{line:?}");
            let mut len = None;
            loop {
                line.clear();
                assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((key, value)) = line.split_once(':') {
                    assert!(!key.eq_ignore_ascii_case("authorization"));
                    if key.eq_ignore_ascii_case("content-length") {
                        len = Some(value.trim().parse().unwrap());
                    }
                }
            }
            let mut body = vec![0; len.unwrap()];
            read.read_exact(&mut body).await.unwrap();
            let req: Value = serde_json::from_slice(&body).unwrap();
            let messages = req["messages"].as_array().unwrap();
            assert!(messages.iter().any(|v| v["content"] == question));
            if question == "after restore" {
                assert!(messages.iter().any(|v| v["content"] == "first question"));
                assert!(messages.iter().any(|v| v["content"] == "first answer"));
            }
            let delta = json!({"id":"fixture","object":"chat.completion.chunk","created":1,"model":"fixture-model",
                "choices":[{"index":0,"delta":{"role":"assistant","content":answer},"finish_reason":"stop"}]});
            let body = format!("data: {delta}\n\ndata: [DONE]\n\n");
            write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });

    async fn maintenance(f: &Fixture, args: &[&str]) -> std::process::Output {
        bounded(f.command().args(args).output()).await.unwrap()
    }
    fn success_json(o: std::process::Output) -> Value {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice(&o.stdout).unwrap()
    }
    async fn find_answer(client: &mut Client, text: &str) -> String {
        bounded(async {
            let mut thread = None;
            while let Some(frame) = client.next_event().await {
                if let Frame::Event { event, .. } = frame {
                    if event["type"] == "assistant_committed" && event["content"] == text {
                        thread = event["thread"].as_str().map(str::to_owned);
                    }
                    if event["type"] == "turn_result" {
                        break;
                    }
                }
            }
            thread.expect("actual committed answer with durable ID")
        })
        .await
    }

    let root = LocalDataRoot::new(f.0.join("home/.clew"));
    let repo = f.0.join("repo");
    let repo = repo.to_str().unwrap();
    for archived in [false, true] {
        let mut args = vec!["thread", "list", "--repo", repo];
        if archived {
            args.push("--archived");
        }
        let empty = success_json(maintenance(&f, &args).await);
        assert_eq!(empty["threads"], json!([]));
        assert_eq!(empty["archived"], archived);
        assert!(
            !root.threads_dir().exists(),
            "a catalog query must not seed threads"
        );
        assert_eq!(
            fs::read_dir(repo).unwrap().count(),
            0,
            "a catalog query must not write a project"
        );
    }

    let mut client = Client::spawn(f.process(), 4).unwrap();
    bounded(client.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
    bounded(client.request(Command::Start {
        desktop_user: false,
        skills: vec![],
        input_id: "first".into(),
        text: "first question".into(),
    }))
    .await
    .unwrap();
    let id = find_answer(&mut client, "first answer").await;
    let found = ConversationCatalog::find_thread(&root, &id).unwrap();
    let path = found.path().to_owned();
    let saved_perms = path.with_extension("permissions.json");
    let log_before = fs::read(&path).unwrap();
    let perms_before = fs::read(&saved_perms).unwrap();

    // This is a held writer in another actual stdio process. Do not stop it.
    for action in ["archive", "restore"] {
        let locked = maintenance(&f, &["thread", action, "--id", &id]).await;
        assert_eq!(locked.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&locked.stderr).contains("open in another process"));
    }
    let invalid = maintenance(&f, &["thread", "archive", "--id", path.to_str().unwrap()]).await;
    assert_eq!(invalid.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&invalid.stderr)
            .contains("--id requires a complete managed conversation ID")
    );
    assert_eq!(
        bounded(client.request(Command::Ping)).await.unwrap()["busy"],
        false
    );
    bounded(client.request(Command::Close)).await.unwrap();
    bounded(client.close()).await.unwrap();

    let other = f.0.join("other-repo");
    fs::create_dir(&other).unwrap();
    let partitions = fs::read_dir(root.threads_dir()).unwrap().count();
    let empty_other =
        success_json(maintenance(&f, &["thread", "list", "--repo", other.to_str().unwrap()]).await);
    assert_eq!(empty_other["threads"], json!([]));
    assert_eq!(
        fs::read_dir(root.threads_dir()).unwrap().count(),
        partitions
    );
    let absent = f.0.join("absent-repo");
    let unavailable =
        maintenance(&f, &["thread", "list", "--repo", absent.to_str().unwrap()]).await;
    assert_eq!(unavailable.status.code(), Some(1));
    assert!(!absent.exists());
    assert_eq!(
        fs::read_dir(root.threads_dir()).unwrap().count(),
        partitions
    );

    let list = success_json(maintenance(&f, &["thread", "list", "--repo", repo]).await);
    assert_eq!(list["threads"][0]["thread_id"], id);
    assert_eq!(list["archived"], false);
    let archived = success_json(maintenance(&f, &["thread", "archive", "--id", &id]).await);
    assert_eq!(archived["thread_id"], id);
    assert_eq!(archived["archived"], true);
    let repeat = success_json(maintenance(&f, &["thread", "archive", "--id", &id]).await);
    assert_eq!(repeat, archived);
    let list = success_json(maintenance(&f, &["thread", "list", "--repo", repo]).await);
    assert_eq!(list["threads"], json!([]));
    let archives =
        success_json(maintenance(&f, &["thread", "list", "--archived", "--repo", repo]).await);
    assert_eq!(archives["threads"][0]["thread_id"], id);
    assert_eq!(archives["archived"], true);
    assert!(
        JsonlThreadStore::inspect(&path).is_ok(),
        "archive remains readable"
    );

    for stdio in [false, true] {
        let mut cmd = if stdio {
            f.process_for(Some(&id))
        } else {
            let mut cmd = f.command();
            cmd.args(["--resume", &id]);
            cmd
        };
        let rejected = bounded(cmd.stderr(Stdio::piped()).output()).await.unwrap();
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(
            rejected.stdout.is_empty(),
            "no fake hello or fresh conversation"
        );
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains("thread restore --id"),
            "{rejected:?}"
        );
    }
    let summary = f.0.join("home/summary.md");
    fs::write(&summary, "synthetic compact summary").unwrap();
    let compact = maintenance(
        &f,
        &[
            "thread",
            "compact",
            "--state",
            path.to_str().unwrap(),
            "--summary-file",
            summary.to_str().unwrap(),
        ],
    )
    .await;
    assert_eq!(compact.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&compact.stderr).contains("thread restore --id"));
    assert_eq!(fs::read(&path).unwrap(), log_before);
    assert_eq!(fs::read(&saved_perms).unwrap(), perms_before);
    let restored = success_json(maintenance(&f, &["thread", "restore", "--id", &id]).await);
    assert_eq!(restored["thread_id"], id);
    assert_eq!(restored["archived"], false);
    let archives =
        success_json(maintenance(&f, &["thread", "list", "--repo", repo, "--archived"]).await);
    assert_eq!(archives["threads"], json!([]));
    assert_eq!(fs::read(&path).unwrap(), log_before);
    assert_eq!(fs::read(&saved_perms).unwrap(), perms_before);

    let mut resumed = Client::spawn(f.process_for(Some(&id)), 4).unwrap();
    let hello = bounded(resumed.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
    let history = hello["restored"]["conversation"].as_array().unwrap();
    assert!(history.iter().any(|entry| entry["text"] == "first answer"));
    bounded(resumed.request(Command::Start {
        desktop_user: false,
        skills: vec![],
        input_id: "second".into(),
        text: "after restore".into(),
    }))
    .await
    .unwrap();
    assert_eq!(find_answer(&mut resumed, "second answer").await, id);
    bounded(resumed.request(Command::Close)).await.unwrap();
    bounded(resumed.close()).await.unwrap();
    bounded(model).await.unwrap();
    let reopened = ConversationCatalog::find_thread(&root, &id).unwrap();
    assert_eq!(reopened.path(), path);
    assert_eq!(
        reopened.user_messages(),
        &["first question", "after restore"]
    );
    assert_eq!(fs::read(&saved_perms).unwrap(), perms_before);
}

#[tokio::test]
async fn subprocess_exits_on_invalid_or_oversized_frames_without_starting_session() {
    for malformed in [vec![b'x'; MAX_FRAME + 1], b"{\"id\":1".to_vec()] {
        let fixture = Fixture::new();
        let mut process = fixture.process();
        process
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        let mut child = process.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        write_frame(
            &mut input,
            &Request {
                id: 1,
                command: Command::Hello { version: VERSION },
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            bounded(read_frame::<Frame>(&mut output)).await.unwrap(),
            Some(Frame::Response {
                id: 1,
                result: Ok(_)
            })
        ));
        bounded(input.write_all(&malformed)).await.unwrap();
        drop(input);
        assert!(!bounded(child.wait()).await.unwrap().success());
        assert!(!fixture.has_thread());
    }
}

#[tokio::test]
async fn desktop_file_suggestions_are_scoped_paths_not_turns() {
    let fixture = Fixture::new();
    let repo = fixture.0.join("repo").canonicalize().unwrap();
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join("src/readme.md"), "BODY-NEVER-RETURNED").unwrap();
    fs::write(repo.join("src/read-hidden.md"), "IGNORED-BODY").unwrap();
    fs::write(repo.join("src/read-secret.md"), "DENIED-BODY").unwrap();
    fs::write(repo.join(".gitignore"), "src/read-hidden.md\n").unwrap();
    fs::write(
        fixture.0.join("config.json"),
        json!({"permissions":{"denied":[repo.join("src/read-secret.md")]}}).to_string(),
    )
    .unwrap();
    let client = Client::spawn(fixture.process(), 3).unwrap();
    bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    for include in [false, true] {
        let result = bounded(async {
            loop {
                let res = client
                    .request(Command::FileCandidates {
                        query: "read".into(),
                        include_ignored: include,
                    })
                    .await
                    .unwrap();
                if matches!(res["status"].as_str(), Some("ready" | "limited")) {
                    break res;
                }
                assert_eq!(res["status"], "searching", "{res}");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        let rows = result["items"].as_array().unwrap();
        assert!(rows.iter().any(|r| r["path"] == "src/readme.md"));
        assert_eq!(
            rows.iter().any(|r| r["path"] == "src/read-hidden.md"),
            include
        );
        assert!(!result.to_string().contains("read-secret"));
        assert!(!result.to_string().contains("BODY"));
    }
    let closed = bounded(client.request(Command::FileCandidates {
        query: String::new(),
        include_ignored: false,
    }))
    .await
    .unwrap();
    assert_eq!(closed["status"], "empty");
    assert_eq!(closed["items"], json!([]));
    assert!(
        bounded(client.request(Command::FileCandidates {
            query: "x".repeat(257),
            include_ignored: false
        }))
        .await
        .is_err()
    );
    bounded(client.request(Command::FileCandidates {
        query: "again".into(),
        include_ignored: false,
    }))
    .await
    .unwrap();
    bounded(client.close()).await.unwrap();
    assert!(!fixture.has_thread());
}

#[tokio::test]
async fn desktop_reasoning_cas_does_not_replace_an_existing_threads_working_reasoning() {
    let f = Fixture::new();
    let sidecar_config = f.0.join("home/.clew/config.json");
    fs::create_dir_all(sidecar_config.parent().unwrap()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let profile = json!({
        "service":"fixture","model":"fixture-model","protocol":"chat_completions",
        "context_window_tokens":65536,"max_output_tokens":1024,
        "output_reserve_tokens":1024,"compact_threshold_tokens":40960,
        "reasoning":{"mode":"enabled","effort":"low"}
    });
    fs::write(&sidecar_config, json!({"models":{
        "default_profile":"fixture",
        "services":{"fixture":{"base_url":format!("http://{address}/v1"),
            "auth":{"type":"none"},"reasoning":{"dialect":"deepseek","supported_levels":["low","high"]}}},
        "profiles":{"fixture":profile,"other":profile}
    }}).to_string()).unwrap();
    let (arrived, first_received) = oneshot::channel();
    let (release, held) = oneshot::channel();
    let model = tokio::spawn(async move {
        let mut first = Some((arrived, held));
        for (question, effort) in [
            ("first fixture question", "low"),
            // The existing root thread has its own working reasoning.
            // Updating the shared profile is not a thread model selection.
            ("second fixture question", "low"),
        ] {
            let (stream, _) = listener.accept().await.unwrap();
            let (r, mut w) = stream.into_split();
            let mut r = BufReader::new(r);
            let mut line = String::new();
            r.read_line(&mut line).await.unwrap();
            assert!(line.contains("/v1/chat/completions"));
            let mut length = None;
            loop {
                line.clear();
                assert_ne!(r.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((key, value)) = line.split_once(':') {
                    assert!(!key.eq_ignore_ascii_case("authorization"));
                    if key.eq_ignore_ascii_case("content-length") {
                        length = Some(value.trim().parse().unwrap());
                    }
                }
            }
            let mut bytes = vec![0; length.unwrap()];
            r.read_exact(&mut bytes).await.unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["reasoning_effort"], effort);
            assert_eq!(body["thinking"]["type"], "enabled");
            assert_eq!(
                body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rfind(|m| m["role"] == "user")
                    .unwrap()["content"],
                question
            );
            if let Some((arrived, held)) = first.take() {
                arrived.send(()).unwrap();
                held.await.unwrap();
            }
            let delta = json!({"id":"fixture","object":"chat.completion.chunk","created":1,"model":"fixture-model",
                "choices":[{"index":0,"delta":{"role":"assistant","reasoning_content":"synthetic reasoning","content":"fixture answer"},"finish_reason":"stop"}]});
            let body = format!("data: {delta}\n\ndata: [DONE]\n\n");
            w.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
    });
    async fn desktop(f: &Fixture, request: Value) -> (bool, Value) {
        let mut child = f
            .command()
            .arg("desktop-data")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .await
            .unwrap();
        let out = bounded(child.wait_with_output()).await.unwrap();
        (
            out.status.success(),
            serde_json::from_slice(&out.stdout).unwrap(),
        )
    }
    async fn terminal(client: &mut Client) {
        bounded(async {
            loop {
                if let Some(Frame::Event { event, .. }) = client.next_event().await
                    && event["type"] == "turn_result"
                {
                    assert_eq!(event["outcome"], "completed", "{event}");
                    break;
                }
            }
        })
        .await;
    }
    let repo = f.0.join("repo");
    let mut process = f.command();
    process
        .args(["app-server", "--stdio", "--repo"])
        .arg(&repo)
        .current_dir(&repo)
        .stderr(Stdio::null());
    let mut client = Client::spawn(process, 4).unwrap();
    bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    let (ok, base) = desktop(&f, json!({"op":"settings","repo":repo})).await;
    assert!(ok);
    bounded(client.request(Command::Start {
        desktop_user: false,
        skills: vec![],
        input_id: "one".into(),
        text: "first fixture question".into(),
    }))
    .await
    .unwrap();
    bounded(first_received).await.unwrap();
    let (ok, updated)=desktop(&f,json!({"op":"setReasoning","repo":repo,"profile":"fixture","effort":"high","version":base["version"]})).await;
    assert!(ok, "{updated}");
    let (ok, stale)=desktop(&f,json!({"op":"setReasoning","repo":repo,"profile":"fixture","effort":"low","version":base["version"]})).await;
    assert!(!ok);
    assert_eq!(stale["error"]["code"], "version_conflict");
    let saved: Value = serde_json::from_slice(&fs::read(&sidecar_config).unwrap()).unwrap();
    assert_eq!(saved["models"]["default_profile"], "fixture");
    assert_eq!(
        saved["models"]["profiles"]["other"]["reasoning"]["effort"],
        "low"
    );
    assert_eq!(
        saved["models"]["profiles"]["fixture"]["reasoning"]["effort"],
        "high"
    );
    release.send(()).unwrap();
    terminal(&mut client).await;
    bounded(client.request(Command::Start {
        desktop_user: false,
        skills: vec![],
        input_id: "two".into(),
        text: "second fixture question".into(),
    }))
    .await
    .unwrap();
    terminal(&mut client).await;
    bounded(client.request(Command::Close)).await.unwrap();
    bounded(client.close()).await.unwrap();
    bounded(model).await.unwrap();
}

#[tokio::test]
async fn context_projection_follows_real_preflight_compaction_and_usage_stays_separate() {
    async fn model_request(listener: &TcpListener) -> (Value, tokio::net::tcp::OwnedWriteHalf) {
        let (socket, _) = listener.accept().await.unwrap();
        let (read, write) = socket.into_split();
        let mut read = BufReader::new(read);
        let mut line = String::new();
        read.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("POST /v1/chat/completions "));
        let mut length = None;
        loop {
            line.clear();
            assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                assert!(!name.eq_ignore_ascii_case("authorization"));
                if name.eq_ignore_ascii_case("content-length") {
                    length = Some(value.trim().parse().unwrap());
                }
            }
        }
        let mut body = vec![0; length.unwrap()];
        read.read_exact(&mut body).await.unwrap();
        (serde_json::from_slice(&body).unwrap(), write)
    }
    async fn answer(
        request: Value,
        mut write: tokio::net::tcp::OwnedWriteHalf,
        text: &str,
        input: u64,
    ) {
        let usage = json!({"prompt_tokens":input,"completion_tokens":7,"total_tokens":input+7});
        let (mime, body) = if request["stream"] == true {
            let delta = json!({"id":"context-fixture","object":"chat.completion.chunk","created":1,"model":"fixture",
                "choices":[{"index":0,"delta":{"role":"assistant","content":text},"finish_reason":"stop"}]});
            let counts = json!({"id":"context-fixture","object":"chat.completion.chunk","created":1,"model":"fixture",
                "choices":[],"usage":usage});
            (
                "text/event-stream",
                format!("data: {delta}\n\ndata: {counts}\n\ndata: [DONE]\n\n"),
            )
        } else {
            ("application/json", json!({"id":"context-fixture","object":"chat.completion","created":1,"model":"fixture",
                "choices":[{"index":0,"message":{"role":"assistant","content":text},"finish_reason":"stop","logprobs":null}],
                "usage":usage}).to_string())
        };
        write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    }
    async fn through(client: &mut Client, kind: &str, facts: &mut Vec<Value>) {
        bounded(async {
            while let Some(frame) = client.next_event().await {
                if let Frame::Event { seq, event } = frame {
                    if seq > 0 {
                        assert_eq!(seq, facts.len() as u64 + 1);
                        let found = event["type"] == kind;
                        facts.push(event);
                        if found {
                            return;
                        }
                    } else {
                        assert!(event.get("context").is_none());
                    }
                }
            }
            panic!("stdio stream ended before {kind}");
        })
        .await;
    }

    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    fs::write(
        fixture.0.join("config.json"),
        json!({"models":{"default_profile":"fixture",
        "services":{"fixture":{"base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
        "profiles":{"fixture":{"service":"fixture","model":"fixture","protocol":"chat_completions",
            "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
            "compact_threshold_tokens":40000,"connect_timeout_seconds":2,"wait_notice_seconds":1,
            "read_timeout_seconds":6,"request_deadline_seconds":10}}}})
        .to_string(),
    )
    .unwrap();
    let (waiting, second_request) = oneshot::channel();
    let (release, steered) = oneshot::channel();
    let model = tokio::spawn(async move {
        let first_answer = format!(
            "First answer. {}",
            "Earlier assistant analysis. ".repeat(40)
        );
        let second_answer = format!(
            "Second answer, before compaction. {}",
            "Additional assistant context. ".repeat(40)
        );
        let (request, write) = model_request(&listener).await;
        answer(request, write, &first_answer, 42_000).await;
        let (request, write) = model_request(&listener).await;
        assert!(request.to_string().contains("SYNTHETIC_CONTEXT_SECOND"));
        waiting.send(()).unwrap();
        steered.await.unwrap();
        answer(request, write, &second_answer, 44_000).await;
        let (request, write) = model_request(&listener).await;
        assert!(request.to_string().contains("First answer."));
        assert!(
            request
                .get("tools")
                .is_none_or(|x| x.as_array().is_some_and(Vec::is_empty))
        );
        answer(request, write, "SYNTHETIC_COMPACTED_SUMMARY", 55_000).await;
        let (request, write) = model_request(&listener).await;
        assert!(request.to_string().contains("SYNTHETIC_COMPACTED_SUMMARY"));
        // OPT-01 retains original user intent by source; don't use its absence
        // as proof that the checkpoint was installed or usurp the usage test.
        let messages = request["messages"].as_array().expect("chat messages");
        for original in ["SYNTHETIC_CONTEXT_SECOND", "SYNTHETIC_CONTEXT_STEER"] {
            assert_eq!(
                messages
                    .iter()
                    .filter(|item| item["role"] == "user" && item["content"] == original)
                    .count(),
                1,
                "each genuine input survives as its own user message"
            );
        }
        answer(request, write, "Third answer, using compressed context", 73).await;
    });

    let mut client = Client::spawn(fixture.process(), 8).unwrap();
    let hello = bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    assert!(hello["restored"].is_null() && hello.get("context").is_none());
    let mut facts = Vec::new();
    bounded(client.request(Command::Start {
        desktop_user: false,
        skills: vec![],
        input_id: "first".into(),
        text: "First question".into(),
    }))
    .await
    .unwrap();
    through(&mut client, "turn_result", &mut facts).await;
    assert_eq!(facts.last().unwrap()["outcome"], "completed");
    let first_turn_end = facts.len();

    bounded(client.request(Command::Start {
        desktop_user: false,
        skills: vec![],
        input_id: "second".into(),
        text: "SYNTHETIC_CONTEXT_SECOND".into(),
    }))
    .await
    .unwrap();
    through(&mut client, "turn_started", &mut facts).await;
    let second = facts.last().unwrap().clone();
    bounded(second_request).await.unwrap();
    bounded(client.request(Command::Steer {
        skills: vec![],
        turn: second["turn"].as_u64().unwrap(),
        input_id: "steer".into(),
        text: "SYNTHETIC_CONTEXT_STEER".into(),
    }))
    .await
    .unwrap();
    release.send(()).unwrap();
    through(&mut client, "turn_result", &mut facts).await;
    assert_eq!(facts.last().unwrap()["outcome"], "completed");
    bounded(model).await.unwrap();

    let has_context_type = |v: &Value| v["type"] == "context_tokens_measured";
    for event in &facts {
        assert_eq!(
            event.get("context").is_some(),
            has_context_type(event),
            "{event}"
        );
        if has_context_type(event) {
            assert_eq!(event.as_object().unwrap().len(), 7); // existing six keys and context
            assert_eq!(event["context"].as_object().unwrap().len(), 4);
            assert_eq!(event["context"]["input_capacity_tokens"], 64_512);
            assert_eq!(event["context"]["auto_compact_limit_tokens"], 40_000);
            assert!(!event.to_string().contains("SYNTHETIC"));
        }
    }
    let first = facts[..first_turn_end]
        .iter()
        .find(|v| has_context_type(v))
        .unwrap();
    assert_eq!(first["context"]["source"], "estimated");
    let second_facts = &facts[first_turn_end..];
    let start = second_facts
        .iter()
        .position(|e| e["type"] == "compaction_started")
        .unwrap();
    let commit = second_facts
        .iter()
        .position(|e| e["type"] == "compaction_succeeded")
        .unwrap();
    assert!(start < commit);
    assert!(!second_facts[start..=commit].iter().any(has_context_type));
    let prior = second_facts[..start]
        .iter()
        .rfind(|v| has_context_type(v))
        .unwrap();
    let after = second_facts[commit + 1..]
        .iter()
        .find(|v| has_context_type(v))
        .unwrap();
    assert_eq!(prior["context"]["source"], "hybrid");
    assert_eq!(after["context"]["source"], "estimated");
    let before_tokens = prior["context"]["tokens"].as_u64().unwrap();
    let after_tokens = after["context"]["tokens"].as_u64().unwrap();
    assert!(before_tokens >= 40_000 && after_tokens < before_tokens);
    for event in [prior, after] {
        for id in ["thread", "session", "turn"] {
            assert_eq!(event[id], second[id]);
        }
        assert!(
            event["step"].is_null(),
            "preflight predates the assigned step"
        );
    }

    bounded(client.request(Command::Close)).await.unwrap();
    bounded(client.close()).await.unwrap();
    let mut data = fixture
        .command()
        .arg("desktop-data")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let query = json!({"op":"usage","repo":fixture.0.join("repo"),"id":second["thread"]});
    data.stdin
        .take()
        .unwrap()
        .write_all(query.to_string().as_bytes())
        .await
        .unwrap();
    let result = bounded(data.wait_with_output()).await.unwrap();
    assert!(result.status.success());
    let usage: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(usage["requests"], "3");
    assert_eq!(usage["input"], "86073");
    assert_eq!(usage["last"]["input"], "73");
    assert!(usage["last"].get("context").is_none());
    let breakdown = usage["context"]
        .as_object()
        .expect("four-part context estimate");
    assert_eq!(breakdown.len(), 4);
    for key in ["rules", "tools", "images", "history"] {
        assert!(breakdown.contains_key(key), "missing estimate key {key}");
    }
    for gauge_key in [
        "tokens",
        "input_capacity_tokens",
        "auto_compact_limit_tokens",
        "source",
    ] {
        assert!(
            !breakdown.contains_key(gauge_key),
            "usage must stay separate from context gauge key {gauge_key}"
        );
    }
    assert_ne!(
        after_tokens, 73,
        "the preflight estimate is not the last provider report"
    );
}

#[tokio::test]
async fn manual_compact_is_a_distinct_task_without_a_synthetic_user_message() {
    let fixture = Fixture::new();
    let fresh = Client::spawn(fixture.process(), 8).unwrap();
    bounded(fresh.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    let absent = bounded(fresh.request(Command::Compact)).await.unwrap_err();
    assert!(absent.to_string().contains("no_conversation_to_compact"));
    assert!(!fixture.has_thread());
    bounded(fresh.request(Command::Close)).await.unwrap();
    drop(fresh);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    fs::write(fixture.0.join("config.json"),json!({"models":{"default_profile":"fixture",
      "services":{"fixture":{"base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
      "profiles":{"fixture":{"service":"fixture","model":"fixture","protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":40000,"connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":6,"request_deadline_seconds":10}}}}).to_string()).unwrap();
    let model = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in [
            "Detailed answer ".repeat(300),
            "Short retained summary.".to_owned(),
        ] {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut reader = BufReader::new(read);
            let mut line = String::new();
            let mut length = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).await.unwrap();
            let request: Value = serde_json::from_slice(&bytes).unwrap();
            let (mime, body) = if request["stream"] == true {
                let delta = json!({"id":"manual-compact","object":"chat.completion.chunk","created":1,"model":"fixture","choices":[{"index":0,"delta":{"role":"assistant","content":response},"finish_reason":"stop"}]});
                (
                    "text/event-stream",
                    format!("data: {delta}\n\ndata: [DONE]\n\n"),
                )
            } else {
                ("application/json",json!({"id":"manual-compact","object":"chat.completion","created":1,"model":"fixture","choices":[{"index":0,"message":{"role":"assistant","content":response},"finish_reason":"stop"}]}).to_string())
            };
            write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            requests.push(request);
        }
        requests
    });
    let mut client = Client::spawn(fixture.process(), 8).unwrap();
    bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    bounded(client.request(Command::Start {
        desktop_user: false,
        input_id: "only-user-input".into(),
        text: "Keep this context for manual compaction.".into(),
        skills: vec![],
    }))
    .await
    .unwrap();
    let mut facts = Vec::new();
    for compact in [false, true] {
        if compact {
            bounded(client.request(Command::Compact)).await.unwrap();
        }
        bounded(async {
            while let Some(Frame::Event { event, .. }) = client.next_event().await {
                let terminal = event["type"] == "turn_result";
                facts.push(event);
                if terminal {
                    break;
                }
            }
        })
        .await;
        assert_eq!(facts.last().unwrap()["outcome"], "completed");
    }
    assert_eq!(facts.last().unwrap()["task_kind"], "compact");
    assert_eq!(facts.last().unwrap()["compacted"], true);
    assert_eq!(
        facts
            .iter()
            .filter(|e| e["type"] == "input_recorded")
            .count(),
        1
    );
    assert!(facts.iter().any(|e| e["type"] == "compaction_succeeded"));
    let requests = bounded(model).await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(!requests[1].to_string().contains("/compact"));
    bounded(client.request(Command::Close)).await.unwrap();
    drop(client);
}

#[tokio::test]
async fn desktop_titles_retry_until_committed_without_blocking_live_work() {
    use tokio::net::tcp::OwnedWriteHalf;
    async fn request(listener: &TcpListener) -> (Value, OwnedWriteHalf) {
        bounded(async {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, write) = socket.into_split();
            let mut read = BufReader::new(read);
            let mut size = None;
            loop {
                let mut line = String::new();
                assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    size = Some(length.trim().parse().unwrap());
                }
            }
            let mut bytes = vec![0; size.unwrap()];
            read.read_exact(&mut bytes).await.unwrap();
            (serde_json::from_slice(&bytes).unwrap(), write)
        })
        .await
    }
    async fn answer(mut write: OwnedWriteHalf, content: &str) {
        let data = json!({"id":"title-fixture","object":"chat.completion.chunk","created":1,"model":"fixture-model","choices":[{"index":0,"delta":{"role":"assistant","content":content},"finish_reason":"stop"}]});
        let body = format!("data: {data}\n\ndata: [DONE]\n\n");
        write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    }
    async fn start(client: &Client, id: &str, text: &str, desktop_user: bool) {
        assert_eq!(
            bounded(client.request(Command::Start {
                desktop_user,
                skills: vec![],
                input_id: id.into(),
                text: text.into()
            }))
            .await
            .unwrap()["accepted"],
            true
        );
    }
    async fn event(client: &mut Client, kind: &str) -> Value {
        bounded(async {
            while let Some(frame) = client.next_event().await {
                if let Frame::Event { event, .. } = frame
                    && event["type"] == kind
                {
                    return event;
                }
            }
            panic!("missing desktop event {kind}");
        })
        .await
    }
    fn catalog_path(
        root: &clew::local_data_root::LocalDataRoot,
        binding: &clew::RepositoryBinding,
        thread: &str,
    ) -> PathBuf {
        clew::ConversationCatalog::with_data_root(root, binding.clone())
            .unwrap()
            .list()
            .unwrap()
            .into_iter()
            .find(|entry| entry.thread_id() == Some(thread))
            .unwrap()
            .path()
            .to_owned()
    }
    async fn desktop(f: &Fixture, input: Value) -> Value {
        let mut child = f
            .command()
            .arg("desktop-data")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .await
            .unwrap();
        let result = bounded(child.wait_with_output()).await.unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
        serde_json::from_slice(&result.stdout).unwrap()
    }
    async fn open(f: &Fixture, thread: Option<&str>, workbench: bool) -> Client {
        let client = Client::spawn(f.process_for(thread), 16).unwrap();
        let hello = bounded(client.request(Command::HelloIdentity { version: VERSION }))
            .await
            .unwrap();
        if let Some(id) = thread {
            assert_eq!(hello["thread"], id);
        }
        bounded(client.request(Command::EnableDesktopDisplay {
            manual_only: workbench,
        }))
        .await
        .unwrap();
        client
    }
    async fn close(client: Client) {
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
    }
    let f = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    fs::write(
        f.0.join("config.json"),
        json!({"models":{"default_profile":"fixture","services":{"fixture":{"base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},"profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":8,"request_deadline_seconds":12}}}}).to_string(),
    ).unwrap();
    fs::write(
        f.0.join("repo/AGENTS.md"),
        "PRIVATE_PROJECT_INSTRUCTION_CANARY",
    )
    .unwrap();
    let mut client = open(&f, None, true).await;
    start(&client, "cancel-1", "CANCELLED_PRIOR_QUESTION", true).await;
    let (ordinary_cancelled, held) = request(&listener).await;
    assert!(
        ordinary_cancelled
            .to_string()
            .contains("CANCELLED_PRIOR_QUESTION")
    );
    assert!(
        ordinary_cancelled
            .to_string()
            .contains("PRIVATE_PROJECT_INSTRUCTION_CANARY"),
        "the auxiliary request must exclude real rules present on the ordinary route"
    );
    let started = event(&mut client, "turn_started").await;
    let first_thread = started["thread"].as_str().unwrap();
    bounded(client.request(Command::Interrupt {
        turn: started["turn"].as_u64().unwrap(),
    }))
    .await
    .unwrap();
    assert_eq!(
        event(&mut client, "turn_result").await["outcome"],
        "cancelled"
    );
    drop(held);

    // A real permanent HTTP failure does not consume the first success either.
    start(&client, "fail-1", "FAILED_PRIOR_QUESTION", true).await;
    let (failed, mut error_reply) = request(&listener).await;
    assert!(failed.to_string().contains("FAILED_PRIOR_QUESTION"));
    error_reply.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();
    drop(error_reply);
    assert_eq!(event(&mut client, "turn_result").await["outcome"], "failed");

    start(
        &client,
        "first-success",
        "Isolated successful question",
        true,
    )
    .await;
    let (ordinary, reply) = request(&listener).await;
    assert!(
        ordinary
            .to_string()
            .contains("Isolated successful question")
    );
    answer(reply, "Only the final answer").await;
    assert_eq!(
        event(&mut client, "turn_result").await["outcome"],
        "completed"
    );

    let (title_request, held) = timeout(Duration::from_secs(2), request(&listener))
        .await
        .expect("first successfully completed Desktop turn did not start a title request");
    assert_eq!(title_request["model"], "fixture-model");
    assert!(
        title_request
            .get("tools")
            .is_none_or(|v| v.as_array().unwrap().is_empty())
    );
    let serial = title_request.to_string();
    assert!(!serial.contains("CANCELLED_PRIOR_QUESTION"));
    assert!(!serial.contains("FAILED_PRIOR_QUESTION"));
    assert!(!serial.contains("PRIVATE_PROJECT_INSTRUCTION_CANARY"));
    let messages = title_request["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(
        serde_json::from_str::<Value>(messages.last().unwrap()["content"].as_str().unwrap())
            .unwrap(),
        json!({"user":"Isolated successful question","assistant":"Only the final answer"}),
    );

    // Hold the auxiliary completion while a subsequent ordinary round fully completes.
    start(
        &client,
        "next-cycle",
        "Next user task must not wait for title",
        true,
    )
    .await;
    let (next, reply) = request(&listener).await;
    assert!(
        next.to_string()
            .contains("Next user task must not wait for title")
    );
    answer(reply, "Next task completed").await;
    assert_eq!(
        event(&mut client, "turn_result").await["outcome"],
        "completed"
    );
    // A different writer's title request proceeds while A is still held.
    let mut other = open(&f, None, true).await;
    start(&other, "second-thread", "Question for second thread", true).await;
    let (_, reply) = request(&listener).await;
    answer(reply, "Second thread answer").await;
    let other_started = event(&mut other, "turn_started").await;
    let second_thread = other_started["thread"].as_str().unwrap();
    assert_ne!(first_thread, second_thread);
    assert_eq!(
        event(&mut other, "turn_result").await["outcome"],
        "completed"
    );
    let (request_b, held_b) = request(&listener).await;
    let second_serial = request_b.to_string();
    assert!(second_serial.contains("Question for second thread"));
    assert!(!second_serial.contains("Isolated successful question"));

    let repo = f.0.join("repo");
    let root = clew::local_data_root::LocalDataRoot::new(f.0.join("home/.clew"));
    let binding = clew::RepositoryBinding::new(&repo).unwrap();
    let record_a = catalog_path(&root, &binding, first_thread);
    let record_b = catalog_path(&root, &binding, second_thread);
    let a_before = fs::read(&record_a).unwrap();
    let b_before = fs::read(&record_b).unwrap();
    // Manual clearing is a durable tombstone, not permission to regenerate.
    assert_eq!(
        desktop(
            &f,
            json!({"op":"rename","repo":repo,"id":second_thread,"title":""})
        )
        .await["title"],
        "Question for second thread"
    );
    let before = desktop(&f, json!({"op":"catalogRevision","repo":repo})).await;
    answer(held_b, r#"{"title":"Must not replace manual reset"}"#).await;
    answer(held, r#"{"title":"Isolated fixture title"}"#).await;
    let title_path = record_a.with_extension("title.json");
    bounded(async {
        while fs::read_to_string(&title_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_none_or(|value| value["title"] != "Isolated fixture title")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(fs::read(&record_a).unwrap(), a_before);
    assert_eq!(fs::read(&record_b).unwrap(), b_before);
    close(client).await;
    close(other).await;

    // Existing desktop-data readback maps the committed title to the exact
    // conversation without opening its writer or modifying user history.
    let listed = desktop(&f, json!({"op":"list","repo":repo})).await;
    let titles = listed["threads"].as_array().unwrap();
    assert!(
        titles
            .iter()
            .any(|row| row["id"] == first_thread && row["title"] == "Isolated fixture title")
    );
    assert!(
        titles
            .iter()
            .any(|row| row["id"] == second_thread && row["title"] == "Question for second thread")
    );
    assert_ne!(
        desktop(&f, json!({"op":"catalogRevision","repo":repo})).await["project"],
        before["project"]
    );

    // Generic stdio can elect DirectStdio display for itself. That still
    // cannot start a Desktop title even if a Start carries a manual bit.
    // It does not consume eligibility for the same conversation when reopened
    // as a real Desktop writer. Only a successful title or manual decision
    // durably ends automatic generation.
    let mut direct = open(&f, None, false).await;
    start(&direct, "external", "Direct stdio first success", true).await;
    let (body, reply) = request(&listener).await;
    assert!(body.to_string().contains("Direct stdio first success"));
    answer(reply, "Direct stdio answer").await;
    let direct_started = event(&mut direct, "turn_started").await;
    let direct_thread = direct_started["thread"].as_str().unwrap();
    assert_eq!(
        event(&mut direct, "turn_result").await["outcome"],
        "completed"
    );
    close(direct).await;
    let direct_path = catalog_path(&root, &binding, direct_thread);
    let direct_title = direct_path.with_extension("title.json");
    assert!(!direct_title.exists());
    assert!(
        timeout(Duration::from_millis(300), listener.accept())
            .await
            .is_err(),
        "DirectStdio cannot generate a Desktop title"
    );
    let mut resumed = open(&f, Some(direct_thread), true).await;
    assert!(
        timeout(Duration::from_millis(300), listener.accept())
            .await
            .is_err(),
        "opening an existing thread alone must not generate a title"
    );
    start(
        &resumed,
        "resumed",
        "This existing history is not a first success",
        true,
    )
    .await;
    let (body, reply) = request(&listener).await;
    assert!(
        body.to_string()
            .contains("This existing history is not a first success")
    );
    answer(reply, "Same history answer").await;
    assert_eq!(
        event(&mut resumed, "turn_result").await["outcome"],
        "completed"
    );
    let (retry, reply) = request(&listener).await;
    assert_eq!(
        serde_json::from_str::<Value>(
            retry["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap()
        )
        .unwrap(),
        json!({"user":"This existing history is not a first success","assistant":"Same history answer"})
    );
    // A failed title attempt must leave the local fallback and permit
    // another successful ordinary Desktop turn after reopening.
    answer(reply, "not a title").await;
    close(resumed).await;
    assert!(!direct_title.exists());
    let mut resumed = open(&f, Some(direct_thread), true).await;
    start(
        &resumed,
        "retry-title",
        "Another successful turn can retry the title",
        true,
    )
    .await;
    let (body, reply) = request(&listener).await;
    assert!(
        body.to_string()
            .contains("Another successful turn can retry the title")
    );
    answer(reply, "Retry task answer").await;
    assert_eq!(
        event(&mut resumed, "turn_result").await["outcome"],
        "completed"
    );
    let (retry, reply) = request(&listener).await;
    assert_eq!(
        serde_json::from_str::<Value>(
            retry["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap()
        )
        .unwrap(),
        json!({"user":"Another successful turn can retry the title","assistant":"Retry task answer"})
    );
    answer(reply, r#"{"title":"Recovered title"}"#).await;
    bounded(async {
        while !direct_title.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&direct_title).unwrap()).unwrap()["title"],
        "Recovered title"
    );
    // A committed title blocks all later generation, not only its in-flight
    // duplicate; ordinary sampling must continue.
    start(
        &resumed,
        "titled",
        "Continue the already named thread",
        true,
    )
    .await;
    let (body, reply) = request(&listener).await;
    assert!(
        body.to_string()
            .contains("Continue the already named thread")
    );
    answer(reply, "Follow-up answer").await;
    assert_eq!(
        event(&mut resumed, "turn_result").await["outcome"],
        "completed"
    );
    assert!(
        timeout(Duration::from_millis(300), listener.accept())
            .await
            .is_err(),
        "a committed title must not be regenerated"
    );
    close(resumed).await;
}

#[tokio::test]
async fn published_latest_fork_is_readable_during_a_later_turn_without_stopping_it() {
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    fs::write(
        fixture.0.join("config.json"),
        json!({"models":{"default_profile":"fixture","services":{"fixture":{
            "base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
              "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
              "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":8,"request_deadline_seconds":12}}}}).to_string(),
    ).unwrap();
    let (started, running) = oneshot::channel();
    let (finish, held) = oneshot::channel();
    let synthetic = tokio::spawn(async move {
        let mut gate = Some((started, held));
        for n in 1..=2 {
            let (socket, _) = listener.accept().await.unwrap();
            let (r, mut w) = socket.into_split();
            let mut r = BufReader::new(r);
            let mut line = String::new();
            r.read_line(&mut line).await.unwrap();
            assert!(line.contains("/v1/chat/completions"));
            let mut length = None;
            loop {
                line.clear();
                assert_ne!(r.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    assert!(!name.eq_ignore_ascii_case("authorization"));
                    if name.eq_ignore_ascii_case("content-length") {
                        length = Some(value.trim().parse().unwrap());
                    }
                }
            }
            let mut contents = vec![0; length.unwrap()];
            r.read_exact(&mut contents).await.unwrap();
            assert!(
                String::from_utf8(contents)
                    .unwrap()
                    .contains(&format!("fork fixture question {n}"))
            );
            if n == 2 {
                let (started, held) = gate.take().unwrap();
                started.send(()).unwrap();
                held.await.unwrap();
            }
            let delta = json!({"id":format!("fixture-{n}"),"object":"chat.completion.chunk","created":1,"model":"fixture-model",
                "choices":[{"index":0,"delta":{"role":"assistant","content":format!("fork fixture response {n}")},"finish_reason":"stop"}]});
            let body = format!("data: {delta}\n\ndata: [DONE]\n\n");
            w.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
    });
    let mut client = Client::spawn(fixture.process(), 12).unwrap();
    let hello = bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    assert_eq!(hello["conversationFork"], true);
    let start = |n| Command::Start {
        input_id: format!("fork-input-{n}"),
        text: format!("fork fixture question {n}"),
        desktop_user: false,
        skills: vec![],
    };
    let latest = |id: &str| Command::ForkConversation {
        target_id: id.into(),
        cutoff: None,
    };
    bounded(client.request(start(1))).await.unwrap();
    bounded(async {
        while let Some(frame) = client.next_event().await {
            if matches!(frame, Frame::Event { event, .. } if event["type"] == "turn_result") {
                return;
            }
        }
        panic!("source ended without first turn result");
    })
    .await;
    let points = bounded(client.request(Command::ForkPoints)).await.unwrap();
    assert_eq!(points["active"], false);
    assert_eq!(points["points"].as_array().unwrap().len(), 1);
    assert_eq!(points["points"][0]["ordinal"], 1);
    let result = bounded(client.request(latest("fork-receipt-fixture")))
        .await
        .unwrap();
    assert_eq!(result["cutoff"], points["points"][0]["sequence"]);
    bounded(client.request(start(2))).await.unwrap();
    bounded(running).await.unwrap();
    assert_eq!(
        bounded(client.request(Command::Ping)).await.unwrap()["busy"],
        true
    );
    // Same operation after a lost receipt: no new branch; latest with a fresh id still refuses.
    let repeated = bounded(client.request(latest("fork-receipt-fixture")))
        .await
        .unwrap();
    assert_eq!(repeated, result);
    let refused = bounded(client.request(latest("fork-fresh-active-fixture")))
        .await
        .unwrap_err();
    assert!(format!("{refused:?}").contains("fork_source_busy"));
    assert_eq!(
        bounded(client.request(Command::Ping)).await.unwrap()["busy"],
        true
    );
    finish.send(()).unwrap();
    bounded(async {
        while let Some(frame) = client.next_event().await {
            if let Frame::Event { event, .. } = frame {
                if event["type"] == "turn_result" {
                    return;
                }
            }
        }
        panic!("source ended without the second turn result");
    })
    .await;
    bounded(synthetic).await.unwrap();
    bounded(client.close()).await.unwrap();
}

#[tokio::test]
async fn edit_replaces_the_same_live_thread_and_can_stop_an_active_turn_without_replaying_it() {
    use clew::{EditInputAnchor, app_server_client::wire::EditStart};
    use std::sync::{Arc, Mutex};

    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    fs::write(
        fixture.0.join("config.json"),
        json!({"models":{"default_profile":"fixture","services":{"fixture":{
            "base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
              "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
              "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
              "read_timeout_seconds":16,"request_deadline_seconds":20}}}}).to_string(),
    ).unwrap();
    let samples = Arc::new(Mutex::new(Vec::<Value>::new()));
    let observer = samples.clone();
    let (entered, active_sample) = oneshot::channel();
    let provider = tokio::spawn(async move {
        let mut entered = Some(entered);
        for n in 1..=4 {
            let (socket, _) = listener.accept().await.unwrap();
            let (r, mut w) = socket.into_split();
            let mut r = BufReader::new(r);
            let mut line = String::new();
            r.read_line(&mut line).await.unwrap();
            assert!(line.contains("/v1/chat/completions"));
            let mut length = None;
            loop {
                line.clear();
                assert_ne!(r.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    assert!(!name.eq_ignore_ascii_case("authorization"));
                    if name.eq_ignore_ascii_case("content-length") {
                        length = Some(value.trim().parse().unwrap());
                    }
                }
            }
            let mut input = vec![0; length.unwrap()];
            r.read_exact(&mut input).await.unwrap();
            observer
                .lock()
                .unwrap()
                .push(serde_json::from_slice(&input).unwrap());
            if n == 3 {
                entered.take().unwrap().send(()).unwrap();
                // No answer to this source request; the real edit handoff must stop it.
                tokio::spawn(async move {
                    let mut ignored = [0];
                    let _ = r.read(&mut ignored).await;
                    drop(w);
                });
                continue;
            }
            let delta = json!({"id":format!("edit-fixture-{n}"),"object":"chat.completion.chunk","created":1,"model":"fixture-model",
                "choices":[{"index":0,"delta":{"role":"assistant","content":format!("EDIT_FIXTURE_ANSWER_{n}")},"finish_reason":"stop"}]});
            let body = format!("data: {delta}\n\ndata: [DONE]\n\n");
            w.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
    });
    async fn wait_for(client: &mut Client, key: &str) -> Value {
        bounded(async {
            while let Some(frame) = client.next_event().await {
                if let Frame::Event { event, .. } = frame
                    && event["type"] == key
                {
                    return event;
                }
            }
            panic!("source connection ended before {key}");
        })
        .await
    }
    let start = |id: &str, text: &str| Command::Start {
        input_id: id.into(),
        text: text.into(),
        desktop_user: false,
        skills: vec![],
    };
    let edit = |anchor: EditInputAnchor, op: &str, id: &str, text: &str| {
        Command::EditStart(EditStart {
            anchor,
            operation_id: op.into(),
            input_id: id.into(),
            text: text.into(),
            retained_indexes: vec![],
            images: vec![],
            desktop_user: false,
        })
    };
    let mut client = Client::spawn(fixture.process(), 12).unwrap();
    let hello = bounded(client.request(Command::HelloIdentity { version: VERSION }))
        .await
        .unwrap();
    assert_eq!(hello["editSentInput"], true);
    bounded(client.request(start("old-first", "ORIGINAL_EDIT_TEXT")))
        .await
        .unwrap();
    let original = wait_for(&mut client, "input_recorded").await;
    wait_for(&mut client, "turn_result").await;
    let preview = bounded(client.request(Command::EditInput { anchor: None }))
        .await
        .unwrap();
    let anchor: EditInputAnchor = serde_json::from_value(preview["anchor"].clone()).unwrap();
    assert_eq!(anchor.input_id, "old-first");
    assert_eq!(preview["text"], "ORIGINAL_EDIT_TEXT");
    assert_eq!(samples.lock().unwrap().len(), 1);
    let reply = bounded(client.request(edit(
        anchor.clone(),
        "edit-operation",
        "edit-input",
        "CORRECTED_EDIT_TEXT",
    )))
    .await
    .unwrap();
    assert_eq!(reply["accepted"], true);
    let committed = wait_for(&mut client, "edit_committed").await;
    assert_eq!(committed["thread"], original["thread"]);
    assert_eq!(committed["inputId"], "edit-input");
    assert_eq!(committed["operationId"], "edit-operation");
    wait_for(&mut client, "turn_result").await;
    let duplicate = bounded(client.request(edit(
        anchor,
        "edit-operation",
        "edit-input",
        "CORRECTED_EDIT_TEXT",
    )))
    .await
    .unwrap();
    assert_eq!(duplicate["receipt"]["sequence"], committed["sequence"]);
    assert_eq!(samples.lock().unwrap().len(), 2);

    bounded(client.request(start("active-original", "ACTIVE_ORIGINAL_TO_STOP")))
        .await
        .unwrap();
    bounded(active_sample).await.unwrap();
    let active_record = wait_for(&mut client, "input_recorded").await;
    let uncommitted = bounded(client.request(Command::Steer {
        turn: active_record["turn"].as_u64().unwrap(),
        input_id: "not-yet-durable".into(),
        text: "STEER_NOT_REPLAYED".into(),
        skills: Vec::new(),
    }))
    .await
    .unwrap();
    assert_eq!(uncommitted["accepted"], true);
    let preview = bounded(client.request(Command::EditInput { anchor: None }))
        .await
        .unwrap();
    let anchor: EditInputAnchor = serde_json::from_value(preview["anchor"].clone()).unwrap();
    let admitted = bounded(client.request(edit(
        anchor,
        "active-operation",
        "active-edited",
        "ACTIVE_REPLACEMENT",
    )))
    .await
    .unwrap();
    assert_eq!(admitted["stopping"], true);
    let stopped = wait_for(&mut client, "turn_cancelled").await;
    assert_eq!(stopped["thread"], original["thread"]);
    let edited = wait_for(&mut client, "edit_committed").await;
    assert_eq!(edited["thread"], original["thread"]);
    assert_eq!(edited["inputId"], "active-edited");
    wait_for(&mut client, "turn_result").await;
    bounded(client.close()).await.unwrap();
    bounded(provider).await.unwrap();
    let supplied = samples.lock().unwrap();
    assert_eq!(supplied.len(), 4);
    assert!(supplied[1].to_string().contains("CORRECTED_EDIT_TEXT"));
    assert!(!supplied[1].to_string().contains("ORIGINAL_EDIT_TEXT"));
    assert!(!supplied[1].to_string().contains("EDIT_FIXTURE_ANSWER_1"));
    assert!(supplied[3].to_string().contains("CORRECTED_EDIT_TEXT"));
    assert!(supplied[3].to_string().contains("ACTIVE_REPLACEMENT"));
    assert!(!supplied[3].to_string().contains("ACTIVE_ORIGINAL_TO_STOP"));
    assert!(!supplied[3].to_string().contains("STEER_NOT_REPLAYED"));
}

// Exercises the actual Desktop/TUI shared application process, not a registry
// substitute. The model endpoint is synthetic; no claim about model initiative.
#[cfg(target_os = "macos")]
mod explicit_tool_target {
    use super::*;
    use clew::app_server_client::wire::HumanDecision;
    use clew::local_data_root::LocalDataRoot;
    use clew::{ConversationCatalog, JsonlThreadStore, RepositoryBinding};
    use tokio::net::tcp::OwnedWriteHalf;

    async fn sample(listener: &TcpListener) -> (Value, OwnedWriteHalf) {
        bounded(async {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, write) = socket.into_split();
            let mut read = BufReader::new(read);
            let mut line = String::new();
            read.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("POST /v1/chat/completions "), "{line}");
            let mut length = None;
            loop {
                line.clear();
                assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    assert!(!name.eq_ignore_ascii_case("authorization"));
                    if name.eq_ignore_ascii_case("content-length") {
                        length = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
            }
            let mut bytes = vec![0; length.unwrap()];
            read.read_exact(&mut bytes).await.unwrap();
            (serde_json::from_slice(&bytes).unwrap(), write)
        })
        .await
    }

    async fn answer(mut write: OwnedWriteHalf, step: usize, call: Option<&(&str, Value)>) {
        let (delta, finish) = match call {
            Some((name, arguments)) => (
                json!({"role":"assistant","tool_calls":[{
                    "index":0,"id":format!("target-call-{step}"),"type":"function",
                    "function":{"name":name,"arguments":arguments.to_string()}
                }]}),
                "tool_calls",
            ),
            None => (
                json!({"role":"assistant","content":"TARGET_FIXTURE_FINISHED"}),
                "stop",
            ),
        };
        let chunk = json!({"id":format!("target-sample-{step}"),"object":"chat.completion.chunk",
            "created":1,"model":"fixture-model","choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
        let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
        write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    }

    fn returned_tool(request: &Value, step: usize) -> Value {
        let expected = format!("target-call-{step}");
        let messages: Vec<_> = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "tool" && message["tool_call_id"] == expected)
            .collect();
        assert_eq!(
            messages.len(),
            1,
            "exactly one durable output per call: {request}"
        );
        serde_json::from_str(messages[0]["content"].as_str().unwrap()).unwrap()
    }

    fn assert_output(name: &str, args: &Value, value: &Value, b: &std::path::Path, writable: bool) {
        match name {
            "list_files" => assert!(
                value["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| entry["path"] == "settings.txt"),
                "{value}"
            ),
            "find_files" => assert_eq!(value["files"], json!(["settings.txt"]), "{value}"),
            "search_text" => {
                assert_eq!(value["returned"], 1, "{value}");
                assert_eq!(value["matches"][0]["path"], "settings.txt");
                assert_eq!(value["matches"][0]["text"], "value=B");
            }
            "read_file" => assert_eq!(
                value["lines"][0]["text"],
                if args.get("cwd").is_some() {
                    "value=B"
                } else {
                    "value=A"
                },
                "{value}"
            ),
            "apply_patch" if writable => {
                assert_eq!(value["status"], "applied", "{value}");
                assert_eq!(value["changed_count"], 1);
                assert!(
                    value["paths"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|path| path == &json!(b.join("settings.txt"))),
                    "{value}"
                );
            }
            "apply_patch" => {
                assert_eq!(value["error"]["code"], "ApprovalRejected", "{value}");
                assert_eq!(value["error"]["reason"], "Denied", "{value}");
                assert_eq!(value["started"], false);
            }
            "run_command" => {
                assert_eq!(value["exit_code"], 0, "{value}");
                assert_eq!(value["stdout"], "B_NATIVE_CHECK_PASSED\n", "{value}");
                assert_eq!(value["resources_reclaimed"], true, "{value}");
                assert_eq!(value["reclamation_scope"], "process_group", "{value}");
                assert!(value["rejection"].is_null(), "{value}");
            }
            _ => panic!("unexpected fixture call {name}"),
        }
        if args.get("cwd").is_some() && !matches!(name, "run_command" | "apply_patch") {
            assert_eq!(
                value["cwd"],
                json!(b),
                "resolved target must be explicit: {value}"
            );
        }
    }

    #[tokio::test]
    async fn patch_model_receipts_leave_full_live_and_cold_diff_for_review() {
        let f = Fixture::new();
        let repo = fs::canonicalize(f.0.join("repo")).unwrap();
        fs::write(repo.join("exists.txt"), "actual line\n").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let config = json!({"permissions":{"mode":"ask","include_temp":false},
            "models":{"default_profile":"fixture","services":{"fixture":{
                "base_url":format!("http://{addr}/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
                "read_timeout_seconds":12,"request_deadline_seconds":20}}}});
        fs::write(f.0.join("config.json"), config.to_string()).unwrap();
        let block = |title| {
            (0..45)
                .map(|n| format!("+{title} {n:02} 0123456789 ABCDEFGHIJKL\n"))
                .collect::<String>()
        };
        let calls = vec![
            (
                "apply_patch",
                json!({"patch":format!("*** Begin Patch\n*** Add File: first.txt\n{}*** End Patch",block("CONFIRMED_FIRST"))}),
            ),
            (
                "apply_patch",
                json!({"patch":format!("*** Begin Patch\n*** Add File: second.txt\n{}*** End Patch",block("CONFIRMED_SECOND"))}),
            ),
            (
                "apply_patch",
                json!({"patch":"*** Begin Patch\n*** Update File: exists.txt\n@@\n-actual line\n+actual line\n*** End Patch"}),
            ),
            (
                "apply_patch",
                json!({"patch":format!("*** Begin Patch\n*** Add File: prefix.txt\n{}*** Update File: exists.txt\n@@\n-missing expected\n+not written\n*** End Patch",block("UNCOMMITTED_PREFIX"))}),
            ),
            ("get_turn_diff", json!({})),
        ];
        let provider = tokio::spawn(async move {
            let mut captured = Vec::new();
            for step in 0..=calls.len() {
                let (request, write) = sample(&listener).await;
                if step > 0 {
                    let value = returned_tool(&request, step - 1);
                    let tool = request["messages"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|m| m["tool_call_id"] == format!("target-call-{}", step - 1))
                        .unwrap();
                    captured.push((value, tool["content"].as_str().unwrap().len()));
                }
                answer(write, step, calls.get(step)).await;
            }
            let (request, write) = sample(&listener).await;
            let cold: Vec<_> = (0..5).map(|step| returned_tool(&request, step)).collect();
            answer(write, 6, None).await;
            (captured, cold)
        });
        let mut client = Client::spawn(f.process(), 128).unwrap();
        bounded(client.request(Command::HelloIdentity { version: VERSION }))
            .await
            .unwrap();
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "patch-receipt-first".into(),
            text: "Run the isolated patch fixture.".into(),
        }))
        .await
        .unwrap();
        let mut live = Vec::new();
        let thread = bounded(async {
            let mut thread = String::new();
            loop {
                let frame = client.next_event().await.unwrap();
                match frame {
                    Frame::Approval { request } => {
                        panic!("fixture unexpectedly requires approval: {request}")
                    }
                    Frame::Event { event, .. } if event["type"] == "turn_started" => {
                        thread = event["thread"].as_str().unwrap().to_owned()
                    }
                    Frame::Event { event, .. } if event["type"] == "tool_output" => {
                        live.push(event)
                    }
                    Frame::Event { event, .. } if event["type"] == "turn_result" => {
                        assert_eq!(event["outcome"], "completed", "{event}");
                        break thread;
                    }
                    _ => {}
                }
            }
        })
        .await;
        bounded(client.close()).await.unwrap();
        let mut reopened = Client::spawn(f.process_for(Some(&thread)), 128).unwrap();
        let hello = bounded(reopened.request(Command::HelloIdentity { version: VERSION }))
            .await
            .unwrap();
        assert_eq!(hello["thread"], thread);
        bounded(reopened.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "patch-receipt-cold".into(),
            text: "Check restored receipt history without running any tool.".into(),
        }))
        .await
        .unwrap();
        let cold_event = bounded(async {
            loop {
                if let Frame::Event { event, .. } = reopened.next_event().await.unwrap()
                    && event["type"] == "turn_result"
                {
                    break event;
                }
            }
        })
        .await;
        assert_eq!(cold_event["outcome"], "completed");
        bounded(reopened.close()).await.unwrap();
        let (captured, cold) = bounded(provider).await.unwrap();
        assert_eq!(live.len(), 5);
        let (values, counts): (Vec<_>, Vec<_>) = captured.into_iter().unzip();
        println!(
            "actual model Tool Output UTF-8 bytes per call (three successes, preflight failure, requested diff): {counts:?}"
        );
        assert_eq!(values, cold);
        assert_eq!(
            fs::read_to_string(repo.join("exists.txt")).unwrap(),
            "actual line\n"
        );
        for (path, needle) in [
            ("first.txt", "CONFIRMED_FIRST"),
            ("second.txt", "CONFIRMED_SECOND"),
        ] {
            assert!(
                fs::read_to_string(repo.join(path))
                    .unwrap()
                    .contains(needle)
            );
        }
        assert_eq!(values[0]["status"], "applied");
        assert_eq!(values[0]["paths"], json!(["first.txt"]));
        assert_eq!(values[1]["paths"], json!(["second.txt"]));
        assert_eq!(values[3]["status"], "failed");
        // The entire patch is preflighted before any write. A later context
        // conflict must not leave even an earlier valid Add File on disk.
        assert!(!repo.join("prefix.txt").exists());
        assert_eq!(values[3]["paths"], json!([]));
        assert_eq!(values[3]["changed_count"], 0);
        assert_eq!(values[3]["write_attempted"], false);
        assert_eq!(values[3]["net_change"], "none");
        assert_eq!(values[3]["error"]["code"], "PatchConflict");
        assert!(
            values[4]["diff"]
                .as_str()
                .unwrap()
                .contains("CONFIRMED_FIRST")
        );
        assert!(
            values[4]["diff"]
                .as_str()
                .unwrap()
                .contains("CONFIRMED_SECOND")
        );
        assert!(
            !values[4]["diff"]
                .as_str()
                .unwrap()
                .contains("UNCOMMITTED_PREFIX")
        );
        let local = LocalDataRoot::new(f.0.join("home/.clew"));
        let found = ConversationCatalog::find_thread(&local, &thread).unwrap();
        let persisted = JsonlThreadStore::open(found.path()).unwrap();
        let raw: Vec<Value> = persisted
            .display_history()
            .iter()
            .filter_map(|entry| {
                if let clew::ThreadDisplayEntry::ToolCall(tool) = entry {
                    tool.output
                        .as_deref()
                        .and_then(|content| serde_json::from_str(content).ok())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(raw.len(), 5);
        let live_receipts: Vec<Value> = live
            .iter()
            .map(|event| serde_json::from_str(event["content"].as_str().unwrap()).unwrap())
            .collect();
        assert_eq!(
            live_receipts, raw,
            "live and cold UI receive the original review facts"
        );
        assert_eq!(live[3]["is_error"], true);

        assert!(raw[0]["diff"].as_str().unwrap().contains("CONFIRMED_FIRST"));
        assert!(
            raw[1]["turn_diff"]
                .as_str()
                .unwrap()
                .contains("CONFIRMED_FIRST")
        );
        assert_eq!(raw[3]["diff"], "");
        assert_eq!(raw[3]["changed_count"], 0);
        assert_eq!(raw[3]["write_attempted"], false);
        assert_eq!(raw[3]["exact"], true);
        assert!(
            !raw[3]["turn_diff"]
                .as_str()
                .unwrap()
                .contains("UNCOMMITTED_PREFIX")
        );
        assert!(
            raw[3]["turn_diff"]
                .as_str()
                .unwrap()
                .contains("CONFIRMED_SECOND")
        );
        for receipt in &values[..4] {
            assert!(
                receipt.get("diff").is_none() && receipt.get("turn_diff").is_none(),
                "ordinary model receipt re-echoes a diff"
            );
        }
        assert_eq!(values[2]["net_change"], "none");
        assert!(values[3].get("partial").is_none());
    }

    async fn exercise(writable: bool) {
        let f = Fixture::new();
        let a = fs::canonicalize(f.0.join("repo")).unwrap();
        let b = f.0.join("other-project");
        fs::create_dir(&b).unwrap();
        let b = fs::canonicalize(b).unwrap();
        fs::write(a.join("settings.txt"), "value=A\n").unwrap();
        fs::write(b.join("settings.txt"), "value=B\n").unwrap();
        fs::write(a.join("check.sh"), "printf 'WRONG_A_CHECK\\n'; exit 9\n").unwrap();
        fs::write(b.join("check.sh"),
            "IFS= read -r value < settings.txt\n[ \"$value\" = 'value=B updated' ] || exit 8\nprintf 'B_NATIVE_CHECK_PASSED\\n'\n").unwrap();
        let a_before = fs::read(a.join("settings.txt")).unwrap();
        let b_before = fs::read(b.join("settings.txt")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let config = json!({"permissions":{"mode":"ask","include_temp":false,
            "readwrite":if writable { vec![b.clone()] } else { vec![] }},
            "models":{"default_profile":"fixture","services":{"fixture":{
                "base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
                "read_timeout_seconds":12,"request_deadline_seconds":20}}}});
        fs::write(f.0.join("config.json"), config.to_string()).unwrap();
        let calls = if writable {
            vec![
                ("list_files", json!({"cwd":b})),
                ("find_files", json!({"cwd":b,"query":"settings"})),
                (
                    "search_text",
                    json!({"cwd":b,"query":"value=","extensions":["txt"]}),
                ),
                (
                    "read_file",
                    json!({"cwd":b,"path":"settings.txt","start_line":1,"end_line":1}),
                ),
                (
                    "apply_patch",
                    json!({"cwd":b,"patch":"*** Begin Patch\n*** Update File: settings.txt\n@@\n-value=B\n+value=B updated\n*** End Patch"}),
                ),
                (
                    "run_command",
                    json!({"cwd":b,"command":"/bin/sh ./check.sh","timeout":10}),
                ),
                (
                    "read_file",
                    json!({"path":"settings.txt","start_line":1,"end_line":1}),
                ),
            ]
        } else {
            vec![
                (
                    "read_file",
                    json!({"cwd":b,"path":"settings.txt","start_line":1,"end_line":1}),
                ),
                (
                    "apply_patch",
                    json!({"cwd":b,"patch":"*** Begin Patch\n*** Update File: settings.txt\n@@\n-value=B\n+value=B updated\n*** End Patch"}),
                ),
                (
                    "read_file",
                    json!({"path":"settings.txt","start_line":1,"end_line":1}),
                ),
            ]
        };
        let expected_calls = calls.len();
        let natural_task = format!(
            "请去 {} 把 settings.txt 的 value=B 改成 value=B updated，并执行那边的检查。",
            b.display()
        );
        let model_b = b.clone();
        let model_task = natural_task.clone();
        let provider = tokio::spawn(async move {
            let mut observed = Vec::new();
            for step in 0..=calls.len() {
                let (request, write) = sample(&listener).await;
                assert!(
                    request["messages"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(
                            |message| message["role"] == "user" && message["content"] == model_task
                        )
                );
                if step == 0 {
                    for name in [
                        "list_files",
                        "find_files",
                        "search_text",
                        "read_file",
                        "apply_patch",
                    ] {
                        assert!(
                            request["tools"].as_array().unwrap().iter().any(
                                |tool| tool["function"]["name"] == name
                                    && tool["function"]["parameters"]["properties"]
                                        .get("cwd")
                                        .is_some()
                            ),
                            "{name} must advertise its selectable target"
                        );
                    }
                } else {
                    let previous = &calls[step - 1];
                    let value = returned_tool(&request, step - 1);
                    assert_output(previous.0, &previous.1, &value, &model_b, writable);
                    observed.push((previous.0.to_owned(), value));
                }
                answer(write, step, calls.get(step)).await;
            }
            observed
        });
        let mut client = Client::spawn(f.process(), 128).unwrap();
        let hello = bounded(client.request(Command::HelloIdentity { version: VERSION }))
            .await
            .unwrap();
        assert_eq!(hello["repo"], json!(a));
        assert!(hello["thread"].is_null());
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "target-user".into(),
            text: natural_task.clone(),
        }))
        .await
        .unwrap();
        let mut approvals = 0;
        let mut facts = Vec::new();
        let thread = bounded(async {
            loop {
                match client
                    .next_event()
                    .await
                    .expect("live STDIO must finish its turn")
                {
                    Frame::Approval { request } => {
                        assert!(!writable, "pre-authorized B must not prompt: {request}");
                        approvals += 1;
                        assert_eq!(request["tool"], "apply_patch");
                        assert_eq!(request["arguments"]["cwd"], json!(b));
                        assert_eq!(
                            request["scope"]["readwrite"],
                            json!([b.join("settings.txt")])
                        );
                        assert_eq!(fs::read(a.join("settings.txt")).unwrap(), a_before);
                        assert_eq!(fs::read(b.join("settings.txt")).unwrap(), b_before);
                        client
                            .request(Command::Approval {
                                request_id: request["request_id"].as_u64().unwrap(),
                                decision: HumanDecision::Deny,
                            })
                            .await
                            .unwrap();
                    }
                    Frame::Event { event, .. } => {
                        let end = event["type"] == "turn_result";
                        facts.push(event.clone());
                        if end {
                            assert_eq!(event["outcome"], "completed", "{facts:?}");
                            break facts
                                .iter()
                                .find(|fact| fact["type"] == "turn_started")
                                .unwrap()["thread"]
                                .as_str()
                                .unwrap()
                                .to_owned();
                        }
                    }
                    Frame::ApprovalFailed { reason, .. } => {
                        panic!("approval transport failed: {reason}")
                    }
                    _ => {}
                }
            }
        })
        .await;
        let observed = bounded(provider).await.unwrap();
        assert_eq!(observed.len(), expected_calls);
        assert_eq!(approvals, usize::from(!writable));
        assert_eq!(
            facts
                .iter()
                .filter(|fact| fact["type"] == "tool_invocation")
                .count(),
            expected_calls
        );
        assert_eq!(
            facts
                .iter()
                .filter(|fact| fact["type"] == "tool_output")
                .count(),
            expected_calls
        );
        for fact in &facts {
            if let Some(actual) = fact.get("thread") {
                assert_eq!(
                    actual,
                    &json!(thread),
                    "tool target must not rebind the conversation"
                );
            }
        }
        assert_eq!(fs::read(a.join("settings.txt")).unwrap(), a_before);
        assert_eq!(
            fs::read(b.join("settings.txt")).unwrap(),
            if writable {
                b"value=B updated\n".to_vec()
            } else {
                b_before
            }
        );
        assert_eq!(
            fs::read_to_string(f.0.join("config.json")).unwrap(),
            config.to_string()
        );
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap(); // Waits for the actual child to exit/reap.
        assert!(
            tokio::net::TcpStream::connect(address).await.is_err(),
            "fixture listener must be closed"
        );
        let local = LocalDataRoot::new(f.0.join("home/.clew"));
        let found = ConversationCatalog::find_thread(&local, &thread).unwrap();
        let inspection = JsonlThreadStore::inspect(found.path()).unwrap();
        assert_eq!(inspection.repository().root(), a);
        assert_eq!(inspection.thread_id(), thread);
        assert_eq!(inspection.user_messages(), &[natural_task]);
        let a_catalog =
            ConversationCatalog::with_data_root(&local, RepositoryBinding::new(&a).unwrap())
                .unwrap();
        assert_eq!(a_catalog.list().unwrap().len(), 1);
        let b_catalog =
            ConversationCatalog::with_data_root(&local, RepositoryBinding::new(&b).unwrap())
                .unwrap();
        assert!(b_catalog.list().unwrap().is_empty());
    }

    #[tokio::test]
    async fn stdio_explicit_target_b_reads_searches_edits_and_runs_without_moving_thread_a() {
        exercise(true).await;
    }

    #[tokio::test]
    async fn stdio_explicit_target_b_denied_patch_never_writes_b_or_falls_back_to_a() {
        exercise(false).await;
    }

    async fn command_completion_config(f: &Fixture) -> TcpListener {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        fs::write(f.0.join("config.json"), json!({"permissions":{"mode":"ask","include_temp":false},
            "models":{"default_profile":"fixture","services":{"fixture":{
                "base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
                "read_timeout_seconds":12,"request_deadline_seconds":20}}}}).to_string()).unwrap();
        listener
    }

    async fn command_completion_event(
        client: &mut Client,
        predicate: impl Fn(&Value) -> bool,
    ) -> Value {
        bounded(async {
            loop {
                match client.next_event().await.expect("stdio event stream") {
                    Frame::Event { event, .. } if predicate(&event) => break event,
                    Frame::Event { .. } => {}
                    other => panic!("unexpected command fixture transport: {other:?}"),
                }
            }
        })
        .await
    }

    async fn launch_gated_completion(
        client: &mut Client,
        listener: &TcpListener,
        mode: &str,
    ) -> (String, OwnedWriteHalf) {
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "original-user".into(),
            text: "Start the fixture build.".into(),
        }))
        .await
        .unwrap();
        let (_, write) = sample(listener).await;
        answer(write, 0, Some(&("run_command", json!({
            "command":"while [ ! -f .command-release ]; do /bin/sleep 0.02; done; printf 'FINAL_STDERR_DATA_ONLY\n' >&2; exit 7",
            "timeout":20,"yield_time_ms":25,"completion":mode
        })))).await;
        let (request, write) = sample(listener).await;
        let result = returned_tool(&request, 0);
        assert_eq!(result["status"], "running", "{result}");
        (result["process_id"].as_str().unwrap().to_owned(), write)
    }

    #[tokio::test]
    async fn stdio_command_completion_silent_wait_samples_only_when_the_command_finishes() {
        let f = Fixture::new();
        let listener = command_completion_config(&f).await;
        let mut client = Client::spawn(f.process(), 256).unwrap();
        bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        let (id, write) = launch_gated_completion(&mut client, &listener, "resume").await;
        answer(
            write,
            1,
            Some(&("wait_command", json!({"process_id":id,"timeout_ms":4500}))),
        )
        .await;
        command_completion_event(&mut client, |event| {
            event["type"] == "tool_invocation" && event["tool"] == "wait_command"
        })
        .await;
        assert!(
            timeout(Duration::from_millis(1150), listener.accept())
                .await
                .is_err(),
            "silence while running produced another provider request"
        );
        fs::write(f.0.join("repo/.command-release"), b"allow exit").unwrap();
        let (request, write) = sample(&listener).await;
        let result = returned_tool(&request, 1);
        assert_eq!(result["status"], "completed", "{result}");
        assert_eq!(result["reason"], "completed");
        assert_eq!(result["exit_code"], 7);
        assert_eq!(result["resources_reclaimed"], true);
        assert!(result.to_string().contains("FINAL_STDERR_DATA_ONLY"));
        assert!(
            !request.to_string().contains("host-command-completions"),
            "active wait already delivered"
        );
        answer(write, 2, None).await;
        command_completion_event(&mut client, |event| event["type"] == "turn_result").await;
        assert!(
            timeout(Duration::from_millis(350), listener.accept())
                .await
                .is_err(),
            "terminal wait was followed by duplicate automatic delivery"
        );
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
    }

    async fn idle_completion_path(mode: &str, managed: bool, user_first: bool) {
        let f = Fixture::new();
        let listener = command_completion_config(&f).await;
        let mut client = Client::spawn(f.process(), 256).unwrap();
        let hello = if managed {
            Command::HelloIdentity { version: VERSION }
        } else {
            Command::Hello { version: VERSION }
        };
        bounded(client.request(hello)).await.unwrap();
        let (id, write) = launch_gated_completion(&mut client, &listener, mode).await;
        answer(write, 1, None).await;
        let started = command_completion_event(&mut client, |e| e["type"] == "turn_started").await;
        let thread = started["thread"].as_str().unwrap().to_owned();
        let session = started["session"].as_str().unwrap().to_owned();
        command_completion_event(&mut client, |e| e["type"] == "turn_result").await;
        fs::write(f.0.join("repo/.command-release"), b"allow exit").unwrap();
        let terminal = command_completion_event(&mut client, |e| {
            e["type"] == "command_activity" && e["state"] == "exited"
        })
        .await;
        assert_eq!(terminal["process_id"], id);
        assert_eq!(terminal["thread"], thread);
        assert_eq!(terminal["session"], session);
        assert_eq!(terminal["source_turn"], started["turn"]);
        assert_eq!(terminal["exit_code"], 7);
        assert_eq!(terminal["resources_reclaimed"], true);
        assert_eq!(terminal["continuation"], mode);
        assert!(!terminal.to_string().contains("FINAL_STDERR_DATA_ONLY"));
        if managed || mode == "notify" {
            assert!(
                timeout(Duration::from_millis(350), listener.accept())
                    .await
                    .is_err(),
                "unclaimed Desktop or notify-only path started a request"
            );
        }
        if mode == "resume" {
            if user_first {
                bounded(client.request(Command::Start {
                    desktop_user: false,
                    skills: vec![],
                    input_id: "real-user-next".into(),
                    text: "USER_OWNS_NEXT_TURN".into(),
                }))
                .await
                .unwrap();
            } else if managed {
                let wrong = bounded(client.request(Command::ResumeCommandCompletion {
                    session: "other-session".into(),
                }))
                .await
                .unwrap();
                assert_eq!(wrong["accepted"], false);
                let claim = bounded(client.request(Command::ResumeCommandCompletion {
                    session: session.clone(),
                }))
                .await
                .unwrap();
                assert_eq!(claim["accepted"], true);
            }
            let (request, write) = sample(&listener).await;
            let messages = request["messages"].as_array().unwrap();
            let receipts: Vec<_> = messages
                .iter()
                .filter(|m| {
                    m["content"]
                        .as_str()
                        .is_some_and(|s| s.contains("<host-command-completions>"))
                })
                .collect();
            assert_eq!(receipts.len(), 1);
            assert_eq!(receipts[0]["role"], "system");
            assert!(receipts[0]["content"].as_str().unwrap().contains(&id));
            // The launch tool declaration/arguments legitimately contain the
            // shell source. Only the automatic host fact must not contain logs.
            assert!(
                !receipts[0]["content"]
                    .as_str()
                    .unwrap()
                    .contains("FINAL_STDERR_DATA_ONLY")
            );
            assert_eq!(returned_tool(&request, 0)["stderr"], "");
            assert_eq!(
                messages
                    .iter()
                    .filter(|m| m["role"] == "user" && m["content"] == "USER_OWNS_NEXT_TURN")
                    .count(),
                usize::from(user_first)
            );
            answer(write, 2, None).await;
            let second =
                command_completion_event(&mut client, |e| e["type"] == "turn_started").await;
            assert_eq!(second["session"], session);
            assert_eq!(second["thread"], thread);
            assert_ne!(second["turn"], started["turn"]);
            assert_eq!(second["trigger"] == "command_completion", !user_first);
            command_completion_event(&mut client, |e| e["type"] == "turn_result").await;
            if managed {
                let duplicate = bounded(client.request(Command::ResumeCommandCompletion {
                    session: session.clone(),
                }))
                .await
                .unwrap();
                assert_eq!(duplicate["accepted"], false);
            }
            assert!(
                timeout(Duration::from_millis(300), listener.accept())
                    .await
                    .is_err()
            );
        }
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
        let local = LocalDataRoot::new(f.0.join("home/.clew"));
        let found = ConversationCatalog::find_thread(&local, &thread).unwrap();
        let snapshot = JsonlThreadStore::read_display_snapshot(found.path()).unwrap();
        let final_activity: Vec<_> = snapshot
            .entries
            .iter()
            .filter_map(|entry| {
                if let clew::ThreadDisplayEntry::CommandActivity(activity) = entry {
                    activity.resources_reclaimed.then_some(activity)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(final_activity.len(), 1);
        assert_eq!(final_activity[0].process_id, id);
        assert_eq!(final_activity[0].exit_code, Some(7));
        let inspect = JsonlThreadStore::inspect(found.path()).unwrap();
        assert_eq!(
            inspect.user_messages().len(),
            if user_first { 2 } else { 1 }
        );
    }

    #[tokio::test]
    async fn stdio_command_completion_idle_returns_to_original_thread() {
        idle_completion_path("resume", false, false).await;
    }

    #[tokio::test]
    async fn stdio_command_completion_notify_only_records_final_fact_without_model() {
        idle_completion_path("notify", false, false).await;
    }

    #[tokio::test]
    async fn stdio_command_completion_desktop_claim_uses_the_existing_writer() {
        idle_completion_path("resume", true, false).await;
    }

    #[tokio::test]
    async fn stdio_command_completion_desktop_user_start_consumes_ready_fact_without_auto_turn() {
        idle_completion_path("resume", true, true).await;
    }

    #[tokio::test]
    async fn stdio_command_completion_later_turn_stop_releases_wait_without_reviving_the_session() {
        let f = Fixture::new();
        let listener = command_completion_config(&f).await;
        let mut client = Client::spawn(f.process(), 256).unwrap();
        bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        let (id, write) = launch_gated_completion(&mut client, &listener, "resume").await;
        answer(write, 1, None).await;
        command_completion_event(&mut client, |e| e["type"] == "turn_result").await;
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "later-user".into(),
            text: "Wait for the original process.".into(),
        }))
        .await
        .unwrap();
        let (_, write) = sample(&listener).await;
        answer(
            write,
            2,
            Some(&("wait_command", json!({"process_id":id,"timeout_ms":3000}))),
        )
        .await;
        let waiting = command_completion_event(&mut client, |e| {
            e["type"] == "tool_invocation" && e["tool"] == "wait_command"
        })
        .await;
        let turn = waiting["turn"].as_u64().unwrap();
        bounded(client.request(Command::Interrupt { turn }))
            .await
            .unwrap();
        let stopped = command_completion_event(&mut client, |e| e["type"] == "turn_result").await;
        assert_eq!(stopped["outcome"], "cancelled", "{stopped}");
        fs::write(
            f.0.join("repo/.command-release"),
            b"allow actual process to exit",
        )
        .unwrap();
        let terminal = command_completion_event(&mut client, |e| {
            e["type"] == "command_activity" && e["state"] == "exited"
        })
        .await;
        assert_eq!(terminal["process_id"], id);
        assert_eq!(
            terminal["exit_code"], 7,
            "later Turn Stop must not kill the previous Turn's process"
        );
        assert_eq!(terminal["continuation"], "notify");
        assert!(
            timeout(Duration::from_millis(350), listener.accept())
                .await
                .is_err(),
            "stopped thread resumed itself"
        );
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
    }

    #[tokio::test]
    async fn stdio_command_completion_only_admitted_steer_releases_wait() {
        let f = Fixture::new();
        let listener = command_completion_config(&f).await;
        let mut client = Client::spawn(f.process(), 256).unwrap();
        bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        let (id, write) = launch_gated_completion(&mut client, &listener, "notify").await;
        answer(
            write,
            1,
            Some(&("wait_command", json!({"process_id":id,"timeout_ms":3000}))),
        )
        .await;
        let waiting = command_completion_event(&mut client, |e| {
            e["type"] == "tool_invocation" && e["tool"] == "wait_command"
        })
        .await;
        let turn = waiting["turn"].as_u64().unwrap();
        let new_turn = bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "not-a-steer".into(),
            text: "NOT_STEER_INPUT".into(),
        }))
        .await;
        assert_eq!(new_turn.unwrap_err(), "turn_busy");
        assert!(
            timeout(Duration::from_millis(350), listener.accept())
                .await
                .is_err()
        );
        bounded(client.request(Command::Steer {
            turn,
            input_id: "accepted-steer".into(),
            text: "REAL_STEER_INPUT".into(),
            skills: vec![],
        }))
        .await
        .unwrap();
        let (request, write) = sample(&listener).await;
        let released = returned_tool(&request, 1);
        assert_eq!(released["reason"], "user_input");
        assert_eq!(released["status"], "running");
        let messages = request["messages"].as_array().unwrap();
        assert_eq!(
            messages
                .iter()
                .filter(|m| m["role"] == "user" && m["content"] == "REAL_STEER_INPUT")
                .count(),
            1
        );
        assert!(!request.to_string().contains("NOT_STEER_INPUT"));
        answer(write, 2, None).await;
        command_completion_event(&mut client, |e| e["type"] == "turn_result").await;
        fs::write(f.0.join("repo/.command-release"), b"late completion").unwrap();
        let terminal = command_completion_event(&mut client, |e| {
            e["type"] == "command_activity" && e["state"] == "exited"
        })
        .await;
        assert_eq!(terminal["exit_code"], 7);
        assert!(
            timeout(Duration::from_millis(350), listener.accept())
                .await
                .is_err()
        );
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
    }

    #[tokio::test]
    async fn stdio_command_completion_busy_joins_the_next_step_not_a_new_turn() {
        let f = Fixture::new();
        let listener = command_completion_config(&f).await;
        let mut client = Client::spawn(f.process(), 256).unwrap();
        bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        let (id, write) = launch_gated_completion(&mut client, &listener, "resume").await;
        let started = command_completion_event(&mut client, |e| e["type"] == "turn_started").await;
        fs::write(
            f.0.join("repo/.command-release"),
            b"finish whilst model is already active",
        )
        .unwrap();
        // The response to the currently open provider operation remains under
        // its owner; completion does not request another sample in parallel.
        assert!(
            timeout(Duration::from_millis(350), listener.accept())
                .await
                .is_err()
        );
        answer(write, 1, Some(&("repository_info", json!({})))).await;
        let (request, write) = sample(&listener).await;
        let receipts: Vec<_> = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| {
                m["content"]
                    .as_str()
                    .is_some_and(|s| s.contains("<host-command-completions>"))
            })
            .collect();
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0]["content"].as_str().unwrap().contains(&id));
        assert!(
            request["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["tool_call_id"] == "target-call-1")
        );
        answer(write, 2, None).await;
        let terminal = command_completion_event(&mut client, |e| {
            e["type"] == "command_activity" && e["state"] == "exited"
        })
        .await;
        assert_eq!(terminal["source_turn"], started["turn"]);
        let result = command_completion_event(&mut client, |e| e["type"] == "turn_result").await;
        assert_ne!(result["trigger"], "command_completion");
        assert!(
            timeout(Duration::from_millis(350), listener.accept())
                .await
                .is_err()
        );
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
    }

    #[tokio::test]
    async fn stdio_command_completion_two_ready_commands_share_one_notification_sample() {
        let f = Fixture::new();
        let listener = command_completion_config(&f).await;
        let mut client = Client::spawn(f.process(), 256).unwrap();
        bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "coalesced-source".into(),
            text: "Start both fixture checks.".into(),
        }))
        .await
        .unwrap();
        let (_, mut write) = sample(&listener).await;
        let calls: Vec<_> = [7, 8].into_iter().enumerate().map(|(index, code)| json!({
            "index":index,"id":format!("coalesce-{index}"),"type":"function",
            "function":{"name":"run_command","arguments":json!({
                "command":format!("while [ ! -f .command-release ]; do /bin/sleep 0.02; done; exit {code}"),
                "timeout":12,"yield_time_ms":30
            }).to_string()}
        })).collect();
        let chunk = json!({"id":"coalesce-start","object":"chat.completion.chunk","created":1,
            "model":"fixture-model","choices":[{"index":0,"delta":{"role":"assistant","tool_calls":calls},"finish_reason":"tool_calls"}]});
        let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
        write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        let (request, write) = sample(&listener).await;
        let ids: Vec<_> = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| {
                if m["role"] != "tool" {
                    return None;
                }
                let output: Value = serde_json::from_str(m["content"].as_str()?).unwrap();
                assert_eq!(output["status"], "running");
                Some(output["process_id"].as_str().unwrap().to_owned())
            })
            .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        fs::write(f.0.join("repo/.command-release"), b"same release").unwrap();
        assert!(
            timeout(Duration::from_millis(550), listener.accept())
                .await
                .is_err()
        );
        answer(write, 1, Some(&("repository_info", json!({})))).await;
        let (request, write) = sample(&listener).await;
        let contexts: Vec<_> = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["content"].as_str())
            .filter(|s| s.contains("<host-command-completions>"))
            .collect();
        assert_eq!(contexts.len(), 1);
        assert!(ids.iter().all(|id| contexts[0].contains(id)));
        assert!(contexts[0].contains(r#""exit_code":7"#));
        assert!(contexts[0].contains(r#""exit_code":8"#));
        answer(write, 2, None).await;
        command_completion_event(&mut client, |e| e["type"] == "turn_result").await;
        assert!(
            timeout(Duration::from_millis(350), listener.accept())
                .await
                .is_err()
        );
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
    }

    #[tokio::test]
    async fn stdio_command_output_tail_and_absolute_reread_preserve_incremental_cursor() {
        let f = Fixture::new();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let config = json!({"permissions":{"mode":"ask","include_temp":false},
            "models":{"default_profile":"fixture","services":{"fixture":{
                "base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
                "read_timeout_seconds":12,"request_deadline_seconds":20}}}});
        fs::write(f.0.join("config.json"), config.to_string()).unwrap();
        // Keep the fixture process alive until an inspection returns; this
        // test-only gate has nothing to do with where stdout is captured.
        let release = f.0.join("repo/.release-output-fixture");
        let release_command = release.clone();
        let provider = tokio::spawn(async move {
            // Exactly 33 KiB, produced on stdout without a file or redirection.
            // Per-line sequence numbers make omissions/duplication detectable.
            let expected: String = (0..1024)
                .map(|index| format!("{index:04}:abcdefghijklmnopqrstuvwxyza\n"))
                .collect();
            assert_eq!(expected.len(), 33 * 1024);
            let command = "i=0; while [ \"$i\" -lt 1024 ]; do printf '%04d:abcdefghijklmnopqrstuvwxyza\\n' \"$i\"; i=$((i+1)); done; while [ ! -f .release-output-fixture ]; do /bin/sleep 0.02; done";
            let (request, write) = sample(&listener).await;
            assert!(request["tools"].as_array().unwrap().iter().any(|tool| {
                tool["function"]["name"] == "read_command_output"
                    && tool["function"]["parameters"]["properties"]
                        .get("start_offset")
                        .is_some()
            }));
            answer(
                write,
                0,
                Some(&(
                    "run_command",
                    json!({
                        "command":command,"timeout":12,"yield_time_ms":30
                    }),
                )),
            )
            .await;
            let (mut request, mut write) = sample(&listener).await;
            let first = returned_tool(&request, 0);
            assert!(first.get("error").is_none(), "{first}");
            assert_eq!(first["state"], "running", "{first}");
            let id = first["process_id"]
                .as_str()
                .expect("yielded command identity")
                .to_owned();
            let mut incremental = first["stdout"].as_str().unwrap().to_owned();
            assert_eq!(first["stdout_chunk"]["start_offset"], 0);
            assert_eq!(first["stdout_chunk"]["end_offset"], incremental.len());
            // Block 3 budgets each stream by escaped JSON text (7 KiB),
            // not the historical 2 KiB raw-byte cap.
            assert!(serde_json::to_string(&incremental).unwrap().len() <= 7 * 1024);
            assert_eq!(incremental, expected[..incremental.len()]);
            let mut step = 1;
            // Inspect before releasing the child to prove it returns
            // immediately and does not consume the incremental cursor.
            answer(
                write,
                step,
                Some(&(
                    "read_command_output",
                    json!({"process_id":id,"limit_bytes":2048}),
                )),
            )
            .await;
            (request, write) = sample(&listener).await;
            let running_tail = returned_tool(&request, step);
            step += 1;
            assert_eq!(running_tail["process_id"], id);
            assert!(running_tail.get("error").is_none(), "{running_tail}");
            assert_eq!(running_tail["state"], "running");
            assert!(running_tail["exit_code"].is_null());
            let start = running_tail["start_offset"].as_u64().unwrap() as usize;
            let end = running_tail["end_offset"].as_u64().unwrap() as usize;
            assert!(end <= expected.len() && end - start <= 2048);
            assert_eq!(running_tail["text"], expected[start..end]);
            assert_eq!(running_tail["available_start_offset"], 0);
            fs::write(&release_command, b"test gate").unwrap();

            // Wait for actual terminal/reclaimed state instead of tight-loop
            // repeating an identical read. Wait itself is a non-consuming tail
            // observation, so the next incremental poll must still start at
            // the exact byte delivered by run_command.
            answer(
                write,
                step,
                Some(&("wait_command", json!({"process_id":id,"timeout_ms":8000}))),
            )
            .await;
            (request, write) = sample(&listener).await;
            let waited = returned_tool(&request, step);
            step += 1;
            assert_eq!(waited["process_id"], id);
            assert_eq!(waited["status"], "completed", "{waited}");
            assert_eq!(waited["state"], "exited");
            assert_eq!(waited["reason"], "completed");
            assert_eq!(waited["exit_code"], 0);
            assert_eq!(waited["resources_reclaimed"], true);
            assert_eq!(waited["output_mode"], "retained_tail");
            let wait_start = waited["stdout_chunk"]["start_offset"].as_u64().unwrap() as usize;
            assert_eq!(waited["stdout_chunk"]["end_offset"], expected.len());
            assert_eq!(waited["stdout"], expected[wait_start..]);
            assert!(serde_json::to_string(&waited["stdout"]).unwrap().len() <= 7 * 1024);

            // Explicit terminal tail remains exactly the requested byte range.
            answer(
                write,
                step,
                Some(&(
                    "read_command_output",
                    json!({"process_id":id,"limit_bytes":2048}),
                )),
            )
            .await;
            (request, write) = sample(&listener).await;
            let tail = returned_tool(&request, step);
            step += 1;
            assert_eq!(tail["process_id"], id);
            assert!(tail.get("error").is_none(), "{tail}");
            assert_eq!(tail["state"], "exited");
            assert_eq!(tail["start_offset"], expected.len() - 2048);
            assert_eq!(tail["end_offset"], expected.len());
            assert_eq!(tail["text"], expected[expected.len() - 2048..]);
            assert_eq!(tail["available_start_offset"], 0);
            assert_eq!(tail["available_end_offset"], expected.len());
            assert_eq!(tail["exit_code"], 0);
            assert_eq!(tail["resources_reclaimed"], true);
            answer(
                write,
                step,
                Some(&(
                    "read_command_output",
                    json!({
                        "process_id":id,"start_offset":0,"limit_bytes":2048
                    }),
                )),
            )
            .await;
            (request, write) = sample(&listener).await;
            let beginning = returned_tool(&request, step);
            step += 1;
            assert_eq!(beginning["text"], expected[..2048]);
            assert_eq!(beginning["start_offset"], 0);
            assert_eq!(beginning["end_offset"], 2048);
            assert_eq!(beginning["available_end_offset"], expected.len());
            assert_eq!(beginning["state"], "exited");
            // Reading both ends did not consume anything: the first poll must
            // start exactly where run_command stopped, then cover every byte.
            let mut consecutive_polls = 0;
            loop {
                assert!(step < 32, "bounded fixture must drain its 33 KiB output");
                if consecutive_polls == 2 {
                    // Test an absolute reread of the next unread span at a
                    // nonzero cursor too, rather than asking the model to
                    // repeat one identical poll indefinitely. The subsequent
                    // poll must still start at this exact offset.
                    let offset = incremental.len();
                    answer(
                        write,
                        step,
                        Some(&(
                            "read_command_output",
                            json!({
                                "process_id":id,"start_offset":offset,"limit_bytes":2048
                            }),
                        )),
                    )
                    .await;
                    (request, write) = sample(&listener).await;
                    let reread = returned_tool(&request, step);
                    step += 1;
                    let end = (offset + 2048).min(expected.len());
                    assert_eq!(reread["process_id"], id);
                    assert_eq!(reread["state"], "exited");
                    assert_eq!(reread["start_offset"], offset);
                    assert_eq!(reread["end_offset"], end);
                    assert_eq!(reread["text"], expected[offset..end]);
                    assert_eq!(reread["available_end_offset"], expected.len());
                    consecutive_polls = 0;
                }
                answer(
                    write,
                    step,
                    Some(&(
                        "poll_command",
                        json!({
                            "process_id":id,"yield_time_ms":1
                        }),
                    )),
                )
                .await;
                (request, write) = sample(&listener).await;
                let value = returned_tool(&request, step);
                step += 1;
                assert_eq!(value["process_id"], id);
                assert_eq!(
                    value["stdout_chunk"]["start_offset"],
                    incremental.len(),
                    "{value}"
                );
                assert!(value["stdout_chunk"]["dropped"].is_null(), "{value}");
                let text = value["stdout"].as_str().unwrap();
                assert!(serde_json::to_string(text).unwrap().len() <= 7 * 1024);
                assert!(
                    !text.is_empty(),
                    "terminal poll must advance while output remains"
                );
                incremental.push_str(text);
                consecutive_polls += 1;
                assert_eq!(value["stdout_chunk"]["end_offset"], incremental.len());
                assert_eq!(value["state"], "exited");
                assert_eq!(value["exit_code"], 0);
                assert_eq!(value["resources_reclaimed"], true);
                assert_eq!(value["stderr"], "");
                if value["output_pending"] == false {
                    break;
                }
            }
            assert_eq!(incremental, expected);
            let run_calls = request["messages"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|message| message["tool_calls"].as_array())
                .flatten()
                .filter(|call| call["function"]["name"] == "run_command")
                .count();
            assert_eq!(run_calls, 1, "inspection must not rerun the command");
            answer(write, step, None).await;
            step
        });
        let mut client = Client::spawn(f.process(), 128).unwrap();
        bounded(client.request(Command::HelloIdentity { version: VERSION }))
            .await
            .unwrap();
        bounded(client.request(Command::Start {
            desktop_user: false, skills: vec![], input_id: "output-inspection-user".into(),
            text: "运行一次有长输出的检查，直接查看结尾和开头，再确认输出完整与退出状态。不要把输出重定向到文件。".into(),
        })).await.unwrap();
        let mut invocation_count = 0;
        timeout(Duration::from_secs(30), async {
            loop {
                match client.next_event().await.expect("live STDIO turn") {
                    Frame::Approval { request } => {
                        panic!("stdout-only command unexpectedly prompted: {request}")
                    }
                    Frame::Event { event, .. } => {
                        if event["type"] == "tool_invocation" {
                            invocation_count += 1;
                        }
                        if event["type"] == "turn_result" {
                            assert_eq!(event["outcome"], "completed", "{event}");
                            break;
                        }
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("bounded output-inspection turn");
        assert_eq!(bounded(provider).await.unwrap(), invocation_count);
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
        assert!(tokio::net::TcpStream::connect(address).await.is_err());
        fs::remove_file(release).unwrap();
        assert_eq!(
            fs::read_dir(f.0.join("repo")).unwrap().count(),
            0,
            "reading native output must not create workspace logs"
        );
    }
}

#[path = "fixtures/mcp/http.rs"]
mod model_failure_http;

#[tokio::test]
async fn stdio_replays_model_failure_pairs_without_provider_payload() {
    use model_failure_http::{Reply, Server};
    let sse = |events: Vec<Value>| {
        events
            .into_iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect::<String>()
    };
    let chunk = |delta: Value, finish: &str| {
        json!({"id":"fixture-chat","object":"chat.completion.chunk","created":1,"model":"fixture-model",
            "choices":[{"index":0,"delta":delta,"finish_reason":finish}]})
    };
    let chat_empty = format!(
        "{}data: [DONE]\n\n",
        sse(vec![chunk(json!({"role":"assistant"}), "stop")])
    );
    let chat_bad = sse(vec![chunk(
        json!({"role":"assistant","tool_calls":[{
            "index":0,"id":"fixture-tool","type":"function",
            "function":{"name":"read_file","arguments":"PRIVATE_WIRE_PAYLOAD"}
        }]}),
        "tool_calls",
    )]) + "data: [DONE]\n\n";
    let metered_chat = |delta: Value, reason: &str| {
        let mut event = chunk(delta, reason);
        event["usage"] = json!({"prompt_tokens":42,"completion_tokens":1024});
        // A clean EOF after a valid finish_reason is deliberately used here.
        sse(vec![event])
    };
    let truncated_chat_call = json!({"role":"assistant","tool_calls":[{
        "index":0,"id":"fixture-truncated-chat","type":"function",
        "function":{"name":"read_file","arguments":"{\"path\":\"PRIVATE_WIRE_PAYLOAD"}
    }]});
    let metered_messages = |tool: bool, reason: &str| {
        let mut events = vec![json!({"type":"message_start","message":{
            "id":"fixture-message","type":"message","role":"assistant","content":[],
            "model":"fixture-model","stop_reason":null,"usage":{"input_tokens":42,"output_tokens":0}
        }})];
        if tool {
            events.push(
                json!({"type":"content_block_start","index":0,"content_block":{
                    "type":"tool_use","id":"fixture-truncated-message","name":"read_file","input":{}
                }}),
            );
            events.push(json!({"type":"content_block_delta","index":0,"delta":{
                "type":"input_json_delta","partial_json":"{\"path\":\"PRIVATE_WIRE_PAYLOAD"
            }}));
        } else {
            events.push(
                json!({"type":"content_block_start","index":0,"content_block":{
                    "type":"text","text":"partial answer"
                }}),
            );
        }
        events.extend([
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},
                "usage":{"output_tokens":1024}}),
            json!({"type":"message_stop"}),
        ]);
        sse(events)
    };
    let response = |call: Value| {
        sse(vec![json!({"type":"response.completed","response":{
            "id":"fixture-response","status":"completed","model":"fixture-model","output":[call]
        }})])
    };
    let incomplete = |item: Value, reason: &str| {
        sse(vec![
            json!({"type":"response.output_item.done","output_index":0,"item":item}),
            json!({"type":"response.incomplete","response":{
                "id":"fixture-response","status":"incomplete","output":[item],
                "incomplete_details":{"reason":reason},
                "usage":{"input_tokens":42,"output_tokens":1024}
            }}),
        ])
    };
    let partial_text = json!({"type":"message","id":"fixture-partial","status":"incomplete",
        "role":"assistant","content":[{"type":"output_text","text":"partial answer"}]});
    let partial_call = json!({"type":"function_call","id":"fixture-partial-call",
        "call_id":"fixture-truncated-tool","status":"incomplete","name":"read_file",
        "arguments":"{\"path\":\"PRIVATE_WIRE_PAYLOAD"});
    let anthropic = |details| {
        sse(vec![
            json!({"type":"error","error":{"type":"rate_limit_error",
             "message":"PRIVATE_WIRE_PAYLOAD","details":details}}),
        ])
    };
    for (protocol, path, body, expected) in [
        (
            "chat_completions",
            "/v1/chat/completions",
            chat_empty,
            "model_empty_response",
        ),
        (
            "chat_completions",
            "/v1/chat/completions",
            chat_bad,
            "model_malformed_tool_arguments",
        ),
        (
            "chat_completions",
            "/v1/chat/completions",
            metered_chat(
                json!({"role":"assistant","content":"partial answer"}),
                "length",
            ),
            "model_output_limit_reached",
        ),
        (
            "chat_completions",
            "/v1/chat/completions",
            metered_chat(truncated_chat_call, "length"),
            "model_output_limit_reached",
        ),
        (
            "chat_completions",
            "/v1/chat/completions",
            metered_chat(
                json!({"role":"assistant","refusal":"declined"}),
                "content_filter",
            ),
            "model_refusal",
        ),
        (
            "responses",
            "/v1/responses",
            response(json!({"type":"function_call",
            "id":"fixture-item","name":"read_file","arguments":"{\"private\":\"PRIVATE_WIRE_PAYLOAD\"}"})),
            "model_incomplete_tool_identity",
        ),
        (
            "responses",
            "/v1/responses",
            response(json!({"type":"function_call",
            "id":"fixture-item","call_id":"fixture-tool","name":"read_file","arguments":"PRIVATE_WIRE_PAYLOAD"})),
            "model_malformed_tool_arguments",
        ),
        (
            "responses",
            "/v1/responses",
            incomplete(partial_text.clone(), "max_output_tokens"),
            "model_output_limit_reached",
        ),
        (
            "responses",
            "/v1/responses",
            incomplete(partial_call, "max_output_tokens"),
            "model_output_limit_reached",
        ),
        (
            "responses",
            "/v1/responses",
            // An explicit incomplete terminal now recovers via compression;
            // preserve the separate failure diagnostic for a generated error.
            sse(vec![
                json!({"type":"response.output_item.done","output_index":0,"item":partial_text.clone()}),
                json!({"type":"response.failed","response":{"id":"fixture-response","status":"failed","error":{"code":"model_context_window_exceeded"},"usage":{"input_tokens":42,"output_tokens":1024}}}),
            ]),
            "model_context_window_exceeded",
        ),
        (
            "responses",
            "/v1/responses",
            incomplete(partial_text, "content_filter"),
            "model_refusal",
        ),
        (
            "anthropic_messages",
            "/v1/messages",
            anthropic(Value::Null),
            "model_stream_rate_limited",
        ),
        (
            "anthropic_messages",
            "/v1/messages",
            anthropic(json!({"error_code":"enforced_spend_limit_reached"})),
            "model_quota_exhausted",
        ),
        (
            "anthropic_messages",
            "/v1/messages",
            metered_messages(false, "max_tokens"),
            "model_output_limit_reached",
        ),
        (
            "anthropic_messages",
            "/v1/messages",
            metered_messages(true, "max_tokens"),
            "model_output_limit_reached",
        ),
        (
            "anthropic_messages",
            "/v1/messages",
            metered_messages(false, "refusal"),
            "model_refusal",
        ),
        (
            "anthropic_messages",
            "/v1/messages",
            metered_messages(false, "pause_turn"),
            "model_provider_paused",
        ),
    ] {
        let f = Fixture::new();
        let provider = Server::listen(move |request| {
            assert_eq!(request.path, path);
            Reply::sse(body.clone())
        })
        .await;
        // A Custom Messages route without discovered capabilities uses the
        // provider's default, not an assertion that it supports explicit Off.
        let reasoning = if protocol == "anthropic_messages" {
            "service_default"
        } else {
            "off"
        };
        fs::write(f.0.join("config.json"), json!({
            "permissions":{"mode":"ask","include_temp":false},
            "models":{"default_profile":"fixture","services":{"fixture":{
                "backend":"custom","base_url":provider.url("/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":protocol,
                "reasoning":{"mode":reasoning},
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
                "read_timeout_seconds":8,"request_deadline_seconds":12}}}
        }).to_string()).unwrap();
        let mut client = Client::spawn(f.process(), 256).unwrap();
        bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "model-failure-replay".into(),
            text: "Produce a fixture response.".into(),
        }))
        .await
        .unwrap_or_else(|error| panic!("{protocol} for {expected}: {error}"));
        let mut usage_receipts = 0;
        let result = bounded(async {
            loop {
                let event = client.next_event().await.expect("stdio event");
                if let Frame::Event { event, .. } = event {
                    assert!(!event.to_string().contains("PRIVATE_WIRE_PAYLOAD"));
                    assert_ne!(
                        event["type"], "call_recorded",
                        "failed samples must not admit calls"
                    );
                    assert_ne!(
                        event["type"], "tool_started",
                        "failed samples must not dispatch calls"
                    );
                    assert_ne!(
                        event["type"], "assistant_committed",
                        "failed samples must not commit a final answer"
                    );
                    if event["type"] == "model_usage_measured" {
                        usage_receipts += 1;
                    }
                    if event["type"] == "turn_result" {
                        break event;
                    }
                }
            }
        })
        .await;
        let expected_usage = matches!(
            expected,
            "model_output_limit_reached"
                | "model_context_window_exceeded"
                | "model_refusal"
                | "model_provider_paused"
        );
        assert_eq!(
            usage_receipts,
            usize::from(expected_usage),
            "{protocol}: {result}"
        );
        assert!(!provider.requests().is_empty(), "{protocol}: {result}");
        assert_eq!(result["outcome"], "failed", "{protocol}: {result}");
        assert_eq!(result["failure_kind"], expected, "{protocol}: {result}");
        bounded(client.close()).await.unwrap();
    }
}

/// Manual target-platform probe: real app-server, fake loopback provider,
/// workspace-only reads, durable outputs, and the same Interrupt route as UI.
#[tokio::test]
#[ignore = "release target-platform Stop ACK/terminal measurement; no timing gate"]
async fn a03_stdio_durable_stop_latency_benchmark() {
    use std::time::Instant;
    fn written_outputs(root: &std::path::Path) -> usize {
        fs::read_dir(root)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                let path = entry.path();
                if path.is_dir() {
                    written_outputs(&path)
                } else if path.extension().is_some_and(|e| e == "jsonl") {
                    fs::read_to_string(path)
                        .unwrap_or_default()
                        .lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                        .filter(|record| record["event"] == "function_call_output")
                        .count()
                } else {
                    0
                }
            })
            .sum()
    }
    for trial in 0..5 {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("repo/payload.txt"), "x".repeat(4096)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        fs::write(fixture.0.join("config.json"), json!({"models":{
            "default_profile":"fixture","services":{"fixture":{"base_url":format!("http://{address}/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture","protocol":"chat_completions",
            "context_window_tokens":131072,"max_output_tokens":8192,"output_reserve_tokens":8192,
            "compact_threshold_tokens":110000,"connect_timeout_seconds":2,"read_timeout_seconds":60,"request_deadline_seconds":90}}
        }}).to_string()).unwrap();
        let (release_response, hold_response) = oneshot::channel();
        let provider = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut read = BufReader::new(read);
            let mut line = String::new();
            read.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("POST /v1/chat/completions "));
            let mut length = None;
            loop {
                line.clear();
                assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    assert!(!name.eq_ignore_ascii_case("authorization"));
                    if name.eq_ignore_ascii_case("content-length") {
                        length = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
            }
            let mut body = vec![0; length.unwrap()];
            read.read_exact(&mut body).await.unwrap();
            hold_response.await.unwrap();
            let calls: Vec<_> = (0..256).map(|index| json!({"index":index,"id":format!("disk-{index}"),"type":"function",
                "function":{"name":"read_file","arguments":json!({"path":"payload.txt","start_line":1,"end_line":1}).to_string()}})).collect();
            let chunk = json!({"id":"disk-stop","object":"chat.completion.chunk","created":1,"model":"fixture",
                "choices":[{"index":0,"delta":{"role":"assistant","tool_calls":calls},"finish_reason":"tool_calls"}]});
            let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            write.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            // A very fast machine may finish the whole batch before Interrupt.
            // Keep the next sample pending rather than provoke an unrelated retry.
            if let Ok(Ok((socket, _))) = timeout(Duration::from_secs(60), listener.accept()).await {
                let (mut read, _write) = socket.into_split();
                let mut bytes = [0; 4096];
                while let Ok(n) = read.read(&mut bytes).await {
                    if n == 0 {
                        break;
                    }
                }
            }
        });
        let mut client = Client::spawn(fixture.process(), 4096).unwrap();
        bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        bounded(client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: format!("disk-{trial}"),
            text: "Read the isolated fixture.".into(),
        }))
        .await
        .unwrap();
        let turn = timeout(Duration::from_secs(60), async {
            while let Some(Frame::Event { event, .. }) = client.next_event().await {
                if event["type"] == "turn_started" {
                    return event["turn"].as_u64().unwrap();
                }
                assert_ne!(
                    event["type"], "turn_result",
                    "must start a turn before Stop: {event}"
                );
            }
            panic!("missing turn_started")
        })
        .await
        .unwrap();
        release_response.send(()).unwrap();
        // Receiving ToolStarted is not a valid timing trigger: if synchronous
        // commits starve the host loop, all facts may arrive only AFTER the batch.
        // Inspect only this private fixture journal from the separate client
        // process, and issue Stop while the batch is visibly still being written.
        let outputs_at_stop = timeout(Duration::from_secs(60), async {
            loop {
                let count = written_outputs(&fixture.0.join("home/.clew/threads"));
                if count > 0 {
                    break count;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
        assert!(
            outputs_at_stop < 256,
            "probe missed the active write interval; not a valid latency sample"
        );
        let sent = Instant::now();
        let control = client.handle();
        let (ack_us, ping_us, (outcome, outputs, terminal_us)) = tokio::join!(
            async {
                let ack = timeout(
                    Duration::from_secs(60),
                    control.request(Command::Interrupt { turn }),
                )
                .await
                .unwrap()
                .unwrap();
                assert_eq!(ack["accepted"], true, "{ack}");
                sent.elapsed().as_micros()
            },
            async {
                timeout(Duration::from_secs(60), control.request(Command::Ping))
                    .await
                    .unwrap()
                    .unwrap();
                sent.elapsed().as_micros()
            },
            async {
                timeout(Duration::from_secs(60), async {
                    let mut outputs = 0;
                    while let Some(Frame::Event { event, .. }) = client.next_event().await {
                        if event["type"] == "output_recorded" {
                            outputs += 1;
                        }
                        if event["type"] == "turn_result" {
                            return (
                                event["outcome"].clone(),
                                outputs,
                                sent.elapsed().as_micros(),
                            );
                        }
                    }
                    panic!("missing turn_result")
                })
                .await
                .unwrap()
            },
        );
        assert_eq!(outcome, "cancelled");
        assert_eq!(outputs, 256, "all calls have durable explicit results");
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
        provider.abort();
        let _ = provider.await;
        println!(
            "{}",
            json!({"probe":"A03-stdio","trial":trial,"os":std::env::consts::OS,
            "arch":std::env::consts::ARCH,"stop_to_accepted_us":ack_us,"stop_to_terminal_us":terminal_us,
            "ping_during_stop_us":ping_us,"outputs":outputs,"written_outputs_at_stop":outputs_at_stop,"measurement":"actual app-server stdio + JSONL sync + read_file; stop triggered by first private journal output, not delayed observation; synthetic loopback model; no UI render"})
        );
    }
}
