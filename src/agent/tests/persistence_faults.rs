//! Exercise real buffered-file failures through the Agent commit boundaries.
use super::*;
use crate::agent::{ObservationDeliveryError, RunObservation, RunObserver, TurnInput};
use crate::thread_store::{ThreadStoreError, fault_injection::IoFault};
use crate::{HistoryEntry, ThreadDisplayEntry, ThreadRecoveryEvent};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const FAULTS: [IoFault; 3] = [IoFault::WriteAfterBytes(23), IoFault::Flush, IoFault::Sync];

#[tokio::test]
async fn world_state_commit_failure_never_samples_or_installs_the_candidate() {
    struct Host;
    impl crate::ToolExecutor for Host {
        fn permission_context(&self) -> Option<String> {
            Some("HOST_STATE_NOT_ACCEPTED".into())
        }
        fn prepare(&mut self, _: &str, _: &str) -> crate::ToolJob {
            panic!("no tools")
        }
    }
    for fault in FAULTS {
        // TurnStarted and the real user message precede the host-state commit.
        let (_case, store) = Case::new(2, fault);
        let mut agent = Agent::with_tool_executor(
            OneResponseModel(Some(ModelResponse::final_text("answer"))),
            Host,
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("test-thread", "fault-session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert!(
            agent.model.0.is_some(),
            "durable host facts precede sampling"
        );
        assert!(
            !agent
                .history
                .entries()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::WorldState(_)))
        );
        assert!(agent.persistence_failed);
        assert!(matches!(
            agent
                .append_durable_event(
                    crate::agent::TurnId(999),
                    None,
                    crate::thread_store::ThreadEvent::TurnCancelled
                )
                .await,
            Err(TurnError::SessionUnavailableAfterPersistenceFailure)
        ));
    }
}

struct Case(PathBuf);
impl Case {
    fn new(prefix: usize, fault: IoFault) -> (Self, JsonlThreadStore) {
        let mut store = failing_thread_store(usize::MAX);
        store.inject_io_failure(prefix, fault);
        (Self(store.path().parent().unwrap().to_path_buf()), store)
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Receipts(Arc<Mutex<Vec<RunObservation>>>);
impl RunObserver for Receipts {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        self.0.lock().unwrap().push(event.clone());
        Ok(())
    }
}

fn partial(fault: IoFault) -> bool {
    matches!(fault, IoFault::WriteAfterBytes(_))
}

fn reopen(path: &Path, failed_bytes: &[u8], fault: IoFault, unknown: bool) -> JsonlThreadStore {
    assert_eq!(
        fs::read(path).unwrap(),
        failed_bytes,
        "drop must not write after failure"
    );
    let store = JsonlThreadStore::open(path).unwrap();
    assert_eq!(
        store
            .recovery_events()
            .iter()
            .any(|event| matches!(event, ThreadRecoveryEvent::TailBytesDiscarded { .. })),
        partial(fault)
    );
    assert_eq!(
        store.recovery_events().iter().any(|event| matches!(
            event,
            ThreadRecoveryEvent::CallOutcomeUnknownRecorded { .. }
        )),
        unknown
    );
    let history = store.restored_history().entries().to_vec();
    let display = store.display_history().to_vec();
    drop(store);
    let repaired = fs::read(path).unwrap();
    let again = JsonlThreadStore::open(path).unwrap();
    assert!(again.recovery_events().is_empty());
    assert_eq!(again.restored_history().entries(), history);
    assert_eq!(again.display_history(), display);
    assert_eq!(
        fs::read(path).unwrap(),
        repaired,
        "recovery must be idempotent"
    );
    again
}

#[tokio::test]
async fn mid_commit_failures_keep_receipts_history_and_session_consistent() {
    for fault in FAULTS {
        // TurnStarted, submitted input, committed assistant, TurnCompleted.
        for prefix in 0usize..4 {
            let (_case, store) = Case::new(prefix, fault);
            let path = store.path().to_path_buf();
            let receipts = Arc::new(Mutex::new(Vec::new()));
            let mut agent = Agent::new(
                OneResponseModel(Some(ModelResponse::final_text("answer"))),
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("test-thread", "fault-session").unwrap(),
            )
            .with_thread_store(store)
            .unwrap()
            .with_run_observer(Receipts(receipts.clone()));
            let handle = agent.turn_input_handle();
            assert_eq!(
                agent
                    .run_turn_with_steering(
                        TurnInput::new("initial", "question").unwrap(),
                        &TurnCancellation::new()
                    )
                    .await,
                Err(TurnError::ThreadStore(ThreadStoreError::Io(
                    std::io::ErrorKind::Other
                ))),
                "{fault:?}, prefix={prefix}"
            );
            assert!(handle.active_turn_id().is_none());
            assert_eq!(agent.history.entries().len(), prefix.saturating_sub(1));
            assert_eq!(
                agent.model.0.is_some(),
                prefix < 2,
                "input commit must precede sampling"
            );
            let events = receipts.lock().unwrap().clone();
            assert_eq!(
                events
                    .iter()
                    .filter(|e| matches!(e, RunObservation::UserMessageRecorded { .. }))
                    .count(),
                usize::from(prefix >= 2)
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|e| matches!(e, RunObservation::AssistantMessageCommitted { .. }))
                    .count(),
                usize::from(prefix >= 3)
            );
            assert!(
                !agent
                    .trace_records()
                    .iter()
                    .any(|r| matches!(r.event(), TraceEvent::TurnCompleted))
            );
            let failed_bytes = fs::read(&path).unwrap();
            assert_eq!(
                agent
                    .append_durable_event(
                        crate::agent::TurnId(999),
                        None,
                        crate::thread_store::ThreadEvent::TurnCancelled
                    )
                    .await,
                Err(TurnError::SessionUnavailableAfterPersistenceFailure)
            );
            assert_eq!(fs::read(&path).unwrap(), failed_bytes);
            drop(agent);
            let restored = reopen(&path, &failed_bytes, fault, false);
            // flush/sync can fail with a complete record already readable on disk.
            let complete_records = prefix + usize::from(!partial(fault));
            assert_eq!(
                restored.history_len(),
                complete_records.saturating_sub(1).min(2)
            );
            assert_eq!(
                restored
                    .display_history()
                    .iter()
                    .any(|entry| matches!(entry, ThreadDisplayEntry::TurnCompleted { .. })),
                complete_records == 4
            );
            assert_eq!(
                restored.display_history().iter().any(|entry| matches!(
                    entry,
                    ThreadDisplayEntry::AssistantMessage {
                        delivered: true,
                        ..
                    }
                )),
                complete_records >= 3
            );
            let mut resumed = Agent::new(
                OneResponseModel(Some(ModelResponse::final_text("resumed"))),
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("test-thread", "recovered-session").unwrap(),
            )
            .with_thread_store(restored)
            .unwrap();
            assert_eq!(
                resumed.run_turn("continue").await.unwrap().content(),
                "resumed"
            );
        }
    }
}

#[tokio::test]
async fn mid_commit_call_and_output_failures_do_not_advance_effects() {
    for fault in FAULTS {
        for prefix in [2, 3] {
            let (_case, store) = Case::new(prefix, fault);
            let path = store.path().to_path_buf();
            let mut agent = Agent::with_tool_executor(
                OneResponseModel(Some(ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new("call"),
                    "read_file",
                    r#"{"path":"main.rs"}"#,
                )))),
                ScriptedTool::respond_with(ToolResult::success("real output")),
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("test-thread", "fault-session").unwrap(),
            )
            .with_thread_store(store)
            .unwrap();
            assert_eq!(
                agent.run_turn("question").await,
                Err(TurnError::ThreadStore(ThreadStoreError::Io(
                    std::io::ErrorKind::Other
                )))
            );
            assert_eq!(agent.history.entries().len(), prefix - 1);
            assert_eq!(
                agent.tool_executor.received_invocations().len(),
                usize::from(prefix == 3)
            );
            assert_eq!(
                agent
                    .append_durable_event(
                        crate::agent::TurnId(999),
                        None,
                        crate::thread_store::ThreadEvent::TurnCancelled
                    )
                    .await,
                Err(TurnError::SessionUnavailableAfterPersistenceFailure)
            );
            let failed_bytes = fs::read(&path).unwrap();
            drop(agent);
            let unknown = (prefix == 2 && !partial(fault)) || (prefix == 3 && partial(fault));
            let restored = reopen(&path, &failed_bytes, fault, unknown);
            if prefix == 2 && partial(fault) {
                assert_eq!(restored.history_len(), 1);
            } else {
                assert_eq!(restored.history_len(), 3);
                let Some(HistoryEntry::FunctionCallOutput(output)) =
                    restored.restored_history().entries().last()
                else {
                    panic!("missing recovered output")
                };
                assert_eq!(output.is_error(), unknown);
                if unknown {
                    assert!(output.content().contains("CallOutcomeUnknown"));
                } else {
                    assert_eq!(output.content(), "real output");
                }
            }
        }
    }
}

#[tokio::test]
async fn mid_commit_checkpoint_failure_keeps_runtime_history_until_reopen() {
    for fault in FAULTS {
        let (_case, store) = Case::new(4, fault);
        let path = store.path().to_path_buf();
        let mut agent = Agent::with_tool_executor(
            OneResponseModel(Some(ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("call"),
                "read_file",
                r#"{"path":"main.rs"}"#,
            )))),
            ScriptedTool::respond_with(ToolResult::success("real output")),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("test-thread", "fault-session").unwrap(),
        )
        .with_auto_compactor(
            crate::compaction::ModelCompactor::new(OneResponseModel(Some(
                ModelResponse::final_text("replacement"),
            ))),
            1,
        )
        .unwrap()
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            agent.run_turn("question").await,
            Err(TurnError::ThreadStore(ThreadStoreError::Io(
                std::io::ErrorKind::Other
            )))
        );
        assert_eq!(agent.history.entries().len(), 3);
        assert!(
            !agent
                .history
                .entries()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::CompactionSummary(_)))
        );
        assert!(!agent.trace_records().iter().any(|r| matches!(
            r.event(),
            TraceEvent::CompactionSucceeded { .. } | TraceEvent::CompactionRetryScheduled { .. }
        )));
        assert_eq!(agent.tool_executor.received_invocations().len(), 1);
        assert_eq!(
            agent
                .append_durable_event(
                    crate::agent::TurnId(999),
                    None,
                    crate::thread_store::ThreadEvent::TurnCancelled
                )
                .await,
            Err(TurnError::SessionUnavailableAfterPersistenceFailure)
        );
        let failed_bytes = fs::read(&path).unwrap();
        drop(agent);
        let restored = reopen(&path, &failed_bytes, fault, false);
        if partial(fault) {
            assert_eq!(restored.history_len(), 3);
        } else {
            assert_eq!(
                restored.restored_history().entries(),
                &[
                    HistoryEntry::CompactionSummary("replacement".to_owned()),
                    HistoryEntry::UserMessage("question".to_owned()),
                ]
            );
        }
        let mut resumed = Agent::new(
            OneResponseModel(Some(ModelResponse::final_text("resumed"))),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("test-thread", "recovered-session").unwrap(),
        )
        .with_thread_store(restored)
        .unwrap();
        assert_eq!(
            resumed.run_turn("continue").await.unwrap().content(),
            "resumed"
        );
    }
}

#[tokio::test]
async fn next_explicit_turn_recovers_storage_failure_without_replaying_old_tools() {
    for fault in FAULTS {
        let (_case, store) = Case::new(2, fault);
        let mut agent = Agent::new(
            SequenceModel(VecDeque::from([
                ModelResponse::final_text("first answer"),
                ModelResponse::final_text("recovered answer"),
            ])),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("test-thread", "recover-session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("first").await,
            Err(TurnError::ThreadStore(_))
        ));
        assert!(agent.persistence_failed);
        let answer = agent
            .run_turn("try again after the disk recovers")
            .await
            .unwrap();
        assert_eq!(answer.content(), "recovered answer");
        assert!(!agent.persistence_failed);
        let path = agent.thread_store.as_ref().unwrap().path().to_owned();
        drop(agent);
        let reopened = JsonlThreadStore::open(path).unwrap();
        assert!(
            format!("{:?}", reopened.restored_history().entries()).contains("recovered answer")
        );
    }
}
