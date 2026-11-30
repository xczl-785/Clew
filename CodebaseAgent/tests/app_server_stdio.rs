//! Real executable with private stdio and a loopback-only synthetic provider.
use codebase_agent::app_server_client::{
    Client,
    wire::{Command, Frame, MAX_FRAME, Request, VERSION, read_frame, write_frame},
};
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
        has_jsonl(&self.0.join("home/.cba/threads"))
    }

    fn process(&self) -> Process {
        self.process_for(None)
    }

    fn process_for(&self, thread: Option<&str>) -> Process {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_codebase-agent"));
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
            .stderr(Stdio::null());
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
            decision: codebase_agent::app_server_client::wire::HumanDecision::Once
        }))
        .await
        .is_err()
    );
    assert!(
        bounded(client.request(Command::Start {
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
    let mut client = Client::spawn(fixture.process(), 2).unwrap();
    bounded(client.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
    bounded(client.request(Command::FileCandidates {
        query: "editing".into(),
        include_ignored: false,
    }))
    .await
    .unwrap();
    bounded(client.request(Command::Start {
        input_id: "fixture-id".into(),
        text: "fixture question".into(),
    }))
    .await
    .unwrap();
    bounded(arrival).await.unwrap();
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
    bounded(client.request(Command::Close)).await.unwrap();
    bounded(client.close()).await.unwrap();
    bounded(fake_model).await.unwrap();
    let thread = reliable[answer].1["thread"].as_str().unwrap();
    let restored = Client::spawn(fixture.process_for(Some(thread)), 2).unwrap();
    let reply = bounded(restored.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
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
