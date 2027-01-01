//! Admission is shared; only the executing Agent consumes input or writes history.
use super::TurnId;
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnInput {
    id: String,
    content: String,
    skills: Vec<crate::skills::SkillSelection>,
    images: Vec<crate::user_image::PreparedUserImage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnInputError {
    EmptyId,
    EmptyContent,
    TooManyImages,
    ImageBytesExceeded,
}

impl TurnInput {
    pub fn new(id: impl Into<String>, content: impl Into<String>) -> Result<Self, TurnInputError> {
        let input = Self {
            id: id.into(),
            content: content.into(),
            skills: Vec::new(),
            images: Vec::new(),
        };
        if input.id.trim().is_empty() {
            return Err(TurnInputError::EmptyId);
        }
        if input.content.trim().is_empty() {
            return Err(TurnInputError::EmptyContent);
        }
        Ok(input)
    }
    /// Explicit prepared media; ordinary text admission retains its existing contract.
    pub fn with_attachments(
        id: impl Into<String>,
        content: impl Into<String>,
        images: Vec<crate::user_image::PreparedUserImage>,
    ) -> Result<Self, TurnInputError> {
        let input = Self {
            id: id.into(),
            content: content.into(),
            skills: Vec::new(),
            images,
        };
        if input.id.trim().is_empty() {
            return Err(TurnInputError::EmptyId);
        }
        if input.content.trim().is_empty() && input.images.is_empty() {
            return Err(TurnInputError::EmptyContent);
        }
        if input.images.len() > crate::user_image::MAX_IMAGES_PER_INPUT {
            return Err(TurnInputError::TooManyImages);
        }
        if input
            .images
            .iter()
            .map(|image| image.bytes().len())
            .sum::<usize>()
            > crate::user_image::MAX_INPUT_IMAGE_BYTES
        {
            return Err(TurnInputError::ImageBytesExceeded);
        }
        Ok(input)
    }

    pub fn images(&self) -> &[crate::user_image::PreparedUserImage] {
        &self.images
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn with_skills(mut self, skills: Vec<crate::skills::SkillSelection>) -> Self {
        self.skills = skills;
        self
    }

    pub fn skills(&self) -> &[crate::skills::SkillSelection] {
        &self.skills
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SteerError {
    NoActiveTurn,
    ExpectedTurnMismatch { expected: TurnId, actual: TurnId },
    ActiveTurnNotSteerable { task_kind: super::TaskKind },
    DuplicateInput,
    ImagesUnsupported,
    TurnImageBudgetExceeded,
}

#[derive(Default)]
struct InputState {
    active: Option<ActiveInput>,
    generation: u64,
}

struct ActiveInput {
    turn_id: TurnId,
    kind: super::TaskKind,
    accepting: bool,
    steerable: bool,
    images_supported: bool,
    image_count: usize,
    image_bytes: usize,
    pending: VecDeque<TurnInput>,
    ids: HashSet<String>,
}

/// Bound to one Agent instance. A cloned handle never owns its history or execution.
#[derive(Clone, Default)]
pub struct TurnInputHandle {
    state: Arc<Mutex<InputState>>,
    notify: Arc<tokio::sync::Notify>,
}

impl TurnInputHandle {
    pub fn has_pending_input(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active
            .as_ref()
            .is_some_and(|a| !a.pending.is_empty())
    }
    pub fn activity(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .generation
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

    pub fn active_turn_id(&self) -> Option<TurnId> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active
            .as_ref()
            .filter(|active| active.accepting)
            .map(|active| active.turn_id)
    }

    /// Current task classification; identity and input policy stay in the same registry.
    pub fn active_task_kind(&self) -> Option<super::TaskKind> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active
            .as_ref()
            .filter(|a| a.accepting)
            .map(|a| a.kind)
    }

    /// Success acknowledges admission only, not persistence or model visibility.
    pub fn steer(&self, expected: TurnId, input: TurnInput) -> Result<TurnId, SteerError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
            return Err(SteerError::ActiveTurnNotSteerable {
                task_kind: active.kind,
            });
        }
        if !input.images().is_empty() && !active.images_supported {
            return Err(SteerError::ImagesUnsupported);
        }
        if active.ids.contains(input.id()) {
            return Err(SteerError::DuplicateInput);
        }
        // All live images remain available to later Steps, even after pending
        // input is consumed. Admission owns the cumulative per-Turn budget.
        let image_count = active.image_count + input.images().len();
        let image_bytes = active.image_bytes
            + input
                .images()
                .iter()
                .map(|image| image.bytes().len())
                .sum::<usize>();
        if image_count > crate::user_image::MAX_IMAGES_PER_INPUT
            || image_bytes > crate::user_image::MAX_INPUT_IMAGE_BYTES
        {
            return Err(SteerError::TurnImageBudgetExceeded);
        }
        active.ids.insert(input.id.clone());
        active.image_count = image_count;
        active.image_bytes = image_bytes;
        active.pending.push_back(input);
        let turn_id = active.turn_id;
        state.generation += 1;
        self.notify.notify_waiters();
        Ok(turn_id)
    }

    pub(super) fn begin(
        &self,
        turn_id: TurnId,
        initial_id: Option<&str>,
        steerable: bool,
        kind: super::TaskKind,
        images_supported: bool,
        initial_images: &[crate::user_image::PreparedUserImage],
    ) -> ActiveTurnInput {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(state.active.is_none(), "one active Turn per Agent");
        state.active = Some(ActiveInput {
            turn_id,
            kind,
            accepting: true,
            steerable,
            images_supported,
            image_count: initial_images.len(),
            image_bytes: initial_images.iter().map(|image| image.bytes().len()).sum(),
            pending: VecDeque::new(),
            ids: initial_id.into_iter().map(str::to_owned).collect(),
        });
        ActiveTurnInput {
            handle: self.clone(),
        }
    }

    pub(super) fn close(&self) -> Vec<TurnInput> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    pub(super) fn close_if_empty(&self) -> bool {
        let mut state = self
            .handle
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let active = state.active.as_mut().unwrap();
        if !active.pending.is_empty() {
            return false;
        }
        active.accepting = false;
        true
    }
    pub fn take_pending(&self) -> Vec<TurnInput> {
        self.handle
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
        self.handle
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active = None;
    }
}

#[cfg(test)]
#[test]
fn poisoned_input_state_remains_observable_and_drop_does_not_panic() {
    let handle = TurnInputHandle::default();
    let state = handle.state.clone();
    let _ = std::thread::spawn(move || {
        let _guard = state.lock().unwrap();
        panic!("fixture poisoning");
    })
    .join();
    assert!(!handle.has_pending_input());
    assert!(handle.active_turn_id().is_none());
    let _ = handle.close();
}
