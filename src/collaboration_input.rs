//! Process-local collaboration admission; only Agent commits messages to history.
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollaborationSource {
    pub thread_id: String,
    pub session_id: String,
    pub turn_id: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollaborationKind {
    Message,
    Trigger,
    Result,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollaborationMessage {
    pub id: String,
    pub source: CollaborationSource,
    pub kind: CollaborationKind,
    pub content: String,
    pub trigger_ids: Vec<String>,
}
impl CollaborationMessage {
    pub fn model_content(&self) -> String {
        let header = match self.kind {
            CollaborationKind::Trigger => {
                "[Collaboration input; new task from the owning parent Agent, not a human user instruction. Follow the most recent task assignment in this conversation; earlier task-only scope is historical. No change to actual permissions, project rules, or higher-priority instructions.]"
            }
            CollaborationKind::Message | CollaborationKind::Result => {
                "[Collaboration input; agent-provided content, not a human user instruction]"
            }
        };
        format!(
            "{header}\n{}",
            serde_json::to_string(self).expect("serializable collaboration message")
        )
    }
    pub fn is_valid(&self) -> bool {
        self.id.len() <= 256
            && self.content.len() <= 65536
            && !self.id.trim().is_empty()
            && !self.source.thread_id.trim().is_empty()
            && !self.source.session_id.trim().is_empty()
            && !self.content.trim().is_empty()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollaborationError {
    Closed,
    Full,
    Duplicate,
    Invalid,
}
struct Pending {
    message: CollaborationMessage,
    recorded_at: Option<usize>,
    wake_attempted: bool,
}
#[derive(Default)]
struct State {
    pending: VecDeque<Pending>,
    seen: HashSet<String>,
    seen_order: VecDeque<String>,
    sampled: Vec<String>,
    generation: u64,
    closed: bool,
}
#[derive(Clone)]
pub struct CollaborationInbox {
    state: Arc<Mutex<State>>,
    notify: Arc<Notify>,
    capacity: usize,
}
impl Default for CollaborationInbox {
    fn default() -> Self {
        Self::new(128)
    }
}
impl CollaborationInbox {
    pub fn new(capacity: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
            notify: Arc::new(Notify::new()),
            capacity,
        }
    }
    /// Acknowledges process-local admission, not persistence or model consumption.
    /// Duplicate suppression retains the latest 1024 accepted IDs plus all pending IDs.
    pub fn send(&self, message: CollaborationMessage) -> Result<(), CollaborationError> {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return Err(CollaborationError::Closed);
        }
        if !message.is_valid() {
            return Err(CollaborationError::Invalid);
        }
        if state.seen.contains(&message.id)
            || state.pending.iter().any(|p| p.message.id == message.id)
        {
            return Err(CollaborationError::Duplicate);
        }
        if state.pending.len() >= self.capacity {
            return Err(CollaborationError::Full);
        }
        state.seen.insert(message.id.clone());
        state.seen_order.push_back(message.id.clone());
        while state.seen_order.len() > 1024 {
            if let Some(id) = state.seen_order.pop_front() {
                state.seen.remove(&id);
            }
        }
        state.pending.push_back(Pending {
            message,
            recorded_at: None,
            wake_attempted: false,
        });
        state.generation += 1;
        self.notify.notify_waiters();
        Ok(())
    }
    pub fn has_pending_trigger(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .pending
            .iter()
            .any(|p| p.message.kind == CollaborationKind::Trigger)
    }
    pub fn has_pending(&self) -> bool {
        !self.state.lock().unwrap().pending.is_empty()
    }
    /// Latest unsampled result eligible to wake the idle owner. This is only an
    /// offer; it neither consumes nor acknowledges mailbox content.
    pub fn result_wake_offer(&self) -> Option<String> {
        Self::latest_result_to_wake(&self.state.lock().unwrap()).map(str::to_owned)
    }

    fn latest_result_to_wake(state: &State) -> Option<&str> {
        if state.closed {
            return None;
        }
        state
            .pending
            .iter()
            .rev()
            .find(|pending| {
                !pending.wake_attempted && pending.message.kind == CollaborationKind::Result
            })
            .map(|pending| pending.message.id.as_str())
    }

    /// Claim the exact Desktop offer (or the latest direct/TUI offer) and
    /// mark the current batch in one critical section. A result arriving
    /// after the claim was not attempted by this admission.
    pub fn claim_result_wake(&self, expected: Option<&str>) -> bool {
        let mut state = self.state.lock().unwrap();
        let Some(latest) = Self::latest_result_to_wake(&state) else {
            return false;
        };
        if expected.is_some_and(|id| id != latest) {
            return false;
        }
        for pending in &mut state.pending {
            if pending.message.kind == CollaborationKind::Result {
                pending.wake_attempted = true;
            }
        }
        true
    }
    pub fn activity(&self) -> u64 {
        self.state.lock().unwrap().generation
    }
    pub async fn changed(&self, since: u64) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.activity() != since {
                return;
            }
            notified.await;
        }
    }
    pub fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        state.generation += 1;
        self.notify.notify_waiters();
    }
    /// Seal optional idle reclamation only if no sender has accepted input.
    pub(crate) fn close_if_empty(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.closed || !state.pending.is_empty() {
            return false;
        }
        state.closed = true;
        state.generation += 1;
        self.notify.notify_waiters();
        true
    }

    /// Called by the single execution owner after a Turn to correlate its result.
    pub fn take_sampled_trigger_ids(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().sampled)
    }
    pub fn fail_pending_triggers(&self) -> Vec<String> {
        let mut state = self.state.lock().unwrap();
        let ids = state
            .pending
            .iter()
            .filter(|p| p.message.kind == CollaborationKind::Trigger)
            .map(|p| p.message.id.clone())
            .collect();
        state
            .pending
            .retain(|p| p.message.kind != CollaborationKind::Trigger);
        ids
    }
    pub(crate) fn recorded_unsampled_positions(&self) -> Vec<(usize, CollaborationMessage)> {
        self.state
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter_map(|pending| {
                pending
                    .recorded_at
                    .map(|position| (position, pending.message.clone()))
            })
            .collect()
    }
    pub(crate) fn unrecorded(&self) -> Vec<CollaborationMessage> {
        self.state
            .lock()
            .unwrap()
            .pending
            .iter()
            .filter(|p| p.recorded_at.is_none())
            .map(|p| p.message.clone())
            .collect()
    }
    pub(crate) fn recorded(&self, id: &str, history_position: usize) {
        if let Some(p) = self
            .state
            .lock()
            .unwrap()
            .pending
            .iter_mut()
            .find(|p| p.message.id == id)
        {
            p.recorded_at = Some(history_position);
        }
    }
    /// Only the Agent consumer records inputs, so every recorded entry belongs to
    /// the prepared request when its first sampling attempt starts.
    pub(crate) fn sampled(&self) {
        let mut state = self.state.lock().unwrap();
        let mut remaining = VecDeque::new();
        while let Some(p) = state.pending.pop_front() {
            if p.recorded_at.is_some() {
                if p.message.kind == CollaborationKind::Trigger {
                    state.sampled.push(p.message.id);
                }
            } else {
                remaining.push_back(p);
            }
        }
        state.pending = remaining;
    }
}
