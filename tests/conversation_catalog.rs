mod support;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use clew::local_data_root::LocalDataRoot;
use clew::{ConversationCatalog, ConversationCatalogError, RepositoryBinding};

struct Case {
    root: PathBuf,
}

impl Case {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "clew-conversation-catalog-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn repository(&self, name: &str) -> RepositoryBinding {
        let path = self.root.join(name);
        fs::create_dir_all(&path).unwrap();
        RepositoryBinding::new(path).unwrap()
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn thread_lookup_finds_exact_ids_across_workspaces_without_writing() {
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let first = ConversationCatalog::with_data_root(&root, case.repository("first")).unwrap();
    let second = ConversationCatalog::with_data_root(&root, case.repository("second")).unwrap();
    drop(first.create("thread-first").unwrap());
    let store = second.create("thread-second").unwrap();
    let path = store.path().to_owned();
    drop(store);
    let bytes = fs::read(&path).unwrap();
    let files = fs::read_dir(second.workspace_dir()).unwrap().count();

    let found = ConversationCatalog::find_thread(&root, "thread-second").unwrap();

    assert_eq!(found.path(), path);
    assert_eq!(found.thread_id(), "thread-second");
    assert_eq!(found.repository().root(), second.repository().root());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read_dir(second.workspace_dir()).unwrap().count(), files);
    assert_eq!(
        ConversationCatalog::find_thread(&root, "thread").unwrap_err(),
        ConversationCatalogError::ThreadNotFound
    );
}

#[test]
fn thread_lookup_rejects_invalid_ids_and_never_creates_missing_data_directories() {
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("absent"));
    for id in [
        "",
        "../thread",
        "thread.jsonl",
        "a/b",
        "a\\b",
        "with space",
        "中文",
    ] {
        assert_eq!(
            ConversationCatalog::find_thread(&root, id).unwrap_err(),
            ConversationCatalogError::InvalidConversationId
        );
    }
    assert_eq!(
        ConversationCatalog::find_thread(&root, "thread-valid").unwrap_err(),
        ConversationCatalogError::ThreadNotFound
    );
    assert!(!root.path().exists());
}

#[test]
fn thread_lookup_does_not_import_external_files_or_descend_into_subagents() {
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let repository = case.repository("repository");
    let catalog = ConversationCatalog::with_data_root(&root, repository.clone()).unwrap();
    let external = case.root.join("external.jsonl");
    drop(clew::JsonlThreadStore::create(&external, "external", &repository).unwrap());
    let child_path = catalog.workspace_dir().join("subagents/child.jsonl");
    fs::create_dir(child_path.parent().unwrap()).unwrap();
    drop(
        clew::JsonlThreadStore::create_subagent(
            &child_path,
            "child",
            &repository,
            SubagentOrigin::from_history("parent", "reader", ForkHistory::None, &[]).unwrap(),
        )
        .unwrap(),
    );

    for id in ["external", "child"] {
        assert_eq!(
            ConversationCatalog::find_thread(&root, id).unwrap_err(),
            ConversationCatalogError::ThreadNotFound
        );
    }
    fs::copy(&child_path, catalog.workspace_dir().join("child.jsonl")).unwrap();
    assert_eq!(
        ConversationCatalog::find_thread(&root, "child").unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
    assert!(external.exists());
    assert!(
        catalog
            .list()
            .unwrap()
            .iter()
            .all(|entry| entry.thread_id() != Some("external"))
    );
}

#[test]
fn thread_lookup_rejects_ambiguous_ids_across_workspace_partitions() {
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    for name in ["first", "second"] {
        let catalog = ConversationCatalog::with_data_root(&root, case.repository(name)).unwrap();
        drop(catalog.create("duplicate").unwrap());
    }
    assert_eq!(
        ConversationCatalog::find_thread(&root, "duplicate").unwrap_err(),
        ConversationCatalogError::AmbiguousThreadId
    );
}

#[test]
fn thread_lookup_reports_bad_records_and_rejects_id_or_partition_mismatches() {
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let first = ConversationCatalog::with_data_root(&root, case.repository("first")).unwrap();
    let second = ConversationCatalog::with_data_root(&root, case.repository("second")).unwrap();
    let original = first.create("original").unwrap();
    let wrong_id = first.workspace_dir().join("wrong-id.jsonl");
    fs::copy(original.path(), &wrong_id).unwrap();
    assert_eq!(
        ConversationCatalog::find_thread(&root, "wrong-id").unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
    let wrong_partition = second.workspace_dir().join("original.jsonl");
    fs::copy(original.path(), &wrong_partition).unwrap();
    drop(original);
    fs::remove_file(first.workspace_dir().join("original.jsonl")).unwrap();
    assert_eq!(
        ConversationCatalog::find_thread(&root, "original").unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
    fs::write(first.workspace_dir().join("broken.jsonl"), b"not json\n").unwrap();
    assert!(matches!(
        ConversationCatalog::find_thread(&root, "broken"),
        Err(ConversationCatalogError::ThreadStore(_))
    ));
}

#[cfg(any(unix, windows))]
#[test]
#[cfg_attr(windows, ignore = "requires Windows symbolic-link creation privilege")]
fn thread_lookup_never_follows_file_partition_or_threads_directory_links() {
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let catalog =
        ConversationCatalog::with_data_root(&root, case.repository("repository")).unwrap();
    let external = case.root.join("external.jsonl");
    drop(clew::JsonlThreadStore::create(&external, "linked", catalog.repository()).unwrap());
    let file_link = catalog.workspace_dir().join("linked.jsonl");
    let other_root = LocalDataRoot::new(case.root.join("other-data"));
    let other_catalog =
        ConversationCatalog::with_data_root(&other_root, case.repository("other")).unwrap();
    drop(other_catalog.create("other-linked").unwrap());
    let partition_link = root.threads_dir().join("linked-partition");
    let linked_root = LocalDataRoot::new(case.root.join("linked-data"));
    fs::create_dir(linked_root.path()).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&external, &file_link).unwrap();
        std::os::unix::fs::symlink(other_catalog.workspace_dir(), &partition_link).unwrap();
        std::os::unix::fs::symlink(root.threads_dir(), linked_root.threads_dir()).unwrap();
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(&external, &file_link).unwrap();
        std::os::windows::fs::symlink_dir(other_catalog.workspace_dir(), &partition_link).unwrap();
        std::os::windows::fs::symlink_dir(root.threads_dir(), linked_root.threads_dir()).unwrap();
    }
    for id in ["linked", "other-linked"] {
        assert_eq!(
            ConversationCatalog::find_thread(&root, id).unwrap_err(),
            ConversationCatalogError::ThreadNotFound
        );
    }
    assert_eq!(
        ConversationCatalog::find_thread(&linked_root, "linked").unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
}

#[test]
fn generated_title_completion_is_once_only_but_failed_attempts_can_retry() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(case.root.join("data"), case.repository("repo")).unwrap();
    let store = catalog.create("automatic-title").unwrap();
    let path = store.path().to_path_buf();
    let original = fs::read(&path).unwrap();
    assert!(catalog.begin_generated_title(&path, "request-1").unwrap());
    assert!(!path.with_extension("title.json").exists());
    assert!(catalog.begin_generated_title(&path, "request-2").unwrap());
    assert!(
        catalog
            .finish_generated_title(&path, "request-1", "代码调用分析")
            .unwrap()
    );
    assert_eq!(
        catalog.list().unwrap()[0].custom_title(),
        Some("代码调用分析")
    );
    assert!(!catalog.begin_generated_title(&path, "request-3").unwrap());
    assert_eq!(fs::read(&path).unwrap(), original);
    catalog.rename(&path, "手动命名").unwrap();
    assert!(
        !catalog
            .finish_generated_title(&path, "request-1", "迟到结果")
            .unwrap()
    );
    catalog.rename(&path, "").unwrap();
    assert!(catalog.list().unwrap()[0].custom_title().is_none());
    assert!(!catalog.begin_generated_title(&path, "request-4").unwrap());
    assert!(
        !catalog
            .finish_generated_title(&path, "request-1", "迟到结果")
            .unwrap()
    );
    drop(store);
}

#[test]
fn generated_title_cannot_revive_deleted_thread_or_override_legacy_manual_title() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(case.root.join("data"), case.repository("repo")).unwrap();
    let store = catalog.create("deleted-title").unwrap();
    let path = store.path().to_path_buf();
    drop(store);
    fs::write(path.with_extension("title.json"), "\"旧版手动标题\"").unwrap();
    assert!(!catalog.begin_generated_title(&path, "request").unwrap());
    fs::remove_file(path.with_extension("title.json")).unwrap();
    assert!(catalog.begin_generated_title(&path, "request").unwrap());
    catalog.delete(&path, None).unwrap();
    assert!(
        catalog
            .finish_generated_title(&path, "request", "过期")
            .is_err()
    );
    assert!(!path.with_extension("title.json").exists());
}

#[test]
fn managed_threads_live_outside_the_repository_and_lists_are_workspace_scoped() {
    let case = Case::new();
    let first_repository = case.repository("first-repository");
    let second_repository = case.repository("second-repository");
    let app_data = case.root.join("application-data");
    let first_catalog = ConversationCatalog::at(&app_data, first_repository.clone()).unwrap();
    let second_catalog = ConversationCatalog::at(&app_data, second_repository).unwrap();

    let first = first_catalog.create("thread-first").unwrap();
    let first_path = first.path().to_path_buf();
    drop(first);
    let second = second_catalog.create("thread-second").unwrap();
    drop(second);

    assert!(!first_path.starts_with(first_repository.root()));
    let conversations = first_catalog.list().unwrap();
    assert_eq!(conversations.len(), 1);
    assert_eq!(conversations[0].thread_id(), Some("thread-first"));
    assert_eq!(conversations[0].path(), first_path);
}

#[test]
fn deletion_rejects_current_or_locked_threads_but_allows_confirmed_corrupt_entries() {
    let case = Case::new();
    let repository = case.repository("repository");
    let catalog = ConversationCatalog::at(case.root.join("application-data"), repository).unwrap();
    let active = catalog.create("thread-active").unwrap();
    let active_path = active.path().to_path_buf();

    assert_eq!(
        catalog.delete(&active_path, Some(&active_path)),
        Err(ConversationCatalogError::CurrentThread)
    );
    assert_eq!(
        catalog.delete(&active_path, None),
        Err(ConversationCatalogError::ThreadAlreadyActive)
    );
    drop(active);

    let corrupt_path = catalog.workspace_dir().join("corrupt.jsonl");
    fs::write(&corrupt_path, b"not-json\n").unwrap();
    let conversations = catalog.list().unwrap();
    let corrupt = conversations
        .iter()
        .find(|entry| file_name(entry.path()) == "corrupt.jsonl")
        .unwrap();
    assert!(corrupt.thread_id().is_none());
    assert!(corrupt.inspect_error().is_some());

    catalog.delete(&corrupt_path, None).unwrap();
    assert!(!corrupt_path.exists());
}

#[test]
fn catalog_refuses_an_application_data_directory_inside_the_workspace() {
    let case = Case::new();
    let repository = case.repository("repository");
    let state_path = repository.root().join("state");
    let error = ConversationCatalog::at(&state_path, repository).unwrap_err();

    assert_eq!(error, ConversationCatalogError::StateInsideRepository);
    assert!(!state_path.exists());
}

#[test]
fn catalog_rejects_paths_and_ids_that_could_escape_its_workspace_directory() {
    let case = Case::new();
    let repository = case.repository("repository");
    let catalog = ConversationCatalog::at(case.root.join("application-data"), repository).unwrap();
    let outside = case.root.join("outside.jsonl");
    fs::write(&outside, b"not-json\n").unwrap();

    assert_eq!(
        catalog.create("../outside").unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
    assert_eq!(
        catalog.delete(&outside, None),
        Err(ConversationCatalogError::InvalidConversationPath)
    );
    assert!(outside.exists());
}

#[tokio::test]
async fn catalog_user_text_survives_compaction_without_changing_records() {
    use clew::{Agent, AgentLimits, JsonlThreadStore, ModelResponse, SessionIdentity};
    let case = Case::new();
    let repository = case.repository("titles");
    let catalog = ConversationCatalog::at(case.root.join("application-data"), repository).unwrap();
    let store = catalog.create("thread-title").unwrap();
    let path = store.path().to_owned();
    let model = support::ScriptedModel::from_responses([
        ModelResponse::final_text("answer"),
        ModelResponse::final_text("another answer"),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new("thread-title", "session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("你好\n  世界").await.unwrap();
    agent.run_turn("查找 Debug 日志").await.unwrap();
    drop(agent);
    let mut store = JsonlThreadStore::open(&path).unwrap();
    store.compact("compact summary").unwrap();
    drop(store);
    let before = fs::read(&path).unwrap();
    let entries = catalog.list().unwrap();
    assert_eq!(
        entries[0].user_messages(),
        &["你好 世界".to_owned(), "查找 Debug 日志".to_owned()]
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn custom_titles_are_independent_of_history_and_survive_reopening() {
    let case = Case::new();
    let repository = case.repository("repository");
    let app_data = case.root.join("application-data");
    let catalog = ConversationCatalog::at(&app_data, repository.clone()).unwrap();
    let store = catalog.create("title-test").unwrap();
    let path = store.path().to_owned();
    let before = fs::read(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    // The active thread's store lock must not block editing display metadata.
    catalog.rename(&path, "  中文 新标题  ").unwrap();
    let reopened = ConversationCatalog::at(&app_data, repository).unwrap();
    assert_eq!(
        reopened.list().unwrap()[0].custom_title(),
        Some("中文 新标题")
    );
    catalog.rename(&path, "第二个标题").unwrap();
    assert_eq!(catalog.title(&path).unwrap().as_deref(), Some("第二个标题"));
    assert!(catalog.title(&case.root.join("outside.jsonl")).is_err());
    assert_eq!(
        catalog.list().unwrap()[0].custom_title(),
        Some("第二个标题")
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    let metadata_lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path.with_extension("title.json.lock"))
        .unwrap();
    metadata_lock.try_lock().unwrap();
    assert!(catalog.rename(&path, "不能覆盖").is_err());
    assert_eq!(
        catalog.list().unwrap()[0].custom_title(),
        Some("第二个标题")
    );
    drop(metadata_lock);
    catalog.rename(&path, "   ").unwrap();
    assert_eq!(catalog.title(&path).unwrap(), None);
    assert_eq!(catalog.list().unwrap()[0].custom_title(), None);
    // A manual reset must also supersede background title generation.
    assert!(path.with_extension("title.json").exists());
    catalog.rename(&path, "删除时清理").unwrap();
    drop(store);
    assert_eq!(catalog.delete(&path, None).unwrap(), None);
    assert!(!path.with_extension("title.json").exists());
    assert!(catalog.rename(&path, "不能复活").is_err());
}

#[test]
fn rename_failure_retains_history_and_cleanup_failure_still_reports_deleted() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(
        case.root.join("application-data"),
        case.repository("repository"),
    )
    .unwrap();
    let store = catalog.create("title-failure").unwrap();
    let path = store.path().to_owned();
    drop(store);
    let before = fs::read(&path).unwrap();
    let title_path = path.with_extension("title.json");
    // An invalid sidecar cannot hide the conversation or be replaced by a partial write.
    fs::create_dir(&title_path).unwrap();
    assert!(catalog.rename(&path, "new title").is_err());
    assert_eq!(catalog.list().unwrap()[0].custom_title(), None);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(fs::read_dir(catalog.workspace_dir()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".tmp-")
    }));
    assert!(
        catalog
            .rename(case.root.join("outside.jsonl"), "outside")
            .is_err()
    );
    assert!(catalog.delete(&path, None).unwrap().is_some());
    assert!(!path.exists());
    assert!(catalog.list().unwrap().is_empty());
}

#[test]
fn duplicate_titles_do_not_merge_identity_or_reorder_sessions() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(
        case.root.join("application-data"),
        case.repository("repository"),
    )
    .unwrap();
    let first = catalog.create("first").unwrap();
    let second = catalog.create("second").unwrap();
    let order = catalog
        .list()
        .unwrap()
        .iter()
        .map(|entry| entry.path().to_owned())
        .collect::<Vec<_>>();
    catalog.rename(first.path(), "same").unwrap();
    catalog.rename(second.path(), "same").unwrap();
    let entries = catalog.list().unwrap();
    assert!(
        entries
            .iter()
            .all(|entry| entry.custom_title() == Some("same"))
    );
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.path().to_owned())
            .collect::<Vec<_>>(),
        order
    );
    fs::write(first.path().with_extension("title.json"), b"invalid-json").unwrap();
    assert_eq!(catalog.list().unwrap().len(), 2);
}

#[test]
fn injected_data_roots_isolate_catalogs_without_migrating_existing_threads() {
    use clew::local_data_root::LocalDataRoot;
    let case = Case::new();
    let repository = case.repository("repository");
    let original = LocalDataRoot::new(case.root.join("original"));
    let replacement = LocalDataRoot::new(case.root.join("replacement"));
    let old_catalog = ConversationCatalog::with_data_root(&original, repository.clone()).unwrap();
    drop(old_catalog.create("retained-thread").unwrap());
    let new_catalog =
        ConversationCatalog::with_data_root(&replacement, repository.clone()).unwrap();
    assert!(new_catalog.list().unwrap().is_empty());
    assert_eq!(old_catalog.list().unwrap().len(), 1);
    assert!(
        new_catalog
            .workspace_dir()
            .starts_with(fs::canonicalize(replacement.threads_dir()).unwrap())
    );
    let rejected = LocalDataRoot::new(repository.root().join("forbidden"));
    assert_eq!(
        ConversationCatalog::with_data_root(&rejected, repository).unwrap_err(),
        ConversationCatalogError::StateInsideRepository
    );
    assert!(!rejected.path().exists());
}

#[test]
fn archive_and_restore_never_repair_or_rewrite_the_thread() {
    use clew::{ConversationArchiveFilter, JsonlThreadStore, ThreadStoreError};
    use std::io::Write;

    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let cat = ConversationCatalog::with_data_root(&root, case.repository("repo")).unwrap();
    let s = cat.create("keep-history").unwrap();
    let path = s.path().to_owned();
    let marker = path.with_extension("archive.json");
    assert!(!cat.archived(&path).unwrap());
    assert_eq!(
        cat.archive(&path).unwrap_err(),
        ConversationCatalogError::ThreadAlreadyActive
    );
    assert_eq!(
        cat.restore(&path).unwrap_err(),
        ConversationCatalogError::ThreadAlreadyActive
    );
    assert!(!marker.exists());
    drop(s);

    cat.rename(&path, "keep title").unwrap();
    // Legacy disk bytes may need writer repair. Archive/restore are read-side
    // lifecycle transitions and must preserve them exactly rather than repair.
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"{\"event\":")
        .unwrap();
    let original = fs::read(&path).unwrap();
    let mtime = fs::metadata(&path).unwrap().modified().unwrap();
    cat.archive(&path).unwrap();
    let marker_bytes = fs::read(&marker).unwrap();
    let marker_mtime = fs::metadata(&marker).unwrap().modified().unwrap();
    cat.archive(&path).unwrap(); // Idempotence is no write.
    assert_eq!(fs::read(&marker).unwrap(), marker_bytes);
    assert_eq!(
        fs::metadata(&marker).unwrap().modified().unwrap(),
        marker_mtime
    );

    assert!(cat.list().unwrap().is_empty());
    let rows = cat
        .list_with_filter(ConversationArchiveFilter::Archived)
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].archived(), Ok(true));
    assert_eq!(rows[0].custom_title(), Some("keep title"));
    assert_eq!(rows[0].modified(), Some(mtime));
    assert_eq!(
        ConversationCatalog::find_thread(&root, "keep-history").unwrap_err(),
        ConversationCatalogError::ThreadArchived
    );
    assert_eq!(
        ConversationCatalog::find_thread_any(&root, "keep-history")
            .unwrap()
            .path(),
        path
    );
    assert_eq!(
        JsonlThreadStore::open(&path).unwrap_err(),
        ThreadStoreError::ThreadArchived
    );
    assert!(
        JsonlThreadStore::read_display_snapshot(&path)
            .unwrap()
            .partial_tail
    );
    cat.rename(&path, "renamed while archived").unwrap();
    assert_eq!(fs::read(&marker).unwrap(), marker_bytes);
    assert!(cat.archived(&path).unwrap());
    cat.restore(&path).unwrap();
    let restored_marker_mtime = fs::metadata(&marker).unwrap().modified().unwrap();
    cat.restore(&path).unwrap();
    assert_eq!(
        fs::metadata(&marker).unwrap().modified().unwrap(),
        restored_marker_mtime
    );
    assert_eq!(
        cat.list().unwrap()[0].custom_title(),
        Some("renamed while archived")
    );
    assert!(
        cat.list_with_filter(ConversationArchiveFilter::Archived)
            .unwrap()
            .is_empty()
    );
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), mtime);
    assert_eq!(fs::read(&path).unwrap(), original); // Not even a tail repair.
    assert!(JsonlThreadStore::open(&path).is_ok()); // Existing writer recovery after restore.
}

#[test]
fn invalid_archive_state_never_becomes_active_or_overwritten() {
    use clew::{ConversationArchiveFilter, JsonlThreadStore, ThreadStoreError};
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let cat = ConversationCatalog::with_data_root(&root, case.repository("repo")).unwrap();
    let s = cat.create("managed").unwrap();
    let record = s.path().to_owned();
    drop(s);
    let state = record.with_extension("archive.json");
    for bytes in [
        b"not json".as_slice(),
        br#"{"version":1,"thread_id":"other","archived":false}"#,
        &[b'a'; 4100],
    ] {
        fs::write(&state, bytes).unwrap();
        assert_eq!(
            cat.archived(&record),
            Err(ConversationCatalogError::InvalidArchiveState)
        );
        assert_eq!(
            cat.archive(&record),
            Err(ConversationCatalogError::InvalidArchiveState)
        );
        assert_eq!(
            cat.restore(&record),
            Err(ConversationCatalogError::InvalidArchiveState)
        );
        assert_eq!(
            ConversationCatalog::find_thread(&root, "managed").unwrap_err(),
            ConversationCatalogError::InvalidArchiveState
        );
        assert_eq!(
            JsonlThreadStore::open(&record).unwrap_err(),
            ThreadStoreError::InvalidArchiveState
        );
        assert!(cat.list().unwrap().is_empty());
        assert!(
            cat.list_with_filter(ConversationArchiveFilter::Archived)
                .unwrap()
                .is_empty()
        );
        let inventory = cat
            .list_with_filter(ConversationArchiveFilter::All)
            .unwrap();
        assert_eq!(inventory.len(), 1);
        assert_eq!(
            inventory[0].archived(),
            Err(ConversationCatalogError::InvalidArchiveState)
        );
        assert_eq!(fs::read(&state).unwrap(), bytes);
    }
}

#[test]
fn archive_paths_are_managed_roots_not_external_or_child_logs() {
    use clew::JsonlThreadStore;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let cat = ConversationCatalog::with_data_root(&root, case.repository("repo")).unwrap();
    let other = ConversationCatalog::with_data_root(&root, case.repository("other")).unwrap();

    let missing = cat.workspace_dir().join("missing.jsonl");
    assert_eq!(
        cat.archive(&missing),
        Err(ConversationCatalogError::ThreadNotFound)
    );
    assert_eq!(
        cat.restore(&missing),
        Err(ConversationCatalogError::ThreadNotFound)
    );
    assert!(!missing.with_extension("jsonl.lock").exists());
    assert!(!missing.with_extension("archive.json").exists());

    let child = cat.workspace_dir().join("child.jsonl");
    drop(
        JsonlThreadStore::create_subagent(
            &child,
            "child",
            cat.repository(),
            SubagentOrigin::from_history("real", "worker", ForkHistory::None, &[]).unwrap(),
        )
        .unwrap(),
    );
    assert_eq!(
        cat.archive(&child),
        Err(ConversationCatalogError::InvalidConversationPath)
    );
    assert_eq!(
        cat.restore(&child),
        Err(ConversationCatalogError::InvalidConversationPath)
    );
    assert!(cat.list().unwrap().is_empty());
    let source = other.create("other").unwrap();
    let foreign = cat.workspace_dir().join("other.jsonl");
    fs::copy(source.path(), &foreign).unwrap();
    assert_eq!(
        cat.archive(&foreign),
        Err(ConversationCatalogError::InvalidConversationPath)
    );
    assert_eq!(
        cat.archive(source.path()),
        Err(ConversationCatalogError::InvalidConversationPath)
    );
    assert!(!foreign.with_extension("archive.json").exists());
}

#[cfg(unix)]
#[test]
fn archived_roots_check_canonical_lock_and_archive_marker_never_follows_links() {
    use clew::{JsonlThreadStore, ThreadStoreError};
    use std::os::unix::fs::symlink;
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let cat = ConversationCatalog::with_data_root(&root, case.repository("repo")).unwrap();
    let s = cat.create("managed").unwrap();
    let record = s.path().to_owned();
    let alias = case.root.join("alias.jsonl");
    symlink(&record, &alias).unwrap();
    assert_eq!(
        JsonlThreadStore::open(&alias).unwrap_err(),
        ThreadStoreError::ThreadAlreadyActive
    );
    drop(s);
    let alias_writer = JsonlThreadStore::open(&alias).unwrap();
    assert_eq!(alias_writer.path(), record);
    assert_eq!(
        cat.archive(&record),
        Err(ConversationCatalogError::ThreadAlreadyActive)
    );
    drop(alias_writer);
    cat.archive(&record).unwrap();
    assert_eq!(
        JsonlThreadStore::open(&alias).unwrap_err(),
        ThreadStoreError::ThreadArchived
    );
    assert_eq!(
        cat.archive(&alias),
        Err(ConversationCatalogError::InvalidConversationPath)
    );
    let state = record.with_extension("archive.json");
    let bytes = fs::read(&state).unwrap();
    let external = case.root.join("external.json");
    fs::rename(&state, &external).unwrap();
    symlink(&external, &state).unwrap();
    assert_eq!(
        cat.restore(&record),
        Err(ConversationCatalogError::InvalidArchiveState)
    );
    assert_eq!(
        JsonlThreadStore::open(&record).unwrap_err(),
        ThreadStoreError::InvalidArchiveState
    );
    assert_eq!(fs::read(&external).unwrap(), bytes);
}

#[test]
fn opening_catalog_for_inspection_creates_no_application_or_project_directories() {
    let case = Case::new();
    let repo = case.repository("repo");
    let root = LocalDataRoot::new(case.root.join("data"));
    assert!(
        ConversationCatalog::open_existing(&root, repo.clone())
            .unwrap()
            .is_none()
    );
    assert!(!root.path().exists());
    let inside = LocalDataRoot::new(repo.root().join("data"));
    assert_eq!(
        ConversationCatalog::open_existing(&inside, repo.clone()).unwrap_err(),
        ConversationCatalogError::StateInsideRepository
    );
    assert!(!inside.path().exists());
    fs::create_dir(root.path()).unwrap();
    assert!(
        ConversationCatalog::open_existing(&root, repo.clone())
            .unwrap()
            .is_none()
    );
    assert!(!root.threads_dir().exists());
    fs::write(root.threads_dir(), b"not a directory").unwrap();
    assert_eq!(
        ConversationCatalog::open_existing(&root, repo.clone()).unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
    fs::remove_file(root.threads_dir()).unwrap();
    fs::create_dir(root.threads_dir()).unwrap();
    assert!(
        ConversationCatalog::open_existing(&root, repo.clone())
            .unwrap()
            .is_none()
    );
    assert_eq!(fs::read_dir(root.threads_dir()).unwrap().count(), 0);
    let created = ConversationCatalog::with_data_root(&root, repo.clone()).unwrap();
    assert_eq!(
        ConversationCatalog::open_existing(&root, repo)
            .unwrap()
            .unwrap()
            .workspace_dir(),
        created.workspace_dir()
    );
}

#[cfg(unix)]
#[test]
fn opening_existing_catalog_does_not_follow_linked_managed_directories() {
    use std::os::unix::fs::symlink;
    let case = Case::new();
    let repo = case.repository("repo");
    let root = LocalDataRoot::new(case.root.join("data"));
    let created = ConversationCatalog::with_data_root(&root, repo.clone()).unwrap();
    let external = case.root.join("external");
    fs::rename(created.workspace_dir(), &external).unwrap();
    symlink(&external, created.workspace_dir()).unwrap();
    assert_eq!(
        ConversationCatalog::open_existing(&root, repo.clone()).unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
    let link_root = LocalDataRoot::new(case.root.join("link-root"));
    symlink(root.path(), link_root.path()).unwrap();
    assert_eq!(
        ConversationCatalog::open_existing(&link_root, repo).unwrap_err(),
        ConversationCatalogError::InvalidConversationPath
    );
    assert!(fs::read_dir(external).unwrap().next().is_none());
}

#[test]
fn desktop_permanent_delete_requires_archived_and_rechecks_writer_and_marker() {
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let catalog = ConversationCatalog::with_data_root(&root, case.repository("repo")).unwrap();
    let store = catalog.create("disposable").unwrap();
    let path = store.path().to_owned();
    assert_eq!(
        catalog.delete_archived(&path),
        Err(ConversationCatalogError::ThreadAlreadyActive)
    );
    drop(store);
    assert_eq!(
        catalog.delete_archived(&path),
        Err(ConversationCatalogError::ThreadNotArchived)
    );
    catalog.archive(&path).unwrap();
    // The confirmation was shown while archived, but another client restored it.
    catalog.restore(&path).unwrap();
    assert_eq!(
        catalog.delete_archived(&path),
        Err(ConversationCatalogError::ThreadNotArchived)
    );
    assert!(path.exists());
    catalog.archive(&path).unwrap();
    fs::write(path.with_extension("archive.json"), b"broken").unwrap();
    assert_eq!(
        catalog.delete_archived(&path),
        Err(ConversationCatalogError::InvalidArchiveState)
    );
    assert!(path.exists());
    fs::remove_file(path.with_extension("archive.json")).unwrap();
    catalog.archive(&path).unwrap();
    assert_eq!(catalog.delete_archived(&path), Ok(None));
    assert!(!path.exists());
}

#[test]
fn desktop_search_matches_renamed_title_and_only_original_prompt_per_project() {
    use clew::desktop_catalog;
    use std::io::Write;
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let repo = case.repository("one");
    let catalog = ConversationCatalog::with_data_root(&root, repo.clone()).unwrap();
    let store = catalog.create("searchable").unwrap();
    let path = store.path().to_owned();
    drop(store);
    let mut log = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(
        log,
        "{}",
        serde_json::json!({"event":"user_message_submitted","content":"Original Needle"})
    )
    .unwrap();
    writeln!(
        log,
        "{}",
        serde_json::json!({"event":"user_message_submitted","content":"private later text"})
    )
    .unwrap();
    drop(log);
    catalog.rename(&path, "Renamed").unwrap();
    for query in ["renamed", "original needle"] {
        let (rows, next, complete) = desktop_catalog::search(&root, &repo, query, 0, 30).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(complete);
        assert!(next.is_none());
        assert_eq!(rows[0].summary.id, "searchable");
        assert_eq!(rows[0].first_prompt.as_deref(), Some("Original Needle"));
    }
    assert!(
        desktop_catalog::search(&root, &repo, "private later", 0, 30)
            .unwrap()
            .0
            .is_empty()
    );
    assert!(
        desktop_catalog::search(&root, &case.repository("other"), "Original", 0, 30)
            .unwrap()
            .0
            .is_empty()
    );
    catalog
        .rename(&path, &format!("{} tail-unique", "a".repeat(120)))
        .unwrap();
    assert_eq!(
        desktop_catalog::search(&root, &repo, "tail-unique", 0, 30)
            .unwrap()
            .0
            .len(),
        1
    );
    catalog.archive(&path).unwrap();
    assert!(
        desktop_catalog::search(&root, &repo, "original", 0, 30)
            .unwrap()
            .0[0]
            .archived
    );
}

#[test]
fn desktop_search_reports_exact_prefix_limit_and_malformed_prompt_as_incomplete() {
    use clew::desktop_catalog;
    use std::io::Write;
    let case = Case::new();
    let root = LocalDataRoot::new(case.root.join("data"));
    let repo = case.repository("repo");
    let catalog = ConversationCatalog::with_data_root(&root, repo.clone()).unwrap();
    let store = catalog.create("bounded").unwrap();
    let path = store.path().to_owned();
    drop(store);
    let len = fs::metadata(&path).unwrap().len() as usize;
    let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    // A valid irrelevant record ending at the exact byte cap, followed by the
    // real original prompt. EOF of Take is not EOF of the record file.
    let padding = serde_json::json!({"event":"padding","text":""}).to_string();
    let pad = "x".repeat(1024 * 1024 - len - padding.len() - 1);
    writeln!(f, "{}", serde_json::json!({"event":"padding","text":pad})).unwrap();
    writeln!(
        f,
        "{}",
        serde_json::json!({"event":"user_message","content":"later-original"})
    )
    .unwrap();
    drop(f);
    let result = desktop_catalog::search(&root, &repo, "later-original", 0, 30).unwrap();
    assert!(!result.2);
    assert!(result.0.is_empty());
    let empty = desktop_catalog::search(&root, &repo, "", 0, 30).unwrap();
    assert!(empty.2);
    assert!(empty.0[0].first_prompt.is_none());
    let store = catalog.create("malformed").unwrap();
    let path = store.path().to_owned();
    drop(store);
    let mut f = fs::OpenOptions::new().append(true).open(path).unwrap();
    writeln!(
        f,
        "{}",
        serde_json::json!({"event":"user_message","content":9})
    )
    .unwrap();
    drop(f);
    assert!(
        !desktop_catalog::search(&root, &repo, "anything", 0, 30)
            .unwrap()
            .2
    );
}

#[test]
fn future_archive_and_title_fields_preserve_known_state() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(case.root.join("data"), case.repository("repo")).unwrap();
    let store = catalog.create("future").unwrap();
    let path = store.path().to_path_buf();
    fs::write(
        path.with_extension("archive.json"),
        br#"{"version":2,"thread_id":"future","archived":true,"new_flag":true}"#,
    )
    .unwrap();
    assert!(catalog.archived(&path).unwrap());
    fs::write(
        path.with_extension("title.json"),
        br#"{"title":"manual","generation_request":null,"future":true}"#,
    )
    .unwrap();
    assert_eq!(catalog.title(&path).unwrap().as_deref(), Some("manual"));
    assert!(!catalog.begin_generated_title(&path, "late").unwrap());
}

#[test]
fn stale_pending_title_can_retry_but_oversized_manual_metadata_cannot_be_overwritten() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(case.root.join("data"), case.repository("repo")).unwrap();
    let store = catalog.create("retry").unwrap();
    let path = store.path().to_path_buf();
    fs::write(
        path.with_extension("title.json"),
        br#"{"title":null,"generation_request":"crashed-request"}"#,
    )
    .unwrap();
    assert!(catalog.begin_generated_title(&path, "retry").unwrap());
    assert!(
        catalog
            .finish_generated_title(&path, "retry", &"中".repeat(60))
            .unwrap()
    );
    assert_eq!(catalog.title(&path).unwrap(), Some("中".repeat(48)));
    catalog.rename(&path, &"manual".repeat(4000)).unwrap();
    assert!(!catalog.begin_generated_title(&path, "late").unwrap());
    assert!(
        !catalog
            .finish_generated_title(&path, "late", "replace manual")
            .unwrap()
    );
}
