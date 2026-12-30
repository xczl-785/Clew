use super::*;
use serde_json::json;

fn response(structured: serde_json::Value) -> CallToolResult {
    serde_json::from_value(json!({
        "isError": false,
        "content": [{"type":"text", "text":"not an authoritative replacement for structuredContent"}],
        "structuredContent": structured
    })).unwrap()
}

#[test]
fn maps_actual_search_shape_and_limits_sources_in_original_order() {
    let result = map_search(response(json!({
        "search_id":"search_test", "session_id":"session_test",
        "results": (0..10).map(|i| json!({"url":format!("https://example.com/{i}"),"title":format!("Page {i}"),"publish_date":"2026-11-04","excerpts":["first paragraph", "second paragraph"]})).collect::<Vec<_>>(),
        "warnings":[{"type":"warning","message":"Results may be cached","detail":null}]
    }))).unwrap();
    assert_eq!(result.sources.len(), 8);
    assert_eq!(result.sources[0].url, "https://example.com/0");
    assert_eq!(result.sources[7].url, "https://example.com/7");
    assert_eq!(
        result.sources[0].snippet.as_deref(),
        Some("first paragraph\n\nsecond paragraph")
    );
    assert_eq!(
        result.sources[0].published_at.as_deref(),
        Some("2026-11-04")
    );
    assert_eq!(result.sources[0].acquired_at, None);
    assert_eq!(result.warnings, ["Results may be cached"]);
}

#[test]
fn maps_full_content_with_acquisition_date_without_claiming_completeness() {
    let result = map_fetch(response(json!({
        "extract_id":"extract_test", "session_id":"session_test",
        "results":[{"url":"https://example.com/docs","title":"Docs","excerpts":["short"],"full_content":"start\nlong body\nend","acquired_at":"2026-11-04T00:00:00Z"}],
        "errors":[], "warnings":[{"message":"Source content may be cached"}]
    }))).unwrap();
    assert_eq!(result.text, "start\nlong body\nend");
    assert_eq!(result.warnings, ["Source content may be cached"]);
    assert_eq!(result.acquired_at.as_deref(), Some("2026-11-04T00:00:00Z"));
    assert_eq!(
        result.completeness,
        super::super::SourceCompleteness::Unknown
    );
}

#[test]
fn url_failure_is_not_hidden_by_successful_mcp_envelope() {
    let result = map_fetch(response(json!({
        "extract_id":"extract_test", "session_id":"session_test", "results":[],
        "errors":[{"url":"https://example.com/missing","error_type":"http_error","http_status_code":404,"content":"private upstream diagnostic"}],
        "warnings":null
    }))).unwrap_err();
    assert_eq!(result.code, "WebNotFound");
    assert!(!result.message.contains("private upstream diagnostic"));
}

#[test]
fn excerpts_never_substitute_for_missing_full_content() {
    let result = map_fetch(response(json!({
        "results":[{"url":"https://example.com","excerpts":["only an excerpt"],"full_content":null}], "errors":[], "warnings":null
    }))).unwrap_err();
    assert_eq!(result.code, "WebContentUnavailable");
}

#[test]
fn absent_structured_content_does_not_fall_back_to_text() {
    let result: CallToolResult = serde_json::from_value(
        json!({"isError":false,"content":[{"type":"text","text":"{\"results\":[]}"}]}),
    )
    .unwrap();
    assert_eq!(map_search(result).unwrap_err().code, "WebInvalidResponse");
}

#[test]
fn streamed_body_is_rejected_before_forwarding_the_chunk_crossing_the_limit() {
    futures::executor::block_on(async {
        let failure = Arc::new(AtomicU16::new(0));
        let chunks = futures::stream::iter([
            Ok::<_, std::io::Error>(vec![b'a'; 4]),
            Ok(vec![b'b'; 5]),
            Ok(vec![b'c'; 1]),
        ]);
        let result = bounded_chunks(chunks, 8, failure.clone())
            .collect::<Vec<_>>()
            .await;
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].as_ref().unwrap(), b"aaaa");
        assert!(matches!(result[1], Err(TransportFailure::TooLarge)));
        assert_eq!(failure.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn sse_response_limit_counts_multiple_individually_small_events() {
    futures::executor::block_on(async {
        let chunks = futures::stream::iter([
            Ok::<_, std::io::Error>(b"data:a\n\n".to_vec()),
            Ok(b"data:b\n\n".to_vec()),
        ]);
        let result = bounded_chunks(chunks, 12, Arc::new(AtomicU16::new(0)))
            .collect::<Vec<_>>()
            .await;
        assert_eq!(result.len(), 2);
        assert!(matches!(result[1], Err(TransportFailure::TooLarge)));
    });
}

fn local_response(content_type: &str, body: &str) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    // No Content-Length: exercise actual bytes rather than trusting a declaration.
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n{body}"
    );
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let count = socket.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
            if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                let header = String::from_utf8_lossy(&request[..end]);
                let length: usize = header
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|value| value.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if request.len() >= end + 4 + length {
                    break;
                }
            }
        }
        let _ = socket.write_all(response.as_bytes());
    });
    (url, worker)
}

fn http(limit: usize) -> BoundedHttp {
    BoundedHttp {
        client: reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .into(),
        failure: Arc::new(AtomicU16::new(0)),
        limit,
    }
}

fn list_message() -> ClientJsonRpcMessage {
    serde_json::from_value(json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}))
        .unwrap()
}

#[tokio::test]
async fn json_transport_rejects_unannounced_oversize_before_json_parsing() {
    let (url, server) = local_response("application/json", &"x".repeat(65));
    let http = http(64);
    let result = http
        .post_message(url.into(), list_message(), None, None, Headers::new())
        .await;
    assert!(matches!(
        result,
        Err(StreamableHttpError::Client(TransportFailure::TooLarge))
    ));
    assert_eq!(http.public_error().code, "WebResponseTooLarge");
    server.join().unwrap();
}

#[tokio::test]
async fn json_transport_accepts_valid_sdk_response_within_budget() {
    let (url, server) = local_response(
        "application/json",
        r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#,
    );
    let result = http(256)
        .post_message(url.into(), list_message(), None, None, Headers::new())
        .await
        .unwrap();
    assert!(matches!(result, StreamableHttpPostResponse::Json(_, None)));
    server.join().unwrap();
}

#[tokio::test]
async fn sse_transport_enforces_raw_response_budget_before_sse_parsing() {
    let (url, server) = local_response(
        "text/event-stream",
        &format!("data: {}\n\n", "x".repeat(65)),
    );
    let http = http(64);
    let result = http
        .post_message(url.into(), list_message(), None, None, Headers::new())
        .await
        .unwrap();
    let StreamableHttpPostResponse::Sse(mut stream, _) = result else {
        panic!("expected SSE");
    };
    assert!(stream.next().await.unwrap().is_err());
    assert_eq!(http.public_error().code, "WebResponseTooLarge");
    server.join().unwrap();
}

#[test]
fn cancellation_before_start_does_not_open_a_connection() {
    let cancellation = TurnCancellation::new();
    cancellation.cancel();
    assert_eq!(
        ParallelClient::new()
            .search("official docs", &cancellation)
            .unwrap_err()
            .code,
        "WebCancelled"
    );
}

#[test]
fn public_errors_never_copy_remote_diagnostics() {
    let result: CallToolResult = serde_json::from_value(
        json!({"isError":true,"content":[{"type":"text","text":"secret upstream diagnostic"}]}),
    )
    .unwrap();
    let error = map_search(result).unwrap_err();
    assert_eq!(error.code, "WebServiceFailed");
    assert!(!error.message.contains("secret"));
}

fn stalled_initialization(
    cancellation: Option<TurnCancellation>,
) -> (String, std::thread::JoinHandle<bool>) {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut bytes = [0; 4096];
        assert!(socket.read(&mut bytes).unwrap() > 0);
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
        }
        // An owned runtime must not leave the transport holding this connection.
        loop {
            match socket.read(&mut bytes) {
                Ok(0) => return true,
                Ok(_) => continue,
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => return true,
                Err(_) => return false,
            }
        }
    });
    (url, worker)
}

#[test]
fn cancellation_interrupts_in_flight_sdk_initialization_and_releases_the_connection() {
    let cancellation = TurnCancellation::new();
    let (url, server) = stalled_initialization(Some(cancellation.clone()));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = runtime.block_on(run_call(
        http(1024),
        &url,
        "web_search",
        json!({"objective":"docs","search_queries":["docs"]}),
        &cancellation,
        Duration::from_secs(1),
    ));
    drop(runtime);
    assert_eq!(result.unwrap_err().code, "WebCancelled");
    assert!(server.join().unwrap());
}

#[test]
fn sdk_initialization_deadline_releases_the_connection() {
    let (url, server) = stalled_initialization(None);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = runtime.block_on(run_call(
        http(1024),
        &url,
        "web_search",
        json!({"objective":"docs","search_queries":["docs"]}),
        &TurnCancellation::new(),
        Duration::from_millis(50),
    ));
    drop(runtime);
    assert_eq!(result.unwrap_err().code, "WebTimeout");
    assert!(server.join().unwrap());
}
