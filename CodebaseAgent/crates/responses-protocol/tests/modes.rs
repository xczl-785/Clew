use responses_protocol::{Mode, Session};
use serde_json::{Value, json};

fn run(mode: Mode, events: &[Value]) -> Result<Value, responses_protocol::Error> {
    let mut session = Session::new(mode);
    let mut reply = None;
    for event in events {
        reply = session.push(&event.to_string())?.or(reply);
    }
    session.finish()?;
    Ok(reply.unwrap())
}
fn call() -> Value {
    json!({"type":"function_call","id":"item","call_id":"call","name":"read_file","arguments":"{}"})
}
fn terminal(output: Value) -> Value {
    json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":output}})
}
#[test]
fn off_allows_index_only_deltas_while_native_requires_identity() {
    let data = [
        json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{"}),
        terminal(json!([call()])),
    ];
    assert_eq!(
        run(Mode::ResponsesOff, &data).unwrap()["output"],
        json!([call()])
    );
    assert!(run(Mode::Native, &data).is_err());
}
#[test]
fn empty_terminal_is_reconstructed_only_in_native_mode() {
    let data = [
        json!({"type":"response.output_item.done","output_index":0,"item":call()}),
        terminal(json!([])),
    ];
    assert!(run(Mode::ResponsesOff, &data).is_err());
    assert_eq!(run(Mode::Native, &data).unwrap()["output"], json!([call()]));
}
#[test]
fn native_reasoning_and_queued_events_never_enable_off_thinking() {
    let reasoning =
        json!({"type":"reasoning","id":"reason","summary":[],"encrypted_content":"opaque"});
    for data in [
        vec![terminal(json!([reasoning]))],
        vec![
            json!({"type":"response.queued","response":{"id":"reply"}}),
            terminal(json!([call()])),
        ],
    ] {
        assert!(run(Mode::ResponsesOff, &data).is_err());
        assert!(run(Mode::Native, &data).is_ok());
    }
}

#[test]
fn done_comparison_preserves_each_modes_metadata_policy() {
    let mut done = call();
    done["status"] = json!("in_progress");
    done["vendor_metadata"] = json!("old");
    let mut final_item = done.clone();
    final_item["status"] = json!("completed");
    final_item["vendor_metadata"] = json!("new");
    let mut data = [
        json!({"type":"response.output_item.done","output_index":0,"item":done}),
        terminal(json!([final_item])),
    ];
    assert!(run(Mode::ResponsesOff, &data).is_ok());
    assert!(run(Mode::Native, &data).is_err());
    data[1]["response"]["output"][0]["arguments"] = json!("{\"path\":\"different\"}");
    for mode in [Mode::ResponsesOff, Mode::Native] {
        assert!(run(mode, &data).is_err());
    }
}

#[test]
fn both_modes_reject_contradictions_duplicates_eof_and_unknown_events() {
    let prefix = json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"item","delta":"{\"path\":"});
    let done = json!({"type":"response.output_item.done","output_index":0,"item":call()});
    for mode in [Mode::ResponsesOff, Mode::Native] {
        for data in [
            vec![prefix.clone(), terminal(json!([call()]))],
            vec![done.clone(), done.clone(), terminal(json!([call()]))],
            vec![
                json!({"type":"response.created","response":{"id":"different"}}),
                terminal(json!([call()])),
            ],
            vec![
                json!({"type":"response.failed","response":{"error":{"message":"private-details"}}}),
            ],
            vec![json!({"type":"private-unknown-event"})],
        ] {
            let error = run(mode, &data).unwrap_err();
            assert!(!format!("{error:?}").contains("private-"));
        }
        assert!(matches!(
            run(mode, std::slice::from_ref(&done)),
            Err(responses_protocol::Error::MissingTerminal)
        ));
    }
}

#[test]
fn complete_sdk_body_validation_keeps_off_rules_without_sse() {
    use responses_protocol::validate_complete_response;
    let valid =
        json!({"id":"reply","status":"completed","output":[call()],"usage":{"input_tokens":11}});
    validate_complete_response(Mode::ResponsesOff, &valid).unwrap();
    for mutation in [
        "error",
        "incomplete_details",
        "id",
        "status",
        "output",
        "signature",
        "reasoning",
    ] {
        let mut body = valid.clone();
        match mutation {
            "error" | "incomplete_details" => body[mutation] = json!({"message":"private-details"}),
            "id" => body["id"] = json!(""),
            "status" => body["status"] = json!("incomplete"),
            "output" => body["output"] = Value::Null,
            "signature" => body["output"][0]["signature"] = json!("private-signature"),
            "reasoning" => body["output"] = json!([{"type":"reasoning","id":"r","summary":[]}]),
            _ => unreachable!(),
        }
        let error = validate_complete_response(Mode::ResponsesOff, &body).unwrap_err();
        assert!(!format!("{error:?}").contains("private-"));
    }
}

#[test]
fn no_stream_mode_accepts_a_success_envelope_with_failure_details() {
    for mode in [Mode::ResponsesOff, Mode::Native] {
        for field in ["error", "incomplete_details"] {
            let mut event = terminal(json!([call()]));
            event["response"][field] = json!({"message":"private-failure-details"});
            let error = run(mode, &[event]).unwrap_err();
            assert!(!format!("{error:?}").contains("private-failure-details"));
        }
    }
}
