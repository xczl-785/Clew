//! Tiny HTTP/1.1 loopback peer for the black-box app-server tests. Never
//! forwards traffic, reads real configuration, or invokes any real tool.
#![allow(
    dead_code,
    reason = "each integration test compiles only the subset it exercises"
)]

use serde_json::Value;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
};

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: Value,
}

pub enum Reply {
    Send {
        status: &'static str,
        mime: &'static str,
        headers: Vec<(&'static str, &'static str)>,
        body: String,
    },
    /// Close after receiving the complete request, before responding.
    Disconnect,
    /// Give the real client nothing until it drops this socket.
    Hold,
}

impl Reply {
    pub fn json(value: Value) -> Self {
        Self::Send {
            status: "200 OK",
            mime: "application/json",
            headers: vec![],
            body: value.to_string(),
        }
    }

    pub fn status(status: &'static str, text: &str) -> Self {
        Self::Send {
            status,
            mime: "text/plain",
            headers: vec![],
            body: text.into(),
        }
    }

    pub fn sse(body: String) -> Self {
        Self::Send {
            status: "200 OK",
            mime: "text/event-stream",
            headers: vec![],
            body,
        }
    }

    pub fn with_header(mut self, name: &'static str, value: &'static str) -> Self {
        if let Self::Send { headers, .. } = &mut self {
            headers.push((name, value));
        }
        self
    }
}

pub struct Server {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
    accepted: Arc<AtomicUsize>,
    dropped_held: Arc<AtomicUsize>,
    errors: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

impl Server {
    pub async fn listen(reply: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let reply = Arc::new(reply);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let accepted = Arc::new(AtomicUsize::new(0));
        let dropped_held = Arc::new(AtomicUsize::new(0));
        let errors = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn({
            let requests = requests.clone();
            let accepted = accepted.clone();
            let dropped_held = dropped_held.clone();
            let errors = errors.clone();
            async move {
                let mut workers = JoinSet::new();
                loop {
                    tokio::select! {
                        result = listener.accept() => {
                            let (socket, from) = result.unwrap();
                            assert!(from.ip().is_loopback());
                            accepted.fetch_add(1, Ordering::SeqCst);
                            let requests = requests.clone();
                            let reply = reply.clone();
                            let dropped_held = dropped_held.clone();
                            workers.spawn(async move {
                                serve_one(socket, requests, reply.as_ref(), dropped_held).await;
                            });
                        }
                        Some(result) = workers.join_next(), if !workers.is_empty() => {
                            if let Err(error) = result {
                                errors.lock().unwrap().push(error.to_string());
                            }
                        }
                    }
                }
            }
        });
        Self {
            addr,
            requests,
            accepted,
            dropped_held,
            errors,
            task,
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    pub fn requests(&self) -> Vec<Request> {
        let errors = self.errors.lock().unwrap();
        assert!(errors.is_empty(), "loopback fixture errors: {errors:?}");
        self.requests.lock().unwrap().clone()
    }

    pub fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }

    pub fn dropped_held(&self) -> usize {
        self.dropped_held.load(Ordering::SeqCst)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve_one(
    socket: TcpStream,
    requests: Arc<Mutex<Vec<Request>>>,
    reply: &(impl Fn(&Request) -> Reply + Send + Sync),
    dropped_held: Arc<AtomicUsize>,
) {
    let (read, mut write) = socket.into_split();
    let mut read = BufReader::new(read);
    let mut line = String::new();
    if read.read_line(&mut line).await.unwrap() == 0 {
        return;
    }
    let parts: Vec<_> = line.split_whitespace().collect();
    assert_eq!(parts.len(), 3, "invalid HTTP request line: {line:?}");
    let (method, path) = (parts[0].to_owned(), parts[1].to_owned());
    let mut headers = BTreeMap::new();
    loop {
        line.clear();
        assert_ne!(
            read.read_line(&mut line).await.unwrap(),
            0,
            "HTTP header EOF"
        );
        if line == "\r\n" {
            break;
        }
        let (key, value) = line.split_once(':').unwrap();
        headers.insert(key.to_ascii_lowercase(), value.trim().to_owned());
    }
    assert!(!headers.contains_key("authorization"));
    assert!(!headers.contains_key("proxy-authorization"));
    let len: usize = headers
        .get("content-length")
        .map_or(0, |x| x.parse().unwrap());
    assert!(len < 4 * 1024 * 1024);
    let mut bytes = vec![0; len];
    read.read_exact(&mut bytes).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    let request = Request {
        method,
        path,
        headers,
        body,
    };
    requests.lock().unwrap().push(request.clone());
    match reply(&request) {
        Reply::Disconnect => {}
        Reply::Hold => {
            // Expect the actual client to terminate the in-flight request;
            // closing the fixture ourselves would not prove peer cleanup.
            let mut data = [0u8; 1];
            match read.read(&mut data).await {
                Ok(0) | Err(_) => {
                    dropped_held.fetch_add(1, Ordering::SeqCst);
                }
                Ok(_) => panic!("unexpected bytes on held HTTP invocation"),
            }
        }
        Reply::Send {
            status,
            mime,
            headers,
            body,
        } => {
            let mut response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len(),
            );
            for (key, value) in headers {
                response.push_str(&format!("{key}: {value}\r\n"));
            }
            response.push_str("\r\n");
            response.push_str(&body);
            // If the test was intentionally cancelled while sending, the
            // connection can disappear. The call count is already recorded.
            let _ = write.write_all(response.as_bytes()).await;
        }
    }
}

/// Reconstruct the exact Custom Chat MCP catalog a provider received, replaying
/// removals as well as additions; only model-facing host deltas count.
#[allow(dead_code)]
pub fn published_mcp_catalog(messages: &[Value]) -> std::collections::BTreeMap<String, Value> {
    let mut published = std::collections::BTreeMap::new();
    for content in messages
        .iter()
        .filter(|item| item["role"] == "system")
        .filter_map(|item| item["content"].as_str())
        .filter(|text| text.starts_with("Host MCP catalog update."))
    {
        let delta: Value = serde_json::from_str(content.split_once('\n').unwrap().1).unwrap();
        for removed in delta["removed"].as_array().unwrap() {
            published.remove(removed.as_str().unwrap());
        }
        for entry in delta["added_or_changed"].as_array().unwrap() {
            published.insert(
                entry["name"].as_str().unwrap().to_owned(),
                entry["parameters"].clone(),
            );
        }
    }
    published
}
