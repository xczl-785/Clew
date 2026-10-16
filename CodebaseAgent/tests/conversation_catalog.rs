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
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-conversation-catalog-{}-{nonce}",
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
