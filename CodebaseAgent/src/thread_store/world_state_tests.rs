use super::*;
use crate::history::HistoryEntry;
use crate::world_state::{WorldStateSectionId, WorldStateSnapshot};

struct Case(PathBuf);
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture() -> (Case, RepositoryBinding, PathBuf) {
    let path = std::env::temp_dir().join(format!(
        "world-state-store-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(path.join("repo")).unwrap();
    let repository = RepositoryBinding::new(path.join("repo")).unwrap();
    let file = path.join("thread.jsonl");
    (Case(path), repository, file)
}
fn snapshot(text: &str) -> WorldStateSnapshot {
    WorldStateSnapshot {
        sections: [(WorldStateSectionId::Permissions, text.into())].into(),
        tool_catalog: None,
        tool_prefix: None,
        tool_prefix_replacements_blocked: false,
        project_rules: None,
    }
}
fn latest(history: &InMemoryHistory) -> Option<&WorldStateSnapshot> {
    history
        .entries()
        .iter()
        .rev()
        .find_map(|entry| match entry {
            HistoryEntry::WorldState(update) => Some(&update.snapshot),
            _ => None,
        })
}

#[test]
fn accepted_world_state_survives_success_failure_cancellation_and_interruption_without_display() {
    for terminal in [
        Some(ThreadEvent::TurnCompleted { elapsed_ms: None }),
        Some(ThreadEvent::TurnFailed {
            kind: "model".into(),
        }),
        Some(ThreadEvent::TurnCancelled),
        None,
    ] {
        let (_case, repository, path) = fixture();
        let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: crate::TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        store
            .append(
                "s",
                1,
                Some(1),
                ThreadEvent::WorldState {
                    update: snapshot("HOST_ONLY_MARKER").full_update(),
                },
            )
            .unwrap();
        if let Some(terminal) = terminal {
            store.append("s", 1, None, terminal).unwrap();
        }
        drop(store);
        let reopened = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(
            latest(reopened.restored_history()),
            Some(&snapshot("HOST_ONLY_MARKER"))
        );
        assert!(!format!("{:?}", reopened.display_history()).contains("HOST_ONLY_MARKER"));
        assert!(
            JsonlThreadStore::inspect(&path)
                .unwrap()
                .user_messages()
                .is_empty()
        );
    }
}

#[test]
fn administrative_compaction_and_repeated_checkpoints_preserve_full_world_state() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            Some(1),
            ThreadEvent::WorldState {
                update: snapshot("first").full_update(),
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    store.compact("summary one").unwrap();
    assert_eq!(latest(store.restored_history()), Some(&snapshot("first")));
    store
        .append(
            "s",
            2,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    store
        .append(
            "s",
            2,
            Some(1),
            ThreadEvent::WorldState {
                update: snapshot("second").full_update(),
            },
        )
        .unwrap();
    store
        .append("s", 2, None, ThreadEvent::TurnCancelled)
        .unwrap();
    store.compact_new_model_context("summary two").unwrap();
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    let entries = reopened.restored_history().entries();
    assert!(matches!(&entries[0], HistoryEntry::CompactionSummary(text) if text == "summary two"));
    assert_eq!(
        latest(reopened.restored_history()),
        Some(&snapshot("second"))
    );
    assert_eq!(entries.len(), 2);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("world_state_compaction_checkpoint"));
}

#[test]
fn failed_world_state_checkpoint_keeps_old_memory() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    let before = store.restored_history().entries().to_vec();
    store.fail_after_successful_appends(0);
    assert!(
        store
            .compact_with_skills_and_world_state(
                "replacement".into(),
                false,
                vec![],
                Default::default(),
                Some(snapshot("not committed"))
            )
            .is_err()
    );
    assert_eq!(store.restored_history().entries(), before);
}

#[test]
fn one_checkpoint_atomically_rebuilds_summary_skills_world_state_and_pending_input() {
    use crate::collaboration_input::{
        CollaborationKind, CollaborationMessage, CollaborationSource,
    };
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    let message = CollaborationMessage {
        id: "pending".into(),
        source: CollaborationSource {
            thread_id: "child".into(),
            session_id: "child-session".into(),
            turn_id: Some(1),
        },
        kind: CollaborationKind::Result,
        content: "preserved result".into(),
        trigger_ids: vec![],
    };
    let mut manifest = crate::skills::SkillUsageManifest::default();
    manifest.record(crate::skills::SkillUse {
        id: "/skills/method/SKILL.md".into(),
        name: "method".into(),
        source: "user".into(),
    });
    store
        .compact_with_skills_and_world_state(
            "summary".into(),
            false,
            vec![message.clone()],
            manifest,
            Some(snapshot("host")),
        )
        .unwrap();
    let before = store.restored_history().entries().to_vec();
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    let entries = reopened.restored_history().entries();
    assert_eq!(entries, before);
    assert!(matches!(entries[0], HistoryEntry::CompactionSummary(_)));
    assert!(matches!(entries[1], HistoryEntry::SkillUsageManifest(_)));
    assert!(matches!(entries[2], HistoryEntry::WorldState(_)));
    assert!(
        matches!(&entries[3], HistoryEntry::UserMessage(text) if text == &message.model_content())
    );
    let lines = fs::read_to_string(&path).unwrap();
    assert_eq!(
        lines.lines().count(),
        2,
        "the replacement is one atomic checkpoint record"
    );
}

#[test]
fn partial_checkpoint_write_keeps_old_state_and_requires_reopen() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            Some(1),
            ThreadEvent::WorldState {
                update: snapshot("old").full_update(),
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let before = store.restored_history().entries().to_vec();
    store.inject_io_failure(0, fault_injection::IoFault::WriteAfterBytes(7));
    assert!(
        store
            .compact_with_skills_and_world_state(
                "new summary".into(),
                false,
                vec![],
                Default::default(),
                Some(snapshot("new"))
            )
            .is_err()
    );
    assert_eq!(store.restored_history().entries(), before);
    assert!(matches!(
        store.append(
            "s",
            2,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            }
        ),
        Err(ThreadStoreError::Io(ErrorKind::BrokenPipe))
    ));
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(latest(reopened.restored_history()), Some(&snapshot("old")));
}

#[test]
fn live_world_state_requires_the_current_active_turn() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    let event = ThreadEvent::WorldState {
        update: snapshot("host").full_update(),
    };
    assert_eq!(
        store.append("s", 1, None, event.clone()),
        Err(ThreadStoreError::InvalidRecord)
    );
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    assert_eq!(
        store.append("other", 1, None, event.clone()),
        Err(ThreadStoreError::InvalidRecord)
    );
    assert_eq!(
        store.append("s", 2, None, event),
        Err(ThreadStoreError::InvalidRecord)
    );
}

#[test]
fn partial_world_state_write_does_not_advance_the_store_snapshot() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            Some(1),
            ThreadEvent::WorldState {
                update: snapshot("old").full_update(),
            },
        )
        .unwrap();
    let before = store.restored_history().entries().to_vec();
    store.inject_io_failure(0, fault_injection::IoFault::WriteAfterBytes(7));
    assert!(
        store
            .append(
                "s",
                1,
                Some(2),
                ThreadEvent::WorldState {
                    update: snapshot("new").full_update()
                }
            )
            .is_err()
    );
    assert_eq!(store.restored_history().entries(), before);
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(latest(reopened.restored_history()), Some(&snapshot("old")));
}

#[test]
fn malformed_world_state_is_rejected_during_write_and_recovery() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    let mut invalid = snapshot("host").full_update();
    invalid.changed.push(WorldStateSectionId::Permissions);
    assert!(
        store
            .append(
                "s",
                1,
                Some(1),
                ThreadEvent::WorldState {
                    update: invalid.clone()
                }
            )
            .is_err()
    );
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"schema_version":1,"sequence":3,"thread_id":"world",
        "session_id":"s","turn_id":1,"step_id":1,"event":"world_state","update":invalid})
    )
    .unwrap();
    writeln!(file, "{}", serde_json::json!({"schema_version":1,"sequence":4,"thread_id":"world",
        "event":"compaction_checkpoint","compacted_through_sequence":3,"summary":"later checkpoint"})).unwrap();
    drop(file);
    assert!(matches!(
        JsonlThreadStore::open(&path),
        Err(ThreadStoreError::InvalidRecord)
    ));
}

#[test]
fn world_state_recovery_rejects_missing_and_mismatched_turn_scope() {
    for session in [None, Some("other")] {
        let (_case, repository, path) = fixture();
        let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: crate::TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        drop(store);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", serde_json::json!({"schema_version":1,"sequence":3,"thread_id":"world",
            "session_id":session,"turn_id":1,"event":"world_state","update":snapshot("host").full_update()})).unwrap();
        drop(file);
        assert!(matches!(
            JsonlThreadStore::open(&path),
            Err(ThreadStoreError::InvalidRecord)
        ));
    }
}

#[test]
fn world_state_cannot_advance_an_unannounced_section_in_memory_or_recovery() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    let old = WorldStateSnapshot {
        sections: [
            (WorldStateSectionId::Permissions, "allow".into()),
            (WorldStateSectionId::Environment, "old environment".into()),
        ]
        .into(),
        tool_catalog: None,
        tool_prefix: None,
        tool_prefix_replacements_blocked: false,
        project_rules: None,
    };
    store
        .append(
            "s",
            1,
            Some(1),
            ThreadEvent::WorldState {
                update: old.full_update(),
            },
        )
        .unwrap();
    let mut changed = old.clone();
    changed
        .sections
        .insert(WorldStateSectionId::Permissions, "deny".into());
    changed
        .sections
        .insert(WorldStateSectionId::Environment, "new environment".into());
    let mut update = changed.update_from(Some(&old)).unwrap();
    update.changed = vec![WorldStateSectionId::Environment];
    assert!(
        update.is_valid(),
        "the corruption crosses updates, not their structural shape"
    );
    assert_eq!(
        store.append(
            "s",
            1,
            Some(2),
            ThreadEvent::WorldState {
                update: update.clone()
            }
        ),
        Err(ThreadStoreError::InvalidRecord)
    );
    assert_eq!(latest(store.restored_history()), Some(&old));
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"schema_version":1,"sequence":4,"thread_id":"world",
        "session_id":"s","turn_id":1,"event":"world_state","update":update})
    )
    .unwrap();
    writeln!(file, "{}", serde_json::json!({"schema_version":1,"sequence":5,"thread_id":"world",
        "event":"compaction_checkpoint","compacted_through_sequence":4,"summary":"must not hide corruption"})).unwrap();
    drop(file);
    assert!(matches!(
        JsonlThreadStore::open(&path),
        Err(ThreadStoreError::InvalidRecord)
    ));
}

#[test]
fn declared_removal_and_checkpoint_reset_restore_consistently() {
    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    let old = snapshot("allow");
    store
        .append(
            "s",
            1,
            Some(1),
            ThreadEvent::WorldState {
                update: old.full_update(),
            },
        )
        .unwrap();
    let empty = WorldStateSnapshot::default();
    store
        .append(
            "s",
            1,
            Some(2),
            ThreadEvent::WorldState {
                update: empty.update_from(Some(&old)).unwrap(),
            },
        )
        .unwrap();
    store
        .compact_with_skills_and_world_state(
            "known empty".into(),
            false,
            vec![],
            Default::default(),
            Some(empty.clone()),
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            Some(3),
            ThreadEvent::WorldState {
                update: snapshot("deny").update_from(Some(&empty)).unwrap(),
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(latest(reopened.restored_history()), Some(&snapshot("deny")));
}

#[test]
fn tool_catalog_delta_replays_and_rejects_unreported_changes() {
    use crate::tools::ToolSpec;

    let (_case, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "world", &repository).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    let previous = snapshot("ok");
    store
        .append(
            "s",
            1,
            Some(1),
            ThreadEvent::WorldState {
                update: previous.full_update(),
            },
        )
        .unwrap();

    let mut current = previous.clone();
    current.set_tool_catalog(&[ToolSpec::new(
        "read_fixture",
        "Read",
        serde_json::json!({"type":"object"}),
    )]);
    let expected = current.update_from(Some(&previous)).unwrap();
    let mut invalid = expected.clone();
    invalid
        .tool_catalog_delta
        .as_mut()
        .unwrap()
        .added_or_changed
        .clear();
    assert!(invalid.is_valid());
    assert!(matches!(
        store.append(
            "s",
            1,
            Some(2),
            ThreadEvent::WorldState {
                update: invalid.clone()
            }
        ),
        Err(ThreadStoreError::InvalidRecord),
    ));
    store
        .append(
            "s",
            1,
            Some(2),
            ThreadEvent::WorldState {
                update: expected.clone(),
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(latest(reopened.restored_history()), Some(&current));
    assert!(
        reopened
            .restored_history()
            .entries()
            .contains(&HistoryEntry::WorldState(expected))
    );
    assert!(!format!("{:?}", reopened.display_history()).contains("read_fixture"));
    drop(reopened);

    let data = fs::read_to_string(&path).unwrap();
    let changed = data
        .lines()
        .map(|line| {
            let mut row: serde_json::Value = serde_json::from_str(line).unwrap();
            if row["event"] == "world_state" && row["step_id"] == 2 {
                row["update"] = serde_json::to_value(&invalid).unwrap();
            }
            row.to_string() + "\n"
        })
        .collect::<String>();
    fs::write(&path, changed).unwrap();
    assert!(matches!(
        JsonlThreadStore::open(&path),
        Err(ThreadStoreError::InvalidRecord)
    ));
}

#[test]
fn project_rule_versions_cannot_move_back_or_switch_routes_without_a_new_epoch() {
    use crate::world_state::ProjectRuleVersion;
    let make = |epoch, revision, route| WorldStateSnapshot {
        project_rules: Some(ProjectRuleVersion {
            epoch,
            revision,
            projection_scope: route,
        }),
        ..Default::default()
    };
    let a = make(1, Some("a".repeat(64)), Some("0".repeat(64)));
    let b = make(1, Some("b".repeat(64)), Some("0".repeat(64)));
    let other = make(1, Some("b".repeat(64)), Some("1".repeat(64)));
    let withdrawn = make(2, None, Some("0".repeat(64)));
    let jump = make(3, Some("a".repeat(64)), Some("0".repeat(64)));
    assert!(ensure_world_state_update(None, &a.full_update()).is_ok());
    assert!(ensure_world_state_update(None, &jump.full_update()).is_err());
    assert!(ensure_world_state_update(Some(&a), &b.update_from(Some(&a)).unwrap()).is_ok());
    assert!(ensure_world_state_update(Some(&a), &other.update_from(Some(&a)).unwrap()).is_err());
    assert!(ensure_world_state_update(Some(&b), &withdrawn.update_from(Some(&b)).unwrap()).is_ok());
    assert!(
        ensure_world_state_update(Some(&withdrawn), &b.update_from(Some(&withdrawn)).unwrap())
            .is_err()
    );
}
