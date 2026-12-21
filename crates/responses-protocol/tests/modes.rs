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
fn native_reasoning_is_not_accepted_in_off_mode() {
    let reasoning =
        json!({"type":"reasoning","id":"reason","summary":[],"encrypted_content":"opaque"});
    let data = [terminal(json!([reasoning]))];
    assert!(run(Mode::ResponsesOff, &data).is_err());
    assert!(run(Mode::Native, &data).is_ok());
}

#[test]
fn off_does_not_dispatch_foreign_namespace_as_a_local_function() {
    let mut foreign = call();
    foreign["namespace"] = json!("remote");
    assert!(run(Mode::ResponsesOff, &[terminal(json!([foreign]))]).is_err());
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
fn both_modes_reject_contradictions_duplicates_and_eof() {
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
#[test]
fn message_phase_follows_done_then_terminal_then_added() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        for (start, done, end, expected) in [
            (
                "commentary",
                Some("final_answer"),
                "commentary",
                "final_answer",
            ),
            (
                "final_answer",
                Some("commentary"),
                "final_answer",
                "commentary",
            ),
            ("commentary", None, "final_answer", "final_answer"),
            ("final_answer", None, "commentary", "commentary"),
        ] {
            let message = |phase: &str| json!({"type":"message","role":"assistant","id":"m","phase":phase,"content":[{"type":"output_text","text":"hello"}]});
            let mut session = Session::new(mode);
            let mut initial = message(start);
            initial["content"] = json!([]);
            for event in [
                json!({"type":"response.output_item.added","output_index":0,"item":initial}),
                json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"item_id":"m","delta":"hello"}),
            ] {
                session.push(&event.to_string()).unwrap();
            }
            if let Some(phase) = done {
                session.push(&json!({"type":"response.output_item.done","output_index":0,"item":message(phase)}).to_string()).unwrap();
            }
            let reply = session
                .push(&terminal(json!([message(end)])).to_string())
                .unwrap()
                .unwrap();
            assert_eq!(reply["output"][0]["phase"], expected);
            assert_eq!(
                session.process_preview().len(),
                usize::from(expected == "commentary")
            );
            assert_eq!(
                session.content_preview(),
                responses_protocol::ContentPreview::Text(if expected == "commentary" {
                    String::new()
                } else {
                    "hello".into()
                })
            );
            session.finish().unwrap();
        }
    }
}

#[test]
fn extension_events_do_not_finish_or_invalidate_a_stream() {
    for mode in [Mode::ResponsesOff, Mode::Native] {
        let extra = json!({"type":"response.future_notification","metadata":"opaque"});
        assert!(matches!(
            run(mode, std::slice::from_ref(&extra)),
            Err(responses_protocol::Error::MissingTerminal)
        ));
        assert!(
            run(
                mode,
                &[
                    json!({"type":"response.queued","response":{"id":"reply"}}),
                    extra,
                    terminal(json!([call()]))
                ]
            )
            .is_ok()
        );
    }
}
