use crate::skills::{SkillContext, SkillUsageManifest, SkillUse};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
mod anthropic;
pub(crate) use anthropic::AnthropicBlock;
pub use anthropic::AnthropicReplyState;
mod chat;
mod gemini;
pub use chat::ChatReplyState;
mod responses;
pub use gemini::GeminiReplyState;
pub(crate) use gemini::GeminiReplyStateError;
pub(crate) use responses::ReplyAdmissionError;
pub use responses::{ResponsesReplayScope, ResponsesReplyState};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningDialect {
    Deepseek,
    Mimo,
    Glm,
    Minimax,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReasoningState {
    pub dialect: ReasoningDialect,
    pub content: String,
}
impl std::fmt::Debug for ReasoningState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReasoningState")
            .field("dialect", &self.dialect)
            .field("content", &"REDACTED")
            .finish()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssistantState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatReplyState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub responses: Option<ResponsesReplyState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gemini: Option<GeminiReplyState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anthropic: Option<AnthropicReplyState>,
    /// Accepted public commentary, separate from final text and private reasoning.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub process_messages: Vec<String>,
}
impl AssistantState {
    pub fn is_empty(&self) -> bool {
        self.reasoning.is_none()
            && self.chat.is_none()
            && self.text.is_none()
            && self.responses.is_none()
            && self.gemini.is_none()
            && self.anthropic.is_none()
            && self.process_messages.is_empty()
    }
    /// Shared live/recovery projection; never interprets reasoning as public text.
    pub(crate) fn process_messages(&self, step: u64, tool_batch: bool) -> Vec<(String, String)> {
        let texts: Vec<String> = if let Some(native) = &self.responses {
            native
                .output()
                .iter()
                .filter(|item| {
                    item["type"] == "message"
                        && (matches!(
                            item["phase"].as_str(),
                            Some("commentary" | "partial_answer")
                        ) || (tool_batch && item["phase"].is_null()))
                })
                .map(|item| {
                    item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|part| part["text"].as_str())
                        .collect()
                })
                .collect()
        } else if let Some(native) = &self.gemini {
            if tool_batch {
                vec![native.text()]
            } else {
                Vec::new()
            }
        } else if let Some(native) = &self.anthropic {
            if tool_batch {
                native.texts().map(str::to_owned).collect()
            } else {
                Vec::new()
            }
        } else if !self.process_messages.is_empty() {
            self.process_messages.clone()
        } else if tool_batch {
            self.text.iter().cloned().collect()
        } else {
            Vec::new()
        };
        texts
            .into_iter()
            .enumerate()
            .filter(|(_, text)| !text.trim().is_empty())
            .map(|(index, text)| (format!("step-{step}-process-{index}"), text))
            .collect()
    }
    /// Public historical transcript without private reasoning, replay scopes or
    /// protocol-native items. A historical response is not a new continuation.
    pub(crate) fn public_transcript(&self, tool_batch: bool) -> Self {
        let process_messages: Vec<_> = self
            .process_messages(0, tool_batch)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        let text = tool_batch
            .then(|| {
                self.text
                    .clone()
                    .or_else(|| (!process_messages.is_empty()).then(|| process_messages.join("\n")))
            })
            .flatten();
        Self {
            text,
            process_messages,
            ..Self::default()
        }
    }

    pub(crate) fn validate_native_fields(&self) -> Result<(), &'static str> {
        let native_count = [
            self.responses.is_some(),
            self.gemini.is_some(),
            self.anthropic.is_some(),
        ]
        .into_iter()
        .filter(|set| *set)
        .count();
        if native_count > 1
            || (native_count == 1
                && (self.reasoning.is_some()
                    || self.chat.is_some()
                    || self.text.is_some()
                    || !self.process_messages.is_empty()))
        {
            return Err("native assistant state cannot be mixed with another protocol");
        }
        Ok(())
    }

    pub(crate) fn validate_final(&self, content: &str) -> Result<(), &'static str> {
        self.validate_native_fields()?;
        if let Some(state) = &self.chat {
            state.validate_calls(std::iter::empty())?;
        }
        if let Some(state) = &self.responses {
            state.validate_final(content)?;
        }
        if let Some(state) = &self.gemini {
            state.validate_final(content)?;
        }
        if let Some(state) = &self.anthropic {
            state.validate_final(content)?;
        }
        Ok(())
    }

    pub(crate) fn validate_calls<'a>(
        &self,
        calls: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<(), &'static str> {
        self.validate_native_fields()?;
        if let Some(state) = &self.responses {
            state.validate_calls(calls)?;
        } else if let Some(state) = &self.gemini {
            state.validate_calls(calls)?;
        } else if let Some(state) = &self.anthropic {
            state.validate_calls(calls)?;
        } else if let Some(state) = &self.chat {
            state.validate_calls(calls.map(|(id, _, _)| id))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CallId(u64);

impl CallId {
    pub(crate) fn new(value: u64) -> Self {
        Self(value)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProviderCallId(String);

impl ProviderCallId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionCall {
    id: CallId,
    provider_call_id: ProviderCallId,
    tool_name: String,
    arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionCallBatch {
    calls: Vec<FunctionCall>,
    state: AssistantState,
}

impl FunctionCallBatch {
    pub(crate) fn new(calls: Vec<FunctionCall>) -> Self {
        debug_assert!(!calls.is_empty());
        Self {
            calls,
            state: AssistantState::default(),
        }
    }

    pub fn with_state(mut self, state: AssistantState) -> Self {
        self.state = state;
        self
    }
    pub fn assistant_state(&self) -> &AssistantState {
        &self.state
    }
    pub fn calls(&self) -> &[FunctionCall] {
        &self.calls
    }
}

impl FunctionCall {
    pub(crate) fn new(
        id: CallId,
        provider_call_id: ProviderCallId,
        tool_name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            id,
            provider_call_id,
            tool_name: tool_name.into(),
            arguments: arguments.into(),
        }
    }

    pub fn id(&self) -> CallId {
        self.id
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
}

/// Host evidence about a failed operation. An ordinary error alone cannot
/// establish whether the operation ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FailedExecution {
    NotStarted,
    StartedUnconfirmed,
}

impl FailedExecution {
    pub(crate) fn status(failed: bool, evidence: Option<Self>) -> &'static str {
        match (failed, evidence) {
            (false, _) => "completed",
            (true, Some(Self::NotStarted)) => "not_started",
            (true, Some(Self::StartedUnconfirmed)) => "started_unconfirmed",
            (true, None) => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionCallOutput {
    call_id: CallId,
    content: String,
    is_error: bool,
    pub(crate) failed_execution: Option<FailedExecution>,
    skill_use: Option<SkillUse>,
    approval: Option<crate::approvals::Receipt>,
    historical_excerpt: Option<HistoricalOutputExcerpt>,
}

/// Extents of the original tool text represented by this effective output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HistoricalOutputExcerpt {
    original_bytes: usize,
    head_bytes: usize,
    tail_bytes: usize,
}

fn historical_output_marker(omitted: usize) -> String {
    format!("\n[... {omitted} bytes omitted from historical tool output ...]\n")
}

impl FunctionCallOutput {
    pub(crate) fn success(call_id: CallId, content: impl Into<String>) -> Self {
        Self {
            call_id,
            content: content.into(),
            is_error: false,
            failed_execution: None,
            skill_use: None,
            approval: None,
            historical_excerpt: None,
        }
    }

    pub(crate) fn failure(call_id: CallId, content: impl Into<String>) -> Self {
        Self {
            call_id,
            content: content.into(),
            is_error: true,
            failed_execution: None,
            skill_use: None,
            approval: None,
            historical_excerpt: None,
        }
    }

    pub(crate) fn excerpt_at_most(&self, target: usize) -> Option<(usize, usize)> {
        if self.content.len() <= target {
            return None;
        }
        let before = self.excerpt_extents();
        let room = target.saturating_sub(historical_output_marker(before.original_bytes).len());
        let mut head = (room / 2).min(before.head_bytes);
        let mut tail = room.div_ceil(2).min(before.tail_bytes);
        while !self.content.is_char_boundary(head) {
            head -= 1;
        }
        while !self.content.is_char_boundary(self.content.len() - tail) {
            tail -= 1;
        }
        let omitted = before.original_bytes - head - tail;
        (head + tail + historical_output_marker(omitted).len() < self.content.len())
            .then_some((head, tail))
    }

    pub(crate) fn is_historical_excerpt(&self) -> bool {
        self.historical_excerpt.is_some()
    }

    fn excerpt_extents(&self) -> HistoricalOutputExcerpt {
        self.historical_excerpt.unwrap_or(HistoricalOutputExcerpt {
            original_bytes: self.content.len(),
            head_bytes: self.content.len(),
            tail_bytes: self.content.len(),
        })
    }

    /// Rebuild a portable historical result without carrying approval or Skill
    /// authority. Further shortening may only use the still-present ends.
    pub(crate) fn portable(&self, call_id: CallId, cut: Option<(usize, usize)>) -> Option<Self> {
        let (content, historical_excerpt) = if let Some((head_bytes, tail_bytes)) = cut {
            let before = self.excerpt_extents();
            let retained = head_bytes.checked_add(tail_bytes)?;
            if head_bytes > before.head_bytes
                || tail_bytes > before.tail_bytes
                || retained >= before.original_bytes
            {
                return None;
            }
            let prefix = self.content.get(..head_bytes)?;
            let suffix = self
                .content
                .get(self.content.len().checked_sub(tail_bytes)?..)?;
            let marker = historical_output_marker(before.original_bytes - retained);
            let shortened = format!("{prefix}{marker}{suffix}");
            if shortened.len() >= self.content.len() {
                return None;
            }
            (
                shortened,
                Some(HistoricalOutputExcerpt {
                    original_bytes: before.original_bytes,
                    head_bytes,
                    tail_bytes,
                }),
            )
        } else {
            (self.content.clone(), self.historical_excerpt)
        };
        Some(Self {
            call_id,
            content,
            is_error: self.is_error,
            failed_execution: self.failed_execution,
            skill_use: None,
            approval: None,
            historical_excerpt,
        })
    }

    /// Only a successful, accepted body read may carry this receipt.
    pub fn with_skill_use(mut self, usage: SkillUse) -> Self {
        if !self.is_error {
            self.skill_use = Some(usage);
        }
        self
    }
    pub fn skill_use(&self) -> Option<&SkillUse> {
        self.skill_use.as_ref()
    }

    pub fn with_approval(mut self, approval: crate::approvals::Receipt) -> Self {
        self.approval = Some(approval);
        self
    }

    pub fn approval(&self) -> Option<&crate::approvals::Receipt> {
        self.approval.as_ref()
    }

    pub fn call_id(&self) -> CallId {
        self.call_id
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn is_error(&self) -> bool {
        self.is_error
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryEntry {
    WorldState(crate::world_state::WorldStateUpdate),
    SkillContext(SkillContext),
    SkillUsageManifest(SkillUsageManifest),
    CompactionSummary(String),
    CommandCompletions(Vec<crate::command_activity::CommandActivity>),
    UserMessage(String),
    Collaboration(crate::collaboration_input::CollaborationMessage),
    PeerThread(crate::collaboration_input::PeerThreadInput),
    UserMessageWithImages {
        content: String,
        attachments: Vec<crate::user_image::ImageAttachmentRef>,
    },
    FunctionCallBatch(FunctionCallBatch),
    FunctionCallOutput(FunctionCallOutput),
    AssistantMessage(String),
    AssistantMessageWithState {
        content: String,
        state: AssistantState,
    },
}

impl HistoryEntry {
    pub fn assistant_state(&self) -> Option<&AssistantState> {
        match self {
            Self::AssistantMessageWithState { state, .. } => Some(state),
            Self::FunctionCallBatch(batch) => Some(batch.assistant_state()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryError {
    InvalidAssistantState,
    EmptyCallBatch,
    DuplicateCall(CallId),
    UnknownCall(CallId),
    DuplicateOutput(CallId),
}

#[derive(Debug, Clone)]
pub struct InMemoryHistory {
    entries: Vec<HistoryEntry>,
    output_recorded: HashMap<CallId, bool>,
}

impl InMemoryHistory {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            output_recorded: HashMap::new(),
        }
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub(crate) fn has_pending_calls(&self) -> bool {
        self.output_recorded.values().any(|recorded| !recorded)
    }

    pub(crate) fn append_collaboration(
        &mut self,
        message: crate::collaboration_input::CollaborationMessage,
    ) {
        self.entries.push(HistoryEntry::Collaboration(message));
    }

    pub(crate) fn append_peer_thread(
        &mut self,
        input: crate::collaboration_input::PeerThreadInput,
    ) {
        self.entries.push(HistoryEntry::PeerThread(input));
    }

    pub(crate) fn append_command_completions(
        &mut self,
        commands: Vec<crate::command_activity::CommandActivity>,
    ) {
        self.entries
            .push(HistoryEntry::CommandCompletions(commands));
    }

    pub(crate) fn append_skill_context(&mut self, context: SkillContext) {
        self.entries.push(HistoryEntry::SkillContext(context));
    }
    pub(crate) fn append_world_state(&mut self, update: crate::world_state::WorldStateUpdate) {
        self.entries.push(HistoryEntry::WorldState(update));
    }
    pub(crate) fn append_skill_usage_manifest(&mut self, manifest: SkillUsageManifest) {
        if !manifest.is_empty() {
            self.entries
                .push(HistoryEntry::SkillUsageManifest(manifest));
        }
    }
    pub fn skill_usage_manifest(&self) -> SkillUsageManifest {
        let mut manifest = SkillUsageManifest::default();
        for entry in &self.entries {
            match entry {
                HistoryEntry::SkillUsageManifest(saved) => manifest.merge(saved),
                HistoryEntry::SkillContext(context) => manifest.record(context.usage.clone()),
                HistoryEntry::FunctionCallOutput(output) => {
                    if let Some(usage) = output.skill_use() {
                        manifest.record(usage.clone());
                    }
                }
                _ => {}
            }
        }
        manifest
    }
    pub(crate) fn replace_with_compaction_summary_and_skills(
        &mut self,
        content: String,
        manifest: SkillUsageManifest,
    ) {
        self.replace_with_compaction_summary(content);
        if !manifest.is_empty() {
            self.entries
                .push(HistoryEntry::SkillUsageManifest(manifest));
        }
    }

    pub(crate) fn append_user_message(&mut self, content: impl Into<String>) {
        self.entries.push(HistoryEntry::UserMessage(content.into()));
    }

    pub(crate) fn append_user_message_with_images(
        &mut self,
        content: impl Into<String>,
        attachments: Vec<crate::user_image::ImageAttachmentRef>,
    ) {
        self.entries.push(HistoryEntry::UserMessageWithImages {
            content: content.into(),
            attachments,
        });
    }

    pub(crate) fn replace_with_compaction_summary(&mut self, content: impl Into<String>) {
        self.entries.clear();
        self.output_recorded.clear();
        self.entries
            .push(HistoryEntry::CompactionSummary(content.into()));
    }

    pub(crate) fn append_assistant_message(&mut self, content: impl Into<String>) {
        self.entries
            .push(HistoryEntry::AssistantMessage(content.into()));
    }

    pub(crate) fn append_assistant_message_with_state(
        &mut self,
        content: String,
        state: AssistantState,
    ) {
        if state.is_empty() {
            self.append_assistant_message(content);
        } else {
            self.entries
                .push(HistoryEntry::AssistantMessageWithState { content, state });
        }
    }

    /// Validate only the new calls against the existing identity index. Does not
    /// copy or mutate old entries; the single writer may persist before append.
    pub(crate) fn validate_call_batch(
        &self,
        batch: &FunctionCallBatch,
    ) -> Result<(), HistoryError> {
        if batch.calls().is_empty() {
            return Err(HistoryError::EmptyCallBatch);
        }
        batch
            .state
            .validate_calls(batch.calls().iter().map(|call| {
                (
                    call.provider_call_id().as_str(),
                    call.tool_name(),
                    call.arguments(),
                )
            }))
            .map_err(|_| HistoryError::InvalidAssistantState)?;

        let mut batch_ids = HashSet::new();
        for call in batch.calls() {
            if self.output_recorded.contains_key(&call.id()) || !batch_ids.insert(call.id()) {
                return Err(HistoryError::DuplicateCall(call.id()));
            }
        }

        Ok(())
    }

    pub(crate) fn append_call_batch(
        &mut self,
        batch: FunctionCallBatch,
    ) -> Result<(), HistoryError> {
        self.validate_call_batch(&batch)?;
        for call in batch.calls() {
            self.output_recorded.insert(call.id(), false);
        }
        self.entries.push(HistoryEntry::FunctionCallBatch(batch));
        Ok(())
    }

    pub(crate) fn validate_output(&self, output: &FunctionCallOutput) -> Result<(), HistoryError> {
        match self.output_recorded.get(&output.call_id()) {
            None => Err(HistoryError::UnknownCall(output.call_id())),
            Some(true) => Err(HistoryError::DuplicateOutput(output.call_id())),
            Some(false) => Ok(()),
        }
    }

    pub(crate) fn append_output(&mut self, output: FunctionCallOutput) -> Result<(), HistoryError> {
        self.validate_output(&output)?;
        self.output_recorded.insert(output.call_id(), true);
        self.entries.push(HistoryEntry::FunctionCallOutput(output));
        Ok(())
    }
}

impl Default for InMemoryHistory {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn durable_assistant_state_round_trips_ordered_gemini_parts() {
        let scope = "a".repeat(64);
        let reference = serde_json::json!({
            "gemini": {"scope": scope, "parts": [
                {"text": "checking"},
                {"functionCall": {"name":"read_file","args":{"path":"Sample"},"id":"wire-42"},
                    "thoughtSignature":"opaque"},
                {"functionCall": {"name":"read_file","args":{"path":"Other"}}}
            ]}
        });
        let state: super::AssistantState = serde_json::from_value(reference.clone()).unwrap();
        assert!(!state.is_empty());
        assert_eq!(serde_json::to_value(state).unwrap(), reference);
    }

    use super::{
        CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryError, InMemoryHistory,
        ProviderCallId,
    };

    #[test]
    fn accepted_world_state_is_appended_as_a_host_fact_without_replacing_messages() {
        let update = crate::world_state::WorldStateSnapshot {
            sections: std::collections::BTreeMap::from([(
                crate::world_state::WorldStateSectionId::Permissions,
                "workspace write; network denied".into(),
            )]),
            ..Default::default()
        }
        .full_update();
        let mut history = InMemoryHistory::new();
        history.append_user_message("real request");
        history.append_world_state(update.clone());
        assert_eq!(
            history.entries(),
            &[
                super::HistoryEntry::UserMessage("real request".into()),
                super::HistoryEntry::WorldState(update),
            ]
        );
    }

    #[test]
    fn incremental_validation_is_read_only_and_preserves_identity_errors() {
        let mut history = InMemoryHistory::new();
        let batch = FunctionCallBatch::new(vec![FunctionCall::new(
            CallId::new(1),
            ProviderCallId::new("one"),
            "read_file",
            "{}",
        )]);
        let output = FunctionCallOutput::success(CallId::new(1), "result");
        history.validate_call_batch(&batch).unwrap();
        assert!(history.entries().is_empty());
        assert_eq!(
            history.validate_output(&output),
            Err(HistoryError::UnknownCall(CallId::new(1)))
        );
        history.append_call_batch(batch.clone()).unwrap();
        assert_eq!(
            history.validate_call_batch(&batch),
            Err(HistoryError::DuplicateCall(CallId::new(1)))
        );
        history.validate_output(&output).unwrap();
        history.validate_output(&output).unwrap();
        assert!(history.has_pending_calls());
        assert_eq!(history.entries().len(), 1);
        history.append_output(output.clone()).unwrap();
        assert_eq!(
            history.validate_output(&output),
            Err(HistoryError::DuplicateOutput(CallId::new(1)))
        );
        assert_eq!(
            history.append_output(output),
            Err(HistoryError::DuplicateOutput(CallId::new(1)))
        );
        assert_eq!(history.entries().len(), 2);
    }

    #[test]
    fn rejects_an_output_without_a_recorded_call() {
        let mut history = InMemoryHistory::new();
        let output = FunctionCallOutput::success(CallId::new(1), "orphan output");

        assert_eq!(
            history.append_output(output),
            Err(HistoryError::UnknownCall(CallId::new(1)))
        );
    }

    #[test]
    fn rejects_a_duplicate_call_id() {
        let mut history = InMemoryHistory::new();
        let call = FunctionCall::new(
            CallId::new(1),
            ProviderCallId::new("provider-call-1"),
            "read_file",
            r#"{"path":"src/main.rs"}"#,
        );

        history
            .append_call_batch(FunctionCallBatch::new(vec![call.clone()]))
            .expect("the first call should be accepted");

        assert_eq!(
            history.append_call_batch(FunctionCallBatch::new(vec![call])),
            Err(HistoryError::DuplicateCall(CallId::new(1)))
        );
    }

    #[test]
    fn rejects_a_batch_atomically_when_any_call_id_is_duplicate() {
        let mut history = InMemoryHistory::new();
        history
            .append_call_batch(FunctionCallBatch::new(vec![FunctionCall::new(
                CallId::new(2),
                ProviderCallId::new("existing"),
                "read_file",
                "{}",
            )]))
            .unwrap();
        let entries_before = history.entries().to_vec();

        let result = history.append_call_batch(FunctionCallBatch::new(vec![
            FunctionCall::new(
                CallId::new(1),
                ProviderCallId::new("new"),
                "list_files",
                "{}",
            ),
            FunctionCall::new(
                CallId::new(2),
                ProviderCallId::new("duplicate"),
                "read_file",
                "{}",
            ),
        ]));

        assert_eq!(result, Err(HistoryError::DuplicateCall(CallId::new(2))));
        assert_eq!(history.entries(), entries_before);
        assert_eq!(
            history.append_output(FunctionCallOutput::success(CallId::new(1), "not recorded")),
            Err(HistoryError::UnknownCall(CallId::new(1)))
        );
    }
}
