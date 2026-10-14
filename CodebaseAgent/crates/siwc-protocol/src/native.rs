//! Production native facts beside the unchanged Pi ResponseSession reducer.
use crate::{
    js_json,
    responses::{NoopHooks, ResponseSession},
};
use serde_json::Value;
use std::collections::BTreeMap;
fn invalid(message: impl Into<String>) -> String {
    message.into()
}

/// Safe native-mode errors. Original Pi callback/provider errors never cross this API.
#[derive(Debug)]
pub enum Error {
    Invalid(String),
    MissingTerminal,
}

/// Uses the promoted Pi reducer; raw facts are retained separately from its UI projection.
pub struct Session {
    reducer: ResponseSession,
    wire: WireState,
    completed: bool,
}
impl Session {
    pub fn new(model_id: &str) -> Self {
        let model = js_json::from_serde(
            &serde_json::json!({"api":"openai-responses","provider":"openai","id":model_id,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0}}),
        );
        let mut reducer = ResponseSession::new(
            &model,
            &js_json::from_serde(&serde_json::json!({})),
            0.0,
            Box::new(NoopHooks),
        );
        reducer
            .accept_headers(200, js_json::from_serde(&serde_json::json!({})))
            .expect("NoopHooks cannot reject headers");
        reducer.take_events();
        Self {
            reducer,
            wire: WireState::default(),
            completed: false,
        }
    }
    pub fn push(&mut self, data: &str) -> Result<Option<Value>, Error> {
        if self.completed {
            return Err(Error::Invalid(invalid(
                "SIWC event after completed response",
            )));
        }
        let event: Value = serde_json::from_str(data)
            .map_err(|_| Error::Invalid(invalid("invalid SIWC Responses event JSON")))?;
        let response = self.wire.push(&event).map_err(Error::Invalid)?;
        if let Some(response) = &response {
            // A full terminal body can finish items not repeated as individual done
            // events. Empty terminal output requires actual done items in WireState.
            for (index, item) in response["output"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                self.wire.check_type(item).map_err(Error::Invalid)?;
                if self
                    .wire
                    .items
                    .get(&(index as u64))
                    .is_none_or(|item| item.done.is_none())
                {
                    self.feed(&serde_json::json!({"type":"response.output_item.done","output_index":index,"item":item}))?;
                }
            }
        }
        self.feed(&event)?;
        if response.is_some() {
            self.reducer.finish().map_err(|_| {
                Error::Invalid(invalid("SIWC response reducer did not finish successfully"))
            })?;
            self.reducer.take_events();
            self.completed = true;
        }
        Ok(response)
    }
    fn feed(&mut self, event: &Value) -> Result<(), Error> {
        self.reducer
            .feed(&js_json::from_serde(event))
            .map_err(|_| Error::Invalid(invalid("SIWC response reducer rejected an event")))?;
        self.reducer.take_events();
        Ok(())
    }
    pub fn finish(&self) -> Result<(), Error> {
        if self.completed {
            Ok(())
        } else {
            Err(Error::MissingTerminal)
        }
    }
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

#[derive(Default)]
struct WireState {
    items: BTreeMap<u64, PartialItem>,
    response_id: Option<String>,
}
impl WireState {
    fn check_type(&self, item: &Value) -> Result<(), String> {
        if !matches!(
            item["type"].as_str(),
            Some("reasoning" | "message" | "function_call")
        ) {
            return Err(invalid("unsupported SIWC output item"));
        }
        Ok(())
    }
    fn push(&mut self, event: &Value) -> Result<Option<Value>, String> {
        let kind = event["type"]
            .as_str()
            .ok_or_else(|| invalid("Responses event lacks type"))?;
        if event.get("output_index").is_some() {
            let target = self.items.entry(index(event, "output_index")?).or_default();
            let id = event
                .get("item_id")
                .or_else(|| event.get("item").and_then(|v| v.get("id")))
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| invalid("SIWC event lacks output item identity"))?;
            if target
                .item_id
                .as_deref()
                .is_some_and(|previous| previous != id)
            {
                return Err(invalid("SIWC stream changed output item identity"));
            }
            target.item_id = Some(id.to_owned());
        }
        match kind {
            "response.created" | "response.in_progress" | "response.queued" => {
                if let Some(id) = event["response"]["id"].as_str() {
                    self.check_response_id(id)?;
                }
            }
            "response.output_item.added" => {
                let index = index(event, "output_index")?;
                let item = &event["item"];
                self.check_type(item)?;
                let target = self.items.entry(index).or_default();
                if target.item.is_some() {
                    return Err(invalid("duplicate output_item.added index"));
                }
                target.item = Some(item.clone());
            }
            "response.output_item.done" => {
                self.check_type(&event["item"])?;
                let target = self.items.entry(index(event, "output_index")?).or_default();
                if target.done.is_some() {
                    return Err(invalid("duplicate output_item.done index"));
                }
                target.done = Some(event["item"].clone());
            }
            "response.function_call_arguments.delta" => {
                let target = self.items.entry(index(event, "output_index")?).or_default();
                target.arguments.push_str(
                    event["delta"]
                        .as_str()
                        .ok_or_else(|| invalid("function arguments delta is not text"))?,
                );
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
                        .ok_or_else(|| invalid("completed arguments are not text"))?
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
                        .ok_or_else(|| invalid("invalid SIWC reasoning delta"))?,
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
                            .ok_or_else(|| invalid("invalid SIWC finalized reasoning"))?
                            .to_owned(),
                    )
                    .is_some()
                {
                    return Err(invalid("duplicate SIWC reasoning finalization"));
                }
            }
            "response.reasoning_summary_part.added" | "response.reasoning_summary_part.done" => {
                let part = &event["part"];
                if part["type"] != "summary_text" || !part["text"].is_string() {
                    return Err(invalid("unsupported SIWC summary part"));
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
                        return Err(invalid("contradictory SIWC summary finalization"));
                    }
                    target.done_summary.insert(key, text.to_owned());
                }
            }
            "response.completed" => {
                let response = &event["response"];
                if response["status"].as_str() != Some("completed") {
                    return Err(invalid("completed event has non-completed status"));
                }
                if response.get("error").is_some_and(|v| !v.is_null())
                    || response
                        .get("incomplete_details")
                        .is_some_and(|v| !v.is_null())
                {
                    return Err(invalid("completed SIWC response contains failure details"));
                }
                let id = response["id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| invalid("completed response lacks id"))?;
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
                    return Err(invalid("unsupported SIWC content part"));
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
                        return Err(invalid("contradictory SIWC text finalization"));
                    }
                    done.insert(key, text.to_owned());
                }
            }
            _ => {
                return Err(invalid("unsupported SIWC Responses event"));
            }
        }
        Ok(None)
    }

    fn check_response_id(&mut self, id: &str) -> Result<(), String> {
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

    fn complete(&self, response: &Value) -> Result<Value, String> {
        let mut response = response.clone();
        let output = response["output"]
            .as_array()
            .ok_or_else(|| invalid("completed response lacks output array"))?;
        if output.is_empty() && !self.items.is_empty() {
            let mut collected = Vec::with_capacity(self.items.len());
            for (expected, (index, item)) in self.items.iter().enumerate() {
                if *index != expected as u64 {
                    return Err(invalid("SIWC stream has a missing output index"));
                }
                collected.push(
                    item.done
                        .clone()
                        .ok_or_else(|| invalid("SIWC stream contains an unfinished output item"))?,
                );
            }
            response["output"] = Value::Array(collected);
        }
        let output = response["output"]
            .as_array()
            .ok_or_else(|| invalid("completed response lacks complete output array"))?;
        for (index, partial) in &self.items {
            let item = usize::try_from(*index)
                .ok()
                .and_then(|index| output.get(index))
                .ok_or_else(|| invalid("streamed output item is missing from completed output"))?;
            if partial
                .item_id
                .as_deref()
                .is_some_and(|id| item["id"] != id)
            {
                return Err(invalid("completed SIWC item changed identity"));
            }
            if let Some(added) = &partial.item {
                for key in [
                    "type",
                    "id",
                    "call_id",
                    "name",
                    "namespace",
                    "role",
                    "phase",
                ] {
                    if added
                        .get(key)
                        .is_some_and(|value| !value.is_null() && item.get(key) != Some(value))
                    {
                        return Err(invalid(format!("completed output changed streamed {key}")));
                    }
                }
            }
            if let Some(done) = &partial.done
                && done != item
            {
                return Err(invalid(
                    "completed SIWC output changed finalized native item",
                ));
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
                                "completed SIWC reasoning contradicts streamed prefix",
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
                                "completed SIWC reasoning contradicts finalized text",
                            ));
                        }
                    }
                }
            }
        }
        Ok(response)
    }
}
fn index(event: &Value, key: &str) -> Result<u64, String> {
    event[key]
        .as_u64()
        .ok_or_else(|| invalid(format!("Responses event lacks {key}")))
}
