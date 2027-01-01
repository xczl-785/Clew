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
fn queued_is_transport_status_and_does_not_enable_reasoning() {
    let reasoning = [terminal(
        json!([{"type":"reasoning","id":"reason","summary":[],"encrypted_content":"opaque"}]),
    )];
    assert!(run(Mode::ResponsesOff, &reasoning).is_err());
    assert!(run(Mode::Native, &reasoning).is_ok());
    let queued = [
        json!({"type":"response.queued","response":{"id":"reply"}}),
        terminal(json!([call()])),
    ];
    for mode in [Mode::Native, Mode::ResponsesOff] {
        assert!(run(mode, &queued).is_ok());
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
    assert!(run(Mode::Native, &data).is_ok());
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

fn message(phase: &str) -> Value {
    json!({"type":"message","role":"assistant","id":"m","phase":phase,"content":[{"type":"output_text","text":"A"}]})
}

fn start(item: Value) -> Value {
    json!({"type":"response.output_item.added","output_index":0,"item":item})
}

fn done(item: Value) -> Value {
    json!({"type":"response.output_item.done","output_index":0,"item":item})
}

#[test]
fn initial_phase_is_provisional_but_two_finalized_phases_must_agree() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        for (early, confirmed) in [
            ("commentary", "final_answer"),
            ("final_answer", "commentary"),
            ("final_answer", "partial_answer"),
        ] {
            let initial = start(message(early));
            let mut final_item = message(confirmed);
            let finished = done(final_item.clone());
            final_item["content"][0]["annotations"] = json!([]);
            final_item["content"][0]["logprobs"] = json!([]);
            let mut session = Session::new(mode);
            for frame in [initial.clone(), finished.clone()] {
                session.push(&frame.to_string()).unwrap();
            }
            let expected = if confirmed == "final_answer" { "A" } else { "" };
            assert_eq!(
                session.content_preview(),
                responses_protocol::ContentPreview::Text(expected.to_owned())
            );
            assert_eq!(
                session.process_preview().is_empty(),
                confirmed == "final_answer"
            );
            let value = session
                .push(&terminal(json!([final_item])).to_string())
                .unwrap()
                .unwrap();
            assert_eq!(value["output"][0], final_item);
            assert_eq!(
                session.content_preview(),
                responses_protocol::ContentPreview::Text(expected.to_owned())
            );
            assert_eq!(
                session.process_preview().is_empty(),
                confirmed == "final_answer"
            );

            // A terminal is independent only if it actually carries these items.
            let tool = json!({"type":"response.output_item.done","output_index":1,"item":call()});
            assert!(
                run(
                    mode,
                    &[
                        initial.clone(),
                        finished.clone(),
                        tool.clone(),
                        terminal(json!([]))
                    ]
                )
                .is_err()
            );
            assert!(
                run(
                    mode,
                    &[
                        initial.clone(),
                        finished.clone(),
                        tool,
                        terminal(json!([final_item, call()]))
                    ]
                )
                .is_ok()
            );
            assert!(run(mode, &[finished, terminal(json!([message(early), call()]))]).is_err());
        }
    }
}

#[test]
fn omitted_phase_and_null_never_erase_a_known_phase() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let mut absent = message("final_answer");
        absent.as_object_mut().unwrap().remove("phase");
        let mut explicit_null = absent.clone();
        explicit_null["phase"] = Value::Null;
        for item in [absent.clone(), explicit_null.clone()] {
            for (initial, finished, last, phase) in [
                (
                    message("commentary"),
                    item.clone(),
                    absent.clone(),
                    "commentary",
                ),
                (
                    message("commentary"),
                    item.clone(),
                    message("final_answer"),
                    "final_answer",
                ),
                (
                    message("commentary"),
                    message("final_answer"),
                    item.clone(),
                    "final_answer",
                ),
            ] {
                let reply = run(
                    mode,
                    &[start(initial), done(finished), terminal(json!([last]))],
                )
                .unwrap();
                assert_eq!(reply["output"][0]["phase"], phase);
            }
        }
        assert_eq!(
            run(mode, &[done(absent), terminal(json!([explicit_null]))]).unwrap()["output"][0],
            explicit_null
        );
    }
}

#[test]
fn refusal_or_contradictory_presentation_never_arms_a_tool_batch() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let mut refused = message("final_answer");
        refused["content"] = json!([{"type":"refusal","refusal":"private"}]);
        let text = message("final_answer");
        assert!(matches!(
            run(mode, &[terminal(json!([refused, call()]))]),
            Err(responses_protocol::Error::Refusal)
        ));
        for early in [
            start(refused.clone()),
            done(refused.clone()),
            json!({"type":"response.refusal.delta","output_index":0,"content_index":0,"item_id":"m","delta":"private"}),
            json!({"type":"response.content_part.added","output_index":0,"content_index":0,"item_id":"m","part":{"refusal":"private"}}),
            json!({"type":"response.content_part.done","output_index":0,"content_index":0,"item_id":"m","part":{"type":"output_text","text":"private"}}),
        ] {
            let error = run(mode, &[early, terminal(json!([text, call()]))]).unwrap_err();
            assert!(!format!("{error:?}").contains("private"));
        }
    }
}

#[test]
fn reject_ambiguous_calls_but_accept_equivalent_local_namespaces() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let item = call();
        for key in ["name", "id", "namespace", "call_id"] {
            let mut bad = item.clone();
            bad[key] = json!("other");
            for event in [start(bad.clone()), done(bad)] {
                assert!(
                    run(mode, &[event, terminal(json!([item]))]).is_err(),
                    "{mode:?} {key}"
                );
            }
        }
        let mut explicit = item.clone();
        explicit["namespace"] = json!("functions");
        for (before, after) in [(item.clone(), explicit.clone()), (explicit, item.clone())] {
            assert_eq!(
                run(mode, &[done(before), terminal(json!([after]))]).unwrap()["output"][0],
                after
            );
        }
        let mut id_conflict = start(item.clone());
        id_conflict["item_id"] = json!("other");
        assert!(run(mode, &[id_conflict, terminal(json!([item]))]).is_err());
        assert!(
            run(
                mode,
                &[
                    done(item.clone()),
                    start(item.clone()),
                    terminal(json!([item]))
                ]
            )
            .is_err()
        );
        let mut args = item.clone();
        args["arguments"] = json!(r#"{"id":1,"\u0069d":2}"#);
        assert!(matches!(
            run(mode, &[terminal(json!([args]))]),
            Err(responses_protocol::Error::MalformedToolArguments(_))
        ));
        assert!(
            Session::new(mode)
                .push(r#"{"type":"response.queued","type":"response.in_progress"}"#)
                .is_err()
        );
    }
}

#[test]
fn overflow_requires_matching_identity_and_no_generation_or_metering() {
    let failure = json!({"type":"response.failed","response":{"id":"reply","status":"failed","error":{"code":"context_length_exceeded"}}});
    let shell = start(json!({"type":"message","id":"m","role":"assistant","content":[]}));
    for mode in [Mode::Native, Mode::ResponsesOff] {
        assert!(matches!(
            run(mode, &[shell.clone(), failure.clone()]),
            Err(responses_protocol::Error::InputOverflow)
        ));
        for first in [
            start(call()),
            start(message("commentary")),
            json!({"type":"response.queued","response":{"id":"other"}}),
            json!({"type":"response.output_text.delta","output_index":0,"item_id":"m","content_index":0,"delta":"abc"}),
        ] {
            let result = run(mode, &[first, failure.clone()]);
            assert!(
                result.is_err() && !matches!(result, Err(responses_protocol::Error::InputOverflow))
            );
        }
        let mut measured = failure.clone();
        measured["response"]["usage"] = json!({"output_tokens_details":{"reasoning_tokens":1}});
        assert!(!matches!(
            run(mode, &[measured]),
            Err(responses_protocol::Error::InputOverflow)
        ));
    }
    assert!(matches!(
        run(
            Mode::Native,
            &[
                start(json!({"type":"reasoning","id":"r","encrypted_content":"opaque"})),
                failure
            ]
        ),
        Err(responses_protocol::Error::ContextExhausted)
    ));
}

#[test]
fn explicit_context_window_reason_distinguishes_input_rejection_from_generation() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let failure = json!({"type":"response.failed","response":{"id":"reply","status":"failed","error":{"code":"model_context_window_exceeded"}}});
        assert!(matches!(
            run(mode, &[failure.clone()]),
            Err(responses_protocol::Error::InputOverflow)
        ));
        let extension = json!({"type":"acme:trace_event","text":"not generated","delta":"also not generated","usage":{"output_tokens":99}});
        assert!(matches!(
            run(mode, &[extension, failure.clone()]),
            Err(responses_protocol::Error::InputOverflow)
        ));
        let partial = start(message("final_answer"));
        assert!(matches!(
            run(mode, &[partial, failure]),
            Err(responses_protocol::Error::ContextExhausted)
        ));
        let incomplete = json!({"type":"response.incomplete","response":{"id":"reply","status":"incomplete","incomplete_details":{"reason":"model_context_window_exceeded"}}});
        assert!(matches!(
            run(mode, &[incomplete]),
            Err(responses_protocol::Error::ContextExhausted)
        ));
    }
}

#[test]
fn terminal_incomplete_keeps_usage_and_never_returns_a_tool_batch() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let mut truncated = call();
        truncated["status"] = json!("incomplete");
        truncated["arguments"] = json!("{\"path\":");
        for (reason, expected) in [
            ("max_output_tokens", "OutputLimitReached"),
            ("content_filter", "Refusal"),
            ("future_reason", "IncompleteUnknown"),
        ] {
            let mut session = Session::new(mode);
            assert!(
                session
                    .push(&done(truncated.clone()).to_string())
                    .unwrap()
                    .is_none()
            );
            let terminal = json!({"type":"response.incomplete","response":{"id":"reply","status":"incomplete","output":[truncated],"usage":{"input_tokens":19,"output_tokens":16384},"incomplete_details":{"reason":reason}}});
            let error = session.push(&terminal.to_string()).unwrap_err();
            assert_eq!(format!("{error:?}"), expected);
            assert_eq!(session.terminal_usage().unwrap()["output_tokens"], 16384);
        }
        let mut session = Session::new(mode);
        assert!(
            session
                .push(&done(truncated.clone()).to_string())
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            session.finish(),
            Err(responses_protocol::Error::MissingTerminal)
        ));
    }
}

#[test]
fn unknown_extension_does_not_create_a_phantom_stream_item() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let item = message("final_answer");
        let events = [
            start(item.clone()),
            json!({"type":"acme:trace_event","output_index":77,"data":"private"}),
            json!({"type":"response.content_part.added","output_index":0,"part":{"type":"new_display_block"}}),
            done(item.clone()),
            json!({"type":"response.output_item.done","output_index":1,"item":{"type":"future_display","id":"display","status":"incomplete"}}),
            terminal(
                json!([item.clone(), {"type":"future_display","id":"display","status":"incomplete"}]),
            ),
        ];
        let response = run(mode, &events).unwrap();
        assert_eq!(response["output"][0], item);
        responses_protocol::validate_complete_response(mode, &response).unwrap();
    }
}

#[test]
fn completed_with_incomplete_item_is_not_a_claimed_token_limit() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let mut item = call();
        item["status"] = json!("incomplete");
        let data = [done(item.clone()), terminal(json!([item]))];
        assert!(matches!(
            run(mode, &data),
            Err(responses_protocol::Error::Invalid(_))
        ));
    }
}
