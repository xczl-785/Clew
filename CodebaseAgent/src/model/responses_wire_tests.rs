use super::configured::wire_tests::{mock, sse};
use crate::{
    ConfiguredModel, ConfiguredModelConfig, HistoryEntry, Model, ModelAuth, ModelProtocol,
    ModelRequest, ModelResponse,
};
use serde_json::{Value, json};
use std::time::Duration;

fn model(url: String, auth: ModelAuth) -> ConfiguredModel {
    ConfiguredModel::new(
        ConfiguredModelConfig::new(
            "qwen-local",
            url,
            auth,
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({"reasoning_effort":"none"}),
        )
        .unwrap()
        .with_protocol(ModelProtocol::Responses),
    )
}
fn request() -> ModelRequest {
    ModelRequest::new(
        "system".into(),
        vec![HistoryEntry::UserMessage("inspect".into())],
        Vec::new(),
    )
}
fn completed(output: Value) -> String {
    sse(
        json!({"type":"response.completed","response":{"id":"resp-1","model":"qwen-local","status":"completed","output":output,"usage":{"input_tokens":20,"output_tokens":5,"total_tokens":25}}}),
    )
}

#[tokio::test]
async fn custom_responses_sends_root_prompt_cache_key_by_default() {
    let body = completed(
        json!([{"id":"msg-1","type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}]),
    );
    let (url, worker) = mock(body, 200);
    let request = request().with_cache_root_thread_id(Some("root-thread".into()));
    model(url, ModelAuth::None).sample(request).await.unwrap();
    let (_, body) = worker.join().unwrap();
    assert_eq!(body["prompt_cache_key"], "root-thread");
    assert_eq!(body["store"], false);
}

#[tokio::test]
async fn completed_output_must_preserve_calls_missing_from_incremental_events() {
    let first = json!({"type":"function_call","id":"item-1","call_id":"call-1","name":"read_file","arguments":"{}"});
    let second = json!({"type":"function_call","id":"item-2","call_id":"call-2","name":"list_files","arguments":"{}"});
    let body = sse(json!({"type":"response.output_item.added","output_index":0,"item":first}))
        + &sse(
            json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{}"}),
        )
        + &sse(
            json!({"type":"response.completed","response":{"id":"resp-1","model":"qwen-local","status":"completed","output":[first,second],"usage":{"input_tokens":20,"output_tokens":5,"total_tokens":25}}}),
        );
    let (url, worker) = mock(body, 200);
    let response = model(url, ModelAuth::None).sample(request()).await.unwrap();
    let ModelResponse::ToolCalls(batch) = response else {
        panic!("expected tools")
    };
    let count = batch.len();
    worker.join().unwrap();
    assert_eq!(count, 2, "response.completed output must be authoritative");
}

#[tokio::test]
async fn terminal_text_usage_and_stateless_history_tool_wire_are_correct() {
    use crate::{
        CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ProviderCallId, ToolSpec,
    };
    let body = completed(
        json!([{"id":"msg-1","type":"message","role":"assistant","content":[{"type":"output_text","text":"完整中文回答"}]}]),
    );
    let (url, worker) = mock(body, 200);
    let request = ModelRequest::new(
        "instructions".into(),
        vec![
            HistoryEntry::CompactionSummary("accepted compact summary".into()),
            HistoryEntry::UserMessage("inspect".into()),
            HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
                CallId::new(900),
                ProviderCallId::new("wire-call"),
                "read_file",
                r#"{"path":"main.rs"}"#,
            )])),
            HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                CallId::new(900),
                "source text",
            )),
        ],
        vec![ToolSpec::new(
            "read_file",
            "Read source",
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        )],
    );
    let (response, usage) = model(url, ModelAuth::None)
        .sample_with_usage(request)
        .await
        .unwrap()
        .into_parts();
    assert_eq!(response, ModelResponse::final_text("完整中文回答"));
    assert_eq!(usage.unwrap().input_tokens(), 20);
    assert_eq!(usage.unwrap().output_tokens(), 5);
    let (headers, body) = worker.join().unwrap();
    assert!(headers.starts_with("POST /custom/v1/responses HTTP/1.1"));
    assert!(!headers.to_lowercase().contains("authorization:"));
    assert_eq!(body["store"], false);
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_output_tokens"], 512);
    assert!(body.get("previous_response_id").is_none());
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(body["reasoning"], json!({"effort":"none"}));
    // The checkpoint is history, separate from the stable instructions. Its
    // position must not reorder or duplicate the following Call/Output pair.
    assert_eq!(body["instructions"], "instructions");
    assert_eq!(
        body["input"],
        json!([
            {"role":"developer","content":super::history_projection::compaction_summary_context("accepted compact summary")},
            {"role":"user","content":"inspect"},
            {"type":"function_call","call_id":"wire-call","name":"read_file","arguments":r#"{"path":"main.rs"}"#},
            {"type":"function_call_output","call_id":"wire-call","output":"source text"}
        ])
    );
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["name"], "read_file");
    assert_eq!(body["tools"][0]["parameters"]["required"], json!(["path"]));
    assert!(!body.to_string().contains("900"));
}

#[tokio::test]
async fn responses_fail_closed_on_missing_terminal_bad_json_and_provider_failures() {
    for body in [
        sse(
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"partial"}),
        ),
        "data: {invalid}\n\n".into(),
        sse(json!({"type":"response.failed","response":{"id":"resp-1","status":"failed"}})),
        sse(json!({"type":"response.incomplete","response":{"id":"resp-1","status":"incomplete"}})),
        sse(
            json!({"type":"response.completed","response":{"id":"resp-1","status":"incomplete","output":[]}}),
        ),
    ] {
        let (url, worker) = mock(body, 200);
        assert_eq!(
            model(url, ModelAuth::None)
                .sample(request())
                .await
                .unwrap_err()
                .kind(),
            crate::ModelErrorKind::InvalidResponse
        );
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn responses_reject_reasoning_signatures_duplicate_calls_and_contradictory_deltas() {
    let call = json!({"type":"function_call","id":"item-1","call_id":"call-1","name":"read_file","arguments":"{}"});
    for body in [
        completed(json!([{"type":"reasoning","encrypted_content":"secret-signature"},call])),
        completed(json!([call, call])),
        sse(
            json!({"type":"response.function_call_arguments.done","output_index":0,"arguments":"{\"path\":\"different\"}"}),
        ) + &completed(json!([call])),
        sse(
            json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"different","name":"read_file","arguments":"{}"}}),
        ) + &completed(json!([call])),
        completed(
            json!([{"type":"function_call","call_id":"call-1","name":"read_file","arguments":"{}","thought_signatures":["state"]}]),
        ),
        completed(
            json!([{"type":"function_call","status":"in_progress","call_id":"call-1","name":"read_file","arguments":"{}"}]),
        ),
        completed(
            json!([{"type":"function_call","call_id":"call-1","name":"read_file","arguments":"{bad"}]),
        ),
        sse(
            json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{\"path\":\"a"}),
        ) + &completed(json!([call])),
        sse(
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","call_id":"different","name":"read_file"}}),
        ) + &completed(json!([call])),
        sse(
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"wrong"}),
        ) + &completed(
            json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}]),
        ),
    ] {
        let (url, worker) = mock(body, 200);
        assert_eq!(
            model(url, ModelAuth::None)
                .sample(request())
                .await
                .unwrap_err()
                .kind(),
            crate::ModelErrorKind::InvalidResponse
        );
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn responses_bearer_and_http_errors_follow_existing_classification() {
    for (status, kind, retryable) in [
        (401, crate::ModelErrorKind::Authentication, false),
        (400, crate::ModelErrorKind::RequestRejected, false),
        (429, crate::ModelErrorKind::RateLimited, true),
        (503, crate::ModelErrorKind::Unavailable, true),
    ] {
        let (url, worker) = mock("private-response-fake-key".into(), status);
        let error = model(url, ModelAuth::Bearer("test-token".into()))
            .sample(request())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), kind);
        assert_eq!(
            error.facts(),
            Some(crate::ModelFailureFacts::HttpStatus(status))
        );
        assert!(!format!("{error:?}").contains("private-response-fake-key"));
        assert_eq!(error.is_retryable(), retryable);
        assert!(
            worker
                .join()
                .unwrap()
                .0
                .to_lowercase()
                .contains("authorization: bearer test-token")
        );
    }
}

#[tokio::test]
async fn off_stream_keeps_optional_event_ids_and_selected_done_field_comparison() {
    let done = json!({"type":"function_call","id":"item-1","call_id":"call-1","name":"read_file","arguments":"{ \"path\": \"main.rs\" }","status":"in_progress","vendor_metadata":"old"});
    let mut final_item = done.clone();
    final_item["status"] = json!("completed");
    final_item["vendor_metadata"] = json!("new");
    let body =
        sse(json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{ "}))
            + &sse(json!({"type":"response.output_item.done","output_index":0,"item":done}))
            + &completed(json!([final_item]));
    let (url, worker) = mock(body, 200);
    let response = model(url, ModelAuth::None).sample(request()).await.unwrap();
    let ModelResponse::ToolCalls(batch) = response else {
        panic!("expected tools")
    };
    assert_eq!(batch.intents()[0].arguments(), "{\"path\":\"main.rs\"}");
    worker.join().unwrap();
}

#[tokio::test]
async fn off_stream_does_not_adopt_native_empty_output_or_metadata_events() {
    let done = json!({"type":"function_call","id":"item-1","call_id":"call-1","name":"read_file","arguments":"{}"});
    for body in [
        sse(json!({"type":"response.output_item.done","output_index":0,"item":done}))
            + &completed(json!([])),
        sse(json!({"type":"response.queued","response":{"id":"resp-1"}}))
            + &completed(json!([done])),
        sse(
            json!({"type":"response.reasoning_summary_text.delta","output_index":0,"item_id":"item-1","summary_index":0,"delta":"private"}),
        ) + &completed(json!([done])),
    ] {
        let (url, worker) = mock(body, 200);
        assert_eq!(
            model(url, ModelAuth::None)
                .sample(request())
                .await
                .unwrap_err()
                .kind(),
            crate::ModelErrorKind::InvalidResponse
        );
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn completed_stream_with_failure_details_never_returns_a_tool_batch() {
    for field in ["error", "incomplete_details"] {
        let mut response = json!({"id":"resp-1","status":"completed","output":[{"type":"function_call","call_id":"call","name":"read_file","arguments":"{}"}]});
        response[field] = json!({"message":"private-failure-details"});
        let (url, worker) = mock(
            sse(json!({"type":"response.completed","response":response})),
            200,
        );
        let error = model(url, ModelAuth::None)
            .sample(request())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), crate::ModelErrorKind::InvalidResponse);
        assert!(!format!("{error:?}").contains("private-failure-details"));
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn responses_preview_arrives_before_terminal_and_late_commentary_clears_it() {
    use super::configured::wire_tests::{Capture, gated_sse};
    use crate::ModelContentUpdate::*;
    for commentary in [false, true] {
        let prefix = sse(
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"hello"}),
        );
        let mut item = json!({"id":"msg","type":"message","role":"assistant","content":[{"type":"output_text","text":"hello"}]});
        if commentary {
            item["phase"] = json!("commentary");
        }
        let suffix = sse(json!({"type":"response.output_item.done","output_index":0,"item":item}))
            + &completed(json!([item]));
        let (url, release, worker) = gated_sse(prefix, suffix);
        let mut observer = Capture {
            updates: vec![],
            release: Some(release),
        };
        let result = model(url, ModelAuth::None)
            .sample_observed(request(), &mut observer)
            .await;
        if commentary {
            assert!(result.is_err(), "commentary alone is not a final answer");
        } else {
            result.unwrap();
        }
        worker.join().unwrap();
        assert_eq!(observer.updates[0], Snapshot("hello".into()));
        assert_eq!(
            observer
                .updates
                .iter()
                .rev()
                .find(|update| matches!(update, Snapshot(_))),
            Some(&Snapshot(if commentary { "" } else { "hello" }.into()))
        );
    }
}

#[tokio::test]
async fn process_stream_off_commentary_arrives_before_terminal_and_survives_tools() {
    use super::configured::wire_tests::{Capture, gated_sse};
    use crate::ModelContentUpdate::*;
    let progress = json!({"type":"message","id":"progress","role":"assistant","phase":"commentary","content":[]});
    let call = json!({"type":"function_call","id":"tool","call_id":"call","name":"read_file","arguments":"{}"});
    let prefix = sse(json!({"type":"response.output_item.added","output_index":0,"item":progress}))
        + &sse(
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"checking"}),
        )
        + &sse(json!({"type":"response.output_item.added","output_index":1,"item":call}));
    let mut accepted = progress;
    accepted["content"] = json!([{"type":"output_text","text":"checking complete"}]);
    let suffix = completed(json!([accepted, call]));
    let (url, release, worker) = gated_sse(prefix, suffix);
    let mut observer = Capture {
        updates: vec![],
        release: Some(release),
    };
    let sample = model(url, ModelAuth::None)
        .sample_observed(request(), &mut observer)
        .await
        .unwrap();
    worker.join().unwrap();
    let updates = observer
        .updates
        .iter()
        .filter_map(|update| match update {
            ProcessSnapshot(messages) => Some(messages),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(updates.first().unwrap()[0].content, "checking");
    assert_eq!(updates.first().unwrap()[0].process_index, None);
    assert_eq!(updates.last().unwrap()[0].content, "checking complete");
    assert_eq!(updates.last().unwrap()[0].process_index, Some(0));
    let withdrawn = observer
        .updates
        .iter()
        .position(|update| matches!(update, Withdrawn))
        .unwrap();
    assert!(
        observer.updates[withdrawn + 1..]
            .iter()
            .any(|update| matches!(update, ProcessSnapshot(_)))
    );
    let (_, state) = sample.response.into_assistant_parts();
    assert_eq!(state.process_messages, ["checking complete"]);
}

#[tokio::test]
async fn observed_partial_response_still_fails_without_terminal() {
    use super::configured::wire_tests::Capture;
    use crate::ModelContentUpdate;
    let (url, worker) = mock(
        sse(
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"unfinished"}),
        ),
        200,
    );
    let mut observer = Capture {
        updates: vec![],
        release: None,
    };
    let result = model(url, ModelAuth::None)
        .sample_observed(request(), &mut observer)
        .await;
    worker.join().unwrap();
    assert!(result.is_err());
    assert_eq!(
        observer.updates,
        vec![ModelContentUpdate::Snapshot("unfinished".into())]
    );
}

#[tokio::test]
async fn process_reply_off_commentary_is_not_part_of_final_answer() {
    let body = completed(json!([
        {"id":"progress","type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking files"}]},
        {"id":"final","type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer"}]}
    ]));
    let (url, worker) = mock(body, 200);
    let response = model(url, ModelAuth::None).sample(request()).await.unwrap();
    worker.join().unwrap();
    let (reply, state) = response.into_assistant_parts();
    assert_eq!(reply, ModelResponse::final_text("answer"));
    assert_eq!(state.process_messages, ["checking files"]);
}

#[tokio::test]
async fn process_reply_off_preserves_early_commentary_when_terminal_omits_phase() {
    let progress = json!({"id":"progress","type":"message","role":"assistant","content":[{"type":"output_text","text":"checking"}]});
    let mut early = progress.clone();
    early["phase"] = json!("commentary");
    let body = sse(json!({"type":"response.output_item.done","output_index":0,"item":early}))
        + &completed(json!([
            progress,
            {"id":"final","type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}
        ]));
    let (url, worker) = mock(body, 200);
    let response = model(url, ModelAuth::None).sample(request()).await.unwrap();
    worker.join().unwrap();
    let (reply, state) = response.into_assistant_parts();
    assert_eq!(reply, ModelResponse::final_text("answer"));
    assert_eq!(state.process_messages, ["checking"]);
}
