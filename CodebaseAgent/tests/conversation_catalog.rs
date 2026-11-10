mod support;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{ConversationCatalog, ConversationCatalogError, RepositoryBinding};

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
            "codebase-agent-conversation-catalog-{}-{nonce}-{sequence}",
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
fn generated_titles_are_once_only_and_manual_reset_rejects_late_results() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(case.root.join("data"), case.repository("repo")).unwrap();
    let store = catalog.create("automatic-title").unwrap();
    let path = store.path().to_path_buf();
    let original = fs::read(&path).unwrap();
    assert!(catalog.begin_generated_title(&path, "request-1").unwrap());
    assert!(!catalog.begin_generated_title(&path, "request-2").unwrap());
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

#[test]
fn catalog_ownership_distinguishes_managed_threads_from_external_resume_files() {
    let case = Case::new();
    let repository = case.repository("repository");
    let catalog = ConversationCatalog::at(case.root.join("application-data"), repository).unwrap();
    let managed = catalog.create("managed").unwrap();
    let external = case.root.join("external.jsonl");
    fs::copy(managed.path(), &external).unwrap();
    let other = ConversationCatalog::at(
        case.root.join("application-data"),
        case.repository("other-repository"),
    )
    .unwrap();
    let other_thread = other.create("other").unwrap();

    assert!(catalog.owns_path(managed.path()));
    assert!(!catalog.owns_path(&external));
    assert!(!catalog.owns_path(other_thread.path()));
    assert!(!catalog.owns_path(&catalog.workspace_dir().join("missing.jsonl")));
    assert!(!catalog.owns_path(&managed.path().with_extension("permissions.json")));
    assert!(catalog.title(&external).is_err());
    assert!(catalog.rename(&external, "must remain external").is_err());
    assert!(external.exists());
}

#[cfg(any(unix, windows))]
#[test]
#[cfg_attr(windows, ignore = "requires Windows symbolic-link creation privilege")]
fn catalog_ownership_rejects_symbolic_links_even_to_managed_threads() {
    let case = Case::new();
    let catalog = ConversationCatalog::at(
        case.root.join("application-data"),
        case.repository("repository"),
    )
    .unwrap();
    let managed = catalog.create("managed").unwrap();
    let link = catalog.workspace_dir().join("linked.jsonl");
    #[cfg(unix)]
    std::os::unix::fs::symlink(managed.path(), &link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(managed.path(), &link).unwrap();

    assert!(!catalog.owns_path(&link));
    assert!(catalog.title(&link).is_err());
}

#[tokio::test]
async fn catalog_user_text_survives_compaction_without_changing_records() {
    use codebase_agent::{Agent, AgentLimits, JsonlThreadStore, ModelResponse, SessionIdentity};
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
    use codebase_agent::local_data_root::LocalDataRoot;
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
