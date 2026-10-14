use serde_json::{Value, json};
use siwc_protocol::{js_json, native, responses};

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
fn run(events: &[Value]) -> Result<Value, native::Error> {
    let mut session = native::Session::new("offline-model");
    let mut reply = None;
    for event in events {
        reply = session.push(&event.to_string())?.or(reply);
    }
    session.finish()?;
    Ok(reply.unwrap())
}

#[test]
fn promoted_original_response_session_retains_done_tool_when_terminal_output_is_empty() {
    let model = js_json::from_serde(
        &json!({"api":"openai-responses","provider":"openai","id":"offline-model"}),
    );
    let mut session = responses::ResponseSession::new(
        &model,
        &js_json::from_serde(&json!({})),
        0.0,
        Box::new(responses::NoopHooks),
    );
    session
        .accept_headers(200, js_json::from_serde(&json!({})))
        .unwrap();
    for event in events(0) {
        session.feed(&js_json::from_serde(&event)).unwrap();
    }
    session.finish().unwrap();
    assert_eq!(session.result()["stopReason"], "toolUse");
    assert_eq!(
        session.result()["content"][0]["arguments"]["path"],
        "README.md"
    );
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
        let error = native::Session::new("offline-model")
            .push(&event.to_string())
            .unwrap_err();
        assert!(!format!("{error:?}").contains("private-"));
    }
}
