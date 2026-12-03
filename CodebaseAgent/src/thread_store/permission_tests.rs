use super::*;
use crate::approvals::ApprovalMode;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "thread-permissions-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(path.join("repo")).unwrap();
        Self(path)
    }
    fn store(&self, id: &str) -> JsonlThreadStore {
        let binding = RepositoryBinding::new(self.0.join("repo")).unwrap();
        JsonlThreadStore::create(self.0.join(format!("{id}.jsonl")), id, &binding).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn mode_updates_survive_reopen_without_touching_active_turn_or_history() {
    let fixture = Fixture::new();
    let mut thread = fixture.store("saved-mode");
    let settings = ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
    let clone = settings.clone();
    thread
        .append(
            "session",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    let before = fs::read(thread.path()).unwrap();
    let history_before = thread.restored_history().entries().len();
    let display_before = thread.display_history().to_vec();
    settings.set_mode(ApprovalMode::FullAccess).unwrap();
    assert_eq!(clone.mode(), ApprovalMode::FullAccess);
    assert_eq!(fs::read(thread.path()).unwrap(), before);
    assert_eq!(thread.restored_history().entries().len(), history_before);
    assert_eq!(thread.display_history(), display_before);
    assert_eq!(
        ThreadPermissionStore::open(&thread).unwrap().mode(),
        ApprovalMode::FullAccess
    );
    settings.set_mode(ApprovalMode::Auto).unwrap();
    assert_eq!(
        ThreadPermissionStore::open(&thread).unwrap().mode(),
        ApprovalMode::Auto
    );
}

#[test]
fn missing_foreign_and_malformed_permission_metadata_are_not_defaulted() {
    let fixture = Fixture::new();
    let thread = fixture.store("identity");
    assert!(matches!(
        ThreadPermissionStore::open(&thread),
        Err(ThreadStoreError::NotFound)
    ));
    let settings = ThreadPermissionStore::create(&thread, ApprovalMode::Auto).unwrap();
    assert!(matches!(
        ThreadPermissionStore::create(&thread, ApprovalMode::Ask),
        Err(ThreadStoreError::AlreadyExists)
    ));
    fs::write(
        settings.path(),
        r#"{"schema_version":1,"thread_id":"other-thread","mode":"full_access"}"#,
    )
    .unwrap();
    assert!(matches!(
        ThreadPermissionStore::open(&thread),
        Err(ThreadStoreError::ThreadMismatch)
    ));
    fs::write(settings.path(), b"{").unwrap();
    assert!(matches!(
        ThreadPermissionStore::open(&thread),
        Err(ThreadStoreError::InvalidRecord)
    ));
}

#[test]
fn failed_atomic_replace_keeps_the_saved_mode_and_all_clones_unchanged() {
    let fixture = Fixture::new();
    let thread = fixture.store("failure");
    let settings = ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
    let clone = settings.clone();
    settings.fail_next_replace();
    assert!(matches!(
        settings.set_mode(ApprovalMode::FullAccess),
        Err(ThreadStoreError::Io(_))
    ));
    assert_eq!(settings.mode(), ApprovalMode::Ask);
    assert_eq!(clone.mode(), ApprovalMode::Ask);
    assert_eq!(
        ThreadPermissionStore::open(&thread).unwrap().mode(),
        ApprovalMode::Ask
    );
    assert!(!fs::read_dir(&fixture.0).unwrap().any(|entry| {
        entry
            .unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext.to_string_lossy().starts_with("tmp-"))
    }));
}

#[test]
fn foreign_sidecar_during_save_is_rejected_without_changing_current_mode() {
    let fixture = Fixture::new();
    let thread = fixture.store("original");
    let settings = ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
    let foreign = r#"{"schema_version":1,"thread_id":"different-thread","mode":"auto"}"#;
    fs::write(settings.path(), foreign).unwrap();
    assert_eq!(
        settings.set_mode(ApprovalMode::FullAccess),
        Err(ThreadStoreError::ThreadMismatch)
    );
    assert_eq!(settings.mode(), ApprovalMode::Ask);
    assert_eq!(fs::read_to_string(settings.path()).unwrap(), foreign);
}

#[test]
fn catalog_deletion_removes_permissions_and_old_handle_cannot_revive_them() {
    let fixture = Fixture::new();
    let binding = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let catalog = crate::ConversationCatalog::at(fixture.0.join("app"), binding).unwrap();
    let thread = catalog.create("remove-permissions").unwrap();
    let path = thread.path().to_path_buf();
    let settings = ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
    let sidecar = settings.path().to_path_buf();
    drop(thread);
    assert_eq!(catalog.delete(&path, None).unwrap(), None);
    assert!(!sidecar.exists());
    assert_eq!(
        settings.set_mode(ApprovalMode::FullAccess),
        Err(ThreadStoreError::NotFound)
    );
    assert!(!sidecar.exists());
}

#[test]
fn permission_cleanup_failure_is_a_warning_after_conversation_was_deleted() {
    let fixture = Fixture::new();
    let binding = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let catalog = crate::ConversationCatalog::at(fixture.0.join("app"), binding).unwrap();
    let thread = catalog.create("permission-cleanup-warning").unwrap();
    let path = thread.path().to_path_buf();
    let sidecar = path.with_extension("permissions.json");
    fs::create_dir(&sidecar).unwrap();
    drop(thread);
    assert!(catalog.delete(&path, None).unwrap().is_some());
    assert!(!path.exists());
    assert!(sidecar.is_dir());
}
