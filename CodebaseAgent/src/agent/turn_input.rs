//! Admission is shared; only the executing Agent consumes input or writes history.
use super::TurnId;
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnInput {
    id: String,
    content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnInputError {
    EmptyId,
    EmptyContent,
}

impl TurnInput {
    pub fn new(id: impl Into<String>, content: impl Into<String>) -> Result<Self, TurnInputError> {
        let input = Self {
            id: id.into(),
            content: content.into(),
        };
        if input.id.trim().is_empty() {
            return Err(TurnInputError::EmptyId);
        }
        if input.content.trim().is_empty() {
            return Err(TurnInputError::EmptyContent);
        }
        Ok(input)
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn content(&self) -> &str {
        &self.content
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SteerError {
    NoActiveTurn,
    ExpectedTurnMismatch { expected: TurnId, actual: TurnId },
    ActiveTurnNotSteerable,
    DuplicateInput,
}

#[derive(Default)]
struct InputState {
    active: Option<ActiveInput>,
}

struct ActiveInput {
    turn_id: TurnId,
    accepting: bool,
    steerable: bool,
    pending: VecDeque<TurnInput>,
    ids: HashSet<String>,
}

/// Bound to one Agent instance. A cloned handle never owns its history or execution.
#[derive(Clone, Default)]
pub struct TurnInputHandle {
    state: Arc<Mutex<InputState>>,
}

impl TurnInputHandle {
    pub fn active_turn_id(&self) -> Option<TurnId> {
        self.state
            .lock()
            .unwrap()
            .active
            .as_ref()
            .filter(|active| active.accepting)
            .map(|active| active.turn_id)
    }

    /// Success acknowledges admission only, not persistence or model visibility.
    pub fn steer(&self, expected: TurnId, input: TurnInput) -> Result<TurnId, SteerError> {
        let mut state = self.state.lock().unwrap();
        let active = state
            .active
            .as_mut()
            .filter(|a| a.accepting)
            .ok_or(SteerError::NoActiveTurn)?;
        if expected != active.turn_id {
            return Err(SteerError::ExpectedTurnMismatch {
                expected,
                actual: active.turn_id,
            });
        }
        if !active.steerable {
            return Err(SteerError::ActiveTurnNotSteerable);
        }
        if !active.ids.insert(input.id.clone()) {
            return Err(SteerError::DuplicateInput);
        }
        active.pending.push_back(input);
        Ok(active.turn_id)
    }

    pub(super) fn begin(&self, turn_id: TurnId, initial_id: Option<&str>) -> ActiveTurnInput {
        let mut state = self.state.lock().unwrap();
        assert!(state.active.is_none(), "one active Turn per Agent");
        state.active = Some(ActiveInput {
            turn_id,
            accepting: true,
            steerable: initial_id.is_some(),
            pending: VecDeque::new(),
            ids: initial_id.into_iter().map(str::to_owned).collect(),
        });
        ActiveTurnInput {
            handle: self.clone(),
        }
    }

    pub(super) fn close(&self) -> Vec<TurnInput> {
        let mut state = self.state.lock().unwrap();
        let Some(active) = state.active.as_mut() else {
            return Vec::new();
        };
        active.accepting = false;
        active.pending.drain(..).collect()
    }
}

pub(super) struct ActiveTurnInput {
    handle: TurnInputHandle,
}

impl ActiveTurnInput {
    pub fn take_pending(&self) -> Vec<TurnInput> {
        self.handle
            .state
            .lock()
            .unwrap()
            .active
            .as_mut()
            .unwrap()
            .pending
            .drain(..)
            .collect()
    }
    pub fn has_pending(&self) -> bool {
        !self
            .handle
            .state
            .lock()
            .unwrap()
            .active
            .as_ref()
            .unwrap()
            .pending
            .is_empty()
    }
}

impl Drop for ActiveTurnInput {
    fn drop(&mut self) {
        // Future drop, unwind and every error exit also invalidate admission.
        self.handle.state.lock().unwrap().active = None;
    }
}
