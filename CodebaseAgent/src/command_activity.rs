use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandActivityState {
    Running,
    Stopping,
    Exited,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandContinuation {
    Resume,
    Notify,
}

/// Structured host facts. Never contains a command line or captured output.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CommandActivity {
    pub thread_id: String,
    pub session_id: String,
    pub origin_turn: u64,
    pub origin_step: u64,
    pub origin_call: u64,
    pub process_id: String,
    pub state: CommandActivityState,
    pub exit_code: Option<i32>,
    pub stop_reason: Option<String>,
    pub resources_reclaimed: bool,
    pub continuation: CommandContinuation,
}

impl CommandActivity {
    pub(crate) fn is_terminal(&self) -> bool {
        self.state == CommandActivityState::Exited && self.resources_reclaimed
    }

    pub(crate) fn is_valid(&self) -> bool {
        !self.thread_id.is_empty()
            && !self.session_id.is_empty()
            && (1..=128).contains(&self.process_id.len())
            && self.origin_turn > 0
            && self.origin_step > 0
            && self.origin_call > 0
            && ((self.state == CommandActivityState::Exited) == self.resources_reclaimed)
            && (self.resources_reclaimed || self.exit_code.is_none())
            && self.stop_reason.as_ref().is_none_or(|reason| {
                !reason.is_empty()
                    && reason.len() <= 80
                    && reason.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
    }

    pub(crate) fn forget_live_state(&mut self) {
        if !self.is_terminal() {
            self.state = CommandActivityState::Unknown;
            self.continuation = CommandContinuation::Notify;
        }
    }
}

#[derive(Default)]
struct State {
    generation: u64,
    commands: BTreeMap<(String, String, String), (u64, CommandActivity)>,
}

/// A coalescing handoff from the command owner to its single session writer.
/// Observing a revision never commits or delivers a fact.
#[derive(Default, Clone)]
pub struct CommandActivityHandle {
    inner: Arc<(Mutex<State>, Notify)>,
}

impl CommandActivityHandle {
    pub fn activity(&self) -> u64 {
        self.inner.0.lock().unwrap().generation
    }

    pub async fn changed(&self, generation: u64) {
        loop {
            let signal = self.inner.1.notified();
            tokio::pin!(signal);
            signal.as_mut().enable();
            if self.activity() != generation {
                return;
            }
            signal.await;
        }
    }

    fn key(fact: &CommandActivity) -> (String, String, String) {
        (
            fact.thread_id.clone(),
            fact.session_id.clone(),
            fact.process_id.clone(),
        )
    }

    #[cfg(any(test, windows, target_os = "macos"))]
    pub(crate) fn publish(&self, fact: CommandActivity) {
        debug_assert!(fact.is_valid());
        if !fact.is_valid() {
            return;
        }
        let mut state = self.inner.0.lock().unwrap();
        let key = Self::key(&fact);
        if state
            .commands
            .get(&key)
            .is_some_and(|(_, old)| old == &fact || old.is_terminal())
        {
            return;
        }
        state.generation += 1;
        let generation = state.generation;
        state.commands.insert(key, (generation, fact));
        drop(state);
        self.inner.1.notify_waiters();
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn has_unsettled(&self) -> bool {
        !self.inner.0.lock().unwrap().commands.is_empty()
    }

    pub(crate) fn snapshot(&self, thread: &str, session: &str) -> Vec<CommandActivity> {
        let state = self.inner.0.lock().unwrap();
        let mut facts = state
            .commands
            .iter()
            .filter(|((owner_thread, owner_session, _), _)| {
                owner_thread == thread && owner_session == session
            })
            .map(|(_, fact)| fact)
            .collect::<Vec<_>>();
        facts.sort_by_key(|(generation, _)| *generation);
        facts.into_iter().map(|(_, fact)| fact.clone()).collect()
    }

    pub(crate) fn forget_terminal(&self, fact: &CommandActivity) {
        debug_assert!(fact.is_terminal());
        self.inner
            .0
            .lock()
            .unwrap()
            .commands
            .remove(&Self::key(fact));
    }
}

pub(crate) fn valid_delivery(
    commands: &[CommandActivity],
    thread: &str,
    session: Option<&str>,
) -> bool {
    let mut seen = std::collections::HashSet::new();
    !commands.is_empty()
        && commands.iter().all(|cmd| {
            cmd.is_valid()
                && cmd.is_terminal()
                && cmd.thread_id == thread
                && Some(cmd.session_id.as_str()) == session
                && seen.insert(&cmd.process_id)
        })
}
