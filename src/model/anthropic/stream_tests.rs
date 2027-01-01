use super::*;
use serde_json::json;

fn start() -> Value {
    json!({"type":"message_start","message":{"type":"message","id":"msg_fixture",
        "role":"assistant","content":[],"stop_reason":null,
        "usage":{"input_tokens":4,"output_tokens":1,"cache_read_input_tokens":0,
                 "cache_creation_input_tokens":7}}})
}

fn begin(index: u64, block: Value) -> Value {
    json!({"type":"content_block_start","index":index,"content_block":block})
}

fn delta(index: u64, delta: Value) -> Value {
    json!({"type":"content_block_delta","index":index,"delta":delta})
}

fn close(index: u64) -> Value {
    json!({"type":"content_block_stop","index":index})
}

fn stop(reason: &str) -> Value {
    json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"output_tokens":3}})
}

fn complete() -> Value {
    json!({"type":"message_stop"})
}

fn feed(
    turn: &mut Turn,
    frames: impl IntoIterator<Item = Value>,
) -> Result<Vec<ModelContentUpdate>, ModelError> {
    frames
        .into_iter()
        .filter_map(|frame| turn.push(&frame.to_string()).transpose())
        .collect()
}

#[test]
fn reassembles_signed_ordered_tools_without_publishing_private_content() {
    let mut turn = Turn::default();
    let updates = feed(&mut turn, [
        start(), json!({"type":"ping"}),
        begin(0, json!({"type":"thinking","thinking":""})),
        delta(0, json!({"type":"thinking_delta","thinking":"private"})),
        delta(0, json!({"type":"signature_delta","signature":"signed"})),
        close(0),
        begin(1, json!({"type":"redacted_thinking","data":"redacted"})), close(1),
        begin(2, json!({"type":"text","text":"", "citations":null})),
        delta(2, json!({"type":"text_delta","text":"I'll read it."})), close(2),
        begin(3, json!({"type":"tool_use","id":"toolu_1","name":"read","input":{}})),
        delta(3, json!({"type":"input_json_delta","partial_json":"{\"path\":"})),
        delta(3, json!({"type":"input_json_delta","partial_json":"\"a.txt\"}"})), close(3),
        stop("tool_use"),
        json!({"type":"message_delta","delta":{"stop_reason":null},"usage":{"output_tokens":5}}),
        complete(),
    ]).unwrap();
    assert!(turn.phase == Phase::Done);
    assert_eq!(
        updates,
        vec![
            ModelContentUpdate::Snapshot("I'll read it.".into()),
            ModelContentUpdate::Withdrawn
        ]
    );
    assert!(
        matches!(&turn.blocks[0], AnthropicBlock::Thinking {thinking, signature} if thinking == "private" && signature == "signed")
    );
    assert!(
        matches!(&turn.blocks[1], AnthropicBlock::RedactedThinking {data} if data == "redacted")
    );
    assert!(
        matches!(&turn.blocks[3], AnthropicBlock::ToolUse {id, name, input}
        if id == "toolu_1" && name == "read" && input["path"] == "a.txt")
    );
    assert_eq!(
        turn.usage.finish(),
        Some(TokenUsage::with_cached_and_write(11, Some(0), Some(7), 5))
    );
}

#[test]
fn plain_text_and_absent_cache_counters_are_supported() {
    let mut turn = Turn::default();
    let mut first = start();
    first["message"]["usage"] = json!({"input_tokens":4, "output_tokens":0});
    let observer = feed(
        &mut turn,
        [
            first,
            json!({"type":"new_nonsemantic_event","payload":"do not display"}),
            begin(0, json!({"type":"text","text":"Hello","citations":[]})),
            delta(0, json!({"type":"text_delta","text":" world."})),
            close(0),
            stop("end_turn"),
            complete(),
        ],
    )
    .unwrap();
    assert_eq!(
        observer.last(),
        Some(&ModelContentUpdate::Snapshot("Hello world.".into()))
    );
    assert_eq!(turn.usage.finish(), Some(TokenUsage::new(4, 3)));
}

#[test]
fn refuses_unclosed_blocks_partial_tool_json_or_duplicate_id() {
    let tool = || json!({"type":"tool_use","id":"toolu_once","name":"read","input":{}});
    for (frames, expected) in [
        (
            vec![start(), begin(0, tool()), stop("tool_use"), complete()],
            ModelErrorReason::ProviderResponseParse,
        ),
        (
            vec![
                start(),
                begin(0, tool()),
                delta(0, json!({"type":"input_json_delta","partial_json":"[]"})),
                close(0),
                stop("tool_use"),
                complete(),
            ],
            ModelErrorReason::MalformedToolArguments,
        ),
        (
            vec![start(), begin(0, tool()), close(0), begin(1, tool())],
            ModelErrorReason::DuplicateToolCallId,
        ),
        (
            vec![
                start(),
                begin(0, json!({"type":"thinking","thinking":""})),
                close(0),
                stop("end_turn"),
                complete(),
            ],
            ModelErrorReason::ProviderResponseParse,
        ),
    ] {
        let mut turn = Turn::default();
        assert_eq!(
            feed(&mut turn, frames).unwrap_err().reason(),
            Some(expected)
        );
        assert!(turn.phase != Phase::Done);
    }
}

#[test]
fn failure_after_tool_announcement_never_completes_turn() {
    for (reason, kind) in [
        ("refusal", ModelErrorKind::RequestRejected),
        ("max_tokens", ModelErrorKind::RequestRejected),
        ("pause_turn", ModelErrorKind::RequestRejected),
        ("end_turn", ModelErrorKind::InvalidResponse),
    ] {
        let mut turn = Turn::default();
        let err = feed(
            &mut turn,
            [
                start(),
                begin(
                    0,
                    json!({"type":"tool_use","id":"toolu_1","name":"read","input":{}}),
                ),
                close(0),
                stop(reason),
                complete(),
            ],
        )
        .unwrap_err();
        assert_eq!(err.kind(), kind);
        assert!(!err.is_retryable());
        assert!(turn.phase != Phase::Done);
    }
}

#[test]
fn retry_classification_is_bounded_and_discards_provider_text() {
    for (error_type, status, kind) in [
        ("rate_limit_error", 429, ModelErrorKind::RateLimited),
        ("overloaded_error", 529, ModelErrorKind::Unavailable),
        ("authentication_error", 401, ModelErrorKind::Authentication),
    ] {
        let mut turn = Turn::default();
        let err = feed(
            &mut turn,
            [
                start(),
                json!({"type":"error",
            "error": {"type":error_type,"message":"PRIVATE_FIXTURE"}}),
            ],
        )
        .unwrap_err();
        assert_eq!(err.kind(), kind);
        assert_eq!(err.facts(), None, "SSE errors do not invent an HTTP status");
        assert_eq!(err.is_retryable(), status != 401);
        let http = http_failure(status);
        assert_eq!(http.kind(), err.kind());
        assert_eq!(http.facts(), Some(ModelFailureFacts::HttpStatus(status)));
        assert_eq!(http.is_retryable(), err.is_retryable());
        assert!(!format!("{err:?}").contains("PRIVATE_FIXTURE"));
    }
}

#[test]
fn replay_keeps_stream_rate_limit_distinct_from_quota_and_unknown() {
    for (failure, expected, retry) in [
        (
            json!({"type":"rate_limit_error","message":"PRIVATE_FIXTURE_DATA"}),
            ModelErrorReason::ResponsesStreamRateLimit,
            true,
        ),
        (
            json!({"type":"rate_limit_error","details":{"error_code":"enforced_spend_limit_reached"},"message":"PRIVATE_FIXTURE_DATA"}),
            ModelErrorReason::ProviderQuotaExhausted,
            false,
        ),
        (
            json!({"type":"PRIVATE_FIXTURE_DATA","message":"PRIVATE_FIXTURE_DATA"}),
            ModelErrorReason::ResponsesServiceFailure,
            false,
        ),
        (
            json!({"message":"PRIVATE_FIXTURE_DATA"}),
            ModelErrorReason::ProviderResponseParse,
            false,
        ),
    ] {
        let mut turn = Turn::default();
        let error = feed(
            &mut turn,
            [start(), json!({"type":"error","error":failure})],
        )
        .unwrap_err();
        assert_eq!(error.reason(), Some(expected));
        assert_eq!(error.is_retryable(), retry);
        assert!(!format!("{error:?}").contains("PRIVATE_FIXTURE_DATA"));
        assert!(
            error.facts().is_none(),
            "stream errors have no HTTP error status"
        );
    }
}

#[test]
fn partial_usage_overflow_and_ambiguous_arguments() {
    let mut usage = Usage::default();
    usage
        .update(&json!({"input_tokens":17,"cache_read_input_tokens":2}))
        .unwrap();
    assert_eq!(usage.context_input(), Some(19));
    assert_eq!(usage.finish(), None);
    let error = json!({"type":"invalid_request_error","message":"prompt is too long: 102 tokens > 100 maximum"});
    assert!(is_input_limit(400, &error));
    assert!(!is_input_limit(413, &error));
    assert!(!is_input_limit(
        400,
        &json!({"type":"invalid_request_error","message":"Echoed prompt is too long"})
    ));
    let mut turn = Turn::default();
    let error=feed(&mut turn,[
        start(), begin(0,json!({"type":"tool_use","id":"t","name":"write","input":{}})),
        delta(0,json!({"type":"input_json_delta","partial_json":r#"{"append":true,"\u0061ppend":false}"#})),close(0),stop("tool_use"),complete(),
    ]).unwrap_err();
    assert_eq!(
        error.reason(),
        Some(ModelErrorReason::MalformedToolArguments)
    );
}

#[test]
fn terminal_reasons_keep_usage_and_discard_truncated_tools() {
    for (reason, expected, compact) in [
        ("max_tokens", ModelErrorReason::OutputLimitReached, false),
        (
            "model_context_window_exceeded",
            ModelErrorReason::ContextWindowExceeded,
            true,
        ),
        ("refusal", ModelErrorReason::ModelRefusal, false),
        ("pause_turn", ModelErrorReason::ProviderPaused, false),
    ] {
        for close_block in [false, true] {
            let mut turn = Turn::default();
            let mut frames = vec![
                start(),
                begin(
                    0,
                    json!({"type":"tool_use", "id":"cut", "name":"write", "input":{}}),
                ),
                delta(
                    0,
                    json!({"type":"input_json_delta", "partial_json":"{\"path\":"}),
                ),
            ];
            if close_block {
                frames.push(close(0));
            }
            frames.extend([stop(reason), complete()]);
            let error = feed(&mut turn, frames).unwrap_err();
            assert_eq!(error.reason(), Some(expected), "{reason}");
            assert_eq!(error.kind(), ModelErrorKind::RequestRejected);
            assert_eq!(error.can_compact_input(), compact);
            assert_eq!(
                error.usage(),
                Some(&TokenUsage::with_cached_and_write(11, Some(0), Some(7), 3))
            );
            assert!(turn.phase != Phase::Done);
            assert!(turn.blocks.is_empty());
        }
    }
}

#[test]
fn citations_and_server_tool_extensions_preserve_text_and_local_call_indexes() {
    for with_tool in [false, true] {
        let mut turn = Turn::default();
        let mut frames = vec![
            start(),
            json!({"type":"future_server_event", "private":"not logged"}),
            begin(
                0,
                json!({"type":"server_tool_use", "id":"server-call", "name":"web_search", "input":{}}),
            ),
            delta(
                0,
                json!({"type":"input_json_delta", "partial_json":"{\"ignored\":"}),
            ),
            close(0),
            begin(
                1,
                json!({"type":"web_search_tool_result", "tool_use_id":"server-call", "content":[]}),
            ),
            close(1),
            begin(
                2,
                json!({"type":"text", "text":"answer", "citations":[{"type":"web_search_result_location", "url":"https://example.test"}]}),
            ),
            delta(
                2,
                json!({"type":"citations_delta", "citation":{"future":"metadata"}}),
            ),
            close(2),
        ];
        if with_tool {
            frames.extend([
                begin(
                    3,
                    json!({"type":"tool_use", "id":"local-call", "name":"read", "input":{}}),
                ),
                close(3),
            ]);
        }
        frames.extend([
            stop(if with_tool { "tool_use" } else { "end_turn" }),
            complete(),
        ]);
        feed(&mut turn, frames).unwrap();
        assert!(turn.phase == Phase::Done);
        assert_eq!(turn.blocks.len(), if with_tool { 2 } else { 1 });
        assert_eq!(turn.calls.len(), usize::from(with_tool));
        assert!(matches!(&turn.blocks[0], AnthropicBlock::Text { text } if text == "answer"));
    }
}

#[test]
fn explicit_refusal_block_keeps_terminal_usage_and_never_accepts_local_tools() {
    for reason in ["end_turn", "tool_use"] {
        let mut turn = Turn::default();
        let updates = feed(&mut turn, [
            start(),
            begin(0, json!({"type":"text","text":"partial answer"})),
            close(0),
            begin(1, json!({"type":"refusal","refusal":"private provider text"})),
            close(1),
            begin(2, json!({"type":"tool_use","id":"must_not_run","name":"write","input":{}})),
            close(2),
            stop(reason),
            json!({"type":"message_delta","delta":{"stop_reason":null},"usage":{"output_tokens":23}}),
        ]).unwrap();
        assert_eq!(
            updates.first(),
            Some(&ModelContentUpdate::Snapshot("partial answer".into()))
        );
        assert_eq!(updates.last(), Some(&ModelContentUpdate::Withdrawn));
        assert!(
            turn.phase != Phase::Done,
            "only message_stop may end the stream"
        );
        // The refusal itself is not retained as a replayable block.
        assert_eq!(turn.blocks.len(), 2);
        let error = feed(&mut turn, [complete()]).unwrap_err();
        assert_eq!(error.reason(), Some(ModelErrorReason::ModelRefusal));
        assert_eq!(
            error.usage(),
            Some(&TokenUsage::with_cached_and_write(11, Some(0), Some(7), 23))
        );
        assert!(!error.is_retryable());
        assert!(turn.phase != Phase::Done, "no tool batch can be returned");
    }
}

#[test]
fn complete_usage_prefix_survives_same_chunk_bad_utf8_but_never_authorizes_tools() {
    for terminal in [false, true] {
        let mut frames = vec![
            start(),
            begin(
                0,
                json!({"type":"tool_use","id":"local","name":"read","input":{}}),
            ),
            close(0),
            stop("tool_use"),
        ];
        if terminal {
            frames.push(complete());
        }
        let mut chunk = frames
            .into_iter()
            .map(|frame| format!("data: {frame}\n\n"))
            .collect::<String>()
            .into_bytes();
        chunk.extend_from_slice(b"data: \xff\n\n");
        let mut turn = Turn::default();
        let mut decoder = SseDecoder::default();
        let mut observer = crate::model::IgnoreModelContent;
        let mut publisher = ContentPublisher::new(&mut observer);
        let error = turn
            .push_chunk(&mut decoder, &chunk, &mut publisher)
            .unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
        assert_eq!(
            error.reason(),
            Some(ModelErrorReason::ProviderResponseParse)
        );
        assert_eq!(
            error.usage(),
            Some(&TokenUsage::with_cached_and_write(11, Some(0), Some(7), 3))
        );
    }

    // An incomplete frame's usage is not provider-reported yet. Keep only
    // actual metered receipts from complete SSE events before the corrupt line.
    let mut chunk = format!("data: {}\n\ndata: {}\n", start(), stop("end_turn")).into_bytes();
    chunk.extend_from_slice(b"data: \xff\n\n");
    let mut turn = Turn::default();
    let mut decoder = SseDecoder::default();
    let mut observer = crate::model::IgnoreModelContent;
    let mut publisher = ContentPublisher::new(&mut observer);
    let error = turn
        .push_chunk(&mut decoder, &chunk, &mut publisher)
        .unwrap_err();
    assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
    assert_eq!(
        error.usage(),
        Some(&TokenUsage::with_cached_and_write(11, Some(0), Some(7), 1))
    );
}
