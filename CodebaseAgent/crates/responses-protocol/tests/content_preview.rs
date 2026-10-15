use responses_protocol::{ContentPreview, Mode, Session};
use serde_json::{Value, json};
fn push(session: &mut Session, event: Value) {
    session.push(&event.to_string()).unwrap();
}
#[test]
fn preview_orders_parts_and_items_and_done_replaces_delta() {
    let mut session = Session::new(Mode::ResponsesOff);
    for (output, content, text) in [(1, 0, "C"), (0, 1, "B"), (0, 0, "A")] {
        push(
            &mut session,
            json!({"type":"response.output_text.delta","output_index":output,"content_index":content,"delta":text}),
        );
    }
    assert_eq!(
        session.content_preview(),
        ContentPreview::Text("ABC".into())
    );
    push(
        &mut session,
        json!({"type":"response.output_text.done","output_index":0,"content_index":0,"text":"a"}),
    );
    assert_eq!(
        session.content_preview(),
        ContentPreview::Text("aBC".into())
    );
}
#[test]
fn tool_fact_withdraws_preview_without_granting_execution_authority() {
    let mut session = Session::new(Mode::ResponsesOff);
    push(
        &mut session,
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"candidate"}),
    );
    push(
        &mut session,
        json!({"type":"response.output_item.added","output_index":1,"item":{"type":"function_call","id":"f","call_id":"c","name":"read_file","arguments":""}}),
    );
    assert_eq!(session.content_preview(), ContentPreview::ToolCalls);
    assert!(session.finish().is_err());
}
#[test]
fn terminal_only_projection_excludes_commentary_and_reasoning() {
    let mut session = Session::new(Mode::Native);
    push(
        &mut session,
        json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[
            {"type":"reasoning","id":"r","summary":[],"encrypted_content":"secret"},
            {"type":"message","id":"c","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"private","annotations":[]}]},
            {"type":"message","id":"m","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]}
        ]}}),
    );
    assert_eq!(
        session.content_preview(),
        ContentPreview::Text("answer".into())
    );
    session.finish().unwrap();
}

#[test]
fn terminal_omitted_phase_never_republishes_known_commentary() {
    for event in ["response.output_item.added", "response.output_item.done"] {
        let mut session = Session::new(Mode::ResponsesOff);
        let mut item = json!({"id":"comment","type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"private"}]});
        push(
            &mut session,
            json!({"type":event,"output_index":0,"item":item}),
        );
        assert_eq!(
            session.content_preview(),
            ContentPreview::Text(String::new())
        );
        item.as_object_mut().unwrap().remove("phase");
        let response=session.push(&json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[item]}}).to_string()).unwrap().unwrap();
        assert_eq!(response["output"][0]["content"][0]["text"], "private");
        assert_eq!(
            session.content_preview(),
            ContentPreview::Text(String::new())
        );
    }
}
