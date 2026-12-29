use responses_protocol::{Error, Mode, Session};
use serde_json::{Value, json};

fn item() -> Value {
    json!({"type":"function_call","id":"item","call_id":"call","name":"read_file","namespace":"functions","arguments":"{\"path\":\"README.md\"}","status":"completed"})
}
fn events(index: u64) -> Vec<Value> {
    vec![
        json!({"type":"response.created","response":{"id":"reply"}}),
        json!({"type":"response.output_item.added","output_index":index,"item":{"type":"function_call","id":"item","call_id":"call","name":"read_file","namespace":"functions","arguments":""}}),
        json!({"type":"response.function_call_arguments.delta","output_index":index,"item_id":"item","delta":"{\"path\":\"README.md\"}"}),
        json!({"type":"response.output_item.done","output_index":index,"item":item()}),
        json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[],"usage":{"input_tokens":19,"output_tokens":7}}}),
    ]
}
fn run(events: &[Value]) -> Result<Value, Error> {
    let mut session = Session::new(Mode::Native);
    let mut reply = None;
    for event in events {
        reply = session.push(&event.to_string())?.or(reply);
    }
    session.finish()?;
    Ok(reply.unwrap())
}

#[test]
fn native_mode_returns_exact_ordered_done_facts_and_terminal_usage() {
    let reply = run(&events(0)).unwrap();
    assert_eq!(reply["output"], json!([item()]));
    assert_eq!(reply["usage"]["input_tokens"], 19);
    let mut full = events(0);
    full[4]["response"]["output"] = json!([item()]);
    assert_eq!(run(&full).unwrap(), reply);
}

#[test]
fn queued_status_is_nonterminal_and_keeps_the_same_response_identity() {
    let mut data = events(0);
    data.insert(
        1,
        json!({"type":"response.queued","response":{"id":"reply","status":"queued"}}),
    );
    assert_eq!(run(&data).unwrap()["output"], json!([item()]));
    data[1]["response"]["id"] = json!("different");
    assert!(run(&data).is_err());
}

#[test]
fn native_mode_rejects_incomplete_duplicate_sparse_or_contradictory_streams() {
    for mutation in [
        "no_terminal",
        "no_done",
        "sparse",
        "duplicate",
        "identity",
        "arguments",
        "terminal_identity",
        "terminal_content",
        "incomplete",
        "non_completed_status",
    ] {
        let mut data = events(if mutation == "sparse" { 1 } else { 0 });
        match mutation {
            "no_terminal" => {
                data.pop();
            }
            "no_done" => {
                data.remove(3);
            }
            "duplicate" => data.insert(4, data[3].clone()),
            "identity" => data[3]["item"]["id"] = json!("different"),
            "arguments" => data[3]["item"]["arguments"] = json!("{}"),
            "terminal_identity" => data[4]["response"]["id"] = json!("different"),
            "terminal_content" => {
                data[4]["response"]["output"] = json!([item()]);
                data[4]["response"]["output"][0]["arguments"] = json!("{}");
            }
            "incomplete" => data[4]["type"] = json!("response.incomplete"),
            "non_completed_status" => data[4]["response"]["status"] = json!("in_progress"),
            _ => {}
        }
        assert!(run(&data).is_err(), "{mutation}");
    }
}

#[test]
fn native_errors_do_not_copy_provider_text_or_unknown_event_names() {
    for event in [
        json!({"type":"private-event-name","text":"private-text"}),
        json!({"type":"response.failed","response":{"error":{"message":"private-message"}}}),
    ] {
        let error = Session::new(Mode::Native)
            .push(&event.to_string())
            .unwrap_err();
        assert!(!format!("{error:?}").contains("private-"));
    }
}

#[test]
fn finalized_item_mismatch_identifies_only_known_fields_without_values() {
    for (done, terminal, expected) in [
        (
            json!({"type":"reasoning","id":"r","summary":[],"encrypted_content":"same"}),
            json!({"type":"reasoning","id":"r","summary":[],"encrypted_content":123}),
            "encrypted_content",
        ),
        (
            json!({"type":"message","id":"m","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"private-before"}]}),
            json!({"type":"message","id":"m","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"private-before"}]}),
            "phase_value",
        ),
        (
            json!({"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":"private-before"}]}),
            json!({"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":"private-after"}]}),
            "content.text",
        ),
        (
            json!({"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":"same","logprobs":null}]}),
            json!({"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":"same"}]}),
            "content.logprobs",
        ),
        (
            item(),
            {
                let mut final_item = item();
                final_item["private_field"] = json!("private-value");
                final_item
            },
            "other_fields",
        ),
    ] {
        let events = [
            json!({"type":"response.output_item.done","output_index":0,"item":done}),
            json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[terminal]}}),
        ];
        let diagnostic = format!("{:?}", run(&events).unwrap_err());
        assert!(diagnostic.contains(expected), "{diagnostic}");
        assert!(!diagnostic.contains("private"), "{diagnostic}");
    }
}

#[test]
fn streamed_reasoning_uses_done_ciphertext_and_keeps_other_fields_strict() {
    let done =
        json!({"type":"reasoning","id":"r","summary":[],"encrypted_content":"done-ciphertext"});
    let terminal =
        json!({"type":"reasoning","id":"r","summary":[],"encrypted_content":"terminal-ciphertext"});
    let data = |item: Value| {
        vec![
            json!({"type":"response.output_item.done","output_index":0,"item":done}),
            json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[item],"usage":{"input_tokens":19}}}),
        ]
    };
    let mut null = terminal.clone();
    null["encrypted_content"] = Value::Null;
    for item in [terminal.clone(), done.clone(), null] {
        assert_eq!(run(&data(item)).unwrap()["output"][0], done);
    }
    let mut missing = terminal.clone();
    missing.as_object_mut().unwrap().remove("encrypted_content");
    assert_eq!(run(&data(missing)).unwrap()["output"][0], done);
    for (field, value) in [
        ("id", json!("different")),
        ("summary", json!([{"type":"summary_text","text":"changed"}])),
        ("content", json!([])),
        ("phase", Value::Null),
        ("encrypted_content", json!(123)),
    ] {
        let mut changed = terminal.clone();
        changed[field] = value;
        assert!(run(&data(changed)).is_err(), "{field}");
    }
    let terminal_only = data(terminal.clone()).pop().unwrap();
    assert_eq!(run(&[terminal_only]).unwrap()["output"][0], terminal);
}

#[test]
fn finalized_tool_cannot_be_reopened_by_a_late_added_event() {
    let data = events(0);
    assert!(run(&[data[3].clone(), data[1].clone(), data[4].clone()]).is_err());
}

#[test]
fn done_only_and_terminal_only_items_keep_the_same_raw_reply() {
    let data = events(0);
    let expected = run(&data).unwrap();
    assert_eq!(run(&[data[3].clone(), data[4].clone()]).unwrap(), expected);
    let mut terminal = data[4].clone();
    terminal["response"]["output"] = json!([item()]);
    assert_eq!(run(&[terminal]).unwrap(), expected);
}

#[test]
fn terminal_only_unknown_output_is_rejected_by_the_protocol_boundary() {
    let terminal = json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[{"type":"unknown-output","id":"item"}]}});
    assert!(run(&[terminal]).is_err());
}

#[test]
fn interleaved_native_facts_preserve_text_arguments_ciphertext_phase_and_usage() {
    let reasoning = json!({"type":"reasoning","id":"reason","summary":[{"type":"summary_text","text":"checking"}],"encrypted_content":"opaque"});
    let message = json!({"type":"message","id":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"你好","annotations":[]}]});
    let mut data = vec![
        json!({"type":"response.created","response":{"id":"reply"}}),
        json!({"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"reason","summary":[]}}),
        json!({"type":"response.output_item.added","output_index":1,"item":{"type":"message","id":"message","role":"assistant","phase":"final_answer","content":[]}}),
        json!({"type":"response.reasoning_summary_text.delta","output_index":0,"item_id":"reason","summary_index":0,"delta":"checking"}),
        json!({"type":"response.output_text.delta","output_index":1,"item_id":"message","content_index":0,"delta":"你"}),
        json!({"type":"response.output_text.delta","output_index":1,"item_id":"message","content_index":0,"delta":"好"}),
        json!({"type":"response.reasoning_summary_text.done","output_index":0,"item_id":"reason","summary_index":0,"text":"checking"}),
        json!({"type":"response.output_text.done","output_index":1,"item_id":"message","content_index":0,"text":"你好"}),
        json!({"type":"response.output_item.done","output_index":1,"item":message}),
        json!({"type":"response.output_item.done","output_index":0,"item":reasoning}),
        json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[],"usage":{"input_tokens":7,"output_tokens":3}}}),
    ];
    let reply = run(&data).unwrap();
    assert_eq!(reply["output"], json!([reasoning, message]));
    assert_eq!(reply["usage"]["input_tokens"], 7);
    for (index, field) in [(3, "delta"), (4, "delta"), (6, "text"), (7, "text")] {
        let original = data[index][field].clone();
        data[index][field] = json!("contradiction");
        assert!(run(&data).is_err(), "event {index}");
        data[index][field] = original;
    }
}

#[test]
fn response_metadata_is_nonterminal_and_does_not_change_native_output() {
    let expected = run(&events(0)).unwrap();
    let mut data = events(0);
    data.insert(3, json!({"type":"response.metadata", "response_id":"reply", "metadata":{"display_hint":"private-metadata"}}));
    data.insert(
        1,
        json!({"type":"response.metadata", "headers":{"routing":"private-routing"}}),
    );
    assert_eq!(run(&data).unwrap(), expected);
    let mut session = Session::new(Mode::Native);
    assert!(
        session
            .push(&json!({"type":"response.metadata"}).to_string())
            .unwrap()
            .is_none()
    );
    assert!(matches!(session.finish(), Err(Error::MissingTerminal)));
}

#[test]
fn response_metadata_does_not_relax_identity_or_finalized_output_checks() {
    for identity in [json!("other"), json!(12), json!("")] {
        let mut mismatch = events(0);
        mismatch.insert(
            1,
            json!({"type":"response.metadata", "response_id":identity}),
        );
        assert!(run(&mismatch).is_err());
    }
    let mut contradiction = events(0);
    contradiction.insert(
        4,
        json!({"type":"response.metadata", "response_id":"reply"}),
    );
    contradiction[5]["response"]["output"] = json!([item()]);
    contradiction[5]["response"]["output"][0]["arguments"] = json!("{}");
    assert!(run(&contradiction).is_err());
    let mut off = Session::new(Mode::ResponsesOff);
    assert!(
        off.push(&json!({"type":"response.metadata"}).to_string())
            .is_err()
    );
}

#[test]
fn content_only_reasoning_keeps_stream_and_terminal_facts_strict() {
    let reasoning = json!({"type":"reasoning","id":"r","content":[{"type":"reasoning_text","text":"private reasoning"}]});
    let data = vec![
        json!({"type":"response.reasoning_text.delta","output_index":0,"item_id":"r","content_index":0,"delta":"private "}),
        json!({"type":"response.reasoning_text.done","output_index":0,"item_id":"r","content_index":0,"text":"private reasoning"}),
        json!({"type":"response.output_item.done","output_index":0,"item":reasoning}),
        json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[reasoning]}}),
    ];
    assert_eq!(run(&data).unwrap()["output"], json!([reasoning]));
    assert!(run(&data[..3]).is_err());
    for terminal in [
        json!({"type":"reasoning","id":"r","content":[{"type":"reasoning_text","text":"changed"}]}),
        json!({"type":"reasoning","id":"r","content":reasoning["content"],"summary":[]}),
        json!({"type":"reasoning","id":"different","content":reasoning["content"]}),
    ] {
        let mut changed = data.clone();
        changed[3]["response"]["output"] = json!([terminal]);
        assert!(run(&changed).is_err());
    }
}
