//! Client-owned input copies, kept separate from the durable conversation.
use codebase_agent::{SteerError, TurnId, TurnInput, TurnInputError};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PendingStatus {
    AwaitingRecord,
    Rejected(String),
}

#[derive(Clone, Debug)]
pub(super) struct PendingInput {
    pub input: TurnInput,
    /// Zero denotes a start request whose Turn has not been allocated yet.
    pub target_turn: u64,
    pub status: PendingStatus,
    pub is_steer: bool,
    /// An optimistic start is displayed in the conversation, never in the Steer preview.
    pub display_message: Option<usize>,
    retried: bool,
}

pub(super) enum RetryInput {
    Start(TurnInput),
    Steer { target: TurnId, input: TurnInput },
}

pub(super) struct PendingInputs {
    prefix: String,
    next_input: u64,
    queue: VecDeque<TurnInput>,
    pending: Vec<PendingInput>,
    acknowledged: HashSet<String>,
}

impl Default for PendingInputs {
    fn default() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        Self {
            prefix: format!("tui-{}-{timestamp}-{instance}", std::process::id()),
            next_input: 0,
            queue: VecDeque::new(),
            pending: Vec::new(),
            acknowledged: HashSet::new(),
        }
    }
}

impl PendingInputs {
    pub fn create(&mut self, content: String) -> Result<TurnInput, TurnInputError> {
        self.next_input += 1;
        TurnInput::new(format!("{}-{}", self.prefix, self.next_input), content)
    }

    pub fn enqueue(&mut self, content: String) -> Result<TurnInput, TurnInputError> {
        let input = self.create(content)?;
        self.queue.push_back(input.clone());
        Ok(input)
    }

    /// The caller alone decides when another Turn may be started.
    pub fn pop_queue(&mut self) -> Option<TurnInput> {
        self.queue.pop_front()
    }

    pub fn queued(&self) -> &VecDeque<TurnInput> {
        &self.queue
    }

    pub fn pending(&self) -> &[PendingInput] {
        &self.pending
    }

    pub fn register_pending(&mut self, input: TurnInput, target_turn: u64) -> bool {
        if self.acknowledged.contains(input.id())
            || self
                .pending
                .iter()
                .any(|item| item.input.id() == input.id())
            || self.queue.iter().any(|item| item.id() == input.id())
        {
            return false;
        }
        self.pending.push(PendingInput {
            input,
            target_turn,
            status: PendingStatus::AwaitingRecord,
            is_steer: false,
            display_message: None,
            retried: false,
        });
        true
    }

    pub fn mark_steer(&mut self, id: &str) {
        if let Some(item) = self.pending.iter_mut().find(|item| item.input.id() == id) {
            item.is_steer = true;
        }
    }

    pub fn mark_start(&mut self, id: &str) {
        if let Some(item) = self.pending.iter_mut().find(|item| item.input.id() == id) {
            item.is_steer = false;
            item.target_turn = 0;
        }
    }

    pub fn display_start(&mut self, id: &str, message: usize) {
        if let Some(item) = self.pending.iter_mut().find(|item| item.input.id() == id) {
            item.display_message = Some(message);
        }
    }

    pub fn starting(&self) -> bool {
        self.starting_input().is_some()
    }

    pub fn starting_input(&self) -> Option<&TurnInput> {
        self.pending
            .iter()
            .find(|item| {
                item.display_message.is_some() && item.status == PendingStatus::AwaitingRecord
            })
            .map(|item| &item.input)
    }

    pub fn reject_unrecorded(&mut self, reason: &str) {
        for item in &mut self.pending {
            if item.status == PendingStatus::AwaitingRecord {
                item.status = PendingStatus::Rejected(reason.to_owned());
            }
        }
    }

    pub fn take_rejected_text(&mut self) -> String {
        let mut rejected = Vec::new();
        self.pending.retain(|item| {
            if matches!(item.status, PendingStatus::Rejected(_)) {
                rejected.push(item.input.content().to_owned());
                false
            } else {
                true
            }
        });
        rejected.join("\n")
    }

    /// Only a matching receipt removes a client copy; equal text is irrelevant.
    pub fn acknowledge(&mut self, input_id: &str) -> bool {
        let Some(index) = self
            .pending
            .iter()
            .position(|item| item.input.id() == input_id)
        else {
            return false;
        };
        self.pending.remove(index);
        self.acknowledged.insert(input_id.to_owned());
        true
    }

    pub fn reject(&mut self, input_id: &str, reason: impl Into<String>) -> bool {
        let Some(item) = self
            .pending
            .iter_mut()
            .find(|item| item.input.id() == input_id)
        else {
            return false;
        };
        item.status = PendingStatus::Rejected(reason.into());
        true
    }

    /// This is a client retry policy, never an implicit runtime redirection.
    /// A start request still needs the caller's serial execution gate.
    pub fn retry(&mut self, input_id: &str, error: &SteerError) -> Option<RetryInput> {
        let item = self
            .pending
            .iter_mut()
            .find(|item| item.input.id() == input_id)?;
        if item.retried {
            return None;
        }
        let retry = match error {
            SteerError::NoActiveTurn => {
                item.target_turn = 0;
                RetryInput::Start(item.input.clone())
            }
            SteerError::ExpectedTurnMismatch { actual, .. } => {
                item.target_turn = actual.value();
                RetryInput::Steer {
                    target: *actual,
                    input: item.input.clone(),
                }
            }
            SteerError::ActiveTurnNotSteerable | SteerError::DuplicateInput => return None,
        };
        item.retried = true;
        item.status = PendingStatus::AwaitingRecord;
        Some(retry)
    }

    /// The caller prepends this text to an existing draft without overwriting it.
    /// Pending Steer copies remain available for receipt coordination.
    pub fn drain_queue_to_draft(&mut self) -> String {
        self.queue
            .drain(..)
            .map(|input| input.content().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_and_steer_are_separate_and_cancel_preserves_queue_order() {
        let mut inputs = PendingInputs::default();
        let first = inputs.enqueue("next one".into()).unwrap();
        inputs.enqueue("next two".into()).unwrap();
        let steer = inputs.create("current supplement".into()).unwrap();
        assert!(inputs.register_pending(steer.clone(), 1));
        assert!(!inputs.register_pending(first, 1));
        assert_eq!(inputs.queued().len(), 2);
        assert_eq!(inputs.drain_queue_to_draft(), "next one\nnext two");
        assert!(inputs.queued().is_empty());
        assert_eq!(inputs.pending()[0].input, steer);
    }

    #[test]
    fn equal_text_uses_distinct_identity_and_receipts_remove_only_one() {
        let mut inputs = PendingInputs::default();
        let first = inputs.create("same".into()).unwrap();
        let second = inputs.create("same".into()).unwrap();
        assert_ne!(first.id(), second.id());
        assert!(inputs.register_pending(first.clone(), 1));
        assert!(inputs.register_pending(second.clone(), 1));
        assert!(inputs.acknowledge(first.id()));
        assert!(!inputs.acknowledge(first.id()));
        assert!(!inputs.register_pending(first, 1));
        assert_eq!(inputs.pending().len(), 1);
        assert_eq!(inputs.pending()[0].input, second);
        assert!(!inputs.acknowledge("unknown"));
    }

    #[test]
    fn rejected_input_keeps_identity_content_and_accepts_late_receipt() {
        let mut inputs = PendingInputs::default();
        let input = inputs.create("retain this".into()).unwrap();
        inputs.register_pending(input.clone(), 3);
        assert!(inputs.reject(input.id(), "closed"));
        assert_eq!(inputs.pending()[0].input, input);
        assert_eq!(
            inputs.pending()[0].status,
            PendingStatus::Rejected("closed".into())
        );
        assert!(inputs.acknowledge(input.id()));
        assert!(inputs.pending().is_empty());
    }

    #[test]
    fn no_active_turn_allows_one_start_retry_with_same_identity() {
        let mut inputs = PendingInputs::default();
        let input = inputs.create("supplement".into()).unwrap();
        inputs.register_pending(input.clone(), 1);
        assert!(
            inputs
                .retry(input.id(), &SteerError::DuplicateInput)
                .is_none()
        );
        let Some(RetryInput::Start(retry)) = inputs.retry(input.id(), &SteerError::NoActiveTurn)
        else {
            panic!("a closed Turn permits one serial start retry");
        };
        assert_eq!(retry, input);
        assert_eq!(inputs.pending()[0].target_turn, 0);
        assert!(
            inputs
                .retry(input.id(), &SteerError::NoActiveTurn)
                .is_none()
        );
        inputs.reject(input.id(), "still unavailable");
        assert_eq!(inputs.pending()[0].input, input);
    }

    #[test]
    fn queue_pop_keeps_identity_and_requires_explicit_pending_registration() {
        let mut inputs = PendingInputs::default();
        let queued = inputs.enqueue("later".into()).unwrap();
        assert!(inputs.pending().is_empty());
        let popped = inputs.pop_queue().unwrap();
        assert_eq!(queued, popped);
        assert!(inputs.register_pending(popped, 0));
        assert_eq!(inputs.pending()[0].target_turn, 0);
        assert!(inputs.pop_queue().is_none());
    }

    #[test]
    fn instances_do_not_reuse_ids_and_empty_input_does_not_queue() {
        let mut first = PendingInputs::default();
        let mut second = PendingInputs::default();
        assert_ne!(
            first.create("same".into()).unwrap().id(),
            second.create("same".into()).unwrap().id()
        );
        assert_eq!(
            first.enqueue(" \n ".into()),
            Err(TurnInputError::EmptyContent)
        );
        assert!(first.queued().is_empty());
    }
}
