use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use crate::{
    ConfiguredModel, ConfiguredModelConfig, HistoryEntry, Model, ModelAuth, ModelErrorKind,
    ModelRequest, ModelResponse,
};
use serde_json::{Value, json};

pub(crate) fn mock(body: String, status: u16) -> (String, thread::JoinHandle<(String, Value)>) {
    mock_response(body, status, "text/event-stream")
}
pub(crate) fn mock_json(
    body: String,
    status: u16,
) -> (String, thread::JoinHandle<(String, Value)>) {
    mock_response(body, status, "application/json")
}
fn mock_response(
    body: String,
    status: u16,
    content_type: &'static str,
) -> (String, thread::JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let worker = thread::spawn(move || serve_response(&listener, body, status, content_type));
    (format!("http://{addr}/custom/v1"), worker)
}

pub(crate) fn mock_sse_sequence(
    bodies: Vec<String>,
) -> (String, thread::JoinHandle<Vec<(String, Value)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        bodies
            .into_iter()
            .map(|body| serve_response(&listener, body, 200, "text/event-stream"))
            .collect()
    });
    (format!("http://{addr}/custom/v1"), worker)
}

pub(crate) fn serve_response(
    listener: &TcpListener,
    body: String,
    status: u16,
    content_type: &str,
) -> (String, Value) {
    serve_response_using(listener, status, content_type, |_| body)
}

pub(crate) fn serve_response_using(
    listener: &TcpListener,
    status: u16,
    content_type: &str,
    choose: impl FnOnce(&Value) -> String,
) -> (String, Value) {
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    let (headers, body_offset, length) = loop {
        let n = stream.read(&mut buf).unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n]);
        if let Some(pos) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
            let headers = String::from_utf8(bytes[..pos].to_vec()).unwrap();
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            break (headers, pos + 4, length);
        }
    };
    while bytes.len() < body_offset + length {
        let n = stream.read(&mut buf).unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n]);
    }
    let request = serde_json::from_slice(&bytes[body_offset..body_offset + length]).unwrap();
    let body = choose(&request);
    write!(stream, "HTTP/1.1 {status} mock\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    (headers, request)
}

fn model(url: String, auth: ModelAuth) -> ConfiguredModel {
    ConfiguredModel::new(
        ConfiguredModelConfig::new(
            "qwen-local",
            url,
            auth,
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({"chat_template_kwargs":{"enable_thinking":false}}),
        )
        .unwrap(),
    )
}

fn request() -> ModelRequest {
    ModelRequest::new(
        "system".into(),
        vec![HistoryEntry::UserMessage("hello".into())],
        Vec::new(),
    )
}

pub(crate) fn sse(value: Value) -> String {
    format!("data: {value}\n\n")
}

#[tokio::test]
async fn chat_body_never_sends_prompt_cache_key() {
    let body = sse(
        json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"answer"},"finish_reason":"stop"}]}),
    ) + "data: [DONE]\n\n";
    let (url, worker) = mock(body, 200);
    let request = request().with_cache_root_thread_id(Some("root-thread".into()));
    model(url, ModelAuth::None).sample(request).await.unwrap();
    let (_, body) = worker.join().unwrap();
    assert!(body.get("prompt_cache_key").is_none());
}

#[tokio::test]
async fn preserves_fragmented_tool_batch_and_wire_history_ids() {
    use crate::{
        CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ProviderCallId, ToolSpec,
    };
    let body = sse(json!({"choices":[{"index":0,"delta":{"tool_calls":[
        {"index":0,"id":"next-call","type":"function","function":{"name":"read_file","arguments":"{\"path\":"}},
        {"index":1,"id":"second-call","type":"function","function":{"name":"list_files","arguments":"{}"}}
    ]},"finish_reason":null}]}))
        + &sse(
            json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"main.rs\"}"}}]},"finish_reason":null}]}),
        )
        + &sse(json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}))
        + "data: [DONE]\n\n";
    let (url, worker) = mock(body, 200);
    let request = ModelRequest::new(
        "instructions".into(),
        vec![
            HistoryEntry::UserMessage("inspect".into()),
            HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
                CallId::new(99),
                ProviderCallId::new("previous-provider-id"),
                "read_file",
                r#"{"path":"main.rs"}"#,
            )])),
            HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                CallId::new(99),
                "source text",
            )),
        ],
        vec![ToolSpec::new(
            "read_file",
            "Read source",
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        )],
    );
    let response = model(url, ModelAuth::None).sample(request).await.unwrap();
    let ModelResponse::ToolCalls(batch) = response else {
        panic!("expected ordered tool batch");
    };
    assert_eq!(batch.len(), 2);
    assert_eq!(batch.intents()[0].provider_call_id().as_str(), "next-call");
    assert_eq!(
        batch.intents()[1].provider_call_id().as_str(),
        "second-call"
    );
    assert_eq!(
        serde_json::from_str::<Value>(batch.intents()[0].arguments()).unwrap(),
        json!({"path":"main.rs"})
    );
    let (_, body) = worker.join().unwrap();
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(
        body["messages"][2]["tool_calls"][0]["id"],
        "previous-provider-id"
    );
    assert_eq!(body["messages"][3]["tool_call_id"], "previous-provider-id");
    assert_eq!(body["messages"][3]["content"], "source text");
    assert_eq!(
        body["tools"][0]["function"]["parameters"]["required"],
        json!(["path"])
    );
    assert!(!body.to_string().contains("99"));
}

#[tokio::test]
async fn classifies_actual_stream_http_failures_and_retryability() {
    for (status, expected, retryable) in [
        (400, ModelErrorKind::RequestRejected, false),
        (403, ModelErrorKind::Authentication, false),
        (429, ModelErrorKind::RateLimited, true),
        (503, ModelErrorKind::Unavailable, true),
    ] {
        let (url, worker) = mock("{\"error\":\"private-body-fake-key\"}".into(), status);
        let error = model(url, ModelAuth::None)
            .sample(request())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), expected);
        assert_eq!(
            error.facts(),
            Some(crate::ModelFailureFacts::HttpStatus(status))
        );
        assert_eq!(error.is_retryable(), retryable);
        assert!(!format!("{error:?}").contains("private-body-fake-key"));
        worker.join().unwrap();
    }
}

#[test]
fn rejects_unsafe_or_ambiguous_configuration_and_redacts_auth() {
    use crate::ConfiguredModelConfigError as Error;
    let config = |url: &str, auth: ModelAuth, max: u64, extra: Value| {
        ConfiguredModelConfig::new(
            "local",
            url,
            auth,
            Duration::from_secs(1),
            Duration::from_secs(1),
            max,
            extra,
        )
    };
    for url in [
        "file:///v1",
        "https://user:secret@example.com/v1",
        "https://example.com/v1?secret=x",
        "https://example.com/v1#fragment",
    ] {
        assert_eq!(
            config(url, ModelAuth::None, 1, json!({})).unwrap_err(),
            Error::InvalidBaseUrl
        );
    }
    for max in [0, u64::MAX] {
        assert_eq!(
            config("http://localhost/v1", ModelAuth::None, max, json!({})).unwrap_err(),
            Error::InvalidMaxOutputTokens
        );
    }
    assert_eq!(
        config(
            "http://localhost/v1",
            ModelAuth::None,
            1,
            json!({"messages":[]})
        )
        .unwrap_err(),
        Error::ReservedExtraBodyField
    );
    assert_eq!(
        config("http://localhost/v1", ModelAuth::None, 1, Value::Null).unwrap_err(),
        Error::ExtraBodyNotObject
    );
    assert_eq!(
        config(
            "http://localhost/v1",
            ModelAuth::Bearer("\r\ninvalid".into()),
            1,
            json!({})
        )
        .unwrap_err(),
        Error::EmptyBearerToken
    );
    assert!(
        !format!(
            "{:?}",
            config(
                "http://localhost/v1",
                ModelAuth::Bearer("secret-token".into()),
                1,
                json!({})
            )
            .unwrap()
        )
        .contains("secret-token")
    );
}

#[tokio::test]
async fn sends_custom_path_without_auth_and_captures_text_usage_and_output_budget() {
    let body = sse(
        json!({"choices":[{"index":0,"delta":{"content":"answer"},"finish_reason":null}]}),
    ) + &sse(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))
        + &sse(
            json!({"choices":[],"usage":{"prompt_tokens":42,"completion_tokens":7,"total_tokens":49}}),
        )
        + "data: [DONE]\n\n";
    let (url, worker) = mock(body, 200);
    let (response, usage) = model(url, ModelAuth::None)
        .sample_with_usage(request())
        .await
        .unwrap()
        .into_parts();
    assert_eq!(response, ModelResponse::final_text("answer"));
    assert_eq!(usage.unwrap().input_tokens(), 42);
    assert_eq!(usage.unwrap().output_tokens(), 7);
    let (headers, body) = worker.join().unwrap();
    assert!(headers.starts_with("POST /custom/v1/chat/completions HTTP/1.1"));
    assert!(!headers.to_lowercase().contains("authorization:"));
    assert_eq!(body["model"], "qwen-local");
    assert_eq!(body["max_tokens"], 512);
    assert_eq!(body["stream"], true);
    assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
}

#[tokio::test]
async fn sends_bearer_and_classifies_rejected_service() {
    let (url, worker) = mock("{}".into(), 401);
    let error = model(url, ModelAuth::Bearer("test-token".into()))
        .sample(request())
        .await
        .unwrap_err();
    assert_eq!(error.into_parts().0, ModelErrorKind::Authentication);
    assert!(
        worker
            .join()
            .unwrap()
            .0
            .to_lowercase()
            .contains("authorization: bearer test-token")
    );
}

#[tokio::test]
async fn rejects_partial_stream_instead_of_delivering_partial_answer() {
    let (url, worker) = mock(
        sse(json!({"choices":[{"index":0,"delta":{"content":"partial"},"finish_reason":null}]})),
        200,
    );
    let error = model(url, ModelAuth::None)
        .sample(request())
        .await
        .unwrap_err();
    assert_eq!(error.into_parts().0, ModelErrorKind::InvalidResponse);
    worker.join().unwrap();
}

#[tokio::test]
async fn rejects_done_without_finish_and_content_after_finish() {
    let partial =
        sse(json!({"choices":[{"index":0,"delta":{"content":"partial"},"finish_reason":null}]}));
    let terminal = sse(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}));
    for body in [
        partial.clone() + "data: [DONE]\n\n",
        terminal + &partial + "data: [DONE]\n\n",
    ] {
        let (url, worker) = mock(body, 200);
        let error = model(url, ModelAuth::None)
            .sample(request())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn rejects_invalid_streamed_tool_batches_atomically() {
    use crate::ModelErrorReason;
    for (calls, reason) in [
        (
            json!([{"index":0,"id":"bad-json","function":{"name":"read_file","arguments":"{bad"}}]),
            ModelErrorReason::MalformedToolArguments,
        ),
        (
            json!([{"index":0,"id":"","function":{"name":"read_file","arguments":"{}"}}]),
            ModelErrorReason::IncompleteToolIdentity,
        ),
        (
            json!([
                {"index":0,"id":"same","function":{"name":"read_file","arguments":"{}"}},
                {"index":1,"id":"same","function":{"name":"list_files","arguments":"{}"}}
            ]),
            ModelErrorReason::DuplicateToolCallId,
        ),
    ] {
        let body = sse(
            json!({"choices":[{"index":0,"delta":{"tool_calls":calls},"finish_reason":"tool_calls"}]}),
        ) + "data: [DONE]\n\n";
        let (url, worker) = mock(body, 200);
        let error = model(url, ModelAuth::None)
            .sample(request())
            .await
            .unwrap_err();
        let (kind, actual_reason, _) = error.into_parts();
        assert_eq!(kind, ModelErrorKind::InvalidResponse);
        assert_eq!(actual_reason, Some(reason));
        worker.join().unwrap();
    }
}

// The terminal is withheld until the observer has seen a snapshot.
pub(crate) fn gated_sse(
    prefix: String,
    suffix: String,
) -> (String, std::sync::mpsc::Sender<()>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (release, wait) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut buf = [0; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&buf[..n]);
            if let Some(pos) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..pos]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= pos + 4 + length {
                    break;
                }
            }
        }
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",prefix.len()+suffix.len(),prefix).unwrap();
        stream.flush().unwrap();
        wait.recv_timeout(Duration::from_secs(5))
            .expect("preview must arrive before terminal");
        stream.write_all(suffix.as_bytes()).unwrap();
    });
    (format!("http://{addr}/custom/v1"), release, worker)
}
pub(crate) struct Capture {
    pub updates: Vec<crate::ModelContentUpdate>,
    pub release: Option<std::sync::mpsc::Sender<()>>,
}
impl crate::ModelContentObserver for Capture {
    fn observe(&mut self, update: crate::ModelContentUpdate) {
        if (matches!(&update,crate::ModelContentUpdate::Snapshot(text) if !text.is_empty())
            || matches!(&update,crate::ModelContentUpdate::ProcessSnapshot(messages) if !messages.is_empty()))
            && let Some(release) = self.release.take()
        {
            release.send(()).unwrap();
        }
        self.updates.push(update);
    }
}

#[tokio::test]
async fn chat_preview_arrives_before_terminal_and_tools_withdraw_it() {
    use crate::ModelContentUpdate::*;
    for tools in [false, true] {
        let prefix = sse(json!({"choices":[{"index":0,"delta":{"content":"hello"}}]}));
        let suffix = if tools {
            sse(
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call","type":"function","function":{"name":"read_file","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}),
            )
        } else {
            sse(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))
        } + "data: [DONE]\n\n";
        let (url, release, worker) = gated_sse(prefix, suffix);
        let mut observer = Capture {
            updates: vec![],
            release: Some(release),
        };
        let request = if tools {
            ModelRequest::new(
                "system".into(),
                vec![HistoryEntry::UserMessage("hello".into())],
                vec![crate::ToolSpec::new(
                    "read_file",
                    "Read file",
                    json!({"type":"object"}),
                )],
            )
        } else {
            request()
        };
        let result = model(url, ModelAuth::None)
            .sample_observed(request, &mut observer)
            .await
            .unwrap();
        worker.join().unwrap();
        assert_eq!(observer.updates[0], Snapshot("hello".into()));
        if tools {
            assert_eq!(observer.updates.last(), Some(&Withdrawn));
            assert!(matches!(
                result.response.into_assistant_parts().0,
                ModelResponse::ToolCalls(_)
            ));
        } else {
            assert_eq!(observer.updates.len(), 1);
        }
    }
}
