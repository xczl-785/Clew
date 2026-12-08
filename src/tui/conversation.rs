//! Display-only messages. Source text is never substituted into model History.
use super::{MessagePresentation, ToolDetail, activity::ActivityGroup};
use codebase_agent::i18n::Text;
use std::collections::BTreeMap;
#[cfg(test)]
use std::ops::Index;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeliveryState {
    Delivered,
    Submitting,
    SubmissionFailed,
    Audit,
    // Reserved for the later content-observer integration, exercised offline here.
    Preview,
}

#[derive(Clone, Copy)]
pub(super) enum ContentFormat {
    Plain,
    Markdown,
}

#[derive(Clone)]
pub(super) struct DisplayMessage {
    /// The group owns its nodes and disclosure state; this entry is only a segment.
    pub activity: Option<usize>,
    pub id: usize,
    pub revision: u64,
    pub source: String,
    /// Product text is resolved only when projecting the selected language.
    pub product: Option<Text>,
    pub presentation: MessagePresentation,
    pub body_start: usize,
    pub delivery: DeliveryState,
    pub format: ContentFormat,
    pub elapsed_ms: Option<u64>,
}

#[derive(Default, Clone)]
pub(super) struct Conversation {
    pub messages: Vec<DisplayMessage>,
    groups: BTreeMap<usize, ActivityGroup>,
    next_id: usize,
    pub tools: BTreeMap<(String, u64), ToolDetail>,
}

impl Conversation {
    /// Reconcile a host fact into the original command card, never a new message.
    pub fn observe_command_activity(
        &mut self,
        activity: codebase_agent::command_activity::CommandActivity,
    ) {
        let key = (activity.session_id.clone(), activity.origin_call);
        let Some(detail) = self.tools.get(&key) else {
            return;
        };
        if detail.tool_name != "run_command" {
            return;
        }
        let Some(group_id) = self.groups.iter().find_map(|(id, group)| {
            (group.session_id == activity.session_id && group.turn_id == Some(activity.origin_turn)
                && group.nodes.iter().any(|node| matches!(&node.content,
                    super::activity::ActivityNode::Tool(tool) if tool.call_id == activity.origin_call)))
                .then_some(*id)
        }) else { return };
        let recorded_process = detail
            .output
            .as_deref()
            .and_then(|output| serde_json::from_str::<serde_json::Value>(output).ok());
        if recorded_process
            .as_ref()
            .and_then(|output| output.get("process_id"))
            .and_then(serde_json::Value::as_str)
            .is_some_and(|id| id != activity.process_id)
        {
            return;
        }
        if detail.command_activity.as_ref().is_some_and(|old| {
            old == &activity
                || old.process_id != activity.process_id
                || (old.state == codebase_agent::command_activity::CommandActivityState::Exited
                    && old.resources_reclaimed)
        }) {
            return;
        }
        self.tools.get_mut(&key).unwrap().command_activity = Some(activity);
        for message in &mut self.messages {
            if message.activity == Some(group_id) {
                message.revision += 1;
            }
        }
    }

    /// Older test fixtures adapt role labels at insertion; production uses typed entries.
    #[cfg(test)]
    pub fn push(&mut self, source: String) {
        let label = source.split('\n').next().unwrap_or("");
        let presentation = if label.starts_with("You") {
            MessagePresentation::User
        } else if label.starts_with("Agent") {
            MessagePresentation::Agent
        } else if label == "Error" {
            MessagePresentation::Error
        } else if label == "System" {
            MessagePresentation::System
        } else if label.starts_with("----------------") {
            MessagePresentation::Checkpoint
        } else {
            MessagePresentation::Plain
        };
        let delivery = if label.contains("not delivered") {
            DeliveryState::Audit
        } else {
            DeliveryState::Delivered
        };
        let body_start = source.find('\n').map_or(source.len(), |index| index + 1);
        self.insert(source, presentation, body_start, delivery);
    }

    pub fn push_message(
        &mut self,
        presentation: MessagePresentation,
        label: &str,
        body: &str,
        delivery: DeliveryState,
    ) -> usize {
        self.insert(
            format!("{label}\n{body}"),
            presentation,
            label.len() + 1,
            delivery,
        )
    }

    fn insert(
        &mut self,
        source: String,
        presentation: MessagePresentation,
        body_start: usize,
        delivery: DeliveryState,
    ) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.messages.push(DisplayMessage {
            elapsed_ms: None,
            activity: None,
            id,
            revision: 0,
            source,
            product: None,
            presentation,
            body_start,
            delivery,
            format: if matches!(presentation, MessagePresentation::Agent) {
                ContentFormat::Markdown
            } else {
                ContentFormat::Plain
            },
        });
        id
    }

    /// Update one message in place. No append, persistence or provider lifecycle side effects.
    pub fn replace_body(&mut self, id: usize, body: &str, delivery: DeliveryState) -> bool {
        let Some(message) = self.messages.iter_mut().find(|message| message.id == id) else {
            return false;
        };
        let new_source = format!("{}{body}", &message.source[..message.body_start]);
        if message.source != new_source || message.delivery != delivery {
            message.source = new_source;
            message.delivery = delivery;
            message.revision += 1;
        }
        true
    }

    pub fn push_product(
        &mut self,
        presentation: MessagePresentation,
        product: impl Into<Text>,
    ) -> usize {
        let id = self.insert(String::new(), presentation, 0, DeliveryState::Delivered);
        self.messages.last_mut().unwrap().product = Some(product.into());
        id
    }

    pub fn replace_product(
        &mut self,
        id: usize,
        presentation: MessagePresentation,
        product: Text,
    ) -> bool {
        let Some(message) = self
            .messages
            .iter_mut()
            .find(|message| message.id == id && message.product.is_some())
        else {
            return false;
        };
        if message.product.as_ref() != Some(&product) || message.presentation != presentation {
            message.product = Some(product);
            message.presentation = presentation;
            message.revision += 1;
        }
        true
    }

    pub fn set_submission_delivery(&mut self, id: usize, delivery: DeliveryState) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id)
            && message.delivery != delivery
        {
            message.delivery = delivery;
            message.revision += 1;
        }
    }

    pub fn push_activity(&mut self, mut group: ActivityGroup) -> usize {
        let id = self.insert(
            String::new(),
            MessagePresentation::Plain,
            0,
            DeliveryState::Delivered,
        );
        self.messages.last_mut().unwrap().activity = Some(id);
        group.segment = id;
        self.groups.insert(id, group);
        id
    }

    /// New work follows the latest durable conversation boundary. A provisional
    /// final answer remains after the work belonging to the same sample.
    pub fn continue_activity(&mut self, id: usize, before: Option<usize>) {
        let Some(group_id) = self.group_id(id) else {
            return;
        };
        let boundary = before
            .and_then(|entry| self.messages.iter().position(|m| m.id == entry))
            .unwrap_or(self.messages.len());
        if let Some(message) = boundary
            .checked_sub(1)
            .and_then(|index| self.messages.get(index))
            && message.activity == Some(group_id)
        {
            self.groups.get_mut(&group_id).unwrap().segment = message.id;
            return;
        }
        let entry = self.insert(
            String::new(),
            MessagePresentation::Plain,
            0,
            DeliveryState::Delivered,
        );
        let mut message = self.messages.pop().unwrap();
        message.activity = Some(group_id);
        self.messages.insert(boundary, message);
        self.groups.get_mut(&group_id).unwrap().segment = entry;
    }

    fn group_id(&self, id: usize) -> Option<usize> {
        self.messages.iter().find(|m| m.id == id)?.activity
    }

    pub fn is_group_segment(&self, entry: usize, group: Option<usize>) -> bool {
        group.is_some_and(|group| self.group_id(entry) == Some(group))
    }

    pub fn set_elapsed(&mut self, id: usize, elapsed_ms: u64) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id)
            && message.delivery == DeliveryState::Delivered
            && message.elapsed_ms != Some(elapsed_ms)
        {
            message.elapsed_ms = Some(elapsed_ms);
            message.revision += 1;
        }
    }
    pub fn group_mut(&mut self, id: usize) -> Option<&mut ActivityGroup> {
        let group = self.group_id(id)?;
        for message in &mut self.messages {
            if message.activity == Some(group) {
                message.revision += 1;
            }
        }
        self.groups.get_mut(&group)
    }
    pub fn group(&self, id: usize) -> Option<&ActivityGroup> {
        self.groups.get(&self.group_id(id)?)
    }
    /// Layout already holds the entry, so it need not scan the history to find it again.
    pub fn group_for_message(&self, message: &DisplayMessage) -> Option<&ActivityGroup> {
        self.groups.get(&message.activity?)
    }
    pub fn len(&self) -> usize {
        self.messages.len()
    }
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.messages.iter().map(|message| message.source.as_str())
    }
    #[cfg(test)]
    pub fn last(&self) -> Option<&str> {
        self.messages.last().map(|message| message.source.as_str())
    }
    #[cfg(test)]
    pub fn join(&self, separator: &str) -> String {
        self.iter().collect::<Vec<_>>().join(separator)
    }
    #[cfg(test)]
    pub fn truncate(&mut self, len: usize) {
        self.messages.truncate(len);
    }
    #[cfg(test)]
    pub fn clear(&mut self) {
        self.messages.clear();
    }
}

#[cfg(test)]
impl From<Vec<String>> for Conversation {
    fn from(sources: Vec<String>) -> Self {
        sources.into_iter().collect()
    }
}

#[cfg(test)]
impl FromIterator<String> for Conversation {
    fn from_iter<T: IntoIterator<Item = String>>(iter: T) -> Self {
        let mut conversation = Self::default();
        for source in iter {
            conversation.push(source);
        }
        conversation
    }
}

#[cfg(test)]
impl Index<usize> for Conversation {
    type Output = String;
    fn index(&self, id: usize) -> &Self::Output {
        &self
            .messages
            .iter()
            .find(|message| message.id == id)
            .expect("message identity")
            .source
    }
}
