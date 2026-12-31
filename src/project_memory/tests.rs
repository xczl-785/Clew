use super::*;
fn fixture() -> (tempfile::TempDir, MemoryStore) {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let store = MemoryStore::new(&LocalDataRoot::new(tmp.path().join("app")), &repo).unwrap();
    (tmp, store)
}
fn save(store: &MemoryStore, name: &str, text: &str) -> Value {
    store
        .execute(
            MemoryRequest::Write {
                name: name.into(),
                content: text.into(),
                version: store
                    .view()
                    .unwrap()
                    .files
                    .iter()
                    .find(|f| f.name == name)
                    .map(|f| f.version.clone()),
            },
            true,
        )
        .unwrap()
}
#[test]
fn project_isolation_index_and_clean_repository() {
    let (tmp, a) = fixture();
    save(
        &a,
        "tests.md",
        "# Tests\nRun cargo test -- --test-threads=1\n",
    );
    assert!(a.context().contains("tests.md"));
    assert_eq!(fs::read_dir(&a.repository).unwrap().count(), 0);
    let repo = tmp.path().join("other");
    fs::create_dir(&repo).unwrap();
    let b = MemoryStore::new(&LocalDataRoot::new(&a.base), &repo).unwrap();
    assert_ne!(a.directory, b.directory);
    assert!(!b.context().contains("tests.md"));
    let reopen = MemoryStore::new(&LocalDataRoot::new(&a.base), &a.repository).unwrap();
    assert!(reopen.context().contains("tests.md"));
}
#[test]
fn update_deduplicates_and_concurrent_edit_rejects() {
    let (_tmp, store) = fixture();
    let saved = save(&store, "tests.md", "Use one thread");
    let version = saved["version"].as_str().unwrap().to_owned();
    store
        .execute(
            MemoryRequest::Update {
                name: "tests.md".into(),
                old: "one".into(),
                new: "two".into(),
                version: version.clone(),
            },
            true,
        )
        .unwrap();
    assert_eq!(store.context().matches("](").count(), 1);
    assert_eq!(
        store
            .execute(
                MemoryRequest::Delete {
                    name: "tests.md".into(),
                    version
                },
                true
            )
            .unwrap_err(),
        "memory_version_conflict"
    );
}
#[test]
fn external_toggle_hot_and_no_agent_enable() {
    let (_tmp, store) = fixture();
    let other = store.clone();
    other
        .execute(MemoryRequest::SetEnabled { enabled: false }, false)
        .unwrap();
    assert!(store.context().is_empty());
    assert_eq!(
        store.execute(MemoryRequest::List, true).unwrap_err(),
        "memory_disabled"
    );
    assert_eq!(
        store
            .execute(MemoryRequest::SetEnabled { enabled: true }, true)
            .unwrap_err(),
        "memory_user_action_required"
    );
    other
        .execute(MemoryRequest::SetEnabled { enabled: true }, false)
        .unwrap();
    assert!(!store.context().is_empty());
}
#[test]
fn invalid_files_do_not_break_startup_or_search() {
    let (_tmp, store) = fixture();
    save(&store, "good.md", "valid");
    fs::write(store.directory.join("broken.md"), [255]).unwrap();
    assert!(!store.context().is_empty());
    assert_eq!(store.view().unwrap().notices.len(), 1);
    assert_eq!(
        store
            .execute(
                MemoryRequest::Search {
                    query: "valid".into(),
                    offset: 0
                },
                true
            )
            .unwrap()["matches"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fs::remove_dir_all(&store.directory).unwrap();
    assert!(!store.context().is_empty());
}
#[test]
fn large_index_keeps_topics_and_useful_budget() {
    let (_tmp, store) = fixture();
    save(&store, "detail.md", "Retain me");
    save(
        &store,
        "MEMORY.md",
        &(0..250)
            .map(|i| format!("line {i}: {}\n", "x".repeat(90)))
            .collect::<String>(),
    );
    let context = store.context();
    assert!(context.contains("line 199"));
    assert!(!context.contains("line 200"));
    assert!(context.contains("Nothing was deleted"));
    assert!(store.view().unwrap().index_needs_cleanup);
    assert!(store.directory.join("detail.md").exists());
}
#[test]
fn traversal_and_symlinks_rejected() {
    let (_tmp, store) = fixture();
    assert!(
        store
            .execute(
                MemoryRequest::Read {
                    name: "../other.md".into(),
                    offset: 0
                },
                true
            )
            .is_err()
    );
    save(&store, "ok.md", "hello");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(_tmp.path().join("outside"), store.directory.join("bad.md"))
            .unwrap();
        assert!(
            store
                .execute(
                    MemoryRequest::Write {
                        name: "bad.md".into(),
                        content: "bad".into(),
                        version: None
                    },
                    true
                )
                .is_err()
        );
        fs::remove_dir_all(&store.directory).unwrap();
        std::os::unix::fs::symlink(&store.repository, &store.directory).unwrap();
        assert!(store.execute(MemoryRequest::List, true).is_err());
    }
}
#[test]
fn promotion_requires_preview_revision_and_never_agent() {
    let (_tmp, store) = fixture();
    save(&store, "lesson.md", "Run tests serially");
    fs::write(store.repository.join("AGENTS.md"), "Handwritten rules\n").unwrap();
    let preview = store
        .execute(
            MemoryRequest::PreviewPromote {
                name: "lesson.md".into(),
            },
            false,
        )
        .unwrap();
    assert_eq!(
        fs::read_to_string(store.repository.join("AGENTS.md")).unwrap(),
        "Handwritten rules\n"
    );
    assert_eq!(
        preview["content"],
        "Handwritten rules\n\n## Project experience: lesson.md\n\nRun tests serially\n"
    );
    let req = MemoryRequest::ConfirmPromote {
        name: "lesson.md".into(),
        version: preview["version"].as_str().unwrap().into(),
    };
    assert_eq!(
        store.execute(req.clone(), true).unwrap_err(),
        "memory_user_action_required"
    );
    store.execute(req, false).unwrap();
    assert_eq!(
        fs::read_to_string(store.repository.join("AGENTS.md")).unwrap(),
        preview["content"].as_str().unwrap()
    );
}
#[test]
fn production_registry_refreshes_external_changes_without_restart() {
    use crate::{RepositoryBinding, ToolExecutor, ToolRegistry};
    let (_tmp, store) = fixture();
    let root = LocalDataRoot::new(&store.base);
    let mut registry = ToolRegistry::new(RepositoryBinding::new(&store.repository).unwrap())
        .with_project_memory(&root);
    assert!(
        registry
            .specifications()
            .iter()
            .any(|t| t.name() == "project_memory")
    );
    let result = registry.execute(
        "project_memory",
        r##"{"op":"write","name":"tests.md","content":"# cargo test -- --test-threads=1"}"##,
    );
    assert!(!result.is_error(), "{}", result.content());
    registry.refresh_project_instructions().unwrap();
    assert!(
        registry
            .memory_context()
            .unwrap()
            .contains("--test-threads=1")
    );
    let external = MemoryStore::new(&root, &store.repository).unwrap();
    external
        .execute(MemoryRequest::SetEnabled { enabled: false }, false)
        .unwrap();
    assert!(
        registry
            .execute(
                "project_memory",
                r#"{"op":"write","name":"bad.md","content":"bad"}"#
            )
            .is_error()
    );
    registry.refresh_project_instructions().unwrap();
    assert!(registry.memory_context().is_none());
    external
        .execute(MemoryRequest::SetEnabled { enabled: true }, false)
        .unwrap();
    registry.refresh_project_instructions().unwrap();
    assert!(
        registry
            .memory_context()
            .unwrap()
            .contains("--test-threads=1")
    );
    assert_eq!(fs::read_dir(&store.repository).unwrap().count(), 0);
}
#[test]
fn promotion_rejects_changes_after_preview() {
    let (_tmp, store) = fixture();
    save(&store, "lesson.md", "good");
    let p = store
        .execute(
            MemoryRequest::PreviewPromote {
                name: "lesson.md".into(),
            },
            false,
        )
        .unwrap();
    fs::write(store.repository.join("AGENTS.md"), "user edit").unwrap();
    assert_eq!(
        store
            .execute(
                MemoryRequest::ConfirmPromote {
                    name: "lesson.md".into(),
                    version: p["version"].as_str().unwrap().into()
                },
                false
            )
            .unwrap_err(),
        "memory_version_conflict"
    );
    assert_eq!(
        fs::read_to_string(store.repository.join("AGENTS.md")).unwrap(),
        "user edit"
    );
    assert_eq!(fs::read_dir(&store.repository).unwrap().count(), 1);
}
#[test]
fn topic_read_pagination_preserves_unicode() {
    let (_tmp, store) = fixture();
    let text = "长期经验".repeat(20000);
    save(&store, "long.md", &text);
    let mut offset = 0;
    let mut actual = String::new();
    loop {
        let result = store
            .execute(
                MemoryRequest::Read {
                    name: "long.md".into(),
                    offset,
                },
                true,
            )
            .unwrap();
        actual.push_str(result["content"].as_str().unwrap());
        match result["nextOffset"].as_u64() {
            Some(next) => offset = next as usize,
            None => break,
        }
    }
    assert_eq!(actual, text);
}

#[test]
fn manually_oversized_index_still_loads_useful_prefix_without_touching_topics() {
    let (_tmp, store) = fixture();
    save(&store, "details.md", "keep complete details");
    fs::write(
        store.directory.join("MEMORY.md"),
        format!("IMPORTANT_COMMAND\n{}", "x".repeat(FILE_BYTES + 1)),
    )
    .unwrap();
    let context = store.context();
    assert!(context.contains("IMPORTANT_COMMAND"));
    assert!(context.contains("Nothing was deleted"));
    assert!(context.len() < INDEX_BYTES + 2048);
    assert!(store.view().unwrap().index_needs_cleanup);
    assert_eq!(
        fs::read_to_string(store.directory.join("details.md")).unwrap(),
        "keep complete details"
    );
}

#[test]
fn full_text_search_paginates_case_insensitively_without_dropping_topics() {
    let (_tmp, store) = fixture();
    save(&store, "lessons.md", &"Verified BUILD lesson\n".repeat(230));
    let first = store
        .execute(
            MemoryRequest::Search {
                query: "build".into(),
                offset: 0,
            },
            true,
        )
        .unwrap();
    assert_eq!(first["matches"].as_array().unwrap().len(), 100);
    let second = store
        .execute(
            MemoryRequest::Search {
                query: "build".into(),
                offset: first["nextOffset"].as_u64().unwrap() as usize,
            },
            true,
        )
        .unwrap();
    assert_eq!(second["matches"].as_array().unwrap().len(), 100);
    let third = store
        .execute(
            MemoryRequest::Search {
                query: "build".into(),
                offset: second["nextOffset"].as_u64().unwrap() as usize,
            },
            true,
        )
        .unwrap();
    assert_eq!(third["matches"].as_array().unwrap().len(), 31);
    assert!(third["nextOffset"].is_null());
}

#[test]
fn malformed_index_does_not_disguise_committed_topic_write_as_failure() {
    let (_tmp, store) = fixture();
    save(&store, "existing.md", "existing");
    fs::write(store.directory.join("MEMORY.md"), [255]).unwrap();
    let result = store
        .execute(
            MemoryRequest::Write {
                name: "new.md".into(),
                content: "new lesson".into(),
                version: None,
            },
            true,
        )
        .unwrap();
    assert_eq!(result["saved"], true);
    assert_eq!(result["indexWarning"], "memory_invalid_utf8");
    assert_eq!(
        fs::read_to_string(store.directory.join("new.md")).unwrap(),
        "new lesson"
    );
}

#[test]
fn deleted_file_is_a_distinct_version_and_stale_editor_cannot_resurrect_it() {
    let (_tmp, store) = fixture();
    let read = || {
        store
            .execute(
                MemoryRequest::Read {
                    name: "empty.md".into(),
                    offset: 0,
                },
                false,
            )
            .unwrap()
    };
    let missing = read();
    assert_eq!(missing["exists"], false);
    let write = |version: Option<String>| {
        store.execute(
            MemoryRequest::Write {
                name: "empty.md".into(),
                content: String::new(),
                version,
            },
            false,
        )
    };
    write(Some(missing["version"].as_str().unwrap().to_owned())).unwrap();
    let opened = read();
    assert_eq!(opened["exists"], true);
    assert_ne!(opened["version"], missing["version"]);
    assert_eq!(write(None).unwrap_err(), "memory_version_conflict");
    assert_eq!(
        write(Some(missing["version"].as_str().unwrap().to_owned())).unwrap_err(),
        "memory_version_conflict"
    );
    let stale = opened["version"].as_str().unwrap().to_owned();
    store
        .execute(
            MemoryRequest::Delete {
                name: "empty.md".into(),
                version: stale.clone(),
            },
            false,
        )
        .unwrap();
    assert_eq!(write(Some(stale)).unwrap_err(), "memory_version_conflict");
    assert!(!store.directory.join("empty.md").exists());
    assert_eq!(read()["version"], missing["version"]);
    write(None).unwrap();
    assert_eq!(read()["exists"], true);
}

#[test]
fn index_failure_after_update_and_delete_reports_actual_topic_state() {
    let (_tmp, store) = fixture();
    let saved = save(&store, "topic.md", "old content");
    std::fs::write(store.directory.join("MEMORY.md"), [255]).unwrap();
    let result = store
        .execute(
            MemoryRequest::Update {
                name: "topic.md".into(),
                old: "old".into(),
                new: "new".into(),
                version: saved["version"].as_str().unwrap().into(),
            },
            false,
        )
        .unwrap();
    assert_eq!(result["saved"], true);
    assert_eq!(result["indexWarning"], "memory_invalid_utf8");
    assert_eq!(
        std::fs::read_to_string(store.directory.join("topic.md")).unwrap(),
        "new content"
    );
    let result = store
        .execute(
            MemoryRequest::Delete {
                name: "topic.md".into(),
                version: result["version"].as_str().unwrap().into(),
            },
            false,
        )
        .unwrap();
    assert_eq!(result["deleted"], "topic.md");
    assert_eq!(result["indexWarning"], "memory_invalid_utf8");
    assert!(!store.directory.join("topic.md").exists());
}

#[test]
fn promotion_to_new_or_blank_agents_starts_with_heading() {
    for original in [None, Some(""), Some(" \r\n\t ")] {
        let (_tmp, store) = fixture();
        save(&store, "lesson.md", "Useful experience");
        let target = store.repository.join("AGENTS.md");
        if let Some(original) = original {
            fs::write(&target, original).unwrap();
        }
        let preview = store
            .execute(
                MemoryRequest::PreviewPromote {
                    name: "lesson.md".into(),
                },
                false,
            )
            .unwrap();
        assert_eq!(
            preview["content"],
            "## Project experience: lesson.md\n\nUseful experience\n"
        );
        store
            .execute(
                MemoryRequest::ConfirmPromote {
                    name: "lesson.md".into(),
                    version: preview["version"].as_str().unwrap().into(),
                },
                false,
            )
            .unwrap();
        assert_eq!(
            fs::read_to_string(target).unwrap(),
            preview["content"].as_str().unwrap()
        );
    }
}
