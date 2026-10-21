//! Display-only messages. Source text is never substituted into model History.
use super::{MessagePresentation, ToolDetail, activity::ActivityGroup};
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

pub(super) struct DisplayMessage {
    pub activity: Option<ActivityGroup>,
    pub id: usize,
    pub revision: u64,
    pub source: String,
    pub presentation: MessagePresentation,
    pub body_start: usize,
    pub delivery: DeliveryState,
    pub format: ContentFormat,
    pub elapsed_ms: Option<u64>,
}

#[derive(Default)]
pub(super) struct Conversation {
    pub messages: Vec<DisplayMessage>,
    next_id: usize,
    pub tools: BTreeMap<(String, u64), ToolDetail>,
}

impl Conversation {
    /// Legacy labels are adapted once on insertion, never interpreted by the renderer.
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

    pub fn set_submission_delivery(&mut self, id: usize, delivery: DeliveryState) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            let label = match delivery {
                DeliveryState::Submitting => "You (提交中)",
                DeliveryState::SubmissionFailed => "You (未交付 · 空闲时 Ctrl+U 取回)",
                _ => "You",
            };
            message.source = format!("{label}\n{}", &message.source[message.body_start..]);
            message.body_start = label.len() + 1;
            message.delivery = delivery;
            message.revision += 1;
        }
    }

    pub fn push_activity(&mut self, group: ActivityGroup) -> usize {
        let id = self.insert(
            String::new(),
            MessagePresentation::Plain,
            0,
            DeliveryState::Delivered,
        );
        self.messages.last_mut().unwrap().activity = Some(group);
        id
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
        let message = self.messages.iter_mut().find(|m| m.id == id)?;
        message.revision += 1;
        message.activity.as_mut()
    }
    pub fn group(&self, id: usize) -> Option<&ActivityGroup> {
        self.messages.iter().find(|m| m.id == id)?.activity.as_ref()
    }
    pub fn len(&self) -> usize {
        self.messages.len()
    }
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

impl From<Vec<String>> for Conversation {
    fn from(sources: Vec<String>) -> Self {
        sources.into_iter().collect()
    }
}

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
