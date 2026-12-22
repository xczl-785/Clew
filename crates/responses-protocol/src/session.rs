//! One Responses stream state, returning raw facts under an explicit protocol mode.
use crate::mode::check_header;
use crate::{Error, Mode, ServiceFailure};
use serde_json::Value;
use std::collections::BTreeMap;
fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}
#[derive(Default)]
struct PartialItem {
    item: Option<Value>,
    done: Option<Value>,
    arguments: String,
    done_arguments: Option<String>,
    text: BTreeMap<u64, String>,
    done_text: BTreeMap<u64, String>,
    item_id: Option<String>,
    summary: BTreeMap<u64, String>,
    done_summary: BTreeMap<u64, String>,
    reasoning: BTreeMap<u64, String>,
    done_reasoning: BTreeMap<u64, String>,
}

/// Display-only projection; it grants no authority to execute tools or commit an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentPreview {
    Text(String),
    ToolCalls,
}

/// Public commentary only, keyed by its source output item throughout streaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessPreview {
    pub output_index: u64,
    pub text: String,
}

pub struct Session {
    mode: Mode,
    items: BTreeMap<u64, PartialItem>,
    response_id: Option<String>,
    completed: bool,
    completed_preview: Option<ContentPreview>,
    completed_process_preview: Option<Vec<ProcessPreview>>,
}
impl Session {
    pub fn process_preview(&self) -> Vec<ProcessPreview> {
        if let Some(preview) = &self.completed_process_preview {
            return preview.clone();
        }
        self.items
            .iter()
            .filter_map(|(output_index, partial)| {
                let item = partial.done.as_ref().or(partial.item.as_ref());
                let commentary = partial
                    .item
                    .iter()
                    .chain(partial.done.iter())
                    .any(|item| item["type"] == "message" && item["phase"] == "commentary");
                if !commentary || item.is_none_or(|item| item["role"] != "assistant") {
                    return None;
                }
                let mut parts = BTreeMap::new();
                if let Some(content) = item.and_then(|item| item["content"].as_array()) {
                    for (index, part) in content.iter().enumerate() {
                        if part["type"] == "output_text"
                            && let Some(text) = part["text"].as_str()
                        {
                            parts.insert(index as u64, text);
                        }
                    }
                }
                if partial.done.is_none() {
                    for (index, text) in &partial.text {
                        parts.insert(*index, text.as_str());
                    }
                    for (index, text) in &partial.done_text {
                        parts.insert(*index, text.as_str());
                    }
                }
                let text = parts.values().copied().collect::<String>();
                (!text.is_empty()).then_some(ProcessPreview {
                    output_index: *output_index,
                    text,
                })
            })
            .collect()
    }
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            items: BTreeMap::new(),
            response_id: None,
            completed: false,
            completed_preview: None,
            completed_process_preview: None,
        }
    }
    pub fn push(&mut self, data: &str) -> Result<Option<Value>, Error> {
        if self.completed {
            return Err(invalid("Responses event after completed response"));
        }
        let event: Value =
            serde_json::from_str(data).map_err(|_| invalid("invalid Responses event JSON"))?;
        if let Some(failure) = ServiceFailure::from_stream_event(&event) {
            if event["type"] == "response.failed"
                && let Some(id) = event["response"].get("id")
            {
                let id = id
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| invalid("invalid Responses failed response identity"))?;
                self.check_response_id(id)?;
            }
            return Err(Error::ServiceFailure(failure));
        }
        let mut response = self.push_event(&event)?;
        // Off providers may omit phase in their terminal snapshot. Preserve an
        // explicit earlier commentary tag so adapters cannot promote it to final.
        if self.mode == Mode::ResponsesOff
            && let Some(output) = response
                .as_mut()
                .and_then(|value| value["output"].as_array_mut())
        {
            for (index, item) in output.iter_mut().enumerate() {
                let known_commentary = self.items.get(&(index as u64)).is_some_and(|partial| {
                    partial
                        .item
                        .iter()
                        .chain(partial.done.iter())
                        .any(|earlier| earlier["phase"] == "commentary")
                });
                if item["type"] == "message" && known_commentary {
                    item["phase"] = Value::String("commentary".to_owned());
                }
            }
        }
        if response.is_some() {
            self.completed = true;
            self.completed_preview = response.as_ref().map(|response| {
                preview_output(
                    response["output"].as_array().expect("validated output"),
                    &self.items,
                )
            });
            self.completed_process_preview = response.as_ref().map(|response| {
                let output = response["output"].as_array().expect("validated output");
                output
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        if item["type"] != "message" || item["phase"] != "commentary" {
                            return None;
                        }
                        let text = item["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|part| part["type"] == "output_text")
                            .filter_map(|part| part["text"].as_str())
                            .collect();
                        Some(ProcessPreview {
                            output_index: index as u64,
                            text,
                        })
                    })
                    .collect()
            });
        }
        Ok(response)
    }
    /// Read from the same partial items used for terminal validation. No second parser.
    pub fn content_preview(&self) -> ContentPreview {
        if let Some(preview) = &self.completed_preview {
            return preview.clone();
        }
        if self.items.values().any(|partial| {
            partial
                .item
                .as_ref()
                .into_iter()
                .chain(partial.done.as_ref())
                .any(|item| item["type"] == "function_call")
                || !partial.arguments.is_empty()
                || partial.done_arguments.is_some()
        }) {
            return ContentPreview::ToolCalls;
        }
        let mut text = String::new();
        for partial in self.items.values() {
            let item = partial.done.as_ref().or(partial.item.as_ref());
            if item.is_some_and(|item| item["type"] != "message" || item["phase"] == "commentary")
                || partial
                    .item
                    .as_ref()
                    .is_some_and(|item| item["phase"] == "commentary")
            {
                continue;
            }
            let mut parts = BTreeMap::new();
            if let Some(content) = item.and_then(|item| item["content"].as_array()) {
                for (index, part) in content.iter().enumerate() {
                    if part["type"] == "output_text"
                        && let Some(text) = part["text"].as_str()
                    {
                        parts.insert(index as u64, text);
                    }
                }
            }
            if partial.done.is_none() {
                for (index, text) in &partial.text {
                    parts.insert(*index, text.as_str());
                }
                for (index, text) in &partial.done_text {
                    parts.insert(*index, text.as_str());
                }
            }
            for part in parts.values() {
                text.push_str(part);
            }
        }
        ContentPreview::Text(text)
    }
    pub fn finish(&self) -> Result<(), Error> {
        if self.completed {
            Ok(())
        } else {
            Err(Error::MissingTerminal)
        }
    }
    fn push_event(&mut self, event: &Value) -> Result<Option<Value>, Error> {
        let kind = event["type"]
            .as_str()
            .ok_or_else(|| invalid("Responses event lacks type"))?;
        // The legacy Off dialect ignores presentation metadata and reasoning is
        // unsupported even if a terminal would otherwise contain usable tools.
        if self.mode == Mode::ResponsesOff {
            if kind.starts_with("response.reasoning") {
                return Err(invalid("reasoning state is unsupported in Responses-Off"));
            }
            if matches!(
                kind,
                "response.content_part.added" | "response.content_part.done"
            ) {
                return Ok(None);
            }
        }
        // SIWC may interleave response-level routing/display metadata. It is not
        // output, cannot complete a reply, and must not create a partial item.
        if self.mode == Mode::Native && kind == "response.metadata" {
            if let Some(id) = event.get("response_id").filter(|value| !value.is_null()) {
                let id = id
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| invalid("invalid Responses metadata response identity"))?;
                self.check_response_id(id)?;
            }
            return Ok(None);
        }
        if self.mode == Mode::Native && event.get("output_index").is_some() {
            let target = self.items.entry(index(event, "output_index")?).or_default();
            let id = event
                .get("item_id")
                .or_else(|| event.get("item").and_then(|v| v.get("id")))
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    if kind.starts_with("response.function_call_arguments.")
                        || event["item"]["type"] == "function_call"
                    {
                        Error::IncompleteToolIdentity(
                            "native Responses event lacks tool item identity",
                        )
                    } else {
                        invalid("native Responses event lacks output item identity")
                    }
                })?;
            if target
                .item_id
                .as_deref()
                .is_some_and(|previous| previous != id)
            {
                return Err(invalid(
                    "native Responses stream changed output item identity",
                ));
            }
            target.item_id = Some(id.to_owned());
        }
        match kind {
            "response.created" | "response.in_progress" | "response.queued"
                if kind != "response.queued" || self.mode == Mode::Native =>
            {
                if let Some(id) = event["response"]["id"].as_str() {
                    self.check_response_id(id)?;
                }
            }
            "response.output_item.added" => {
                let index = index(event, "output_index")?;
                let item = &event["item"];
                self.mode.check_item(item).map_err(Error::Invalid)?;
                let target = self.items.entry(index).or_default();
                if self.mode == Mode::Native && target.done.is_some() {
                    return Err(invalid(
                        "native Responses item was reopened after completion",
                    ));
                }
                if target.item.is_some() {
                    return Err(invalid("duplicate output_item.added index"));
                }
                target.item = Some(item.clone());
            }
            "response.output_item.done" => {
                self.mode
                    .check_item(&event["item"])
                    .map_err(Error::Invalid)?;
                let target = self.items.entry(index(event, "output_index")?).or_default();
                if target.done.is_some() {
                    return Err(invalid("duplicate output_item.done index"));
                }
                target.done = Some(event["item"].clone());
            }
            "response.function_call_arguments.delta" => {
                let target = self.items.entry(index(event, "output_index")?).or_default();
                target
                    .arguments
                    .push_str(event["delta"].as_str().ok_or_else(|| {
                        Error::MalformedToolArguments("function arguments delta is not text")
                    })?);
            }
            "response.output_text.delta" => {
                let target = self.items.entry(index(event, "output_index")?).or_default();
                let text = target
                    .text
                    .entry(index(event, "content_index")?)
                    .or_default();
                text.push_str(
                    event["delta"]
                        .as_str()
                        .ok_or_else(|| invalid("output text delta is not text"))?,
                );
            }
            "response.function_call_arguments.done" => {
                let target = self.items.entry(index(event, "output_index")?).or_default();
                if target.done_arguments.is_some() {
                    return Err(invalid("duplicate function arguments done"));
                }
                target.done_arguments = Some(
                    event["arguments"]
                        .as_str()
                        .ok_or_else(|| {
                            Error::MalformedToolArguments("completed arguments are not text")
                        })?
                        .to_owned(),
                );
            }
            "response.output_text.done" => {
                let target = self.items.entry(index(event, "output_index")?).or_default();
                if target
                    .done_text
                    .insert(
                        index(event, "content_index")?,
                        event["text"]
                            .as_str()
                            .ok_or_else(|| invalid("completed text is not text"))?
                            .to_owned(),
                    )
                    .is_some()
                {
                    return Err(invalid("duplicate output text done"));
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                let target = self.items.entry(index(event, "output_index")?).or_default();
                let (map, key) = if kind == "response.reasoning_summary_text.delta" {
                    (&mut target.summary, "summary_index")
                } else {
                    (&mut target.reasoning, "content_index")
                };
                map.entry(index(event, key)?).or_default().push_str(
                    event["delta"]
                        .as_str()
                        .ok_or_else(|| invalid("invalid native Responses reasoning delta"))?,
                );
            }
            "response.reasoning_summary_text.done" | "response.reasoning_text.done" => {
                let target = self.items.entry(index(event, "output_index")?).or_default();
                let (map, key) = if kind == "response.reasoning_summary_text.done" {
                    (&mut target.done_summary, "summary_index")
                } else {
                    (&mut target.done_reasoning, "content_index")
                };
                if map
                    .insert(
                        index(event, key)?,
                        event["text"]
                            .as_str()
                            .ok_or_else(|| invalid("invalid native Responses finalized reasoning"))?
                            .to_owned(),
                    )
                    .is_some()
                {
                    return Err(invalid("duplicate native Responses reasoning finalization"));
                }
            }
            "response.reasoning_summary_part.added" | "response.reasoning_summary_part.done" => {
                let part = &event["part"];
                if part["type"] != "summary_text" || !part["text"].is_string() {
                    return Err(invalid("unsupported native Responses summary part"));
                }
                if kind.ends_with(".done") {
                    let target = self.items.entry(index(event, "output_index")?).or_default();
                    let key = index(event, "summary_index")?;
                    let text = part["text"].as_str().unwrap();
                    if target
                        .done_summary
                        .get(&key)
                        .is_some_and(|previous| previous != text)
                    {
                        return Err(invalid(
                            "contradictory native Responses summary finalization",
                        ));
                    }
                    target.done_summary.insert(key, text.to_owned());
                }
            }
            "response.completed" => {
                let response = &event["response"];
                let id = check_header(response).map_err(Error::Invalid)?;
                self.check_response_id(id)?;
                return self.complete(response).map(Some);
            }
            "response.failed" | "response.incomplete" | "error" => {
                return Err(invalid(format!("model service returned {kind}")));
            }
            // These carry duplicate presentation/status metadata, not model history.
            "response.content_part.added" | "response.content_part.done" => {
                let part = &event["part"];
                if !matches!(
                    part["type"].as_str(),
                    Some("output_text" | "reasoning_text")
                ) || !part["text"].is_string()
                {
                    return Err(invalid("unsupported native Responses content part"));
                }
                if kind.ends_with(".done") {
                    let target = self.items.entry(index(event, "output_index")?).or_default();
                    let key = index(event, "content_index")?;
                    let text = part["text"].as_str().unwrap();
                    let done = if part["type"] == "output_text" {
                        &mut target.done_text
                    } else {
                        &mut target.done_reasoning
                    };
                    if done.get(&key).is_some_and(|previous| previous != text) {
                        return Err(invalid("contradictory native Responses text finalization"));
                    }
                    done.insert(key, text.to_owned());
                }
            }
            _ => {
                return Err(invalid("unsupported Responses event"));
            }
        }
        Ok(None)
    }

    fn check_response_id(&mut self, id: &str) -> Result<(), Error> {
        if self
            .response_id
            .as_deref()
            .is_some_and(|previous| previous != id)
        {
            return Err(invalid("Responses stream changed response id"));
        }
        self.response_id = Some(id.to_owned());
        Ok(())
    }

    fn complete(&self, response: &Value) -> Result<Value, Error> {
        let mut response = response.clone();
        let output = response["output"]
            .as_array()
            .ok_or_else(|| invalid("completed response lacks output array"))?;
        if self.mode == Mode::Native && output.is_empty() && !self.items.is_empty() {
            let mut collected = Vec::with_capacity(self.items.len());
            for (expected, (index, item)) in self.items.iter().enumerate() {
                if *index != expected as u64 {
                    return Err(invalid(
                        "native Responses stream has a missing output index",
                    ));
                }
                collected.push(item.done.clone().ok_or_else(|| {
                    invalid("native Responses stream contains an unfinished output item")
                })?);
            }
            response["output"] = Value::Array(collected);
        }
        let output = response["output"]
            .as_array_mut()
            .ok_or_else(|| invalid("completed response lacks complete output array"))?;
        self.mode.check_output(output).map_err(Error::Invalid)?;
        for (index, partial) in &self.items {
            let item = usize::try_from(*index)
                .ok()
                .and_then(|index| output.get_mut(index))
                .ok_or_else(|| invalid("streamed output item is missing from completed output"))?;
            if partial
                .item_id
                .as_deref()
                .is_some_and(|id| item["id"] != id)
            {
                return Err(invalid("completed native Responses item changed identity"));
            }
            if let Some(added) = &partial.item {
                self.mode.check_added(added, item).map_err(Error::Invalid)?;
            }
            if let Some(done) = &partial.done {
                self.mode
                    .reconcile_done(done, item)
                    .map_err(Error::Invalid)?;
            }
            if partial
                .done_arguments
                .as_deref()
                .is_some_and(|arguments| item["arguments"].as_str() != Some(arguments))
            {
                return Err(invalid(
                    "completed tool arguments contradict arguments.done",
                ));
            }
            if !partial.arguments.is_empty()
                && (item["type"].as_str() != Some("function_call")
                    || !item["arguments"]
                        .as_str()
                        .is_some_and(|arguments| arguments.starts_with(&partial.arguments)))
            {
                return Err(invalid(
                    "completed tool arguments contradict streamed prefix",
                ));
            }
            for (index, text) in &partial.text {
                let content = usize::try_from(*index)
                    .ok()
                    .and_then(|index| item["content"].get(index));
                if !content.is_some_and(|content| {
                    content["type"].as_str() == Some("output_text")
                        && content["text"]
                            .as_str()
                            .is_some_and(|final_text| final_text.starts_with(text))
                }) {
                    return Err(invalid("completed text contradicts streamed prefix"));
                }
            }
            for (index, text) in &partial.done_text {
                let content = usize::try_from(*index)
                    .ok()
                    .and_then(|index| item["content"].get(index));
                if !content.is_some_and(|content| {
                    content["type"].as_str() == Some("output_text")
                        && content["text"].as_str() == Some(text)
                }) {
                    return Err(invalid("completed text contradicts output_text.done"));
                }
            }
            {
                for (field, kind, prefix, done) in [
                    (
                        "summary",
                        "summary_text",
                        &partial.summary,
                        &partial.done_summary,
                    ),
                    (
                        "content",
                        "reasoning_text",
                        &partial.reasoning,
                        &partial.done_reasoning,
                    ),
                ] {
                    for (index, text) in prefix {
                        let part = usize::try_from(*index)
                            .ok()
                            .and_then(|i| item[field].get(i));
                        if !part.is_some_and(|part| {
                            part["type"] == kind
                                && part["text"]
                                    .as_str()
                                    .is_some_and(|full| full.starts_with(text))
                        }) {
                            return Err(invalid(
                                "completed native Responses reasoning contradicts streamed prefix",
                            ));
                        }
                    }
                    for (index, text) in done {
                        let part = usize::try_from(*index)
                            .ok()
                            .and_then(|i| item[field].get(i));
                        if !part.is_some_and(|part| {
                            part["type"] == kind && part["text"].as_str() == Some(text)
                        }) {
                            return Err(invalid(
                                "completed native Responses reasoning contradicts finalized text",
                            ));
                        }
                    }
                }
            }
        }
        Ok(response)
    }
}
fn index(event: &Value, key: &str) -> Result<u64, Error> {
    event[key]
        .as_u64()
        .ok_or_else(|| invalid(format!("Responses event lacks {key}")))
}

fn preview_output(output: &[Value], partials: &BTreeMap<u64, PartialItem>) -> ContentPreview {
    if output.iter().any(|item| item["type"] == "function_call") {
        return ContentPreview::ToolCalls;
    }
    let mut text = String::new();
    for (index, item) in output.iter().enumerate() {
        // Off terminal metadata may omit a phase known from earlier events.
        // Keep that exclusion in the display projection without changing admission.
        let known_commentary = partials.get(&(index as u64)).is_some_and(|partial| {
            partial
                .item
                .iter()
                .chain(partial.done.iter())
                .any(|item| item["phase"] == "commentary")
        });
        if item["type"] != "message" || item["phase"] == "commentary" || known_commentary {
            continue;
        }
        if let Some(parts) = item["content"].as_array() {
            for part in parts {
                if part["type"] == "output_text"
                    && let Some(value) = part["text"].as_str()
                {
                    text.push_str(value);
                }
            }
        }
    }
    ContentPreview::Text(text)
}

#[cfg(test)]
mod process_tests {
    #[test]
    fn process_snapshots_preserve_multiple_items_and_late_phase_without_reasoning() {
        let mut session = super::Session::new(crate::Mode::Native);
        for event in [
            serde_json::json!({"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"private","summary":[]}}),
            serde_json::json!({"type":"response.reasoning_summary_text.delta","output_index":0,"item_id":"private","summary_index":0,"delta":"never display"}),
            serde_json::json!({"type":"response.output_text.delta","output_index":1,"item_id":"late","content_index":0,"delta":"late phase"}),
        ] {
            session.push(&event.to_string()).unwrap();
        }
        assert!(session.process_preview().is_empty());
        session.push(&serde_json::json!({"type":"response.output_item.added","output_index":1,"item":{"type":"message","id":"late","role":"assistant","phase":"commentary","content":[]}}).to_string()).unwrap();
        session.push(&serde_json::json!({"type":"response.output_item.done","output_index":2,"item":{"type":"message","id":"second","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"second"}]}}).to_string()).unwrap();
        assert_eq!(
            session.process_preview(),
            vec![
                super::ProcessPreview {
                    output_index: 1,
                    text: "late phase".into()
                },
                super::ProcessPreview {
                    output_index: 2,
                    text: "second".into()
                },
            ]
        );
        assert!(
            session.finish().is_err(),
            "item done is not response completion"
        );
    }

    #[test]
    fn terminal_commentary_preserves_source_identity_and_final_separation() {
        let mut session = super::Session::new(crate::Mode::ResponsesOff);
        let response = serde_json::json!({"id":"r","status":"completed","output":[
            {"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":""}]},
            {"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer"}]},
            {"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"progress"}]}
        ]});
        session
            .push(&serde_json::json!({"type":"response.completed","response":response}).to_string())
            .unwrap();
        assert_eq!(
            session.process_preview()[1],
            super::ProcessPreview {
                output_index: 2,
                text: "progress".into()
            }
        );
        assert_eq!(
            session.content_preview(),
            super::ContentPreview::Text("answer".into())
        );
    }
    #[test]
    fn commentary_stream_survives_tools_and_terminal_text_replacement() {
        for mode in [crate::Mode::Native, crate::Mode::ResponsesOff] {
            let mut session = super::Session::new(mode);
            for event in [
                serde_json::json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","id":"first","role":"assistant","content":[]}}),
                serde_json::json!({"type":"response.output_item.added","output_index":1,"item":{"type":"message","id":"progress","role":"assistant","phase":"commentary","content":[]}}),
                serde_json::json!({"type":"response.output_text.delta","output_index":1,"item_id":"progress","content_index":0,"delta":"checking"}),
                serde_json::json!({"type":"response.output_item.added","output_index":2,"item":{"type":"function_call","id":"tool","call_id":"call","name":"read_file","arguments":""}}),
            ] {
                session.push(&event.to_string()).unwrap();
            }
            assert_eq!(
                session.process_preview(),
                vec![super::ProcessPreview {
                    output_index: 1,
                    text: "checking".into()
                }]
            );
            assert_eq!(session.content_preview(), super::ContentPreview::ToolCalls);
            let output = serde_json::json!([
                {"type":"message","id":"first","role":"assistant","content":[{"type":"output_text","text":"earlier"}]},
                {"type":"message","id":"progress","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking done"}]},
                {"type":"function_call","id":"tool","call_id":"call","name":"read_file","arguments":"{}"}
            ]);
            session.push(&serde_json::json!({"type":"response.completed","response":{"id":"r","status":"completed","output":output}}).to_string()).unwrap();
            assert_eq!(
                session.process_preview(),
                vec![super::ProcessPreview {
                    output_index: 1,
                    text: "checking done".into()
                }]
            );
        }
    }
    #[test]
    fn accepted_terminal_retains_earlier_commentary_phase() {
        let mut session = super::Session::new(crate::Mode::ResponsesOff);
        session.push(r#"{"type":"response.output_item.done","output_index":0,"item":{"id":"m","type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking"}]}}"#).unwrap();
        let response = session.push(r#"{"type":"response.completed","response":{"id":"r","status":"completed","output":[{"id":"m","type":"message","role":"assistant","content":[{"type":"output_text","text":"checking"}]}]}}"#).unwrap().unwrap();
        assert_eq!(response["output"][0]["phase"], "commentary");
    }
}

#[cfg(test)]
#[test]
fn structured_rate_limit_is_not_an_invalid_stream() {
    for mode in [Mode::Native, Mode::ResponsesOff] {
        let error = Session::new(mode)
            .push(r#"{"type":"error","error":{"code":"rate_limit_exceeded","message":"sensitive fixture"}}"#)
            .unwrap_err();
        assert!(
            matches!(error, Error::ServiceFailure(ServiceFailure::RateLimited)),
            "{error:?}"
        );
        assert!(!format!("{error:?}").contains("sensitive fixture"));
    }
}
