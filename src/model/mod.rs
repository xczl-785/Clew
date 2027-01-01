mod usage_context;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::history::{CallId, HistoryEntry, ProviderCallId};
use crate::mcp::image::VerifiedMcpImage;
use crate::tools::ToolSpec;

pub(crate) use responses_protocol::parse_wire_json;
mod anthropic;
pub use anthropic::API_VERSION as ANTHROPIC_API_VERSION;
pub use anthropic::{AnthropicEffort, AnthropicModel, AnthropicModelConfig, AnthropicThinking};
mod capabilities;
pub use capabilities::{ModelCapabilities, ReasoningEncoding};
mod chat;
mod chat_wire;
mod configured;
mod gemini;
mod gemini_provider;
mod vertex_adc;
pub use gemini::{
    GeminiFailureReason, GeminiHeaders, GeminiModel, GeminiModelConfig, GeminiRoute,
    GeminiThinkingConfig, gemini_request_error, vertex_publisher_catalog_endpoint,
};
pub use gemini_provider::GeminiProviderConfig;
pub use vertex_adc::{VertexAdcCredentials, VertexAdcError};
mod image_capabilities;
pub use image_capabilities::{ImageCapabilities, ImageInputFormats};
mod failure_facts;
pub(crate) mod history_projection;
pub use failure_facts::{ModelFailureFacts, ModelTransportKind};
mod production;
mod provider_spec;
#[cfg(test)]
pub(crate) use production::user_image_tests::fixed_responses_test_body;
mod http_failure;
mod reasoning;
mod sdk_stream;
pub use production::{ProductionModel, ProductionModelConfig, SdkModelConfig};
pub use provider_spec::SdkProvider;
pub use reasoning::{ReasoningDeclaration, ReasoningOptions, ReasoningPolicy};
mod responses;
mod responses_diagnostics;
mod responses_state;
mod siwc;
mod tool_capabilities;
pub(crate) use responses_state::normalize_assistant_reply;
pub use responses_state::{accept_responses_reply, replay_responses_history};
pub use siwc::{SiwcModel, SiwcModelConfig};

pub use configured::{
    ConfiguredModel, ConfiguredModelConfig, ConfiguredModelConfigError, ModelAuth, ModelProtocol,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelErrorKind {
    Authentication,
    RateLimited,
    RequestRejected,
    /// Local configuration, input or Hook rejection, not a provider response.
    LocalRejected,
    Unavailable,
    InvalidResponse,
    DeadlineExceeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelErrorReason {
    EmptyResponse,
    MissingTerminalEvent,
    IncompleteToolIdentity,
    MalformedToolArguments,
    DuplicateToolCallId,
    ProviderResponseParse,
    OutputLimitReached,
    ContextWindowExceeded,
    ModelRefusal,
    ProviderPaused,
    MalformedFunctionCall,
    ResponsesStreamRateLimit,
    ProviderQuotaExhausted,
    ResponsesServiceFailure,
    HistoryProjectionInvalid,
    UnsupportedReasoningEffort,
    UnsupportedUserImages,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolCallBatchError {
    Empty,
    DuplicateProviderCallId(ProviderCallId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError {
    kind: ModelErrorKind,
    reason: Option<ModelErrorReason>,
    diagnostic: String,
    transient: bool,
    input_overflow: bool,
    retry_after: Option<std::time::Duration>,
    facts: Option<ModelFailureFacts>,
    usage: Option<TokenUsage>,
}

impl ModelError {
    pub fn new(kind: ModelErrorKind, diagnostic: impl Into<String>) -> Self {
        Self {
            kind,
            reason: None,
            diagnostic: diagnostic.into(),
            transient: false,
            input_overflow: false,
            retry_after: None,
            facts: None,
            usage: None,
        }
    }

    pub fn with_reason(
        kind: ModelErrorKind,
        reason: ModelErrorReason,
        diagnostic: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            reason: Some(reason),
            diagnostic: diagnostic.into(),
            transient: false,
            input_overflow: false,
            retry_after: None,
            facts: None,
            usage: None,
        }
    }

    pub fn transient(kind: ModelErrorKind, diagnostic: impl Into<String>) -> Self {
        Self {
            kind,
            reason: None,
            diagnostic: diagnostic.into(),
            transient: true,
            input_overflow: false,
            retry_after: None,
            facts: None,
            usage: None,
        }
    }

    pub(crate) fn input_overflow() -> Self {
        let mut error = Self::with_reason(
            ModelErrorKind::RequestRejected,
            ModelErrorReason::ContextWindowExceeded,
            "Model input exceeds the context window",
        );
        error.input_overflow = true;
        error
    }

    /// A valid response ended at its output budget. It must not be admitted
    /// as a final answer or a batch of executable tool intents.
    pub fn output_limit() -> Self {
        Self::with_reason(
            ModelErrorKind::RequestRejected,
            ModelErrorReason::OutputLimitReached,
            "Model reached its output limit; response was truncated",
        )
    }

    /// Context exhaustion without an explicit recovery-eligible terminal,
    /// such as a service failure after already-observed generation.
    pub fn context_exhausted() -> Self {
        Self::with_reason(
            ModelErrorKind::RequestRejected,
            ModelErrorReason::ContextWindowExceeded,
            "Model exhausted the context window",
        )
    }

    pub fn refusal() -> Self {
        Self::with_reason(
            ModelErrorKind::RequestRejected,
            ModelErrorReason::ModelRefusal,
            "Model refused the response",
        )
    }

    /// Only provider-reported usage, independently of answer admission.
    pub fn with_usage(mut self, usage: Option<TokenUsage>) -> Self {
        self.usage = usage;
        self
    }

    pub fn usage(&self) -> Option<&TokenUsage> {
        self.usage.as_ref()
    }

    pub(crate) fn can_compact_input(&self) -> bool {
        self.input_overflow
    }

    pub(crate) fn disable_overflow_recovery(&mut self) {
        self.input_overflow = false;
    }

    pub(crate) fn retry_after(&self) -> Option<std::time::Duration> {
        self.retry_after
    }

    pub fn facts(&self) -> Option<ModelFailureFacts> {
        self.facts
    }

    pub fn reason(&self) -> Option<ModelErrorReason> {
        self.reason
    }

    pub fn with_facts(mut self, facts: ModelFailureFacts) -> Self {
        self.facts = Some(facts);
        self
    }

    pub(crate) fn is_retryable(&self) -> bool {
        (self.kind == ModelErrorKind::RateLimited
            && self.reason != Some(ModelErrorReason::ProviderQuotaExhausted))
            || (self.transient
                && matches!(
                    self.kind,
                    ModelErrorKind::Unavailable | ModelErrorKind::DeadlineExceeded
                ))
    }

    pub fn kind(&self) -> ModelErrorKind {
        self.kind
    }

    pub(crate) fn into_parts(self) -> (ModelErrorKind, Option<ModelErrorReason>, String) {
        (self.kind, self.reason, self.diagnostic)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallIntent {
    provider_call_id: ProviderCallId,
    tool_name: String,
    arguments: String,
}

impl ToolCallIntent {
    pub fn new(
        provider_call_id: ProviderCallId,
        tool_name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            provider_call_id,
            tool_name: tool_name.into(),
            arguments: arguments.into(),
        }
    }

    pub fn provider_call_id(&self) -> &ProviderCallId {
        &self.provider_call_id
    }

    pub fn tool_name(&self) -> &str {
        &self.tool_name
    }

    pub fn arguments(&self) -> &str {
        &self.arguments
    }

    pub(crate) fn into_parts(self) -> (ProviderCallId, String, String) {
        (self.provider_call_id, self.tool_name, self.arguments)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallBatch {
    intents: Vec<ToolCallIntent>,
}

impl ToolCallBatch {
    pub fn new(
        intents: impl IntoIterator<Item = ToolCallIntent>,
    ) -> Result<Self, ToolCallBatchError> {
        let intents = intents.into_iter().collect::<Vec<_>>();
        if intents.is_empty() {
            return Err(ToolCallBatchError::Empty);
        }

        let mut provider_call_ids = HashSet::new();
        for intent in &intents {
            if !provider_call_ids.insert(intent.provider_call_id().clone()) {
                return Err(ToolCallBatchError::DuplicateProviderCallId(
                    intent.provider_call_id().clone(),
                ));
            }
        }

        Ok(Self { intents })
    }

    pub fn intents(&self) -> &[ToolCallIntent] {
        &self.intents
    }

    pub fn len(&self) -> usize {
        self.intents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.intents.is_empty()
    }

    pub fn into_intents(self) -> Vec<ToolCallIntent> {
        self.intents
    }
}

/// Already-authorized project rule text for a single, exact World State
/// occurrence. This input is ephemeral, not a History or persistence fact.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ProjectRuleMessage(Arc<str>);

impl ProjectRuleMessage {
    pub(crate) fn new(text: impl Into<Arc<str>>) -> Self {
        Self(text.into())
    }

    pub(crate) fn text(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ProjectRuleMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectRuleMessage")
            .field("bytes", &self.0.len())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRequest {
    instructions: String,
    project_rule_messages: BTreeMap<usize, ProjectRuleMessage>,
    memory_context: Option<String>,
    history: Vec<HistoryEntry>,
    tools: Vec<ToolSpec>,
    request_local_tools: Vec<ToolSpec>,
    cache_root_thread_id: Option<String>,
    conversation_thread_id: Option<String>,
    incremental_tool_declarations: bool,
    preserve_tool_prefix: bool,
    // Memory-only companion to durable text History, populated by the active Turn.
    mcp_images: HashMap<CallId, Vec<VerifiedMcpImage>>,
    // Occurrence index, never content/hash matching: identical older messages stay text-only.
    user_images: HashMap<usize, Vec<crate::user_image::PreparedUserImage>>,
}

/// Same local history accounting on one JSON string. Compare both the
/// estimate and encoded bytes before adding an omission marker.
pub(crate) fn history_text_footprint(text: &str) -> (u64, usize) {
    let json = serde_json::to_string(text).expect("a history string always serializes");
    (chat::estimate_serialized_tokens(&json), json.len())
}

impl ModelRequest {
    pub fn new(instructions: String, history: Vec<HistoryEntry>, tools: Vec<ToolSpec>) -> Self {
        Self {
            instructions,
            project_rule_messages: BTreeMap::new(),
            memory_context: None,
            history,
            tools,
            request_local_tools: Vec::new(),
            cache_root_thread_id: None,
            conversation_thread_id: None,
            incremental_tool_declarations: false,
            preserve_tool_prefix: false,
            mcp_images: HashMap::new(),
            user_images: HashMap::new(),
        }
    }

    pub fn with_memory_context(mut self, context: Option<String>) -> Self {
        self.memory_context = context.filter(|text| !text.is_empty());
        self
    }

    pub fn memory_context(&self) -> Option<&str> {
        self.memory_context.as_deref()
    }

    pub fn instructions(&self) -> &str {
        &self.instructions
    }

    /// Root conversation identity for provider prompt-cache affinity.
    pub fn with_cache_root_thread_id(mut self, thread_id: Option<String>) -> Self {
        self.cache_root_thread_id = thread_id;
        self
    }

    pub fn cache_root_thread_id(&self) -> Option<&str> {
        self.cache_root_thread_id.as_deref()
    }

    /// Persistent owning Thread identity, separate from shared prompt-cache affinity.
    pub fn with_conversation_thread_id(mut self, thread_id: Option<String>) -> Self {
        self.conversation_thread_id = thread_id;
        self
    }

    pub fn conversation_thread_id(&self) -> Option<&str> {
        self.conversation_thread_id.as_deref()
    }

    /// Keys are positions in this request's final History, not in the Thread
    /// or in a provider's wire array.
    pub(crate) fn with_project_rule_messages(
        mut self,
        messages: BTreeMap<usize, ProjectRuleMessage>,
    ) -> Self {
        self.project_rule_messages = messages;
        self
    }

    pub(crate) fn project_rule_messages(&self) -> &BTreeMap<usize, ProjectRuleMessage> {
        &self.project_rule_messages
    }

    /// Read-only project guidance associated with this request's World State
    /// entries. The index addresses [Self::history], not the provider's wire
    /// array. These values are not user submissions or durable history.
    pub fn project_rule_guidance(&self) -> impl Iterator<Item = (usize, &str)> + '_ {
        self.project_rule_messages()
            .keys()
            .filter_map(move |&index| {
                self.project_rule_message_at(index)
                    .map(|message| (index, message.text()))
            })
    }

    fn project_rule_message_at(&self, index: usize) -> Option<&ProjectRuleMessage> {
        let message = self.project_rule_messages().get(&index)?;
        let HistoryEntry::WorldState(update) = self.history.get(index)? else {
            return None;
        };
        (update.project_rules_changed
            && update.snapshot.project_rules.is_some()
            && update.is_valid())
        .then_some(message)
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub(crate) fn with_request_local_tools(mut self, tools: Vec<ToolSpec>) -> Self {
        self.request_local_tools = tools;
        self
    }

    pub(crate) fn request_local_tool(&self, name: &str) -> Option<&ToolSpec> {
        self.request_local_tools
            .iter()
            .find(|tool| tool.name() == name)
    }

    pub(crate) fn top_level_tools(&self) -> impl Iterator<Item = &ToolSpec> {
        let fixed = self.uses_top_level_tools();
        // Migrate a once-persisted host declaration at its original slot.
        // The actual request-local contract wins, without modifying the
        // stored legacy snapshot or offering two schemas with the same name.
        self.tools
            .iter()
            .filter(move |_| fixed)
            .filter_map(|tool| {
                self.request_local_tool(tool.name()).or_else(|| {
                    (!crate::desktop_display::is_request_local_name(tool.name())).then_some(tool)
                })
            })
            .chain(self.request_local_tools.iter().filter(move |candidate| {
                !fixed
                    || self
                        .tools
                        .iter()
                        .all(|tool| tool.name() != candidate.name())
            }))
    }

    pub(crate) fn with_incremental_tool_declarations(mut self, enabled: bool) -> Self {
        self.incremental_tool_declarations = enabled;
        self
    }

    pub(crate) fn incremental_tool_declarations(&self) -> bool {
        self.incremental_tool_declarations
    }

    pub(crate) fn with_preserved_tool_prefix(mut self, preserve: bool) -> Self {
        self.preserve_tool_prefix = preserve;
        self
    }

    pub(crate) fn uses_top_level_tools(&self) -> bool {
        !self.incremental_tool_declarations || self.preserve_tool_prefix
    }

    pub(crate) fn dispatches_mcp_tools(&self) -> bool {
        self.preserve_tool_prefix
            && self
                .tools
                .iter()
                .any(|tool| tool.name() == crate::tools::MCP_DISPATCH_TOOL)
    }

    pub(crate) fn frozen_mcp_declarations(&self) -> Option<Vec<ToolSpec>> {
        if self
            .top_level_tools()
            .any(|tool| tool.name() == crate::tools::MCP_TOOL_SEARCH)
        {
            let mut visible: Vec<_> = self.top_level_tools().cloned().collect();
            if self.incremental_tool_declarations
                && let Some(catalog) = self.history.iter().rev().find_map(|entry| match entry {
                    HistoryEntry::WorldState(update) => update.snapshot.tool_catalog.as_ref(),
                    _ => None,
                })
            {
                for tool in catalog
                    .iter()
                    .filter(|tool| crate::tools::is_mcp_operation(&tool.name))
                {
                    if !visible.iter().any(|prior| prior.name() == tool.name) {
                        visible.push(tool.specification());
                    }
                }
            }
            return Some(visible);
        }
        if !self.preserve_tool_prefix {
            return None;
        }
        if !self.incremental_tool_declarations {
            return Some(self.tools.clone());
        }
        self.history
            .iter()
            .rev()
            .find_map(|entry| match entry {
                HistoryEntry::WorldState(update) => Some(&update.snapshot),
                _ => None,
            })
            .filter(|snapshot| snapshot.tool_prefix_replacements_blocked)
            .and_then(|snapshot| snapshot.tool_catalog.as_ref())
            .map(|catalog| {
                catalog
                    .iter()
                    .filter(|tool| crate::tools::is_mcp_operation(&tool.name))
                    .map(|tool| tool.specification())
                    .collect()
            })
    }

    pub(crate) fn with_mcp_images(
        mut self,
        images: HashMap<CallId, Vec<VerifiedMcpImage>>,
    ) -> Self {
        self.mcp_images = images;
        self
    }

    pub(crate) fn has_mcp_images(&self) -> bool {
        self.projected_mcp_images().next().is_some()
    }

    pub(crate) fn mcp_images(&self) -> &HashMap<CallId, Vec<VerifiedMcpImage>> {
        &self.mcp_images
    }

    fn projected_mcp_images(&self) -> impl Iterator<Item = &VerifiedMcpImage> {
        self.history
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) if !output.is_error() => {
                    self.mcp_images.get(&output.call_id())
                }
                _ => None,
            })
            .flatten()
    }

    pub(crate) fn with_user_images(
        mut self,
        images: HashMap<usize, Vec<crate::user_image::PreparedUserImage>>,
    ) -> Self {
        self.user_images = images;
        self
    }

    pub(crate) fn user_images_at(
        &self,
        index: usize,
    ) -> Option<&[crate::user_image::PreparedUserImage]> {
        let HistoryEntry::UserMessageWithImages { attachments, .. } = self.history.get(index)?
        else {
            return None;
        };
        let images = self.user_images.get(&index)?;
        (!images.is_empty()
            && images.len() == attachments.len()
            && images
                .iter()
                .zip(attachments)
                .all(|(image, saved)| image.reference() == saved))
        .then_some(images.as_slice())
    }

    pub(crate) fn has_user_images(&self) -> bool {
        self.projected_user_images().next().is_some()
    }
    pub(crate) fn projected_user_images(
        &self,
    ) -> impl Iterator<Item = &crate::user_image::PreparedUserImage> {
        self.user_images
            .keys()
            .filter_map(|index| self.user_images_at(*index))
            .flatten()
    }

    /// Stable local estimate for just this provider-neutral history projection.
    /// Used for the optional compaction tail, not model usage or total admission.
    pub(crate) fn estimated_history_tokens(&self) -> u64 {
        chat::estimate_wire_tokens(&Value::Array(self.encoded_history()))
    }

    pub fn encoded_size_bytes(&self) -> usize {
        let text_bytes =
            self.projected_user_images()
                .fold(self.encoded_text_size_bytes(), |bytes, image| {
                    bytes
                        .saturating_add(image.bytes().len().div_ceil(3).saturating_mul(4))
                        .saturating_add(128)
                });
        self.projected_mcp_images()
            .fold(text_bytes, |bytes, image| {
                // Base64 plus data-URL prefix and typed output envelope; ASCII needs no escaping.
                bytes
                    .saturating_add(image.png_len().div_ceil(3).saturating_mul(4))
                    .saturating_add(128)
            })
    }

    fn encoded_history(&self) -> Vec<Value> {
        let mut patch_calls = std::collections::HashSet::new();
        self.history
            .iter()
            .enumerate()
            .map(|(index, entry)| match entry {
                HistoryEntry::WorldState(update) => {
                    let mut state = json!({"kind":"world_state","role":"host"});
                    if update.has_text_projection() {
                        state["content"] = json!(update.render());
                    }
                    if let Some(delta) = &update.tool_catalog_delta {
                        if self.dispatches_mcp_tools() {
                            state["mcp_catalog"] = json!(history_projection::mcp_catalog_notice(delta));
                        } else if self.incremental_tool_declarations {
                            let prefix = update.snapshot.tool_prefix_replacements_blocked.then_some(self.tools.as_slice());
                            state["tool_items"] = json!(history_projection::tool_catalog_items(delta, Some("functions"), prefix));
                        }
                    }
                    if let Some(rule) = self.project_rule_message_at(index) {
                        state["project_rule"] = json!({"role":"user","content":rule.text()});
                    }
                    state
                }
                HistoryEntry::SkillContext(context) => json!({"kind":"skill_context","context":context}),
                HistoryEntry::SkillUsageManifest(manifest) => json!({"kind":"skill_usage_manifest","manifest":manifest}),
                HistoryEntry::CompactionSummary(content) => {
                    json!({ "kind": "compaction_summary", "content": content })
                }
                HistoryEntry::CommandCompletions(commands) => json!({"kind":"command_completions","role":"host","commands":commands}),
                HistoryEntry::Collaboration(message) => {
                    json!({ "kind": "subagent_input", "content": message.model_content() })
                }
                HistoryEntry::PeerThread(input) => {
                    json!({ "kind": "peer_thread_input", "content": input.model_content() })
                }
                HistoryEntry::UserMessage(content) => {
                    json!({ "kind": "user_message", "content": content })
                }
                HistoryEntry::UserMessageWithImages { content, attachments } => {
                    json!({ "kind": "user_message", "content": history_projection::unavailable_images_text(content, attachments.len()) })
                }
                HistoryEntry::AssistantMessage(content) => {
                    json!({ "kind": "assistant_message", "content": content })
                }
                HistoryEntry::AssistantMessageWithState { content, state } => json!({ "kind":"assistant_message", "content":content, "assistant_state":state }),
                HistoryEntry::FunctionCallBatch(batch) => {
                    patch_calls.clear();
                    patch_calls.extend(
                        batch.calls().iter().filter(|call| call.tool_name() == "apply_patch").map(|call| call.id())
                    );
                    json!({
                        "assistant_state":batch.assistant_state(),
                        "kind": "function_call_batch",
                        "calls": batch.calls().iter().map(|call| json!({
                            "call_id": call.id().value(),
                            "provider_call_id": call.provider_call_id().as_str(),
                            "tool_name": call.tool_name(),
                            "arguments": call.arguments()
                        })).collect::<Vec<_>>()
                    })
                }
                HistoryEntry::FunctionCallOutput(output) => {
                    let content = if patch_calls.remove(&output.call_id()) {
                        crate::tools::patch_model_receipt(output)
                    } else {
                        std::borrow::Cow::Borrowed(output.content())
                    };
                    json!({
                        "kind": "function_call_output",
                        "call_id": output.call_id().value(),
                        "content": content,
                        "is_error": output.is_error(), "skill_use":output.skill_use()
                    })
                }
            })
            .collect()
    }

    fn encoded_text_size_bytes(&self) -> usize {
        let history = self.encoded_history();
        let tools = self
            .top_level_tools()
            .map(|tool| {
                json!({
                    "name": tool.name(),
                    "description": tool.description(),
                    "parameters": tool.parameters()
                })
            })
            .collect::<Vec<_>>();
        let projection = json!({
            "instructions": self.instructions,
            "project_memory": self.memory_context,
            "history": history,
            "tools": tools
        });
        serde_json::to_vec(&projection)
            .expect("the provider-neutral ModelRequest projection must serialize")
            .len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelResponse {
    FinalText(String),
    ToolCalls(ToolCallBatch),
    WithState {
        reply: Box<ModelResponse>,
        state: crate::history::AssistantState,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenUsage {
    input_tokens: u64,
    /// `None` means the provider did not report cache hits; `Some(0)` is an
    /// explicitly reported miss.
    cached_input_tokens: Option<u64>,
    /// Provider-reported prompt tokens written to cache. Providers without a
    /// cache-write metric report `None`.
    cache_write_input_tokens: Option<u64>,
    output_tokens: u64,
}

impl TokenUsage {
    pub fn new(input_tokens: u64, output_tokens: u64) -> Self {
        Self {
            input_tokens,
            cached_input_tokens: None,
            cache_write_input_tokens: None,
            output_tokens,
        }
    }

    pub fn with_cached(
        input_tokens: u64,
        cached_input_tokens: Option<u64>,
        output_tokens: u64,
    ) -> Self {
        Self {
            input_tokens,
            cached_input_tokens,
            cache_write_input_tokens: None,
            output_tokens,
        }
    }

    pub fn with_cached_and_write(
        input_tokens: u64,
        cached_input_tokens: Option<u64>,
        cache_write_input_tokens: Option<u64>,
        output_tokens: u64,
    ) -> Self {
        Self {
            input_tokens,
            cached_input_tokens,
            cache_write_input_tokens,
            output_tokens,
        }
    }

    pub fn input_tokens(self) -> u64 {
        self.input_tokens
    }
    pub fn cached_input_tokens(self) -> Option<u64> {
        self.cached_input_tokens
    }
    pub fn cache_write_input_tokens(self) -> Option<u64> {
        self.cache_write_input_tokens
    }
    pub fn output_tokens(self) -> u64 {
        self.output_tokens
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSample {
    response: ModelResponse,
    usage: Option<TokenUsage>,
    context_input: Option<u64>,
}

impl ModelSample {
    pub fn new(response: ModelResponse, usage: Option<TokenUsage>) -> Self {
        Self {
            response,
            usage,
            context_input: usage.map(TokenUsage::input_tokens),
        }
    }

    /// Capacity uses the logical input even when billing is partial or spans requests.
    pub(crate) fn with_context_input(mut self, input: Option<u64>) -> Self {
        self.context_input = input;
        self
    }

    pub(crate) fn context_input(&self) -> Option<u64> {
        self.context_input
    }

    pub fn without_usage(response: ModelResponse) -> Self {
        Self::new(response, None)
    }

    pub fn usage(&self) -> Option<&TokenUsage> {
        self.usage.as_ref()
    }

    pub fn into_parts(self) -> (ModelResponse, Option<TokenUsage>) {
        (self.response, self.usage)
    }
}

impl ModelResponse {
    pub fn with_state(self, state: crate::history::AssistantState) -> Self {
        if state.is_empty() {
            self
        } else {
            Self::WithState {
                reply: Box::new(self),
                state,
            }
        }
    }
    pub fn into_assistant_parts(self) -> (Self, crate::history::AssistantState) {
        match self {
            Self::WithState { reply, state } => {
                let (reply, _) = reply.into_assistant_parts();
                (reply, state)
            }
            reply => (reply, crate::history::AssistantState::default()),
        }
    }
    pub fn final_text(content: impl Into<String>) -> Self {
        Self::FinalText(content.into())
    }

    pub fn tool_call(intent: ToolCallIntent) -> Self {
        Self::ToolCalls(ToolCallBatch {
            intents: vec![intent],
        })
    }

    pub fn tool_calls(
        intents: impl IntoIterator<Item = ToolCallIntent>,
    ) -> Result<Self, ToolCallBatchError> {
        ToolCallBatch::new(intents).map(Self::ToolCalls)
    }
}

/// Display-only candidate text. Never reasoning, tool arguments, or a committed answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelProcessMessage {
    pub output_index: u64,
    pub content: String,
    /// Present only after the protocol's complete response has been validated.
    /// This is a projection ordinal, not permission to commit or execute.
    pub process_index: Option<usize>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelContentUpdate {
    Snapshot(String),
    Withdrawn,
    ProcessSnapshot(Vec<ModelProcessMessage>),
}
pub trait ModelContentObserver: Send {
    /// Notification after projection succeeds, immediately before transport.
    fn request_started(&mut self) {}
    fn observe(&mut self, update: ModelContentUpdate);
}
pub(crate) struct ContentPublisher<'a> {
    observer: &'a mut dyn ModelContentObserver,
    last: Option<ModelContentUpdate>,
    last_process: Vec<ModelProcessMessage>,
}
impl<'a> ContentPublisher<'a> {
    fn new(observer: &'a mut dyn ModelContentObserver) -> Self {
        Self {
            observer,
            last: None,
            last_process: Vec::new(),
        }
    }
    fn publish(&mut self, update: ModelContentUpdate) {
        if self
            .last
            .as_ref()
            .is_some_and(|last| matches!(last, ModelContentUpdate::Withdrawn))
            || self.last.as_ref() == Some(&update)
        {
            return;
        }
        if self.last.is_none()
            && matches!(&update,ModelContentUpdate::Snapshot(text) if text.is_empty())
        {
            return;
        }
        self.last = Some(update.clone());
        self.observer.observe(update);
    }
    fn responses(&mut self, preview: responses_protocol::ContentPreview) {
        self.publish(match preview {
            responses_protocol::ContentPreview::Text(text) => ModelContentUpdate::Snapshot(text),
            responses_protocol::ContentPreview::ToolCalls => ModelContentUpdate::Withdrawn,
        });
    }
    fn process(&mut self, preview: Vec<responses_protocol::ProcessPreview>) {
        let messages = preview
            .into_iter()
            .map(|message| ModelProcessMessage {
                output_index: message.output_index,
                content: message.text,
                process_index: None,
            })
            .collect::<Vec<_>>();
        self.process_messages(messages);
    }
    fn process_completed(&mut self, output: &[Value], native: bool) {
        let tool_batch = output.iter().any(|item| item["type"] == "function_call");
        let messages = output
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item["type"] == "message"
                    && (matches!(
                        item["phase"].as_str(),
                        Some("commentary" | "partial_answer")
                    ) || (tool_batch && (!native || item["phase"].is_null())))
            })
            .enumerate()
            .map(
                |(process_index, (output_index, item))| ModelProcessMessage {
                    output_index: output_index as u64,
                    content: item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|part| part["type"] == "output_text")
                        .filter_map(|part| part["text"].as_str())
                        .collect(),
                    process_index: Some(process_index),
                },
            )
            .collect();
        self.process_messages(messages);
    }
    fn process_messages(&mut self, messages: Vec<ModelProcessMessage>) {
        if self.last_process != messages {
            self.last_process = messages.clone();
            self.observer
                .observe(ModelContentUpdate::ProcessSnapshot(messages));
        }
    }
}
pub(crate) struct IgnoreModelContent;
impl ModelContentObserver for IgnoreModelContent {
    fn observe(&mut self, _: ModelContentUpdate) {}
}

/// Only the versioned digest is returned. Credentials are represented by an
/// existing opaque connection identity, never by the bearer/access token.
fn hash_project_rule_route(
    backend: &str,
    protocol: ModelProtocol,
    endpoint: &str,
    model: &str,
    credential_identity: &str,
) -> String {
    let protocol = protocol.as_str();
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    digest.update(b"Clew project rule projection route v1\0");
    for field in [backend, protocol, endpoint, model, credential_identity] {
        digest.update(&(field.len() as u64).to_le_bytes());
        digest.update(field.as_bytes());
    }
    digest
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub trait Model {
    /// Optional owned lifetime for resources usable only during an active Task
    /// (including its retries and tool follow-ups). Dropped on every exit.
    fn sampling_scope(&self) -> Option<Box<dyn Send>> {
        None
    }

    /// Opaque identity of the selected request route. Absence is not evidence
    /// that a rule projection from a previous session is reusable.
    fn project_rule_projection_scope(&self) -> Option<String> {
        None
    }

    /// A complete prepared capability view. Existing standalone Model
    /// implementations can still opt in by the individual legacy methods.
    fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities {
            user_images: self.supports_user_images(),
            tool_images: self.supports_tool_images(),
            incremental_tool_declarations: self.supports_incremental_tool_declarations(),
            mcp_tool_dispatch: self.supports_mcp_tool_dispatch(),
            ..ModelCapabilities::default()
        }
    }

    /// Explicit user image input is independent of optional MCP image outputs.
    fn supports_user_images(&self) -> bool {
        false
    }

    /// Only opt in when the selected model and transport support typed tool outputs.
    fn supports_tool_images(&self) -> bool {
        false
    }

    /// Whether this adapter can declare functions through appended Responses input items.
    fn supports_incremental_tool_declarations(&self) -> bool {
        false
    }

    /// Whether a new model window can use the fixed MCP dispatcher and catalog updates.
    fn supports_mcp_tool_dispatch(&self) -> bool {
        false
    }

    /// This model can summarize a complete replay and explicitly start a fresh context.
    fn supports_new_context_compaction(&self) -> bool {
        false
    }
    fn sample(
        &mut self,
        request: ModelRequest,
    ) -> impl Future<Output = Result<ModelResponse, ModelError>> + Send;
    fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> impl Future<Output = Result<ModelSample, ModelError>> + Send
    where
        Self: Send,
    {
        async move { self.sample(request).await.map(ModelSample::without_usage) }
    }

    fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn ModelContentObserver,
    ) -> impl Future<Output = Result<ModelSample, ModelError>> + Send
    where
        Self: Send,
    {
        observer.request_started();
        self.sample_with_usage(request)
    }

    fn estimate_request_tokens(&self, _request: &ModelRequest) -> Option<u64> {
        None
    }
}

impl ModelErrorKind {
    pub(crate) fn log_name(self) -> &'static str {
        match self {
            Self::Authentication => "authentication",
            Self::RateLimited => "rate_limited",
            Self::RequestRejected => "request_rejected",
            Self::LocalRejected => "local_rejected",
            Self::Unavailable => "unavailable",
            Self::InvalidResponse => "invalid_response",
            Self::DeadlineExceeded => "deadline_exceeded",
        }
    }
}
impl ModelErrorReason {
    pub(crate) fn log_name(self) -> &'static str {
        match self {
            Self::EmptyResponse => "empty_response",
            Self::MissingTerminalEvent => "missing_terminal_event",
            Self::IncompleteToolIdentity => "incomplete_tool_identity",
            Self::MalformedToolArguments => "malformed_tool_arguments",
            Self::DuplicateToolCallId => "duplicate_tool_call_id",
            Self::ProviderResponseParse => "provider_response_parse",
            Self::OutputLimitReached => "output_limit_reached",
            Self::ContextWindowExceeded => "context_window_exceeded",
            Self::ModelRefusal => "model_refusal",
            Self::ProviderPaused => "provider_paused",
            Self::MalformedFunctionCall => "malformed_function_call",
            Self::ResponsesStreamRateLimit => "responses_stream_rate_limit",
            Self::ProviderQuotaExhausted => "provider_quota_exhausted",
            Self::ResponsesServiceFailure => "responses_service_failure",
            Self::HistoryProjectionInvalid => "history_projection_invalid",
            Self::UnsupportedReasoningEffort => "unsupported_reasoning_effort",
            Self::UnsupportedUserImages => "unsupported_user_images",
        }
    }
}
impl ModelError {
    pub(crate) fn log_failure(&self) {
        // The diagnostic string is deliberately excluded, including at DEBUG.
        tracing::warn!(
            event = "model_attempt_failure",
            kind = self.kind.log_name(),
            reason = self
                .reason
                .map_or("unspecified", ModelErrorReason::log_name)
        );
        match self.facts {
            Some(ModelFailureFacts::HttpStatus(status)) => tracing::warn!(
                event = "model_transport_failure",
                stage = "http",
                status_code = status
            ),
            Some(ModelFailureFacts::VertexAdc(reason)) => tracing::warn!(
                event = "model_transport_failure",
                stage = "vertex_adc",
                reason = reason.code()
            ),
            Some(ModelFailureFacts::Gemini { status, reason }) => tracing::warn!(
                event = "model_transport_failure",
                stage = "google",
                status_code = ?status,
                reason = ?reason
            ),
            Some(ModelFailureFacts::SiwcAuthorizationHttpStatus(status)) => tracing::warn!(
                event = "model_transport_failure",
                stage = "authorization",
                status_code = status
            ),
            Some(ModelFailureFacts::Transport(kind)) => tracing::warn!(
                event = "model_transport_failure",
                reason = match kind {
                    ModelTransportKind::Timeout => "timeout",
                    ModelTransportKind::Connection => "connection",
                    ModelTransportKind::ProxyConfiguration => "proxy_configuration",
                    ModelTransportKind::ProxyAutomaticUnsupported => "proxy_automatic_unsupported",
                    ModelTransportKind::ProxyUnavailable => "proxy_unavailable",
                    ModelTransportKind::Request => "request",
                    ModelTransportKind::Other => "other",
                }
            ),
            Some(ModelFailureFacts::SiwcUsageLimitExceeded) => {
                tracing::warn!(event = "model_transport_failure", reason = "usage_limit")
            }
            Some(ModelFailureFacts::SiwcUsageUnavailable) => tracing::warn!(
                event = "model_transport_failure",
                reason = "usage_unavailable"
            ),
            Some(ModelFailureFacts::SiwcServiceError) => {
                tracing::warn!(event = "model_transport_failure", reason = "service_error")
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ModelRequest;
    use crate::history::HistoryEntry;
    use crate::tools::ToolSpec;

    #[test]
    fn compact_patch_projection_is_paired_by_call_in_wire_and_request_budget() {
        use super::history_projection;
        use crate::CallId;
        let patch_id = CallId::new(1);
        let unrelated_id = CallId::new(2);
        let name = |id, provider_id, tool| {
            crate::FunctionCall::new(id, crate::ProviderCallId::new(provider_id), tool, "{}")
        };
        let batch = crate::FunctionCallBatch::new(vec![
            name(patch_id, "patch-1", "apply_patch"),
            name(unrelated_id, "read-2", "read_file"),
        ]);
        let raw = json!({"operation":"apply_patch","status":"applied",
            "paths":["actual.txt"],"changed_count":1,"exact":true,"truncated":false,
            "diff":"diff payload".repeat(100), "turn_diff":"cumulative body"})
        .to_string();
        let request = ModelRequest::new(
            String::new(),
            vec![
                HistoryEntry::FunctionCallBatch(batch),
                HistoryEntry::FunctionCallOutput(crate::FunctionCallOutput::success(
                    unrelated_id,
                    &raw,
                )),
                HistoryEntry::FunctionCallOutput(crate::FunctionCallOutput::success(
                    patch_id, &raw,
                )),
            ],
            Vec::new(),
        );
        let canonical = request.encoded_history();
        assert_eq!(canonical[1]["content"], raw);
        let wire = history_projection::project_request(&request, None).unwrap();
        let values = wire
            .iter()
            .filter_map(|entry| {
                if let history_projection::Entry::Output { name, content, .. } = entry {
                    Some((name.as_str(), content.as_str()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(values[0], ("read_file", raw.as_str()));
        assert_eq!(values[1].0, "apply_patch");
        assert_eq!(canonical[2]["content"].as_str(), Some(values[1].1));
        assert!(!values[1].1.contains("diff payload"));
    }

    #[test]
    fn request_cache_root_identity_is_opt_in() {
        let request = ModelRequest::new("i".to_owned(), Vec::new(), Vec::new());
        assert_eq!(request.cache_root_thread_id(), None);
        let request = request.with_cache_root_thread_id(Some("root-thread".to_owned()));
        assert_eq!(request.cache_root_thread_id(), Some("root-thread"));
    }

    #[test]
    fn conversation_identity_is_independent_of_cache_root_and_content_size() {
        let base = ModelRequest::new("i".into(), vec![], vec![]);
        assert_eq!(base.conversation_thread_id(), None);
        let request = base
            .clone()
            .with_cache_root_thread_id(Some("root".into()))
            .with_conversation_thread_id(Some("child".into()));
        assert_eq!(request.clone().conversation_thread_id(), Some("child"));
        assert_eq!(request.cache_root_thread_id(), Some("root"));
        assert_eq!(request.encoded_size_bytes(), base.encoded_size_bytes());
    }

    #[test]
    fn canonical_request_size_accounts_for_each_model_visible_component() {
        let base = ModelRequest::new("i".to_owned(), Vec::new(), Vec::new());
        let with_instructions =
            ModelRequest::new("instructions expanded".to_owned(), Vec::new(), Vec::new());
        let with_history = ModelRequest::new(
            "i".to_owned(),
            vec![HistoryEntry::UserMessage("history".to_owned())],
            Vec::new(),
        );
        let with_tools = ModelRequest::new(
            "i".to_owned(),
            Vec::new(),
            vec![ToolSpec::new(
                "read_file",
                "read evidence",
                json!({ "type": "object" }),
            )],
        );

        assert!(with_instructions.encoded_size_bytes() > base.encoded_size_bytes());
        assert!(with_history.encoded_size_bytes() > base.encoded_size_bytes());
        assert!(with_tools.encoded_size_bytes() > base.encoded_size_bytes());
        assert_eq!(base.encoded_size_bytes(), base.encoded_size_bytes());
    }
}

#[cfg(test)]
mod responses_wire_tests;

#[cfg(test)]
mod project_rule_projection_tests;

#[cfg(test)]
mod process_projection_tests {
    use super::*;

    #[test]
    fn process_stream_terminal_mapping_matches_durable_projection_with_unphased_items() {
        let output = json!([
            {"type":"message","id":"empty","role":"assistant","content":[{"type":"output_text","text":""}]},
            {"type":"message","id":"progress","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"progress"}]},
            {"type":"function_call","id":"tool","call_id":"call","name":"read_file","arguments":"{}"}
        ]).as_array().unwrap().clone();
        for native in [false, true] {
            let mut observer = configured::wire_tests::Capture {
                updates: vec![],
                release: None,
            };
            ContentPublisher::new(&mut observer).process_completed(&output, native);
            let ModelContentUpdate::ProcessSnapshot(messages) = &observer.updates[0] else {
                panic!("process mapping");
            };
            assert_eq!(messages[1].output_index, 1);
            assert_eq!(messages[1].process_index, Some(1));
            let state = if native {
                crate::AssistantState {
                    responses: Some(
                        crate::ResponsesReplyState::new(
                            crate::ResponsesReplayScope {
                                connection: "fixture".into(),
                                endpoint: "https://fixture.invalid".into(),
                                model: "fixture".into(),
                            },
                            "r".into(),
                            output.clone(),
                        )
                        .unwrap(),
                    ),
                    ..Default::default()
                }
            } else {
                crate::AssistantState {
                    process_messages: vec![String::new(), "progress".into()],
                    ..Default::default()
                }
            };
            assert_eq!(
                state.process_messages(7, true),
                vec![(
                    format!("step-7-process-{}", messages[1].process_index.unwrap()),
                    messages[1].content.clone()
                )]
            );
        }
    }
}
