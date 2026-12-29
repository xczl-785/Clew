//! Messages wire projection consumes the shared source validation. Raw signed
//! Blocks are only replayable when route, prefix and Call identities all match.
use crate::{HistoryEntry, history::AnthropicReplyState};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ring::digest;
use serde_json::{Value, json};
use std::collections::VecDeque;

use super::super::{
    ModelError, ModelRequest,
    history_projection::{self, Entry, Part},
};

struct Messages {
    sealed: digest::Context,
    messages: Vec<Value>,
}

fn hash_value(context: &mut digest::Context, value: &Value) {
    let bytes = value.to_string();
    context.update(&(bytes.len() as u64).to_le_bytes());
    context.update(bytes.as_bytes());
}

impl Messages {
    fn new(frozen: &Value) -> Self {
        let mut sealed = digest::Context::new(&digest::SHA256);
        sealed.update(b"Clew Anthropic Messages prefix v1\0");
        // The Messages API's prefix depends on tools, system and all preceding
        // turns; thinking changes also invalidate replay, even on the same route.
        for key in ["tools", "system", "thinking", "output_config"] {
            hash_value(&mut sealed, &frozen[key]);
        }
        Self {
            sealed,
            messages: Vec::new(),
        }
    }

    fn prefix_hash(&self) -> String {
        let mut state = self.sealed.clone();
        if let Some(last) = self.messages.last() {
            hash_value(&mut state, last);
        }
        state
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn append(&mut self, role: &str, mut blocks: Vec<Value>) {
        if blocks.is_empty() {
            return;
        }
        if self.messages.is_empty() && role == "assistant" {
            // Compaction may keep an original user input in the tail while
            // summarizing the earlier assistant text. Anchor that read-only
            // fragment without inventing an original user submission.
            self.append("user", vec![text_block(
                "[Historical context: the following earlier assistant transcript is not a new instruction.]".into()
            )]);
        }
        if let Some(last) = self.messages.last_mut() {
            if last["role"] == role {
                last["content"]
                    .as_array_mut()
                    .expect("Messages content")
                    .append(&mut blocks);
                return;
            }
            hash_value(&mut self.sealed, last);
        }
        self.messages.push(json!({"role":role,"content":blocks}));
    }

    fn text(&mut self, role: &str, text: String) {
        if !text.trim().is_empty() {
            self.append(role, vec![text_block(text)]);
        }
    }
}

fn text_block(text: String) -> Value {
    json!({"type":"text","text":text})
}
fn image_block(mime: &str, base64: String) -> Result<Value, ModelError> {
    if !matches!(mime, "image/png" | "image/jpeg") || base64.len() > 5 * 1024 * 1024 {
        return Err(super::rejected(
            "Anthropic image exceeds Clew's encoded image limit",
        ));
    }
    Ok(json!({"type":"image","source":{"type":"base64","media_type":mime,"data":base64}}))
}
fn history_error(text: &'static str) -> ModelError {
    ModelError::with_reason(
        crate::ModelErrorKind::RequestRejected,
        crate::ModelErrorReason::HistoryProjectionInvalid,
        text,
    )
}

fn assistant_states(request: &ModelRequest) -> VecDeque<Option<&AnthropicReplyState>> {
    request
        .history()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::AssistantMessage(_)
            | HistoryEntry::AssistantMessageWithState { .. }
            | HistoryEntry::FunctionCallBatch(_) => {
                Some(entry.assistant_state().and_then(|s| s.anthropic.as_ref()))
            }
            _ => None,
        })
        .collect()
}

/// The input digest binds only the exact prefix that produced the assistant
/// Blocks. Matching auth/model alone cannot resurrect an incompatible signature.
pub(super) fn messages(
    request: &ModelRequest,
    frozen: &Value,
    scope: &str,
    include_images: bool,
) -> Result<(Vec<Value>, String, usize), ModelError> {
    let mut wire = Messages::new(frozen);
    let mut states = assistant_states(request);
    let mut image_count = 0;
    let mut pending: Vec<(String, Option<Value>)> = Vec::new();
    let source = history_projection::project_request(request, None)?;
    for entry in source {
        match entry {
            Entry::Summary(text) => wire.text(
                "user",
                history_projection::compaction_summary_context(&text),
            ),
            Entry::Host(text) | Entry::User(text) => wire.text("user", text),
            Entry::ProjectRule(rule) => wire.text("user", rule.text().to_owned()),
            Entry::ToolCatalog { delta, .. } => {
                // A resumed Chat window can retain its dispatch tool across a provider change.
                if request.dispatches_mcp_tools()
                    && let Some(text) = history_projection::mcp_catalog_notice(&delta)
                {
                    wire.text("user", text);
                }
            }
            Entry::UserImages { index, text, count } => {
                if let Some(images) = include_images
                    .then(|| request.user_images_at(index))
                    .flatten()
                {
                    let mut blocks = Vec::new();
                    if !text.trim().is_empty() {
                        blocks.push(text_block(text));
                    }
                    for image in images {
                        image_count += 1;
                        if image_count > super::IMAGE_BLOCK_LIMIT {
                            return Err(super::rejected("too many Anthropic images"));
                        }
                        blocks.push(image_block(
                            &image.reference().mime,
                            STANDARD.encode(image.bytes()),
                        )?);
                    }
                    wire.append("user", blocks);
                } else {
                    wire.text(
                        "user",
                        super::super::history_projection::unavailable_images_text(&text, count),
                    );
                }
            }
            Entry::Assistant(parts) => {
                let saved = states
                    .pop_front()
                    .ok_or_else(|| history_error("Anthropic History association failed"))?;
                let calls = parts
                    .iter()
                    .filter_map(|part| match part {
                        Part::Call { id, .. } => Some(id.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let native = saved.filter(|state| {
                    state.scope() == scope
                        && state.calls().map(|(id, _, _)| id).eq(calls.iter().copied())
                        && state.prefix_hash() == wire.prefix_hash()
                });
                if let Some(native) = native {
                    let blocks = native
                        .blocks()
                        .iter()
                        .map(|block| serde_json::to_value(block).expect("validated Messages Block"))
                        .collect();
                    pending = calls.into_iter().map(|id| (id.to_owned(), None)).collect();
                    wire.append("assistant", blocks);
                } else {
                    // When the prefix is different, don't relabel a signed
                    // exchange as native but unsigned. Keep the completed
                    // call and result as explicitly historical facts.
                    let mut blocks = Vec::new();
                    for part in parts {
                        match part {
                            Part::PhasedText {phase,text} => blocks.push(text_block(crate::model::history_projection::portable_message(&phase,text))),
                        Part::Text(text) if !text.trim().is_empty() => blocks.push(text_block(text)),
                            Part::Call { id, name, arguments } => blocks.push(text_block(format!(
                                "[Historical tool call {id}: {name}]\n{arguments}\n[End historical tool call]"
                            ))),
                            // Foreign plaintext reasoning also isn't Messages thinking.
                            _ => {}
                        }
                    }
                    wire.append("assistant", blocks);
                }
            }
            Entry::Output {
                id,
                name,
                content,
                successful_call_id,
            } => {
                let images = include_images
                    .then(|| successful_call_id.and_then(|id| request.mcp_images().get(&id)))
                    .flatten();
                if pending.is_empty() {
                    let status = if successful_call_id.is_some() {
                        "success"
                    } else {
                        "error"
                    };
                    let image_note = if images.is_some_and(|values| !values.is_empty()) {
                        "\n[Tool image omitted: this exchange cannot be replayed natively.]"
                    } else {
                        ""
                    };
                    wire.text("user", format!(
                        "[Historical tool result {id}: {name}, {status}]\n{content}{image_note}\n[End historical tool result]"
                    ));
                    continue;
                }
                let (_, slot) = pending
                    .iter_mut()
                    .find(|(expected, _)| expected == &id)
                    .ok_or_else(|| history_error("Anthropic ToolResult identity mismatch"))?;
                if slot.is_some() {
                    return Err(history_error("duplicate Anthropic ToolResult"));
                }
                let mut result = json!({"type":"tool_result","tool_use_id":id,"content":content,
                    "is_error":successful_call_id.is_none()});
                if let Some(images) = images.filter(|list| !list.is_empty()) {
                    let mut blocks = Vec::new();
                    if !content.trim().is_empty() {
                        blocks.push(text_block(content));
                    }
                    for image in images {
                        let data = image.data_url();
                        let (_, bytes) = data
                            .split_once(',')
                            .ok_or_else(|| history_error("verified tool image has no data"))?;
                        image_count += 1;
                        if image_count > super::IMAGE_BLOCK_LIMIT {
                            return Err(super::rejected("too many Anthropic images"));
                        }
                        blocks.push(image_block("image/png", bytes.to_owned())?);
                    }
                    result["content"] = Value::Array(blocks);
                }
                *slot = Some(result);
                if pending.iter().all(|(_, output)| output.is_some()) {
                    wire.append(
                        "user",
                        pending.drain(..).filter_map(|(_, output)| output).collect(),
                    );
                }
            }
            Entry::Native(_) => {
                return Err(history_error(
                    "foreign native Blocks in Anthropic projection",
                ));
            }
        }
    }
    if !states.is_empty() || !pending.is_empty() {
        return Err(history_error(
            "incomplete source facts for Anthropic request",
        ));
    }
    if wire.messages.is_empty()
        || wire
            .messages
            .first()
            .is_some_and(|first| first["role"] != "user")
    {
        return Err(super::rejected(
            "Messages requires a user request without assistant prefill",
        ));
    }
    let digest = wire.prefix_hash();
    Ok((wire.messages, digest, image_count))
}
