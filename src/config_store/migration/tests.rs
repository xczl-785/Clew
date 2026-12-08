use super::*;

const OLD_PAIR: &[u8] =
    br#"{ "tools": { "parallel_limit": 2, "execution_capacity": 2 }, "subagents": {"max_agents": 7} }"#;
const OLD_SERIALIZED: &[u8] =
    br#"{ "tools": { "parallel_limit": 2, "execution_capacity": null } }"#;

struct Fixture {
    _root: tempfile::TempDir,
    path: PathBuf,
    store: ConfigStore,
}

impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        fs::write(&path, bytes).unwrap();
        let store = ConfigStore::new(&path, None).unwrap();
        Self {
            _root: root,
            path,
            store,
        }
    }
    fn bytes(&self) -> Vec<u8> {
        fs::read(&self.path).unwrap()
    }
    fn backup(&self) -> Vec<u8> {
        fs::read(self.store.auxiliary(".bak")).expect("original backup")
    }
    fn start(&self) -> ConfigSnapshot {
        self.store.load_for_startup(&self.path).unwrap()
    }
    fn assert_no_write_artifacts(&self) {
        for suffix in [".lock", ".bak", ".tmp", ".bak.tmp"] {
            assert!(
                !self.store.auxiliary(suffix).exists(),
                "unexpected {suffix}"
            );
        }
    }
}

#[test]
fn startup_replaces_old_materialized_defaults_only_after_backing_up_original() {
    for old in [OLD_PAIR, OLD_SERIALIZED] {
        let fixture = Fixture::new(old);
        let pure = fixture.store.load().unwrap().document.unwrap();
        assert_eq!(pure.tools.parallel_limit, Some(2));
        assert_eq!(fixture.bytes(), old);
        fixture.assert_no_write_artifacts();

        let prepared = fixture.start().document.unwrap();
        let runtime = AppConfig::from_document(&prepared).unwrap();
        assert_eq!(runtime.parallel_tools(), None);
        assert_eq!(runtime.execution_runtime().snapshot().capacity, None);
        assert_eq!(fixture.backup(), old);
        let before: Value = serde_json::from_slice(old).unwrap();
        let mut expected = before;
        expected["tools"] = json!({"defaults_version": 1});
        assert_eq!(
            serde_json::from_slice::<Value>(&fixture.bytes()).unwrap(),
            expected
        );
        let migrated = fixture.bytes();
        fixture.start();
        assert_eq!(fixture.bytes(), migrated);
        assert_eq!(fixture.backup(), old);
    }
}

#[test]
fn later_explicit_edit_and_cba_restore_are_not_undone_at_startup() {
    let fixture = Fixture::new(OLD_PAIR);
    let migrated = fixture.start();
    let restored = fixture.store.restore(&migrated).unwrap();
    let restored_bytes = fixture.bytes();
    let backup_after_explicit_restore = fixture.backup();
    let config = AppConfig::from_document(fixture.start().document.as_ref().unwrap()).unwrap();
    assert_eq!(
        (config.parallel_tools(), config.execution_capacity()),
        (Some(2), Some(2))
    );
    assert_eq!(fixture.bytes(), restored_bytes, "no second migration");
    assert_eq!(
        fixture.backup(),
        backup_after_explicit_restore,
        "no second migration backup rotation"
    );

    // An application save of an unmarked custom configuration establishes the
    // current format before any later edit can look like the old example.
    let other = Fixture::new(br#"{"tools":{"parallel_limit":3}}"#);
    let base = other.start();
    let mut edit = base.document.as_ref().unwrap().clone();
    edit.tools.parallel_limit = Some(2);
    edit.tools.execution_capacity = Some(2);
    let saved = other.store.save(&base, &edit).unwrap();
    assert_eq!(
        saved.document.as_ref().unwrap().tools.defaults_version,
        Some(DEFAULTS_VERSION)
    );
    let saved_bytes = other.bytes();
    assert_eq!(
        other.start().document.unwrap().tools.parallel_limit,
        Some(2)
    );
    assert_eq!(other.bytes(), saved_bytes);
    assert_eq!(
        restored.document.unwrap().tools.defaults_version,
        Some(DEFAULTS_VERSION)
    );
}

#[test]
fn desktop_restore_of_legacy_backup_keeps_explicit_limits_on_next_startup() {
    let fixture = Fixture::new(OLD_PAIR);
    let migrated = fixture.start();
    let snapshot = fixture.store.desktop_restore(&migrated).unwrap();
    assert_eq!(
        snapshot.document.unwrap().tools.defaults_version,
        Some(DEFAULTS_VERSION)
    );
    let restored = fixture.bytes();
    let backup = fixture.backup();
    let settings = fixture.start().document.unwrap();
    assert_eq!(
        (
            settings.tools.parallel_limit,
            settings.tools.execution_capacity
        ),
        (Some(2), Some(2))
    );
    assert_eq!(fixture.bytes(), restored);
    assert_eq!(fixture.backup(), backup);
}

#[test]
fn unrelated_save_before_first_runtime_retains_legacy_shape_until_startup() {
    for old in [OLD_PAIR, OLD_SERIALIZED] {
        let fixture = Fixture::new(old);
        let base = fixture.store.load().unwrap();
        let mut edited = base.document.as_ref().unwrap().clone();
        edited.subagents.max_agents = 6;
        let saved = fixture.store.save(&base, &edited).unwrap();
        assert_eq!(saved.document.unwrap().tools.defaults_version, None);
        let as_saved = fixture.bytes();
        let prior: Value = serde_json::from_slice(old).unwrap();
        let after: Value = serde_json::from_slice(&as_saved).unwrap();
        assert_eq!(after["tools"], prior["tools"]);
        let migrated = fixture.start().document.unwrap();
        assert_eq!(migrated.tools.defaults_version, Some(DEFAULTS_VERSION));
        assert_eq!(migrated.subagents.max_agents, 6);
        assert_eq!(fixture.backup(), as_saved);
    }
}

#[test]
fn unmarked_partial_mixed_absent_bad_and_current_configurations_do_not_write() {
    for raw in [
        "{}",
        r#"{"tools":{"parallel_limit":2}}"#,
        r#"{"tools":{"execution_capacity":2}}"#,
        r#"{"tools":{"parallel_limit":1,"execution_capacity":2}}"#,
        r#"{"tools":{"parallel_limit":2,"execution_capacity":3}}"#,
        r#"{"tools":{"parallel_limit":3,"execution_capacity":null}}"#,
        r#"{"tools":{"defaults_version":1,"parallel_limit":2,"execution_capacity":2}}"#,
        r#"{"tools":{"parallel_limit":2,"execution_capacity":2},"subagents":{"max_agents":-1}}"#,
        r#"{"tools":{"parallel_limit":2,"execution_capacity":2}"#,
    ] {
        let fixture = Fixture::new(raw.as_bytes());
        fixture.start();
        assert_eq!(fixture.bytes(), raw.as_bytes());
        fixture.assert_no_write_artifacts();
    }
    let fixture = Fixture::new(b"{}");
    fs::remove_file(&fixture.path).unwrap();
    fixture.start();
    assert!(!fixture.path.exists());
    fixture.assert_no_write_artifacts();
}

#[test]
fn backup_and_final_replace_failures_leave_the_original_at_the_original_path() {
    let blocked = Fixture::new(OLD_PAIR);
    fs::create_dir(blocked.store.auxiliary(".bak")).unwrap();
    let still_running_old = blocked.start();
    assert_eq!(
        still_running_old.document.unwrap().tools.parallel_limit,
        Some(2)
    );
    assert_eq!(blocked.bytes(), OLD_PAIR);
    assert!(!blocked.store.auxiliary(".tmp").exists());
    assert!(!blocked.store.auxiliary(".bak.tmp").exists());

    let fixture = Fixture::new(OLD_PAIR);
    let original_permissions = fs::metadata(&fixture.path).unwrap().permissions();
    let base = fixture.store.load().unwrap();
    let error = fixture
        .store
        .commit_tool_defaults(&base, migration_bytes(&base).unwrap(), |_, _| {
            assert_eq!(
                fixture.backup(),
                OLD_PAIR,
                "backup committed before original replacement"
            );
            assert_eq!(fixture.bytes(), OLD_PAIR);
            Err("fixture denied atomic rename".into())
        })
        .err()
        .unwrap();
    assert_eq!(error.kind, ConfigStoreErrorKind::WriteFailed);
    assert_eq!(fixture.bytes(), OLD_PAIR);
    assert_eq!(
        fs::metadata(&fixture.path).unwrap().permissions(),
        original_permissions
    );
    assert_eq!(fixture.backup(), OLD_PAIR);
    assert!(!fixture.store.auxiliary(".tmp").exists());
}

#[test]
fn startup_respects_repository_boundary_and_compare_and_swap() {
    let fixture = Fixture::new(OLD_PAIR);
    let within = ConfigStore::new(&fixture.path, fixture.path.parent()).unwrap();
    assert_eq!(
        within
            .load_for_startup(&fixture.path)
            .unwrap()
            .document
            .unwrap()
            .tools
            .parallel_limit,
        Some(2)
    );
    assert_eq!(fixture.bytes(), OLD_PAIR);
    fixture.assert_no_write_artifacts();

    let base = fixture.store.load().unwrap();
    let external = br#"{"tools":{"parallel_limit":6}}"#;
    fs::write(&fixture.path, external).unwrap();
    let result =
        fixture
            .store
            .commit_tool_defaults(&base, migration_bytes(&base).unwrap(), replace_file);
    assert_eq!(
        result.err().unwrap().kind,
        ConfigStoreErrorKind::VersionConflict
    );
    assert_eq!(fixture.bytes(), external);
    assert!(!fixture.store.auxiliary(".bak").exists());
}

#[cfg(unix)]
#[test]
fn backup_and_replacement_are_private_and_links_or_read_only_files_are_not_replaced() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let private = Fixture::new(OLD_PAIR);
    fs::set_permissions(&private.path, fs::Permissions::from_mode(0o600)).unwrap();
    let alias = private.path.with_file_name("alias.json");
    symlink(&private.path, &alias).unwrap();
    ConfigStore::new(&alias, None)
        .unwrap()
        .load_for_startup(&alias)
        .unwrap();
    assert_eq!(private.bytes(), OLD_PAIR);
    private.assert_no_write_artifacts();

    fs::set_permissions(&private.path, fs::Permissions::from_mode(0o400)).unwrap();
    private.start();
    assert_eq!(private.bytes(), OLD_PAIR);
    private.assert_no_write_artifacts();

    fs::set_permissions(&private.path, fs::Permissions::from_mode(0o600)).unwrap();
    private.start();
    for path in [private.path.clone(), private.store.auxiliary(".bak")] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
