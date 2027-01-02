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
async fn responses_reject_reasoning_signatures_duplicate_calls_and_conflicting_closed_arguments() {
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
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","call_id":"different","name":"read_file"}}),
        ) + &completed(json!([call])),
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
async fn off_stream_does_not_adopt_native_empty_output_or_reasoning_events() {
    let done = json!({"type":"function_call","id":"item-1","call_id":"call-1","name":"read_file","arguments":"{}"});
    for body in [
        sse(json!({"type":"response.output_item.done","output_index":0,"item":done}))
            + &completed(json!([])),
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

fn stream_limit() -> String {
    sse(
        json!({"type":"error","error":{"code":"rate_limit_exceeded","message":"PRIVATE upstream detail"}}),
    )
}

#[tokio::test]
async fn responses_terminal_errors_use_structured_facts_and_do_not_leak() {
    use crate::{ModelErrorKind as Kind, ModelErrorReason as Reason, ModelFailureFacts};
    for (status, body, expected_kind, expected_reason, retry) in [
        (
            200,
            stream_limit(),
            Kind::RateLimited,
            Some(Reason::ResponsesStreamRateLimit),
            true,
        ),
        (
            200,
            sse(json!({"type":"error","code":"slow_down","message":"PRIVATE"})),
            Kind::RateLimited,
            Some(Reason::ResponsesStreamRateLimit),
            true,
        ),
        (
            200,
            sse(
                json!({"type":"response.failed","response":{"status":"failed","error":{"code":"rate_limit_exceeded","message":"PRIVATE"}}}),
            ),
            Kind::RateLimited,
            Some(Reason::ResponsesStreamRateLimit),
            true,
        ),
        (
            200,
            sse(
                json!({"type":"response.failed","response":{"status":"failed","error":{"code":"insufficient_quota","type":"rate_limit_error","message":"PRIVATE"}}}),
            ),
            Kind::RequestRejected,
            Some(Reason::ProviderQuotaExhausted),
            false,
        ),
        (
            429,
            json!({"error":{"type":"insufficient_quota","message":"PRIVATE"}}).to_string(),
            Kind::RequestRejected,
            Some(Reason::ProviderQuotaExhausted),
            false,
        ),
        (
            429,
            json!({"error":{"code":"rate_limit_exceeded","message":"PRIVATE"}}).to_string(),
            Kind::RateLimited,
            None,
            true,
        ),
        (
            200,
            sse(json!({"type":"error","error":{"code":"invalid_api_key","message":"PRIVATE"}})),
            Kind::Authentication,
            Some(Reason::ResponsesServiceFailure),
            false,
        ),
        (
            200,
            sse(
                json!({"type":"error","error":{"code":"UNKNOWN_PRIVATE","message":"PRIVATE rate_limit_exceeded"}}),
            ),
            Kind::Unavailable,
            Some(Reason::ResponsesServiceFailure),
            false,
        ),
        (
            200,
            "data: {broken}\n\n".to_owned(),
            Kind::InvalidResponse,
            Some(Reason::ProviderResponseParse),
            false,
        ),
        (
            200,
            sse(json!({"type":"error","error":"rate_limit_exceeded"})),
            Kind::InvalidResponse,
            Some(Reason::ProviderResponseParse),
            false,
        ),
        (
            200,
            sse(json!({"type":"response.created","response":{"id":"real"}}))
                + &sse(
                    json!({"type":"response.failed","response":{"id":"different","error":{"code":"rate_limit_exceeded"}}}),
                ),
            Kind::InvalidResponse,
            Some(Reason::ProviderResponseParse),
            false,
        ),
    ] {
        if status == 429 {
            let (url, worker) = super::configured::wire_tests::mock_json(body.clone(), status);
            let error = loopback_sdk(url).sample(request()).await.unwrap_err();
            worker.join().unwrap();
            assert_eq!(error.kind(), expected_kind);
            assert_eq!(error.reason(), expected_reason);
            assert_eq!(error.facts(), Some(ModelFailureFacts::HttpStatus(429)));
            assert_eq!(error.is_retryable(), retry);
            assert!(!format!("{error:?}").contains("PRIVATE"));
        }
        let (url, worker) = if status == 429 {
            super::configured::wire_tests::mock_json(body, status)
        } else {
            mock(body, status)
        };
        let error = model(url, ModelAuth::None)
            .sample(request())
            .await
            .unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.kind(), expected_kind, "{error:?}");
        assert_eq!(error.reason(), expected_reason);
        assert_eq!(error.is_retryable(), retry);
        assert_eq!(
            error.facts(),
            (status == 429).then_some(ModelFailureFacts::HttpStatus(429))
        );
        assert!(!format!("{error:?}").contains("PRIVATE"));
    }
}

fn loopback_sdk(url: String) -> crate::ProductionModel {
    let config = ConfiguredModelConfig::new(
        "gpt-5.4",
        url,
        ModelAuth::Bearer("synthetic-key".into()),
        Duration::from_secs(2),
        Duration::from_secs(3),
        512,
        json!({}),
    )
    .unwrap()
    .with_protocol(ModelProtocol::Responses)
    .with_reasoning(crate::ReasoningOptions {
        dialect: None,
        policy: crate::ReasoningPolicy::ServiceDefault,
    })
    .unwrap();
    crate::ProductionModel::new(crate::ProductionModelConfig::Sdk(
        crate::SdkModelConfig::new(crate::SdkProvider::OpenAI, config).unwrap(),
    ))
}

fn retrying_agent<M: Model + Send>(
    model: M,
    id: crate::SessionIdentity,
    repo: crate::RepositoryBinding,
    store: crate::JsonlThreadStore,
    delay: Duration,
    deadline: Duration,
) -> crate::Agent<M, crate::ToolRegistry> {
    crate::Agent::with_tool_executor(
        model,
        crate::ToolRegistry::new(repo),
        crate::AgentLimits::new(1, 1024 * 1024).unwrap(),
        id,
    )
    .with_thread_store(store)
    .unwrap()
    .with_model_request_timing(
        crate::ModelRequestTiming::new(Duration::from_millis(100), deadline).unwrap(),
    )
    .with_model_retry_policy(crate::ModelRetryPolicy::new(3, delay).unwrap())
    .unwrap()
}

fn read_call(id: &str) -> Value {
    json!({"id":id,"type":"function_call","status":"completed","call_id":id,"name":"read_file",
        "arguments":r#"{"path":"main.rs","start_line":1,"end_line":1}"#})
}

fn fixture() -> (
    tempfile::TempDir,
    crate::RepositoryBinding,
    crate::JsonlThreadStore,
) {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("repo")).unwrap();
    std::fs::write(temp.path().join("repo/main.rs"), "fn main() {}\n").unwrap();
    let repo = crate::RepositoryBinding::new(temp.path().join("repo")).unwrap();
    let store =
        crate::JsonlThreadStore::create(temp.path().join("thread.jsonl"), "child", &repo).unwrap();
    (temp, repo, store)
}

#[tokio::test]
async fn sdk_stream_rate_limit_retries_only_the_current_sample_and_never_replays_tools() {
    use super::configured::wire_tests::mock_sse_sequence;
    use crate::TraceEvent;
    let (temp, repo, store) = fixture();
    let (url, worker) = mock_sse_sequence(vec![
        completed(json!([read_call("committed-read")])),
        sse(
            json!({"type":"response.output_item.done","output_index":0,"item":read_call("unaccepted-read")}),
        ) + &stream_limit(),
        completed(
            json!([{"id":"message","type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}]),
        ),
    ]);
    let mut agent = retrying_agent(
        loopback_sdk(url),
        crate::SessionIdentity::new("child", "session").unwrap(),
        repo,
        store,
        Duration::from_millis(5),
        Duration::from_secs(4),
    );
    assert_eq!(
        agent.run_turn("read main.rs").await.unwrap().content(),
        "done"
    );
    let requests = worker.join().unwrap();
    assert_eq!(requests[1].1, requests[2].1);
    let records = agent.trace_records();
    assert!(
        records
            .iter()
            .any(|r| r.step_id().is_some_and(|s| s.value() == 2)
                && matches!(r.event(), TraceEvent::ModelRetryStarted { attempt: 2 }))
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| matches!(r.event(), TraceEvent::ToolStarted { .. }))
            .count(),
        1
    );
    let log = std::fs::read_to_string(temp.path().join("thread.jsonl")).unwrap();
    assert_eq!(log.matches(r#""event":"function_call_output""#).count(), 1);
    assert!(!log.contains("unaccepted-read"));
    assert!(!log.contains("PRIVATE"));
}

#[tokio::test]
async fn rate_limit_exhaustion_reports_real_child_watermark_and_safe_category_to_parent() {
    use super::configured::wire_tests::mock_sse_sequence;
    let (temp, repo, store) = fixture();
    let (url, worker) = mock_sse_sequence(vec![
        completed(json!([read_call("committed-read")])),
        stream_limit(),
        stream_limit(),
        stream_limit(),
    ]);
    let mut parent =
        crate::subagents::SubagentRuntime::new("parent", 1, crate::ToolExecutionRuntime::new(2));
    parent
        .create(
            "work",
            crate::SessionIdentity::new("child", "session").unwrap(),
            crate::TurnInput::new("initial", "read main.rs").unwrap(),
            |id| {
                Ok(retrying_agent(
                    model(url, ModelAuth::None),
                    id,
                    repo,
                    store,
                    Duration::from_millis(5),
                    Duration::from_secs(4),
                ))
            },
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), parent.wait_for_turn("child"))
        .await
        .unwrap()
        .unwrap();
    let requests = worker.join().unwrap();
    assert!(requests[1..].windows(2).all(|p| p[0].1 == p[1].1));
    let notices = parent.parent_inbox().unrecorded();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].source.turn_id, Some(1));
    assert_eq!(
        serde_json::from_str::<Value>(&notices[0].content).unwrap(),
        json!({
            "status": "failed",
            "error_code": "model_rate_limited",
            "last_persisted_tool_step": 1,
            "execution": [{"step":1, "call_id":1, "tool":"read_file","status":"completed","execution":"completed"}],
            "recorded_trigger_ids": ["initial"],
            "sampled_trigger_ids": ["initial"]
        })
    );
    let (url, parent_request) = mock(
        completed(
            json!([{"id":"parent-reply","type":"message","role":"assistant",
            "content":[{"type":"output_text","text":"read child status"}]}]),
        ),
        200,
    );
    let mut parent_agent = crate::Agent::new(
        model(url, ModelAuth::None),
        crate::AgentLimits::new(1, 1024 * 1024).unwrap(),
        crate::SessionIdentity::new("parent", "root-session").unwrap(),
    )
    .with_collaboration_inbox(parent.parent_inbox());
    parent_agent.run_turn("check delegated work").await.unwrap();
    let (_, parent_wire) = parent_request.join().unwrap();
    let input = parent_wire["input"].to_string();
    assert!(input.contains("model_rate_limited") && input.contains("last_persisted_tool_step"));
    assert!(!input.contains("PRIVATE") && !input.contains("fn main()"));
    parent.shutdown().await;
    let log = std::fs::read_to_string(temp.path().join("thread.jsonl")).unwrap();
    assert_eq!(log.matches(r#""event":"function_call_output""#).count(), 1);
    assert_eq!(log.matches(r#""event":"turn_failed""#).count(), 1);
    assert!(!log.contains("PRIVATE"));
}

#[tokio::test]
async fn stream_limit_backoff_respects_stop_and_preserves_next_attempt_deadline() {
    use super::configured::wire_tests::mock_sse_sequence;
    use crate::{
        ObservationDeliveryError, RunObservation, RunObserver, TraceEvent, TurnCancellation,
        TurnError,
    };
    struct CancelOnceScheduled(TurnCancellation);
    impl RunObserver for CancelOnceScheduled {
        fn observe(
            &mut self,
            observation: &RunObservation,
        ) -> Result<(), ObservationDeliveryError> {
            if matches!(observation, RunObservation::Trace(trace)
                if matches!(trace.event(), TraceEvent::ModelRetryScheduled { .. }))
            {
                self.0.cancel();
            }
            Ok(())
        }
    }
    for stop in [true, false] {
        let (_temp, repo, store) = fixture();
        let mut replies = vec![stream_limit()];
        if !stop {
            replies.push(completed(json!([{
                "id":"message", "type":"message", "role":"assistant",
                "content":[{"type":"output_text","text":"recovered"}]
            }])));
        }
        let (url, worker) = mock_sse_sequence(replies);
        let cancellation = TurnCancellation::new();
        let mut agent = retrying_agent(
            model(url, ModelAuth::None),
            crate::SessionIdentity::new("child", "session").unwrap(),
            repo,
            store,
            Duration::from_secs(2),
            Duration::from_millis(600),
        );
        if stop {
            agent = agent.with_run_observer(CancelOnceScheduled(cancellation.clone()));
        }
        let result = agent
            .run_turn_with_cancellation("read main.rs", &cancellation)
            .await;
        if stop {
            assert!(matches!(result, Err(TurnError::Cancelled)), "{result:?}");
        } else {
            assert_eq!(result.unwrap().content(), "recovered");
        }
        let captured = worker.join().unwrap();
        assert_eq!(captured.len(), if stop { 1 } else { 2 });
        if !stop {
            assert_eq!(
                captured[0].1, captured[1].1,
                "retry must send the same request"
            );
        }
        assert_eq!(
            agent
                .trace_records()
                .iter()
                .filter(|r| matches!(r.event(), TraceEvent::ModelRetryScheduled { .. }))
                .count(),
            1
        );
        assert_eq!(
            agent
                .trace_records()
                .iter()
                .filter(|r| matches!(r.event(), TraceEvent::ModelRetryStarted { attempt: 2 }))
                .count(),
            usize::from(!stop)
        );
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|r| matches!(r.event(), TraceEvent::ToolStarted { .. }))
        );
    }
}

#[tokio::test]
async fn permanent_or_malformed_sse_stops_after_the_first_model_attempt() {
    use crate::{ModelErrorKind, TraceEvent, TurnError};
    for (body, kind) in [
        (
            sse(json!({"type":"error","code":"insufficient_quota"})),
            ModelErrorKind::RequestRejected,
        ),
        (
            sse(json!({"type":"error","code":"invalid_api_key"})),
            ModelErrorKind::Authentication,
        ),
        (
            sse(json!({"type":"error","code":"unknown_provider_error"})),
            ModelErrorKind::Unavailable,
        ),
        (
            "data: {invalid}\n\n".to_owned(),
            ModelErrorKind::InvalidResponse,
        ),
    ] {
        let (_temp, repo, store) = fixture();
        let (url, worker) = mock(body, 200);
        let mut agent = retrying_agent(
            model(url, ModelAuth::None),
            crate::SessionIdentity::new("child", "session").unwrap(),
            repo,
            store,
            Duration::from_millis(5),
            Duration::from_secs(4),
        );
        assert!(matches!(agent.run_turn("read main.rs").await,
            Err(TurnError::Model { kind: actual, .. }) if actual == kind));
        worker.join().unwrap();
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|r| matches!(r.event(), TraceEvent::ModelRetryScheduled { .. }))
        );
    }
}

#[tokio::test]
async fn responses_off_failure_replay_preserves_the_precise_redacted_reason() {
    use crate::ModelErrorReason::*;
    let tool = json!({"type":"function_call","id":"item-1","call_id":"PRIVATE_ID","name":"read_file","arguments":"{}"});
    let mut missing_name = tool.clone();
    missing_name["name"] = Value::Null;
    let mut malformed = tool.clone();
    malformed["arguments"] = json!("{PRIVATE_ARGUMENT");
    let mut non_text = tool.clone();
    non_text["arguments"] = json!({"PRIVATE_ARGUMENT":"raw"});
    for (body, reason) in [
        (completed(json!([])), EmptyResponse),
        (completed(json!([missing_name])), IncompleteToolIdentity),
        (completed(json!([malformed])), MalformedToolArguments),
        (completed(json!([non_text])), MalformedToolArguments),
        (completed(json!([tool, tool])), DuplicateToolCallId),
        (
            sse(
                json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":{"PRIVATE_ARGUMENT":"raw"}}),
            ),
            MalformedToolArguments,
        ),
        (
            sse(
                json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"PRIVATE_TEXT"}),
            ),
            MissingTerminalEvent,
        ),
        (
            "data: {PRIVATE_INVALID}\n\n".to_owned(),
            ProviderResponseParse,
        ),
    ] {
        let (url, worker) = mock(body, 200);
        let error = model(url, ModelAuth::None)
            .sample(request())
            .await
            .unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.reason(), Some(reason), "{error:?}");
        assert!(!format!("{error:?}").contains("PRIVATE"));
    }
}

#[test]
fn incompatible_reasoning_extension_is_not_a_response_parse_failure() {
    for extra in [
        json!({"reasoning_effort":"high"}),
        json!({"thinking":{"type":"enabled"}}),
        json!({"reasoning":{"effort":"high"}}),
    ] {
        let error = super::responses::request_body(&request(), "fixture", 512, &extra).unwrap_err();
        assert_eq!(
            error.reason(),
            Some(crate::ModelErrorReason::UnsupportedReasoningEffort)
        );
        assert!(!error.is_retryable());
    }
}

fn scoped_config(url: String, native: bool) -> ConfiguredModelConfig {
    ConfiguredModelConfig::new(
        "fixture",
        url,
        ModelAuth::None,
        Duration::from_secs(2),
        Duration::from_secs(5),
        512,
        json!({}),
    )
    .unwrap()
    .with_protocol(ModelProtocol::Responses)
    .with_reasoning(crate::ReasoningOptions {
        dialect: None,
        policy: if native {
            crate::ReasoningPolicy::ServiceDefault
        } else {
            crate::ReasoningPolicy::Off
        },
    })
    .unwrap()
}

#[tokio::test]
async fn responses_batch_admission_precedes_all_tool_execution() {
    use super::configured::wire_tests::mock_sse_sequence;
    use crate::TraceEvent;
    for native in [false, true] {
        for case in [
            "valid",
            "name",
            "namespace",
            "status",
            "reopened",
            "duplicate_argument",
            "extensions",
            "refusal",
        ] {
            let (_temp, repo, store) = fixture();
            let mut item = read_call("read");
            if case == "duplicate_argument" {
                item["arguments"] = json!(
                    r#"{"path":"main.rs","p\u0061th":"main.rs","start_line":1,"end_line":1}"#
                );
            }
            let mut done = item.clone();
            match case {
                "name" => done["name"] = json!("other"),
                "namespace" => done["namespace"] = json!("other"),
                "status" => done["status"] = json!("in_progress"),
                "extensions" => {
                    done["vendor_field"] = json!("old");
                    item["vendor_field"] = json!("new");
                }
                _ => {}
            }
            let mut stream =
                sse(json!({"type":"response.output_item.done","output_index":0,"item":done}));
            if case == "extensions" {
                stream +=
                    &sse(json!({"type":"acme:trace_event","output_index":99,"text":"ignored"}));
            }
            if case == "reopened" {
                stream +=
                    &sse(json!({"type":"response.output_item.added","output_index":0,"item":item}));
            }
            let mut output = vec![item];
            if case == "refusal" {
                output.push(json!({"id":"m","type":"message","role":"assistant","content":[{"type":"refusal","refusal":"no"}]}));
            }
            stream += &completed(json!(output));
            let admitted = matches!(case, "valid" | "status" | "extensions");
            let mut streams = vec![stream];
            if admitted {
                streams.push(completed(json!([{"id":"m","type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}])));
            }
            let (url, worker) = mock_sse_sequence(streams);
            let mut agent = retrying_agent(
                ConfiguredModel::new(scoped_config(url, native)),
                crate::SessionIdentity::new("child", "session").unwrap(),
                repo,
                store,
                Duration::from_millis(5),
                Duration::from_secs(6),
            );
            let result = agent.run_turn("read main.rs").await;
            assert_eq!(
                result.is_ok(),
                admitted,
                "mode={native}, {case}, {:?}",
                result.err()
            );
            assert_eq!(
                agent
                    .trace_records()
                    .iter()
                    .filter(|r| matches!(r.event(), TraceEvent::ToolStarted { .. }))
                    .count(),
                usize::from(admitted),
                "{native}, {case}"
            );
            worker.join().unwrap();
        }
    }
}

#[tokio::test]
async fn partial_answer_is_progress_and_survives_scoped_and_portable_history() {
    let progress = json!({"id":"first","type":"message","role":"assistant","phase":"partial_answer","content":[{"type":"output_text","text":"A"}]});
    let answer = json!({"id":"last","type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"B"}]});
    for native in [false, true] {
        let (url, worker) = mock(completed(json!([progress])), 200);
        let error = ConfiguredModel::new(scoped_config(url, native))
            .sample(request())
            .await
            .unwrap_err();
        assert_eq!(error.reason(), Some(crate::ModelErrorReason::EmptyResponse));
        worker.join().unwrap();

        let (url, worker) = mock(completed(json!([progress, answer])), 200);
        let cfg = scoped_config(url, native);
        let reply = ConfiguredModel::new(cfg.clone())
            .sample(request())
            .await
            .unwrap();
        worker.join().unwrap();
        let (reply, state) = reply.into_assistant_parts();
        assert_eq!(reply, ModelResponse::final_text("B"));
        assert_eq!(state.process_messages(1, false)[0].1, "A");
        let history = vec![HistoryEntry::AssistantMessageWithState {
            content: "B".into(),
            state,
        }];
        let req = ModelRequest::new("system".into(), history, Vec::new());
        for same in [true, false] {
            let target = if same {
                cfg.clone()
            } else {
                scoped_config("https://elsewhere.invalid/v1".into(), native)
            };
            let mut body =
                super::responses::configured_request_body(&req, &target, "fixture").unwrap();
            assert_eq!(
                body["input"][0]["phase"],
                if native {
                    "partial_answer"
                } else {
                    "commentary"
                }
            );
            assert_eq!(body["input"][1]["phase"], "final_answer");
            assert_eq!(body["input"][0].get("id").is_some(), same && native);
            super::responses::map_openai_progress(body["input"].as_array_mut().unwrap());
            assert_eq!(body["input"][0]["phase"], "commentary");
        }
    }
}

#[tokio::test]
async fn partial_input_metering_informs_capacity_without_inventing_output() {
    let event = json!({"type":"response.completed","response":{"status":"completed","id":"r","usage":{"input_tokens":37},"output":[{"id":"message","type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}]}});
    for native in [false, true] {
        let (url, worker) = mock(sse(event.clone()), 200);
        let reply = ConfiguredModel::new(scoped_config(url, native))
            .sample_with_usage(request())
            .await
            .unwrap();
        worker.join().unwrap();
        assert_eq!(reply.context_input(), Some(37));
        assert_eq!(reply.into_parts().1, None);
    }
}

#[test]
fn response_tool_bytes_are_strict_even_when_a_utf8_scalar_crosses_chunks() {
    let mut item = read_call("read");
    item["arguments"] = json!(r#"{"path":"ZZZ"}"#);
    let mut bytes = completed(json!([item])).into_bytes();
    let offset = bytes.windows(3).position(|w| w == b"ZZZ").unwrap();
    for replacement in ["\u{4e2d}", "\u{fffd}"] {
        bytes[offset..offset + 3].copy_from_slice(replacement.as_bytes());
        let mut decoder = super::chat_wire::SseDecoder::default();
        assert!(decoder.push(&bytes[..offset + 1]).unwrap().is_empty());
        let events = decoder.push(&bytes[offset + 1..]).unwrap();
        let response = responses_protocol::Session::new(responses_protocol::Mode::Native)
            .push(&events[0])
            .unwrap()
            .unwrap();
        let scope = scoped_config("https://fixture.invalid/v1".into(), true).responses_scope();
        let (reply, _) = super::accept_responses_reply(scope, response)
            .unwrap()
            .into_assistant_parts();
        let ModelResponse::ToolCalls(batch) = reply else {
            panic!("missing tools")
        };
        assert!(batch.intents()[0].arguments().contains(replacement));
    }
    bytes[offset] = 0xff;
    assert!(
        super::chat_wire::SseDecoder::default()
            .push(&bytes)
            .is_err()
    );
}

#[tokio::test]
async fn responses_incomplete_terminal_preserves_usage_without_admitting_calls() {
    for native in [true, false] {
        for truncated in [
            json!({"type":"function_call","id":"f","call_id":"c","name":"read_file","arguments":"{\"path\":","status":"incomplete"}),
            json!({"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":"partial answer"}],"status":"incomplete"}),
        ] {
            for (reason, expected) in [
                (
                    "max_output_tokens",
                    crate::ModelErrorReason::OutputLimitReached,
                ),
                ("content_filter", crate::ModelErrorReason::ModelRefusal),
                (
                    "context_length_exceeded",
                    crate::ModelErrorReason::ContextWindowExceeded,
                ),
                (
                    "context_window_exceeded",
                    crate::ModelErrorReason::ContextWindowExceeded,
                ),
                (
                    "model_context_window_exceeded",
                    crate::ModelErrorReason::ContextWindowExceeded,
                ),
            ] {
                let body = sse(
                    json!({"type":"response.output_item.done","output_index":0,"item":truncated}),
                ) + &sse(json!({
                    "type":"response.incomplete","response":{"id":"r","status":"incomplete","output":[truncated],
                    "incomplete_details":{"reason":reason},"usage":{"input_tokens":42,"output_tokens":16384}}
                }));
                let (url, worker) = mock(body, 200);
                let error = ConfiguredModel::new(scoped_config(url, native))
                    .sample(request())
                    .await
                    .unwrap_err();
                assert_eq!(error.reason(), Some(expected));
                assert_eq!(
                    error.can_compact_input(),
                    expected == crate::ModelErrorReason::ContextWindowExceeded
                );
                assert_eq!(
                    error.usage().copied(),
                    Some(crate::TokenUsage::new(42, 16384))
                );
                worker.join().unwrap();
            }
        }
    }
}

#[tokio::test]
async fn incomplete_batch_leaves_no_call_in_next_turn_request_or_persistent_history() {
    use super::configured::wire_tests::mock_sse_sequence;
    use crate::TraceEvent;
    for native in [true, false] {
        let (temp, repo, store) = fixture();
        let valid = read_call("completed-but-unaccepted");
        let mut truncated = read_call("truncated-unaccepted");
        truncated["status"] = json!("incomplete");
        truncated["arguments"] = json!("{\"path\":");
        let first = sse(json!({"type":"response.output_item.done","output_index":0,"item":valid}))
            + &sse(json!({"type":"response.output_item.done","output_index":1,"item":truncated}))
            + &sse(
                json!({"type":"response.incomplete","response":{"id":"r","status":"incomplete","output":[valid,truncated],"incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":42,"output_tokens":100}}}),
            );
        let second = completed(
            json!([{"id":"m","type":"message","role":"assistant","content":[{"type":"output_text","text":"continued"}]}]),
        );
        let (url, worker) = mock_sse_sequence(vec![first, second]);
        let mut agent = retrying_agent(
            ConfiguredModel::new(scoped_config(url, native)),
            crate::SessionIdentity::new("child", "session").unwrap(),
            repo,
            store,
            Duration::from_millis(5),
            Duration::from_secs(6),
        );
        assert!(agent.run_turn("read main.rs").await.is_err());
        assert!(agent.run_turn("continue").await.is_ok());
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|r| matches!(r.event(), TraceEvent::ToolStarted { .. }))
        );
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 2);
        let input = requests[1].1["input"].to_string();
        assert!(!input.contains("completed-but-unaccepted"));
        assert!(!input.contains("truncated-unaccepted"));
        let log = std::fs::read_to_string(temp.path().join("thread.jsonl")).unwrap();
        assert!(!log.contains("completed-but-unaccepted"));
        assert!(!log.contains("truncated-unaccepted"));
    }
}

#[tokio::test]
async fn failed_completed_response_admission_retains_exact_usage_without_returning_calls() {
    use crate::{ModelErrorReason, TokenUsage};
    for native in [true, false] {
        let duplicate_key = json!({"type":"function_call","id":"f","call_id":"c","name":"read_file","arguments":"{\"path\":1,\"path\":2}"});
        // Native requires an item id in its persisted replay; Off validates the
        // assistant role during projection. These fail after Session completion.
        let invalid_final = if native {
            json!({"type":"function_call","call_id":"c","name":"read_file","arguments":"{}"})
        } else {
            json!({"type":"message","role":"user","content":[{"type":"output_text","text":"not assistant"}]})
        };
        for (item, expected) in [
            (duplicate_key, ModelErrorReason::MalformedToolArguments),
            (
                invalid_final,
                if native {
                    ModelErrorReason::IncompleteToolIdentity
                } else {
                    ModelErrorReason::ProviderResponseParse
                },
            ),
        ] {
            let body = sse(
                json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[item],"usage":{"input_tokens":42,"output_tokens":19,"input_tokens_details":{"cached_tokens":11,"cache_write_tokens":2}}}}),
            );
            let (url, worker) = mock(body, 200);
            let error = ConfiguredModel::new(scoped_config(url, native))
                .sample(request())
                .await
                .unwrap_err();
            assert_eq!(error.reason(), Some(expected));
            assert_eq!(
                error.usage().copied(),
                Some(TokenUsage::with_cached_and_write(42, Some(11), Some(2), 19))
            );
            assert!(!error.is_retryable());
            worker.join().unwrap();
        }
    }
}

#[tokio::test]
async fn responses_terminal_reconciles_semantic_arguments_and_revised_text() {
    for native in [true, false] {
        let mut earlier = read_call("same-call");
        earlier["arguments"] = json!(r#"{"path":"main.rs","start_line":1,"end_line":1}"#);
        let mut terminal = earlier.clone();
        terminal["arguments"] = json!(r#" { "end_line":1, "start_line":1, "path":"main.rs" } "#);
        let frames = sse(
            json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"same-call","delta":"{\"wrong\":"}),
        ) + &sse(
            json!({"type":"response.function_call_arguments.done","output_index":0,"item_id":"same-call","arguments":earlier["arguments"]}),
        ) + &sse(
            json!({"type":"response.output_item.done","output_index":0,"item":earlier}),
        );
        let (url, worker) = mock(frames.clone() + &completed(json!([terminal])), 200);
        let response = ConfiguredModel::new(scoped_config(url, native))
            .sample(request())
            .await
            .unwrap();
        let (reply, _) = response.into_assistant_parts();
        let ModelResponse::ToolCalls(batch) = reply else {
            panic!("expected call")
        };
        assert_eq!(batch.intents().len(), 1);
        assert_eq!(
            serde_json::from_str::<Value>(batch.intents()[0].arguments()).unwrap(),
            json!({"path":"main.rs","start_line":1,"end_line":1})
        );
        worker.join().unwrap();

        terminal["arguments"] = json!(r#"{"path":"other.rs","start_line":1,"end_line":1}"#);
        let (url, worker) = mock(frames + &completed(json!([terminal])), 200);
        let error = ConfiguredModel::new(scoped_config(url, native))
            .sample(request())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), crate::ModelErrorKind::InvalidResponse);
        worker.join().unwrap();

        let body = sse(
            json!({"type":"response.output_text.delta","output_index":0,"item_id":"m","content_index":0,"delta":"earlier text"}),
        ) + &sse(
            json!({"type":"response.output_text.done","output_index":0,"item_id":"m","content_index":0,"text":"earlier closed text"}),
        ) + &completed(
            json!([{"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":"revised answer"}]}]),
        );
        let (url, worker) = mock(body, 200);
        let response = ConfiguredModel::new(scoped_config(url, native))
            .sample(request())
            .await
            .unwrap();
        let (reply, _) = response.into_assistant_parts();
        assert_eq!(reply, ModelResponse::final_text("revised answer"));
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn unknown_phase_delivers_answer_in_both_custom_responses_modes() {
    for native in [false, true] {
        let body = completed(json!([
            {"type":"message","id":"process","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking"}]},
            {"type":"message","id":"m","role":"assistant","phase":"future_display_phase","content":[{"type":"output_text","text":"answer"}]}
        ]));
        let (url, worker) = mock(body, 200);
        let reply = ConfiguredModel::new(scoped_config(url, native))
            .sample(request())
            .await
            .unwrap();
        let (reply, state) = reply.into_assistant_parts();
        assert_eq!(reply, ModelResponse::final_text("answer"));
        if native {
            assert!(state.responses.unwrap().output()[1].get("phase").is_none());
        }
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn malformed_same_chunk_after_terminal_retains_usage_but_not_tool_batch() {
    // A reqwest response from a byte body has a deterministic single data
    // frame, unlike TCP which may split at the terminal/malformed boundary.
    for native in [false, true] {
        for complete in [false, true] {
            let mut bytes = completed(json!([read_call("read")])).into_bytes();
            if !complete {
                bytes.truncate(bytes.len() - 2);
            }
            bytes.extend_from_slice(b"data: \xff\n\n");
            let response = reqwest::Response::from(http::Response::new(bytes));
            let scope = native.then(|| {
                scoped_config("https://fixture.invalid/v1".into(), true).responses_scope()
            });
            let error = super::responses::read_stream_with_scope(
                response,
                &mut super::IgnoreModelContent,
                scope,
            )
            .await
            .unwrap_err();
            assert_eq!(error.kind(), crate::ModelErrorKind::InvalidResponse);
            assert_eq!(
                error.usage().copied(),
                complete.then(|| crate::TokenUsage::new(20, 5))
            );
        }
    }
}
