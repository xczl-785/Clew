use super::*;
fn config() -> GeminiModelConfig {
    GeminiModelConfig {
        route: GeminiRoute::Developer,
        model_name: "gemini-2.5-flash".into(),
        max_output_tokens: 8192,
        connect_timeout: Duration::from_secs(1),
        read_timeout: Duration::from_secs(2),
        replay_scope: "a".repeat(64),
        thinking: None,
        image_input: Some(super::super::ImageInputFormats {
            png: true,
            jpeg: true,
        }),
    }
}
fn event(parts: Value, finish: Option<&str>) -> Value {
    let mut candidate = json!({"index":0,"content":{"role":"model","parts":parts}});
    if let Some(finish) = finish {
        candidate["finishReason"] = json!(finish);
    }
    json!({"candidates":[candidate]})
}
#[test]
fn google_request_is_native_stateless_and_preserves_schema() {
    let tool = crate::tools::ToolSpec::new(
        "read_file",
        "Read source",
        json!({"type":"object","properties":{"path":{"type":"string"}},"additionalProperties":false}),
    );
    let request = ModelRequest::new(
        "rules".into(),
        vec![HistoryEntry::UserMessage("inspect".into())],
        vec![tool],
    );
    let body = config().request_body(&request).unwrap();
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "rules");
    assert_eq!(
        body["contents"][0],
        json!({"role":"user","parts":[{"text":"inspect"}]})
    );
    assert_eq!(
        body["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"]["additionalProperties"],
        false
    );
    for absent in [
        "messages",
        "input",
        "store",
        "previous_response_id",
        "thinkingConfig",
    ] {
        assert!(body.get(absent).is_none());
    }
    assert!(body["generationConfig"].get("thinkingConfig").is_none());
}

#[test]
fn gemini_user_images_encode_inline_pixels_and_use_pixel_budget() {
    use crate::user_image::PreparedUserImage;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::collections::HashMap;
    let mut bytes = Vec::new();
    png::Encoder::new(&mut bytes, 1, 1)
        .write_header()
        .unwrap()
        .write_image_data(&[17])
        .unwrap();
    let image = PreparedUserImage::prepare(&bytes).unwrap();
    let entry = HistoryEntry::UserMessageWithImages {
        content: "inspect".into(),
        attachments: vec![image.reference().clone()],
    };
    let request = ModelRequest::new("rules".into(), vec![entry.clone(), entry], vec![])
        .with_user_images(HashMap::from([(1, vec![image.clone()])]));
    let cfg = config();
    let body = cfg.request_body(&request).unwrap();
    assert_eq!(
        body["contents"][1]["parts"][1],
        json!({"inlineData":{"mimeType":image.reference().mime,"data":STANDARD.encode(image.bytes())}})
    );
    assert!(
        body["contents"][0]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("pixels are not included")
    );
    let plain = request.clone().with_user_images(HashMap::new());
    assert_eq!(
        cfg.estimate_request_tokens(&request).unwrap()
            - cfg.estimate_request_tokens(&plain).unwrap(),
        8192
    );
}

#[test]
fn google_thinking_config_serializes_frozen_controls_without_rewriting_budget() {
    let request = ModelRequest::new(
        "rules".into(),
        vec![HistoryEntry::UserMessage("inspect".into())],
        Vec::new(),
    );
    let mut level_cfg = config();
    level_cfg.thinking = Some(GeminiThinkingConfig::Level("ultra-fast_v2".into()));
    let body = level_cfg.request_body(&request).unwrap();
    assert_eq!(
        body["generationConfig"]["thinkingConfig"],
        json!({"thinkingLevel": "ultra-fast_v2", "includeThoughts": true})
    );

    let mut off_cfg = config();
    off_cfg.thinking = Some(GeminiThinkingConfig::Budget {
        tokens: 0,
        include_thoughts: false,
    });
    let off_body = off_cfg.request_body(&request).unwrap();
    assert_eq!(
        off_body["generationConfig"]["thinkingConfig"],
        json!({"thinkingBudget": 0, "includeThoughts": false})
    );

    let mut oversize = config();
    oversize.max_output_tokens = 4096;
    oversize.thinking = Some(GeminiThinkingConfig::Budget {
        tokens: 99_999,
        include_thoughts: true,
    });
    assert!(oversize.request_body(&request).is_err());
    let mut not_an_enum = config();
    not_an_enum.thinking = Some(GeminiThinkingConfig::Level("bad level".into()));
    assert!(not_an_enum.request_body(&request).is_err());

    let mut low_cfg = config();
    low_cfg.thinking = Some(GeminiThinkingConfig::Budget {
        tokens: 100,
        include_thoughts: true,
    });
    let low_body = low_cfg.request_body(&request).unwrap();
    assert_eq!(
        low_body["generationConfig"]["thinkingConfig"],
        json!({"thinkingBudget": 100, "includeThoughts": true})
    );
}
#[test]
fn signed_parts_and_same_named_calls_are_exact_and_batch_local() {
    let parts = json!([
        {"text":"private thought", "thought":true},
        {"text":"checking"},
        {"functionCall":{"name":"read_file","args":{"path":"A"}},"thoughtSignature":"opaqueA"},
        {"functionCall":{"id":"realGoogleId","name":"read_file","args":{"path":"B"}},"thoughtSignature":"opaqueB"}
    ]);
    let mut reply = StreamReply::default();
    reply.push(event(parts.clone(), Some("STOP"))).unwrap();
    let (response, _) = reply.finish(&config().replay_scope).unwrap().into_parts();
    let (response, state) = response.into_assistant_parts();
    let ModelResponse::ToolCalls(batch) = response else {
        panic!("expected tools")
    };
    assert_eq!(batch.intents().len(), 2);
    assert_eq!(
        batch.intents()[0].provider_call_id().as_str(),
        "gemini_part_2"
    );
    assert_eq!(
        batch.intents()[1].provider_call_id().as_str(),
        "gemini_part_3"
    );
    assert_eq!(state.gemini.unwrap().parts(), parts.as_array().unwrap());
}
#[test]
fn usage_snapshots_are_not_summed_and_thoughts_not_visible() {
    let mut reply = StreamReply::default();
    let mut first = event(
        json!([{"text":"hidden", "thought":true}, {"text":"a"}]),
        None,
    );
    first["usageMetadata"] =
        json!({"promptTokenCount":10,"candidatesTokenCount":1,"thoughtsTokenCount":3});
    reply.push(first).unwrap();
    let mut last = event(
        json!([{"text":"b", "thoughtSignature":"exact"}]),
        Some("STOP"),
    );
    last["usageMetadata"] = json!({"promptTokenCount":10,"cachedContentTokenCount":4,"candidatesTokenCount":2,"thoughtsTokenCount":3});
    reply.push(last).unwrap();
    let (response, usage) = reply.finish(&config().replay_scope).unwrap().into_parts();
    assert_eq!(
        response.into_assistant_parts().0,
        ModelResponse::FinalText("ab".into())
    );
    assert_eq!(usage, Some(TokenUsage::with_cached(10, Some(4), 5)));
}
#[test]
fn incomplete_blocked_or_bad_parts_never_return_partial_tools() {
    for finish in [
        None,
        Some("MAX_TOKENS"),
        Some("SAFETY"),
        Some("CONTINUATION"),
        Some("MALFORMED_FUNCTION_CALL"),
    ] {
        let mut reply = StreamReply::default();
        let result = reply.push(event(
            json!([{"functionCall":{"name":"read_file","args":{}}}]),
            finish,
        ));
        assert!(
            result.is_err() || reply.finish(&config().replay_scope).is_err(),
            "{finish:?}"
        );
    }
    for parts in [
        json!([{"inlineData":{"mimeType":"image/png","data":"x"}}]),
        json!([{"functionCall":{"name":"x","args":[]}}]),
        json!([{"functionCall":{"id":"same","name":"x","args":{}}},{"functionCall":{"id":"same","name":"x","args":{}}}]),
    ] {
        let mut reply = StreamReply::default();
        let result = reply.push(event(parts, Some("STOP")));
        assert!(result.is_err() || reply.finish(&config().replay_scope).is_err());
    }
}
#[test]
fn routes_reject_url_escape_and_use_global_vertex_host() {
    assert_eq!(
        config().endpoint().unwrap(),
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
    );
    let mut c = config();
    c.route = GeminiRoute::Vertex {
        project: "project-1".into(),
        location: "global".into(),
    };
    assert_eq!(
        c.endpoint().unwrap(),
        "https://aiplatform.googleapis.com/v1beta1/projects/project-1/locations/global/publishers/google/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
    );
    for name in [
        "../private",
        "https://foreign.test/x",
        "model?key=x",
        "model#x",
        "model/x",
    ] {
        c.model_name = name.into();
        assert!(c.validate().is_err());
    }
}

fn request() -> ModelRequest {
    ModelRequest::new(
        "fixture rules".into(),
        vec![HistoryEntry::UserMessage("Inspect this fixture".into())],
        vec![],
    )
}
fn sse(events: Vec<Value>) -> String {
    events
        .into_iter()
        .map(|e| format!("data: {e}\n\n"))
        .collect()
}
async fn read_request(stream: &mut tokio::net::TcpStream) -> (String, Value) {
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    let header_end = loop {
        let mut buf = [0u8; 1024];
        let n = stream.read(&mut buf).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n]);
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8(bytes[..header_end].to_vec()).unwrap();
    let size = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|v| v.trim().parse::<usize>().unwrap())
        })
        .unwrap();
    while bytes.len() < header_end + size {
        let mut buf = [0u8; 1024];
        let n = stream.read(&mut buf).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n]);
    }
    (
        head,
        serde_json::from_slice(&bytes[header_end..header_end + size]).unwrap(),
    )
}
async fn fixture(
    replies: Vec<(u16, String, String)>,
) -> (String, tokio::task::JoinHandle<Vec<(String, Value)>>) {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/generate", listener.local_addr().unwrap());
    let worker = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, headers, body) in replies {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
                .await
                .unwrap()
                .unwrap();
            requests.push(read_request(&mut stream).await);
            let reply = format!(
                "HTTP/1.1 {status} fixture\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
                body.len()
            );
            // Deliberately split UTF-8/JSON/SSE boundaries, not just whole events.
            for chunk in reply.as_bytes().chunks(7) {
                stream.write_all(chunk).await.unwrap();
            }
        }
        requests
    });
    (endpoint, worker)
}

fn accept_tools(response: ModelResponse, history: &mut Vec<HistoryEntry>) {
    use crate::history::{CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput};
    let (reply, state) = response.into_assistant_parts();
    let ModelResponse::ToolCalls(batch) = reply else {
        panic!("tools")
    };
    // Exercise a durable round trip of the opaque ordered state.
    let bytes = serde_json::to_vec(&state).unwrap();
    let state = serde_json::from_slice(&bytes).unwrap();
    let calls = batch
        .intents()
        .iter()
        .enumerate()
        .map(|(i, call)| {
            FunctionCall::new(
                CallId::new(i as u64 + 1),
                call.provider_call_id().clone(),
                call.tool_name(),
                call.arguments(),
            )
        })
        .collect::<Vec<_>>();
    history.push(HistoryEntry::FunctionCallBatch(
        FunctionCallBatch::new(calls).with_state(state),
    ));
    history.push(HistoryEntry::FunctionCallOutput(
        FunctionCallOutput::failure(CallId::new(2), "B rejected"),
    ));
    history.push(HistoryEntry::FunctionCallOutput(
        FunctionCallOutput::success(CallId::new(1), "A contents"),
    ));
}

#[tokio::test]
async fn real_http_two_step_preserves_native_parts_and_correlates_outputs_in_call_order() {
    let parts = json!([
        {"text":"看一下"},
        {"functionCall":{"name":"read_file","args":{"path":"A"}},"thoughtSignature":"opaqueA"},
        {"functionCall":{"id":"vendorId","name":"read_file","args":{"path":"B"}},"thoughtSignature":"opaqueB"}
    ]);
    let (endpoint, worker) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![event(parts.clone(), Some("STOP"))]),
        ),
        (
            200,
            String::new(),
            sse(vec![event(
                json!([{"text":"finished","thoughtSignature":"finalExact"}]),
                Some("STOP"),
            )]),
        ),
    ])
    .await;
    let mut model = GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint);
    let first = model.sample(request()).await.unwrap();
    let mut history = request().history().to_vec();
    accept_tools(first, &mut history);
    let mut restored_model = GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(model.endpoint.clone());
    let final_reply = restored_model
        .sample(ModelRequest::new(
            "fixture rules".into(),
            history.clone(),
            vec![],
        ))
        .await
        .unwrap();
    assert_eq!(
        final_reply.into_assistant_parts().0,
        ModelResponse::FinalText("finished".into())
    );
    let requests = worker.await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0]
            .0
            .to_lowercase()
            .contains("x-goog-api-key: synthetic-key")
    );
    assert!(!requests[0].0.to_lowercase().contains("authorization:"));
    assert_eq!(requests[1].1["contents"][1]["parts"], parts);
    let output = &requests[1].1["contents"][2]["parts"];
    assert_eq!(
        output[0],
        json!({"functionResponse":{"name":"read_file","response":{"output":"A contents"}}})
    );
    assert_eq!(
        output[1],
        json!({"functionResponse":{"name":"read_file","id":"vendorId","response":{"error":"[Host tool result: status=error, execution=unknown; check target or receipt before retrying]\nB rejected"}}})
    );
    assert!(!requests[1].1.to_string().contains("gemini_part_"));
    let mut different = config();
    different.replay_scope = "b".repeat(64);
    let portable = different
        .request_body(&ModelRequest::new("rules".into(), history, vec![]))
        .unwrap();
    assert!(!portable.to_string().contains("thoughtSignature"));
    assert!(!portable.to_string().contains("functionCall"));
    assert!(
        portable.to_string().contains("A contents") && portable.to_string().contains("B rejected")
    );
}

fn tool_png() -> crate::mcp::image::VerifiedMcpImage {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut bytes = Vec::new();
    png::Encoder::new(&mut bytes, 1, 1)
        .write_header()
        .unwrap()
        .write_image_data(&[137])
        .unwrap();
    crate::mcp::image::VerifiedMcpImage::from_mcp("image/png", &STANDARD.encode(bytes)).unwrap()
}

#[tokio::test]
async fn same_scope_gemini_tool_result_carries_only_verified_successful_png_through_http() {
    use crate::CallId;
    use std::collections::HashMap;
    let mut cfg = config();
    cfg.model_name = "gemini-3.8-flash".into();
    // User-attachment overrides are a different capability.
    cfg.image_input = None;
    let parts = json!([
        {"functionCall":{"id":"exact-a","name":"read_file","args":{"path":"A"}},"thoughtSignature":"opaqueA"},
        {"functionCall":{"id":"exact-b","name":"read_file","args":{"path":"B"}},"thoughtSignature":"opaqueB"}
    ]);
    let (endpoint, worker) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![event(parts.clone(), Some("STOP"))]),
        ),
        (
            200,
            String::new(),
            sse(vec![event(json!([{"text":"finished"}]), Some("STOP"))]),
        ),
    ])
    .await;
    let mut model = GeminiModel::developer(cfg.clone(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint);
    assert!(model.supports_tool_images());
    assert!(!model.supports_user_images());
    let mut history = request().history().to_vec();
    accept_tools(model.sample(request()).await.unwrap(), &mut history);
    let plain = ModelRequest::new("fixture rules".into(), history, vec![]);
    let image = tool_png();
    let with_image = plain.clone().with_mcp_images(HashMap::from([
        (CallId::new(1), vec![image.clone()]),
        (CallId::new(2), vec![image.clone()]),
        (CallId::new(999), vec![image.clone()]),
    ]));
    let body = cfg
        .request_body(&with_image)
        .expect("qualified Gemini native tool image");
    let delta = cfg.estimate_request_tokens(&with_image).unwrap()
        - cfg.estimate_request_tokens(&plain).unwrap();
    assert!(
        (8192..8448).contains(&delta),
        "reserve only for the actual image: {delta}"
    );
    let expected_blob = json!({"inlineData":{
        "mimeType":"image/png",
        "data":image.data_url().strip_prefix("data:image/png;base64,").unwrap(),
        "displayName":"image-1.png"
    }});
    let output = &body["contents"][2]["parts"];
    assert_eq!(body["contents"][1]["parts"], parts);
    assert_eq!(output[0]["functionResponse"]["name"], "read_file");
    assert_eq!(output[0]["functionResponse"]["id"], "exact-a");
    assert_eq!(
        output[0]["functionResponse"]["response"]["output"],
        "A contents"
    );
    assert_eq!(
        output[0]["functionResponse"]["parts"],
        json!([expected_blob])
    );
    assert_eq!(
        output[0]["functionResponse"]["response"]["images"],
        json!([{"$ref": "image-1.png"}])
    );
    assert!(with_image.encoded_size_bytes() > plain.encoded_size_bytes());

    assert_eq!(
        output[1],
        json!({"functionResponse":{"name":"read_file","id":"exact-b","response":{"error":"[Host tool result: status=error, execution=unknown; check target or receipt before retrying]\nB rejected"}}})
    );
    assert_eq!(
        body["contents"].as_array().unwrap().len(),
        cfg.request_body(&plain).unwrap()["contents"]
            .as_array()
            .unwrap()
            .len()
    );
    model.sample(with_image.clone()).await.unwrap();
    let requests = worker.await.unwrap();
    assert_eq!(requests[1].1, body);
    for route in [
        GeminiRoute::VertexApiKey,
        GeminiRoute::Vertex {
            project: "test-project".into(),
            location: "global".into(),
        },
    ] {
        let mut vertex = cfg.clone();
        vertex.route = route;
        assert_eq!(vertex.request_body(&with_image).unwrap(), body);
    }
    let mut other_scope = cfg.clone();
    other_scope.replay_scope = "b".repeat(64);
    let foreign = other_scope.request_body(&with_image).unwrap();
    assert!(!foreign.to_string().contains("inlineData"));
    assert!(!foreign.to_string().contains("thoughtSignature"));
    assert_eq!(
        other_scope.estimate_request_tokens(&with_image),
        other_scope.estimate_request_tokens(&plain)
    );
    assert!(
        !cfg.request_body(&plain)
            .unwrap()
            .to_string()
            .contains("inlineData")
    );
    for name in [
        "gemini-2.5-flash",
        "gemini-3.5-non-catalog",
        "gemini-pro-latest",
    ] {
        let mut unknown = config();
        unknown.model_name = name.into();
        assert!(unknown.supports_user_images());
        assert!(unknown.request_body(&with_image).is_err(), "{name}");
    }
}

#[tokio::test]
async fn eof_with_unterminated_event_after_stop_is_not_accepted() {
    let body = format!(
        "{}data: {{\"candidates\":[]}}\n",
        sse(vec![event(json!([{"text":"finished"}]), Some("STOP"))])
    );
    let (endpoint, worker) = fixture(vec![(200, String::new(), body)]).await;
    let mut model = GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint);
    assert!(model.sample(request()).await.is_err());
    worker.await.unwrap();
}

#[tokio::test]
async fn redirect_is_not_followed_and_google_errors_do_not_leak_raw_body() {
    let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (endpoint, worker) = fixture(vec![(
        307,
        format!(
            "Location: http://{}/private\r\n",
            target.local_addr().unwrap()
        ),
        "PRIVATE upstream secret".into(),
    )])
    .await;
    let mut model = GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint);
    let error = model.sample(request()).await.unwrap_err();
    assert!(!format!("{error:?}").contains("PRIVATE"));
    worker.await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(30), target.accept())
            .await
            .is_err()
    );
    for (status, reason, expected) in [
        (403, "SERVICE_DISABLED", GeminiFailureReason::ApiDisabled),
        (
            403,
            "BILLING_DISABLED",
            GeminiFailureReason::ProjectOrBilling,
        ),
        (
            403,
            "IAM_PERMISSION_DENIED",
            GeminiFailureReason::CredentialPermission,
        ),
        (403, "PRIVATE-unknown", GeminiFailureReason::Unknown),
        (401, "", GeminiFailureReason::InvalidCredential),
        (429, "", GeminiFailureReason::RateLimited),
    ] {
        let body=json!({"error":{"message":"PRIVATE raw credential data","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":reason,"metadata":{"secret":"PRIVATE"}}]}}).to_string();
        let error = gemini_request_error(status, body.as_bytes());
        assert_eq!(
            error.facts(),
            Some(super::super::ModelFailureFacts::Gemini {
                status: Some(status),
                reason: expected
            })
        );
        assert!(!format!("{error:?}").contains("PRIVATE"));
    }
}

#[derive(Default)]
struct Observer(Vec<ModelContentUpdate>);
impl ModelContentObserver for Observer {
    fn observe(&mut self, update: ModelContentUpdate) {
        self.0.push(update)
    }
}
#[tokio::test]
async fn cancel_drops_http_stream_without_executing_partial_call_or_retrying() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/generate", listener.local_addr().unwrap());
    let worker = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_request(&mut stream).await;
        let body = sse(vec![
            event(json!([{"text":"candidate"}]), None),
            event(
                json!([{"functionCall":{"name":"read_file","args":{}}}]),
                None,
            ),
        ]);
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n",body.len()).as_bytes()).await.unwrap();
        let mut buf = [0u8; 1];
        let ended = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf))
            .await
            .unwrap();
        assert!(
            matches!(ended, Ok(0) | Err(_)),
            "cancel must drop incomplete HTTP body"
        );
    });
    let mut model = GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint);
    let mut observer = Observer::default();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            model.sample_observed(request(), &mut observer)
        )
        .await
        .is_err()
    );
    assert!(
        observer
            .0
            .contains(&ModelContentUpdate::Snapshot("candidate".into()))
    );
    assert!(observer.0.contains(&ModelContentUpdate::Withdrawn));
    worker.await.unwrap();
}

#[test]
fn documented_optional_role_and_unspecified_nonterminal_do_not_invent_finish() {
    let mut reply = StreamReply::default();
    reply.push(json!({"candidates":[{"content":{"parts":[{"text":"a"}]},"finishReason":"FINISH_REASON_UNSPECIFIED"}]})).unwrap();
    reply.push(json!({"candidates":[{"content":{"parts":[{"text":"","thoughtSignature":"tailSignature"}]},"finishReason":"STOP"}]})).unwrap();
    let (response, _) = reply.finish(&config().replay_scope).unwrap().into_parts();
    let (response, state) = response.into_assistant_parts();
    assert_eq!(response, ModelResponse::FinalText("a".into()));
    assert_eq!(
        state.gemini.unwrap().parts()[1],
        json!({"text":"","thoughtSignature":"tailSignature"})
    );
    let mut still_running = StreamReply::default();
    still_running.push(json!({"candidates":[{"content":{"parts":[{"text":"a"}]},"finishReason":"FINISH_REASON_UNSPECIFIED"}]})).unwrap();
    assert!(still_running.finish(&config().replay_scope).is_err());
}

struct VertexHeaders;
impl GeminiHeaders for VertexHeaders {
    fn headers(&self) -> BoxFuture<'_, Result<HeaderMap, ModelError>> {
        Box::pin(async {
            let mut h = HeaderMap::new();
            h.insert(
                "authorization",
                HeaderValue::from_static("Bearer synthetic-adc"),
            );
            h.insert(
                "x-goog-user-project",
                HeaderValue::from_static("quota-not-resource"),
            );
            Ok(h)
        })
    }
}
#[tokio::test]
async fn vertex_uses_same_native_codec_and_retains_full_adc_headers() {
    let (endpoint, worker) = fixture(vec![(
        200,
        String::new(),
        sse(vec![event(
            json!([{"text":"Vertex fixture"}]),
            Some("STOP"),
        )]),
    )])
    .await;
    let mut cfg = config();
    cfg.route = GeminiRoute::Vertex {
        project: "resource-project".into(),
        location: "us-central1".into(),
    };
    assert!(cfg.endpoint().unwrap().starts_with("https://us-central1-aiplatform.googleapis.com/v1beta1/projects/resource-project/locations/us-central1/"));
    assert!(GeminiModel::developer(cfg.clone(), "not-vertex-auth").is_err());
    let mut model = GeminiModel::new(cfg, Arc::new(VertexHeaders))
        .unwrap()
        .with_test_endpoint(endpoint);
    assert_eq!(
        model
            .sample(request())
            .await
            .unwrap()
            .into_assistant_parts()
            .0,
        ModelResponse::FinalText("Vertex fixture".into())
    );
    let requests = worker.await.unwrap();
    let head = requests[0].0.to_lowercase();
    assert!(head.contains("authorization: bearer synthetic-adc"));
    assert!(head.contains("x-goog-user-project: quota-not-resource"));
    assert!(!head.contains("x-goog-api-key"));
    assert_eq!(
        requests[0].1["contents"][0]["parts"][0]["text"],
        "Inspect this fixture"
    );
}

#[test]
fn changed_scope_does_not_upload_foreign_private_reasoning() {
    let state = crate::history::AssistantState {
        reasoning: Some(crate::history::ReasoningState {
            content: "PRIVATE reasoning".into(),
            dialect: crate::history::ReasoningDialect::Deepseek,
        }),
        ..Default::default()
    };
    let history = vec![
        HistoryEntry::UserMessage("question".into()),
        HistoryEntry::AssistantMessageWithState {
            content: "public answer".into(),
            state,
        },
    ];
    let body = config()
        .request_body(&ModelRequest::new("rules".into(), history, vec![]))
        .unwrap();
    assert!(!body.to_string().contains("PRIVATE"));
    assert!(body.to_string().contains("public answer"));
}

#[test]
fn distinct_tool_use_prompt_is_input_not_cache_or_output() {
    let usage=parse_usage(&json!({"promptTokenCount":100,"cachedContentTokenCount":40,"toolUsePromptTokenCount":7,"candidatesTokenCount":11,"thoughtsTokenCount":5,"totalTokenCount":123})).unwrap();
    assert_eq!(usage.input_tokens(), 107);
    assert_eq!(usage.cached_input_tokens(), Some(40));
    assert_eq!(usage.output_tokens(), 16);
}

#[tokio::test]
async fn real_agent_runs_one_declared_tool_then_reads_second_native_http_reply() {
    use crate::tools::{ToolExecutor, ToolJob, ToolResult, ToolSpec};
    use crate::{Agent, AgentLimits, SessionIdentity};
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct FixtureTool(Arc<AtomicUsize>);
    impl ToolExecutor for FixtureTool {
        fn specifications(&self) -> Vec<ToolSpec> {
            vec![ToolSpec::new(
                "inspect_fixture",
                "Inspect harmless fixture",
                json!({"type":"object","properties":{},"additionalProperties":false}),
            )]
        }
        fn prepare(&mut self, name: &str, args: &str) -> ToolJob {
            assert_eq!(name, "inspect_fixture");
            assert_eq!(args, "{}");
            let count = self.0.clone();
            Box::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                ToolResult::success("fixture verified once")
            })
        }
    }
    let parts = json!([{"text":"I will inspect the fixture."},{"functionCall":{"id":"native-inspect","name":"inspect_fixture","args":{}},"thoughtSignature":"signed-fixture"}]);
    let (endpoint, worker) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![event(parts.clone(), Some("STOP"))]),
        ),
        (
            200,
            String::new(),
            sse(vec![event(
                json!([{"text":"The fixture was verified."}]),
                Some("STOP"),
            )]),
        ),
    ])
    .await;
    let model = GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint);
    let count = Arc::new(AtomicUsize::new(0));
    let mut agent = Agent::with_tool_executor(
        model,
        FixtureTool(count.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("gemini-fixture-thread", "gemini-fixture-session").unwrap(),
    );
    assert_eq!(
        agent
            .run_turn("Check the harmless fixture and report what you found.")
            .await
            .unwrap()
            .content(),
        "The fixture was verified."
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let (_, _, history) = agent.into_parts();
    assert_eq!(
        history
            .entries()
            .iter()
            .filter(|e| matches!(e, HistoryEntry::FunctionCallBatch(_)))
            .count(),
        1
    );
    assert_eq!(
        history
            .entries()
            .iter()
            .filter(|e| matches!(e, HistoryEntry::FunctionCallOutput(_)))
            .count(),
        1
    );
    let requests = worker.await.unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].1["tools"][0]["functionDeclarations"][0]["name"],
        "inspect_fixture"
    );
    let contents = requests[1].1["contents"].as_array().unwrap();
    assert!(contents.iter().any(|entry| entry["parts"] == parts));
    assert!(contents.iter().flat_map(|entry|entry["parts"].as_array().unwrap()).any(|part|part==&json!({"functionResponse":{"name":"inspect_fixture","id":"native-inspect","response":{"output":"fixture verified once"}}})));
}

#[tokio::test]
async fn vertex_key_uses_global_publisher_stream_no_oauth_or_fallback() {
    use super::super::{GeminiProviderConfig, ModelFailureFacts};
    let configure = |key: &str| {
        GeminiProviderConfig::vertex_api_key(
            "vertex-fixture",
            "gemini-2.5-flash",
            key.into(),
            Duration::from_secs(1),
            Duration::from_secs(2),
            8192,
        )
        .unwrap()
    };
    let previous = configure("fixture-old-key");
    let renewed = configure("fixture-new-key");
    let developer = GeminiProviderConfig::developer(
        "vertex-fixture",
        "gemini-2.5-flash",
        "fixture-new-key".into(),
        Duration::from_secs(1),
        Duration::from_secs(2),
        8192,
    )
    .unwrap();
    assert_ne!(previous.wire.replay_scope, renewed.wire.replay_scope);
    assert_ne!(developer.wire.replay_scope, renewed.wire.replay_scope);
    assert!(!format!("{renewed:?}").contains("fixture-new-key"));
    assert!(matches!(
        renewed.catalog_target().1,
        super::super::ModelAuth::None
    ));

    let fixed = renewed.wire.endpoint().unwrap();
    assert_eq!(
        fixed,
        "https://aiplatform.googleapis.com/v1beta1/publishers/google/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
    );
    let suffix = fixed
        .strip_prefix("https://aiplatform.googleapis.com")
        .unwrap();
    let redirect = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (loopback, worker) = fixture(vec![
        (400, String::new(), json!({"error":{
            "message":"fixture-old-key private provider blob",
            "details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID"}]
        }}).to_string()),
        (200, String::new(), sse(vec![event(json!([{"text":"Vertex key fixture received"}]), Some("STOP"))])),
        (307, format!("Location: http://{}/different\r\n", redirect.local_addr().unwrap()), String::new()),
    ]).await;
    let endpoint = format!("{}{suffix}", loopback.strip_suffix("/generate").unwrap());
    let mut old_model = previous
        .connect()
        .unwrap()
        .with_test_endpoint(endpoint.clone());
    let failure = old_model.sample(request()).await.unwrap_err();
    assert_eq!(
        failure.facts(),
        Some(ModelFailureFacts::Gemini {
            status: Some(400),
            reason: GeminiFailureReason::InvalidCredential
        })
    );
    assert!(!format!("{failure:?}").contains("fixture-old-key"));
    assert!(!format!("{failure:?}").contains("private provider blob"));
    let mut agent = crate::Agent::new(
        renewed.connect().unwrap().with_test_endpoint(endpoint),
        crate::AgentLimits::new(1, 1024 * 1024).unwrap(),
        crate::SessionIdentity::new("vertex-key-fixture-thread", "vertex-key-fixture-session")
            .unwrap(),
    );
    assert_eq!(
        agent
            .run_turn("Inspect this fixture")
            .await
            .unwrap()
            .content(),
        "Vertex key fixture received"
    );
    assert!(agent.into_model().sample(request()).await.is_err());
    assert!(
        tokio::time::timeout(Duration::from_millis(75), redirect.accept())
            .await
            .is_err()
    );
    let recorded = worker.await.unwrap();
    assert_eq!(recorded.len(), 3);
    for ((request, body), key) in
        recorded
            .iter()
            .zip(["fixture-old-key", "fixture-new-key", "fixture-new-key"])
    {
        assert!(request.starts_with(&format!("POST {suffix} HTTP/1.1\r\n")));
        let header = request.to_ascii_lowercase();
        assert!(header.contains(&format!("x-goog-api-key: {key}\r\n")));
        assert!(!header.contains("authorization:") && !header.contains("x-goog-user-project:"));
        assert!(
            body["contents"]
                .as_array()
                .unwrap()
                .iter()
                .any(|content| content["role"] == "user"
                    && content["parts"][0]["text"] == "Inspect this fixture")
        );
        assert!(!body.to_string().contains(key));
    }
}

#[test]
fn google_summary_is_labelled_history_and_real_user_inputs_remain_distinct_parts() {
    let request = ModelRequest::new(
        "host".into(),
        vec![
            HistoryEntry::CompactionSummary("User requested a handoff.".into()),
            HistoryEntry::UserMessage("Keep migrating; do not remove the archive.".into()),
            HistoryEntry::UserMessage("继续".into()),
        ],
        vec![],
    );
    let body = config().request_body(&request).unwrap();
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "host");
    let parts: Vec<_> = body["contents"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|message| message["parts"].as_array().unwrap())
        .map(|part| part["text"].as_str().unwrap())
        .collect();
    assert!(parts[0].contains("model-generated compaction summary"));
    assert!(parts[0].ends_with("> User requested a handoff."));
    assert_eq!(
        &parts[1..],
        ["Keep migrating; do not remove the archive.", "继续"]
    );
}

#[test]
fn vertex_adc_routes_keep_project_and_location_on_official_global_regional_and_multi_region_hosts()
{
    for (location, host) in [
        ("global", "aiplatform.googleapis.com"),
        ("us-central1", "us-central1-aiplatform.googleapis.com"),
        ("us", "aiplatform.us.rep.googleapis.com"),
        ("eu", "aiplatform.eu.rep.googleapis.com"),
    ] {
        let mut cfg = config();
        cfg.route = GeminiRoute::Vertex {
            project: "fixture-project".into(),
            location: location.into(),
        };
        assert_eq!(
            cfg.endpoint().unwrap(),
            format!(
                "https://{host}/v1beta1/projects/fixture-project/locations/{location}/publishers/google/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
            )
        );
    }
}

#[tokio::test]
async fn google_catalog_choices_send_text_on_each_native_route() {
    let source: Value = serde_json::from_str(include_str!(
        "../../../assets/google-vertex-key-catalog.json"
    ))
    .unwrap();
    let vertex_key_id = source["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            row["vertex_locations"]
                .as_array()
                .unwrap()
                .contains(&json!("global"))
        })
        .nth(4)
        .expect("the fifth real public-directory choice")["id"]
        .as_str()
        .unwrap();
    // Exercise the production encoder/HTTP stream on each route. The
    // existing test-only endpoint substitution changes only the origin, not
    // the expected path or auth; provider/CDN authorization is not emulated.
    for (route, model_id, origin, native_path, key) in [
        (
            GeminiRoute::Developer,
            "gemini-3.8-flash",
            "https://generativelanguage.googleapis.com",
            "/v1beta/models/gemini-3.8-flash:streamGenerateContent?alt=sse",
            Some("test-developer-key"),
        ),
        (
            GeminiRoute::VertexApiKey,
            vertex_key_id,
            "https://aiplatform.googleapis.com",
            "/v1beta1/publishers/google/models/",
            Some("test-vertex-key"),
        ),
        (
            GeminiRoute::Vertex {
                project: "resource-project".into(),
                location: "eu".into(),
            },
            "gemini-3.5-flash-lite",
            "https://aiplatform.eu.rep.googleapis.com",
            "/v1beta1/projects/resource-project/locations/eu/publishers/google/models/gemini-3.5-flash-lite:streamGenerateContent?alt=sse",
            None,
        ),
    ] {
        let native_path = if matches!(route, GeminiRoute::VertexApiKey) {
            format!("{native_path}{model_id}:streamGenerateContent?alt=sse")
        } else {
            native_path.to_owned()
        };
        let mut cfg = config();
        cfg.route = route;
        cfg.model_name = model_id.into();
        assert_eq!(cfg.endpoint().unwrap(), format!("{origin}{native_path}"));
        let (endpoint, worker) = fixture(vec![(
            200,
            String::new(),
            sse(vec![event(
                json!([{"text":"Native Google first reply"}]),
                Some("STOP"),
            )]),
        )])
        .await;
        let endpoint = format!(
            "{}{native_path}",
            endpoint.strip_suffix("/generate").unwrap()
        );
        let model = match key {
            Some(key) => GeminiModel::api_key(cfg, key.into()).unwrap(),
            None => GeminiModel::new(cfg, Arc::new(VertexHeaders)).unwrap(),
        }
        .with_test_endpoint(endpoint);
        let mut agent = crate::Agent::new(
            model,
            crate::AgentLimits::new(1, 1024 * 1024).unwrap(),
            crate::SessionIdentity::new("google-catalog-thread", "google-catalog-session").unwrap(),
        );
        assert_eq!(
            agent
                .run_turn("Return the first answer.")
                .await
                .unwrap()
                .content(),
            "Native Google first reply"
        );
        let requests = worker.await.unwrap();
        assert_eq!(requests.len(), 1);
        let (headers, body) = &requests[0];
        assert!(headers.starts_with(&format!("POST {native_path} HTTP/1.1\r\n")));
        let headers = headers.to_ascii_lowercase();
        if let Some(key) = key {
            assert!(headers.contains(&format!("x-goog-api-key: {key}")));
            assert!(!headers.contains("authorization:"));
            assert!(!headers.contains("x-goog-user-project:"));
        } else {
            assert!(!headers.contains("x-goog-api-key:"));
            assert!(headers.contains("authorization: bearer synthetic-adc"));
            assert!(headers.contains("x-goog-user-project: quota-not-resource"));
        }
        assert_eq!(
            body["contents"][0]["parts"][0]["text"],
            "Return the first answer."
        );
    }
}

#[tokio::test]
async fn real_http_same_route_public_compaction_window_does_not_fabricate_a_signed_exchange() {
    use crate::history::FunctionCallBatch;

    let (endpoint, worker) = fixture(vec![(
        200,
        String::new(),
        sse(vec![event(json!([{"text":"continued"}]), Some("STOP"))]),
    )])
    .await;
    let mut reply = StreamReply::default();
    reply.push(event(json!([
        {"text":"private reasoning", "thought":true},
        {"functionCall":{"name":"read_file","args":{"path":"A"}},"thoughtSignature":"opaque-a"},
        {"functionCall":{"name":"read_file","args":{"path":"B"}},"thoughtSignature":"opaque-b"}
    ]), Some("STOP"))).unwrap();
    let mut history = vec![HistoryEntry::CompactionSummary(
        "older exchange only".into(),
    )];
    accept_tools(
        reply.finish(&config().replay_scope).unwrap().into_parts().0,
        &mut history,
    );
    let HistoryEntry::FunctionCallBatch(batch) = &mut history[1] else {
        panic!("closed batch");
    };
    *batch = FunctionCallBatch::new(batch.calls().to_vec())
        .with_state(batch.assistant_state().public_transcript(true));
    GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint)
        .sample(ModelRequest::new("fixture rules".into(), history, vec![]))
        .await
        .unwrap();
    let captures = worker.await.unwrap();
    let captured = captures[0].1.to_string();
    assert!(captured.contains("[Historical tool call gemini_part_1: read_file]"));
    assert!(
        captured.contains("[Historical tool result gemini_part_1: read_file]")
            && captured.contains("A contents")
    );
    assert!(
        captured.contains("[Historical tool result gemini_part_2: read_file]")
            && captured.contains("B rejected")
    );
    for forbidden in [
        "thoughtSignature",
        "opaque-a",
        "private reasoning",
        "functionCall",
        "functionResponse",
    ] {
        assert!(
            !captured.contains(forbidden),
            "historic fact is not native state: {forbidden}"
        );
    }
}

#[test]
fn vertex_catalog_uses_the_configured_google_host_without_project_or_key_in_url() {
    for (location, host) in [
        ("global", "aiplatform.googleapis.com"),
        ("us", "aiplatform.us.rep.googleapis.com"),
        ("eu", "aiplatform.eu.rep.googleapis.com"),
        ("us-central1", "us-central1-aiplatform.googleapis.com"),
    ] {
        assert_eq!(
            vertex_publisher_catalog_endpoint("fixture-project", location).unwrap(),
            format!("https://{host}/v1beta1/publishers/google/models")
        );
    }
    assert!(vertex_publisher_catalog_endpoint("fixture-project", "foreign.example").is_none());
}

#[tokio::test]
async fn replay_distinguishes_empty_incomplete_tool_failures_and_stream_limits() {
    use ModelErrorReason::*;
    let error = |code, reason| {
        json!({"error":{"code": code, "message":"PRIVATE_FIXTURE_DATA", "details":[
            {"@type":"type.googleapis.com/google.rpc.ErrorInfo", "reason":reason}
        ]}})
    };
    for (frames, expected) in [
        (vec![event(json!([]), Some("STOP"))], EmptyResponse),
        (
            vec![event(json!([{"text":"partial"}]), None)],
            MissingTerminalEvent,
        ),
        (
            vec![event(
                json!([{"functionCall":{"id":"PRIVATE_FIXTURE_DATA","args":{}}}]),
                Some("STOP"),
            )],
            IncompleteToolIdentity,
        ),
        (
            vec![event(
                json!([{"functionCall":{"name":"read","args":"PRIVATE_FIXTURE_DATA"}}]),
                Some("STOP"),
            )],
            MalformedToolArguments,
        ),
        (
            vec![event(
                json!([
                    {"functionCall":{"name":"read","id":"PRIVATE_FIXTURE_DATA","args":{}}},
                    {"functionCall":{"name":"read","id":"PRIVATE_FIXTURE_DATA","args":{}}}
                ]),
                Some("STOP"),
            )],
            DuplicateToolCallId,
        ),
        (
            vec![event(
                json!([{"unexpected":"PRIVATE_FIXTURE_DATA"}]),
                Some("STOP"),
            )],
            EmptyResponse,
        ),
        (
            vec![error(429, "RATE_LIMIT_EXCEEDED")],
            ResponsesStreamRateLimit,
        ),
        (
            vec![error(503, "PRIVATE_FIXTURE_DATA")],
            ResponsesServiceFailure,
        ),
        (
            vec![json!({"error":"PRIVATE_FIXTURE_DATA"})],
            ProviderResponseParse,
        ),
    ] {
        let (endpoint, worker) = fixture(vec![(200, String::new(), sse(frames))]).await;
        let mut model = GeminiModel::developer(config(), "synthetic-key")
            .unwrap()
            .with_test_endpoint(endpoint);
        let failure = model.sample(request()).await.unwrap_err();
        assert_eq!(failure.reason(), Some(expected), "{failure:?}");
        assert!(!format!("{failure:?}").contains("PRIVATE_FIXTURE_DATA"));
        worker.await.unwrap();
    }
}

#[tokio::test]
async fn deferred_mcp_host_search_is_an_ordinary_gemini_function() {
    use crate::{CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ToolSpec};
    let search = crate::tools::MCP_TOOL_SEARCH;
    let loaded = "mcp__fixture__get_issue";
    let schema = |name| {
        ToolSpec::new(
            name,
            "Fixture function",
            json!({"type":"object","properties":{}}),
        )
    };
    let function = |id, name, args| {
        event(
            json!([{"functionCall":{"id":id,"name":name,"args":args}}]),
            Some("STOP"),
        )
    };
    let (endpoint, peer) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![function(
                "search-id",
                search,
                json!({"query":"get_issue"}),
            )]),
        ),
        (
            200,
            String::new(),
            sse(vec![function("read-id", loaded, json!({}))]),
        ),
        (
            200,
            String::new(),
            sse(vec![event(
                json!([{"text":"fixture finished"}]),
                Some("STOP"),
            )]),
        ),
    ])
    .await;
    let mut model = GeminiModel::developer(config(), "synthetic-key")
        .unwrap()
        .with_test_endpoint(endpoint);
    let mut history = request().history().to_vec();
    for (step, (expected, output)) in [(search, "get_issue loaded"), (loaded, "fixture result")]
        .into_iter()
        .enumerate()
    {
        let specs = if step == 0 {
            vec![schema(search)]
        } else {
            vec![schema(search), schema(loaded)]
        };
        let (response, state) = model
            .sample(
                ModelRequest::new("rules".into(), history.clone(), vec![])
                    .with_request_local_tools(specs),
            )
            .await
            .unwrap()
            .into_assistant_parts();
        let ModelResponse::ToolCalls(calls) = response else {
            panic!("expected ordinary function call")
        };
        let [call] = calls.intents() else {
            panic!("expected one function call")
        };
        assert_eq!(call.tool_name(), expected);
        let id = CallId::new(step as u64 + 1);
        history.push(HistoryEntry::FunctionCallBatch(
            FunctionCallBatch::new(vec![FunctionCall::new(
                id,
                call.provider_call_id().clone(),
                expected,
                call.arguments(),
            )])
            .with_state(state),
        ));
        history.push(HistoryEntry::FunctionCallOutput(
            FunctionCallOutput::success(id, output),
        ));
    }
    assert_eq!(
        model
            .sample(
                ModelRequest::new("rules".into(), history, vec![])
                    .with_request_local_tools(vec![schema(search), schema(loaded)])
            )
            .await
            .unwrap()
            .into_assistant_parts()
            .0,
        ModelResponse::final_text("fixture finished")
    );
    let requests = peer.await.unwrap();
    let names = |body: &Value| {
        body["tools"][0]["functionDeclarations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|spec| spec["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&requests[0].1), [search]);
    assert_eq!(names(&requests[1].1), [search, loaded]);
    assert_eq!(requests[1].1["tools"], requests[2].1["tools"]);
    for (request, name, id, output) in [
        (&requests[1].1, search, "search-id", "get_issue loaded"),
        (&requests[2].1, loaded, "read-id", "fixture result"),
    ] {
        let parts: Vec<_> = request["contents"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|message| message["parts"].as_array().unwrap())
            .collect();
        assert!(
            parts.iter().any(
                |part| part["functionCall"]["id"] == id && part["functionCall"]["name"] == name
            )
        );
        assert!(parts.iter().any(|part| part["functionResponse"]
            == json!({"name":name,"id":id,"response":{"output":output}})));
    }
}

fn continued(parts: Value, token: &str) -> Value {
    let mut response = event(parts, Some("CONTINUATION"));
    response["candidates"][0]["continuationToken"] = json!(token);
    response
}

#[tokio::test]
async fn explicit_continuation_uses_original_request_and_counts_each_segment_once() {
    let mut first = continued(
        json!([{"text":"abc","thoughtSignature":"same-scope"}]),
        "fresh",
    );
    first["responseId"] = json!("first");
    first["usageMetadata"] =
        json!({"promptTokenCount":9,"candidatesTokenCount":4,"cachedContentTokenCount":0});
    let mut second = event(json!([{"text":"next"}]), Some("STOP"));
    second["responseId"] = json!("second");
    second["usageMetadata"] =
        json!({"promptTokenCount":8,"candidatesTokenCount":5,"cachedContentTokenCount":2});
    let (endpoint, worker) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![
                first.clone(),
                json!({"usageMetadata":first["usageMetadata"]}),
            ]),
        ),
        (200, String::new(), sse(vec![second])),
    ])
    .await;
    let mut model = GeminiModel::developer(config(), "fake")
        .unwrap()
        .with_test_endpoint(endpoint);
    let sample = model.sample_with_usage(request()).await.unwrap();
    assert_eq!(sample.context_input(), Some(9));
    let (reply, usage) = sample.into_parts();
    assert_eq!(usage, Some(TokenUsage::with_cached(17, Some(2), 9)));
    let (reply, state) = reply.into_assistant_parts();
    assert_eq!(reply, ModelResponse::final_text("abcnext"));
    assert!(!serde_json::to_string(&state).unwrap().contains("fresh"));
    let requests = worker.await.unwrap();
    let mut expected = requests[0].1.clone();
    expected["continuationToken"] = json!("fresh");
    assert_eq!(requests[1].1, expected);
}

#[tokio::test]
async fn continued_calls_require_stop_and_service_errors_keep_classification() {
    let call = json!({"functionCall":{"id":"c1","name":"write","args":{"key":"ZZZ"}}});
    for (status, tail) in [
        (200, continued(json!([{"text":"bad"}]), "t")),
        (200, event(json!([call.clone()]), Some("STOP"))),
        (
            200,
            event(json!([{"functionCall":{"name":"write"}}]), Some("STOP")),
        ),
        (429, json!({"error":{"code":429}})),
        (503, json!({"error":{"code":503}})),
        (
            400,
            json!({"error":{"code":400,"message":"input token count exceeds the maximum number of tokens allowed"}}),
        ),
    ] {
        let (endpoint, worker) = fixture(vec![
            (200, String::new(), sse(vec![continued(json!([call]), "t")])),
            (
                status,
                String::new(),
                if status == 200 {
                    sse(vec![tail])
                } else {
                    tail.to_string()
                },
            ),
        ])
        .await;
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let error = model.sample(request()).await.unwrap_err();
        assert_eq!(
            error.is_retryable(),
            matches!(status, 429 | 503),
            "{error:?}"
        );
        assert!(!error.can_compact_input(), "{error:?}");
        assert_eq!(worker.await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn checkpoint_only_waits_for_stop_and_statistics_trailer_preserves_usage() {
    let checkpoint = json!({"candidates":[{"continuationToken":"earlier","content":{"parts":[{"text":"abc","thought":null,"metadata":{"tag":1}}]}}]});
    let stop = json!({"candidates":[{"finishReason":"STOP"}]});
    let usage = json!({"usageMetadata":{"promptTokenCount":9,"candidatesTokenCount":4}});
    let tail = json!({"usageMetadata":{"cachedContentTokenCount":2}});
    for separator in ["\n\n", "\n\r\n", "\r\n\r\n"] {
        let frames = sse(vec![
            checkpoint.clone(),
            usage.clone(),
            stop.clone(),
            tail.clone(),
        ])
        .replace("\n\n", separator);
        let (endpoint, worker) = fixture(vec![(200, String::new(), frames)]).await;
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let (reply, usage) = model
            .sample_with_usage(request())
            .await
            .unwrap()
            .into_parts();
        assert_eq!(
            reply.into_assistant_parts().0,
            ModelResponse::final_text("abc")
        );
        assert_eq!(usage, Some(TokenUsage::with_cached(9, Some(2), 4)));
        assert_eq!(worker.await.unwrap().len(), 1);
    }
    for frames in [
        vec![checkpoint.clone()],
        vec![checkpoint.clone(), json!({"error":{"code":503}})],
        vec![continued(json!([]), "bad")],
        vec![
            checkpoint.clone(),
            continued(json!([{"text":"suffix"}]), "earlier"),
        ],
        vec![json!({"responseId":"first"}), json!({"responseId":"other"})],
    ] {
        let expects_retry = frames
            .iter()
            .any(|frame| frame.pointer("/error/code") == Some(&json!(503)));
        let (endpoint, worker) = fixture(vec![(200, String::new(), sse(frames))]).await;
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        assert_eq!(
            model.sample(request()).await.unwrap_err().is_retryable(),
            expects_retry
        );
        assert_eq!(worker.await.unwrap().len(), 1);
    }
}

#[test]
fn meter_and_generated_content_survive_later_overflow() {
    let failure = json!({"error":{"code":400,"status":"INVALID_ARGUMENT","message":"The input token count (25,001) exceeds the maximum number of tokens allowed (25,000)."}});
    for (first, can_compact) in [
        (json!({"candidates":null}), true),
        (event(json!([{"partMetadata":{"marker":1}}]), None), true),
        (
            event(json!([{"text":"private","thought":true}]), None),
            false,
        ),
        (event(json!([{"text":"visible"}]), None), false),
        (
            event(json!([{"functionCall":{"name":"read"}}]), None),
            false,
        ),
        (json!({"usageMetadata":{"candidatesTokenCount":1}}), false),
    ] {
        let mut reply = StreamReply::default();
        reply.push(first).unwrap();
        assert_eq!(
            reply.push(failure.clone()).unwrap_err().can_compact_input(),
            can_compact
        );
    }
    let mut reply = StreamReply::default();
    let mut complete = event(json!([{"text":"ok"}]), Some("STOP"));
    complete["usageMetadata"] = json!({"promptTokenCount":9});
    reply.push(complete).unwrap();
    let sample = reply.finish(&config().replay_scope).unwrap();
    assert_eq!(sample.context_input(), Some(9));
    assert!(sample.into_parts().1.is_none());
}

#[tokio::test]
async fn gemini_argument_bytes_are_validated_before_object_decoding() {
    for bad in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/generate", listener.local_addr().unwrap());
        let worker = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let (mut stream, _) = listener.accept().await.unwrap();
            read_request(&mut stream).await;
            let mut bytes=sse(vec![event(json!([{"partMetadata":{"tag":1}},{"functionCall":{"name":"write","args":{"key":"ZZZ"}}}]),Some("STOP"))]).into_bytes();
            if bad {
                let index = bytes.windows(3).position(|v| v == b"ZZZ").unwrap();
                bytes[index] = 0xff;
            }
            stream
                .write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", bytes.len())
                        .as_bytes(),
                )
                .await
                .unwrap();
            stream.write_all(&bytes).await.unwrap();
        });
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let result = model.sample(request()).await;
        if bad {
            assert!(result.is_err());
        } else {
            let ModelResponse::ToolCalls(batch) = result.unwrap().into_assistant_parts().0 else {
                panic!("missing valid call")
            };
            assert_eq!(batch.intents()[0].arguments(), r#"{"key":"ZZZ"}"#);
        }
        worker.await.unwrap();
    }
}

#[tokio::test]
async fn supplement_child_receipt_retry_writes_reopen_compact_and_continue() {
    use crate::collaboration_input::{
        CollaborationInbox, CollaborationKind, CollaborationMessage, CollaborationSource,
    };
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelRequestTiming, ModelRetryPolicy,
        RepositoryBinding, SessionIdentity, ToolExecutor, ToolJob, ToolResult, ToolSpec,
        TurnCancellation, TurnInput,
    };
    use std::sync::Mutex;
    use tokio::sync::Notify;
    struct Writer(Arc<Mutex<Vec<String>>>);
    impl ToolExecutor for Writer {
        fn specifications(&self) -> Vec<ToolSpec> {
            vec![ToolSpec::new(
                "append",
                "append to memory",
                json!({"type":"object","properties":{"line":{"type":"string"}}}),
            )]
        }
        fn prepare(&mut self, name: &str, args: &str) -> ToolJob {
            assert_eq!(name, "append");
            let writes = self.0.clone();
            let line = serde_json::from_str::<Value>(args).unwrap()["line"]
                .as_str()
                .unwrap()
                .to_owned();
            Box::new(move |_| {
                writes.lock().unwrap().push(line.clone());
                ToolResult::success(format!("appended {line} {}", "receipt".repeat(700)))
            })
        }
    }
    struct FirstModel {
        n: usize,
        entered: Arc<Notify>,
        release: Arc<Notify>,
    }
    impl Model for FirstModel {
        fn supports_user_images(&self) -> bool {
            true
        }
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.n += 1;
            assert_eq!(
                request.projected_user_images().count(),
                if self.n == 1 { 1 } else { 2 }
            );
            assert_eq!(
                request
                    .history()
                    .iter()
                    .filter(|e| matches!(e,HistoryEntry::Collaboration(m) if m.id=="child-result"))
                    .count(),
                usize::from(self.n != 1)
            );
            let line = match self.n {
                1 => {
                    self.entered.notify_one();
                    self.release.notified().await;
                    "first"
                }
                2 => {
                    return Err(ModelError::new(ModelErrorKind::RateLimited, "temporary")
                        .with_facts(crate::ModelFailureFacts::HttpStatus(429)));
                }
                3 => "second",
                4 => return Ok(ModelResponse::final_text("appends done")),
                _ => panic!("unexpected resampling"),
            };
            Ok(ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new(format!("call-{}", self.n)),
                "append",
                json!({"line":line}).to_string(),
            )))
        }
    }
    fn image(red: u8) -> crate::user_image::PreparedUserImage {
        let mut bytes = Vec::new();
        png::Encoder::new(&mut bytes, 1, 1)
            .write_header()
            .unwrap()
            .write_image_data(&[red])
            .unwrap();
        crate::user_image::PreparedUserImage::prepare(&bytes).unwrap()
    }
    struct Summary;
    impl crate::compaction::Compactor for Summary {
        async fn compact(
            &mut self,
            request: &ModelRequest,
        ) -> Result<String, crate::compaction::CompactionError> {
            assert!(!request.has_user_images());
            assert!(
                request
                    .history()
                    .iter()
                    .any(|e| matches!(e,HistoryEntry::Collaboration(m) if m.id=="child-result"))
            );
            assert_eq!(
                request
                    .history()
                    .iter()
                    .filter(|e| matches!(e, HistoryEntry::FunctionCallOutput(_)))
                    .count(),
                2
            );
            Ok("two confirmed appends, child check complete".into())
        }
    }
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("history.jsonl");
    let repo = root.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let store =
        JsonlThreadStore::create(&file, "fixture", &RepositoryBinding::new(repo).unwrap()).unwrap();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let inbox = CollaborationInbox::default();
    let writes = Arc::new(Mutex::new(Vec::new()));
    let limits = AgentLimits::new(1, 1024 * 1024).unwrap();
    let mut agent = Agent::with_tool_executor(
        FirstModel {
            n: 0,
            entered: entered.clone(),
            release: release.clone(),
        },
        Writer(writes.clone()),
        limits,
        SessionIdentity::new("fixture", "original").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone())
    .with_thread_store(store)
    .unwrap()
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(10)).unwrap(),
    )
    .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
    .unwrap();
    let handle = agent.turn_input_handle();
    let cancel = TurnCancellation::new();
    let running = agent.run_turn_with_steering(
        TurnInput::with_attachments("one", "look", vec![image(1)]).unwrap(),
        &cancel,
    );
    let insert = async {
        entered.notified().await;
        handle
            .steer(
                handle.active_turn_id().unwrap(),
                TurnInput::with_attachments("two", "compare", vec![image(2)]).unwrap(),
            )
            .unwrap();
        inbox
            .send(CollaborationMessage {
                id: "child-result".into(),
                source: CollaborationSource {
                    thread_id: "child".into(),
                    session_id: "session".into(),
                    turn_id: Some(1),
                },
                kind: CollaborationKind::Result,
                content: "verified".into(),
                trigger_ids: vec![],
            })
            .unwrap();
        release.notify_one();
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(running, insert)
    })
    .await
    .unwrap();
    result.unwrap();
    drop(agent);
    assert!(!inbox.has_pending());
    let (endpoint, worker) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![continued(json!([{"text":"checked "}]), "resume")]),
        ),
        (
            200,
            String::new(),
            sse(vec![event(json!([{"text":"twice"}]), Some("STOP"))]),
        ),
    ])
    .await;
    let model = GeminiModel::developer(config(), "fake")
        .unwrap()
        .with_test_endpoint(endpoint);
    let mut restored = Agent::with_tool_executor(
        model,
        Writer(writes.clone()),
        limits,
        SessionIdentity::new("fixture", "reopened").unwrap(),
    )
    // Force the summary-only path so that both receipts reach the compactor.
    .with_auto_compactor(Summary, 1)
    .unwrap()
    .with_thread_store(JsonlThreadStore::open(&file).unwrap())
    .unwrap();
    restored.run_compaction(&cancel).await.unwrap();
    assert_eq!(
        restored.run_turn("read back").await.unwrap().content(),
        "checked twice"
    );
    drop(restored);
    let requests = worker.await.unwrap();
    let mut expected = requests[0].1.clone();
    expected["continuationToken"] = json!("resume");
    assert_eq!(requests[1].1, expected);
    assert_eq!(*writes.lock().unwrap(), ["first", "second"]);
    let log = std::fs::read_to_string(&file).unwrap();
    assert_eq!(log.matches("image_user_message_submitted").count(), 2);
    assert!(!log.contains("continuationToken"));
    JsonlThreadStore::open(&file).unwrap();
}

#[tokio::test]
async fn stream_error_retries_never_restore_overflow_eligibility() {
    use crate::{
        Agent, AgentLimits, ModelRequestTiming, ModelRetryPolicy, SessionIdentity, TurnError,
    };
    use std::time::Duration;
    for part in [
        json!({"thought":true,"text":"private"}),
        json!({"functionCall":{"name":"read"}}),
        json!({"text":"visible"}),
        Value::Null,
    ] {
        let mut first = vec![];
        if !part.is_null() {
            let mut packet = event(json!([part]), None);
            packet["usageMetadata"] = json!({"promptTokenCount":9,"candidatesTokenCount":4});
            first.push(packet);
        }
        first.push(json!({"error":{"code":429}}));
        let (endpoint, worker) = fixture(vec![
            (200, String::new(), sse(first)),
            (
                200,
                String::new(),
                sse(vec![json!({"error":{"code":"context_length_exceeded"}})]),
            ),
        ])
        .await;
        let model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let mut agent = Agent::new(
            model,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("fixture", "stream").unwrap(),
        )
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(10)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
        .unwrap();
        let error = agent.run_turn("hi").await.unwrap_err();
        assert!(
            matches!(
                error,
                TurnError::Model {
                    kind: ModelErrorKind::RequestRejected,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(worker.await.unwrap().len(), 2);
    }
}

#[test]
fn project_memory_is_user_context_and_not_system_instruction() {
    let request = ModelRequest::new(
        "fixed".into(),
        vec![HistoryEntry::UserMessage("task".into())],
        vec![],
    )
    .with_memory_context(Some("BOUND_MEMORY_SENTINEL".into()));
    let body = config().request_body(&request).unwrap();
    assert!(
        !body["systemInstruction"]
            .to_string()
            .contains("BOUND_MEMORY_SENTINEL")
    );
    let message = body["contents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m.to_string().contains("BOUND_MEMORY_SENTINEL"))
        .unwrap();
    assert_eq!(message["role"], "user");
}

#[tokio::test]
async fn terminal_classification_keeps_trailer_usage_and_discards_unfinished_calls() {
    for (finish, reason) in [
        ("MAX_TOKENS", ModelErrorReason::OutputLimitReached),
        (
            "MALFORMED_FUNCTION_CALL",
            ModelErrorReason::MalformedFunctionCall,
        ),
        ("SAFETY", ModelErrorReason::ModelRefusal),
    ] {
        let (endpoint, worker) = fixture(vec![(200, String::new(), sse(vec![
            event(json!([{"text":"partial"},{"functionCall":{"name":"write","args":"unfinished"}}]), Some(finish)),
            json!({"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":7,"thoughtsTokenCount":2}}),
        ]))]).await;
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let error = model.sample_with_usage(request()).await.unwrap_err();
        assert_eq!(error.reason(), Some(reason));
        assert_eq!(error.usage(), Some(&TokenUsage::new(12, 9)));
        assert_eq!(
            error.can_compact_input(),
            finish == "CONTEXT_WINDOW_EXCEEDED"
        );
        assert!(!error.is_retryable());
        assert!(
            error.facts().is_none(),
            "generic provider facts must not mask the terminal reason"
        );
        assert_eq!(worker.await.unwrap().len(), 1);
    }
}

#[test]
fn part_extensions_are_ignored_without_creating_tools_or_weakening_known_fields() {
    let parts = json!([
        {"inlineData":{"mimeType":"unknown","data":"ignored"},"thoughtSignature":"opaque"},
        {"text":"ok","newAnnotation":[1],"metadata":"future"},
        {"functionCall":{"id":"one","name":"write","args":{"x":1}},"newDecoration":true},
        {"unknownServerTool":{"name":"write","args":{}}}
    ]);
    let saved = GeminiReplyState::new("a".repeat(64), parts.as_array().unwrap().clone()).unwrap();
    assert_eq!(
        saved.parts(),
        &[
            json!({"text":"ok"}),
            json!({"functionCall":{"id":"one","name":"write","args":{"x":1}}}),
        ]
    );
    assert!(!serde_json::to_string(&saved).unwrap().contains("ignored"));
    for bad in [
        json!([{"functionCall":{"name":"write","args":[]},"newDecoration":true}]),
        json!([{"functionCall":{"name":"","args":{}}}]),
        json!([{"functionCall":{"name":"write"},"functionResponse":{"name":"write","response":{}}}]),
        json!([{"functionCall":{"name":"write"},"executableCode":{"language":"PYTHON","code":"print(1)"}}]),
        json!([{"functionCall":{"id":"one","name":"write"}},{"functionCall":{"id":"one","name":"write"}}]),
    ] {
        assert!(GeminiReplyState::new("a".repeat(64), bad.as_array().unwrap().clone()).is_err());
    }
    let mut reply = StreamReply::default();
    reply.push(event(parts, Some("STOP"))).unwrap();
    let ModelResponse::ToolCalls(calls) = reply
        .finish(&"a".repeat(64))
        .unwrap()
        .into_parts()
        .0
        .into_assistant_parts()
        .0
    else {
        panic!("expected complete known call")
    };
    assert_eq!(calls.intents().len(), 1);
}

#[tokio::test]
async fn missing_segment_usage_preserves_reported_subtotal_without_imputing_usage() {
    for reported in [vec![true, false], vec![false, true], vec![false, false]] {
        let mut first = continued(json!([{"text":"a"}]), "next");
        let mut last = event(json!([{"text":"b"}]), Some("STOP"));
        for (frame, present) in [(&mut first, reported[0]), (&mut last, reported[1])] {
            if present {
                frame["usageMetadata"] = json!({"promptTokenCount":11,"candidatesTokenCount":3});
            }
        }
        let (endpoint, worker) = fixture(vec![
            (200, String::new(), sse(vec![first])),
            (200, String::new(), sse(vec![last])),
        ])
        .await;
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let sample = model.sample_with_usage(request()).await.unwrap();
        assert_eq!(
            sample.usage(),
            reported
                .iter()
                .any(|v| *v)
                .then_some(&TokenUsage::new(11, 3))
        );
        assert_eq!(worker.await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn continuation_service_errors_preserve_reported_usage_and_retry_kind() {
    for status in [429, 503] {
        let mut first = continued(
            json!([{"functionCall":{"id":"one","name":"write","args":{}}}]),
            "next",
        );
        first["usageMetadata"] = json!({"promptTokenCount":11,"candidatesTokenCount":3});
        let (endpoint, worker) = fixture(vec![
            (200, String::new(), sse(vec![first])),
            (
                status,
                String::new(),
                json!({"error":{"code":status}}).to_string(),
            ),
        ])
        .await;
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let error = model.sample_with_usage(request()).await.unwrap_err();
        assert!(error.is_retryable());
        assert_eq!(
            error.kind(),
            if status == 429 {
                ModelErrorKind::RateLimited
            } else {
                ModelErrorKind::Unavailable
            }
        );
        assert_eq!(error.usage(), Some(&TokenUsage::new(11, 3)));
        assert_eq!(worker.await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn output_limit_is_metered_without_tools_or_poisoning_the_next_turn() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, RepositoryBinding, SessionIdentity, ToolExecutor,
        ToolJob, ToolSpec, TurnError,
    };
    struct NoDispatch;
    impl ToolExecutor for NoDispatch {
        fn specifications(&self) -> Vec<ToolSpec> {
            vec![ToolSpec::new(
                "write",
                "must not run",
                json!({"type":"object"}),
            )]
        }
        fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
            panic!("truncated batch must not dispatch")
        }
    }
    let (endpoint, worker) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![
                event(
                    json!([
                        {"text":"partial"},
                        {"functionCall":{"id":"complete","name":"write","args":{}}},
                        {"functionCall":{"id":"unfinished","name":"write","args":"{"}}
                    ]),
                    Some("MAX_TOKENS"),
                ),
                json!({"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":9}}),
            ]),
        ),
        (
            200,
            String::new(),
            sse(vec![event(
                json!([{"text":"next turn works"}]),
                Some("STOP"),
            )]),
        ),
    ])
    .await;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("history.jsonl");
    let repository = tmp.path().join("repository");
    std::fs::create_dir(&repository).unwrap();
    let store = JsonlThreadStore::create(
        &path,
        "fixture",
        &RepositoryBinding::new(repository).unwrap(),
    )
    .unwrap();
    let model = GeminiModel::developer(config(), "fake")
        .unwrap()
        .with_test_endpoint(endpoint);
    let mut agent = Agent::with_tool_executor(
        model,
        NoDispatch,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("fixture", "terminals").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    assert!(matches!(
        agent.run_turn("write").await,
        Err(TurnError::Model {
            reason: Some(ModelErrorReason::OutputLimitReached),
            ..
        })
    ));
    assert_eq!(
        agent.run_turn("continue").await.unwrap().content(),
        "next turn works"
    );
    drop(agent);
    let rows = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    assert!(!rows.iter().any(|r| r["event"] == "function_call_batch"));
    assert_eq!(
        rows.iter()
            .filter(|r| r["event"] == "model_usage_recorded")
            .count(),
        1
    );
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.usage_snapshot().output_tokens, 9);
    let captures = worker.await.unwrap();
    assert_eq!(captures.len(), 2);
    let followup = captures[1].1.to_string();
    assert!(!followup.contains("unfinished") && !followup.contains("functionCall"));
}

#[test]
fn partial_or_invalid_usage_trailers_do_not_erase_reported_counts() {
    let mut reply = StreamReply::default();
    reply
        .push(event(json!([{"text":"ok"}]), Some("STOP")))
        .unwrap();
    for fields in [
        json!({"promptTokenCount":9,"candidatesTokenCount":4,"cachedContentTokenCount":2}),
        json!({"promptTokenCount":null,"candidatesTokenCount":"unknown","cachedContentTokenCount":-1}),
        json!({"thoughtsTokenCount":3}),
    ] {
        reply.push(json!({"usageMetadata":fields})).unwrap();
    }
    assert_eq!(
        reply.finish(&"a".repeat(64)).unwrap().usage(),
        Some(&TokenUsage::with_cached(9, Some(2), 7))
    );
}

#[tokio::test]
async fn malformed_utf8_suffix_preserves_only_framed_usage_and_never_admits_calls() {
    use tokio::io::AsyncWriteExt;
    for complete_usage in [true, false] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/generate", listener.local_addr().unwrap());
        let worker = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            read_request(&mut stream).await;
            let mut body = sse(vec![event(
                json!([{"functionCall":{"id":"one","name":"write","args":{}}}]),
                Some("STOP"),
            )]);
            body.push_str(&format!(
                "data: {}\n",
                json!({"usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":3}})
            ));
            if complete_usage {
                body.push('\n');
            }
            let mut bytes = body.into_bytes();
            bytes.extend_from_slice(b"data: \xff\n\n");
            let mut response =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", bytes.len()).into_bytes();
            response.extend_from_slice(&bytes);
            // A single HTTP write carries the valid prefix and broken suffix.
            stream.write_all(&response).await.unwrap();
        });
        let mut model = GeminiModel::developer(config(), "fake")
            .unwrap()
            .with_test_endpoint(endpoint);
        let error = model.sample_with_usage(request()).await.unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
        assert_eq!(
            error.reason(),
            Some(ModelErrorReason::ProviderResponseParse)
        );
        assert_eq!(
            error.usage(),
            complete_usage.then_some(&TokenUsage::new(11, 3))
        );
        worker.await.unwrap();
    }
}

#[tokio::test]
async fn explicit_gemini_input_overflow_compacts_once_and_resumes() {
    use crate::{Agent, AgentLimits, JsonlThreadStore, RepositoryBinding, SessionIdentity};
    struct Summary(Arc<std::sync::atomic::AtomicUsize>);
    impl crate::compaction::Compactor for Summary {
        async fn compact(
            &mut self,
            _: &ModelRequest,
        ) -> Result<String, crate::compaction::CompactionError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok("retained prior facts".into())
        }
    }
    let old_answer = "old answer with compressible historical detail ".repeat(400);
    let (endpoint, worker) = fixture(vec![
        (
            200,
            String::new(),
            sse(vec![event(
                json!([{"text":old_answer.clone()}]),
                Some("STOP"),
            )]),
        ),
        (
            400,
            String::new(),
            json!({"error":{"code":400,"status":"CONTEXT_LENGTH_EXCEEDED"}}).to_string(),
        ),
        (
            200,
            String::new(),
            sse(vec![event(json!([{"text":"resumed"}]), Some("STOP"))]),
        ),
    ])
    .await;
    let model = GeminiModel::developer(config(), "fake")
        .unwrap()
        .with_test_endpoint(endpoint);
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let tmp = tempfile::tempdir().unwrap();
    let repository = tmp.path().join("repository");
    std::fs::create_dir(&repository).unwrap();
    let thread_path = tmp.path().join("thread.jsonl");
    let store = JsonlThreadStore::create(
        &thread_path,
        "fixture",
        &RepositoryBinding::new(&repository).unwrap(),
    )
    .unwrap();
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("fixture", "overflow").unwrap(),
    )
    .with_auto_compactor(Summary(calls.clone()), 512 * 1024)
    .unwrap()
    .with_thread_store(store)
    .unwrap();
    assert_eq!(
        agent.run_turn("previous turn").await.unwrap().content(),
        old_answer
    );
    assert_eq!(
        agent.run_turn("new turn").await.unwrap().content(),
        "resumed"
    );
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    let requests = worker.await.unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[2].1.to_string().contains("retained prior facts"));
    drop(agent);
    let ledger = std::fs::read_to_string(&thread_path).unwrap();
    assert_eq!(
        ledger
            .matches(r#""event":"input_compaction_checkpoint""#)
            .count(),
        1
    );
    JsonlThreadStore::open(thread_path).unwrap();
}
