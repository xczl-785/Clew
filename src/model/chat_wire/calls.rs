use std::collections::{BTreeMap, HashMap};

use super::{ModelError, ModelErrorReason, Value, invalid, invalid_response};
use crate::model::parse_wire_json;
use genai::chat::ToolCall;

pub(super) fn identity(value: &Value) -> Result<&str, ModelError> {
    value
        .as_str()
        .filter(|s| {
            !s.trim().is_empty()
                && s.encode_utf16().count() <= 512
                && !s.chars().any(char::is_control)
        })
        .ok_or_else(|| {
            invalid_response(
                ModelErrorReason::IncompleteToolIdentity,
                "invalid Chat identity",
            )
        })
}

pub(super) fn merge_signature(
    target: &mut Option<String>,
    extra: &Value,
    google: bool,
) -> Result<(), ModelError> {
    if extra.is_null() {
        return Ok(());
    }
    let extra = extra
        .as_object()
        .ok_or_else(|| invalid("invalid Chat extra content"))?;
    let Some(data) = extra.get("google").filter(|v| !v.is_null()) else {
        return if google && !extra.is_empty() {
            Err(invalid("unsupported Google Chat content"))
        } else {
            Ok(())
        };
    };
    let data = data
        .as_object()
        .ok_or_else(|| invalid("invalid Google Chat content"))?;
    let Some(value) = data.get("thought_signature").filter(|v| !v.is_null()) else {
        return if google && !data.is_empty() {
            Err(invalid("unsupported Google Chat state"))
        } else {
            Ok(())
        };
    };
    let signature = value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid("invalid Google Chat signature"))?;
    if target.as_ref().is_some_and(|saved| saved != signature) {
        return Err(invalid("conflicting Google Chat signatures"));
    }
    *target = Some(signature.to_owned());
    Ok(())
}

#[derive(Default)]
struct PartialCall {
    index: Option<usize>,
    id: String,
    name: String,
    arguments: String,
    typed: bool,
    signature: Option<String>,
}

#[derive(Default)]
pub(super) struct Calls {
    // Slot identity never changes, including when a compatible stream assigns
    // an explicit index after the first ID-only fragment.
    slots: Vec<PartialCall>,
    by_index: BTreeMap<usize, usize>,
    by_id: HashMap<String, usize>,
}

fn duplicate() -> ModelError {
    invalid_response(
        ModelErrorReason::DuplicateToolCallId,
        "duplicate Chat tool call identity",
    )
}

impl Calls {
    pub(super) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(super) fn generated(&self) -> bool {
        self.slots.iter().any(|c| {
            !c.id.is_empty()
                || !c.name.is_empty()
                || !c.arguments.is_empty()
                || c.signature.is_some()
        })
    }

    pub(super) fn signed(&self) -> bool {
        self.slots.iter().any(|c| c.signature.is_some())
    }

    fn resolve(
        &self,
        index: Option<usize>,
        id: Option<&str>,
        function: &Value,
    ) -> Result<usize, ModelError> {
        let bound = id.and_then(|id| self.by_id.get(id)).copied();
        if let Some(index) = index {
            let occupant = self.by_index.get(&index).copied();
            if let Some(bound) = bound {
                if occupant != Some(bound)
                    && (occupant.is_some() || self.slots[bound].index.is_some())
                {
                    return Err(duplicate());
                }
                return Ok(bound);
            }
            return Ok(occupant.unwrap_or(self.slots.len()));
        }
        if id.is_none() {
            return Err(invalid("unattributed tool delta"));
        }
        if let Some(slot) = bound {
            return Ok(slot);
        }
        let mut unknown = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, c)| c.id.is_empty());
        let Some((slot, _)) = unknown.next() else {
            return Ok(self.slots.len());
        };
        let independent = function["name"].is_string()
            && function["arguments"]
                .as_str()
                .is_some_and(|s| parse_wire_json(s).is_ok_and(|v| v.is_object()));
        if unknown.next().is_some() || independent {
            return Err(invalid("ambiguous late tool identity"));
        }
        Ok(slot)
    }

    pub(super) fn push(
        &mut self,
        delta: &Value,
        strict: bool,
        google: bool,
    ) -> Result<(), ModelError> {
        let id = delta
            .get("id")
            .filter(|v| !v.is_null())
            .map(identity)
            .transpose()?;
        let index = match &delta["index"] {
            Value::Null if !strict => None,
            value => Some(
                value
                    .as_u64()
                    .filter(|i| *i <= 4096)
                    .ok_or_else(|| invalid("invalid Chat tool index"))? as usize,
            ),
        };
        let function = &delta["function"];
        if !function.is_null() && !function.is_object() {
            return Err(invalid("tool function delta is not an object"));
        }
        let slot = self.resolve(index, id, function)?;
        if slot == self.slots.len() {
            if index.is_none() && slot > 4096 {
                return Err(invalid("invalid Chat tool index"));
            }
            self.slots.push(PartialCall::default());
        }
        let call = &mut self.slots[slot];
        if let Some(index) = index {
            self.by_index.insert(index, slot);
            call.index = Some(index);
        }
        if let Some(id) = id {
            if !call.id.is_empty() && call.id != id {
                return Err(invalid("tool call stream index changed identity"));
            }
            self.by_id.insert(id.to_owned(), slot);
            call.id = id.to_owned();
        }
        merge_signature(&mut call.signature, &delta["extra_content"], google)?;
        if !delta["type"].is_null() {
            if delta["type"] != "function" {
                return Err(invalid("unsupported streamed tool call type"));
            }
            call.typed = true;
        }
        if !function["name"].is_null() {
            let name = identity(&function["name"])?;
            if !call.name.is_empty() && call.name != name {
                return Err(invalid("tool stream index changed function"));
            }
            call.name = name.to_owned();
        }
        if !function["arguments"].is_null() {
            call.arguments
                .push_str(function["arguments"].as_str().ok_or_else(|| {
                    invalid_response(
                        ModelErrorReason::MalformedToolArguments,
                        "tool arguments delta is not text",
                    )
                })?);
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        strict: bool,
        require_initial_signature: bool,
        require_object: bool,
    ) -> Result<Vec<ToolCall>, ModelError> {
        // Order explicit indexes within the indexed positions. Keep independent
        // ID-only calls at their arrival positions.
        let mut indexed = self.by_index.values();
        let order = self
            .slots
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if c.index.is_some() {
                    *indexed.next().expect("each indexed slot has a binding")
                } else {
                    i
                }
            })
            .collect::<Vec<_>>();
        let mut slots = self.slots;
        order
            .into_iter()
            .enumerate()
            .map(|(i, slot)| {
                let call = std::mem::take(&mut slots[slot]);
                if strict && (call.index != Some(i) || !call.typed) {
                    return Err(invalid("SDK stream has incomplete tool indexes or types"));
                }
                if i == 0 && require_initial_signature && call.signature.is_none() {
                    return Err(invalid("missing initial Google Chat signature"));
                }
                if call.id.is_empty() || call.name.is_empty() {
                    return Err(invalid_response(
                        ModelErrorReason::IncompleteToolIdentity,
                        "incomplete Chat tool identity",
                    ));
                }
                let arguments = if require_object {
                    let value = parse_wire_json(&call.arguments).map_err(|_| {
                        invalid_response(
                            ModelErrorReason::MalformedToolArguments,
                            "model returned malformed tool arguments",
                        )
                    })?;
                    if !value.is_object() {
                        return Err(invalid("invalid tool call"));
                    }
                    value
                } else {
                    Value::String(call.arguments)
                };
                Ok(ToolCall {
                    call_id: call.id,
                    fn_name: call.name,
                    fn_arguments: arguments,
                    thought_signatures: call.signature.map(|s| vec![s]),
                })
            })
            .collect()
    }
}
