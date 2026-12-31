use super::*;
struct Fixture {
    _root: tempfile::TempDir,
    repo: PathBuf,
    data: LocalDataRoot,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init"]).unwrap();
        git(&repo, &["config", "user.name", "Test"]).unwrap();
        git(&repo, &["config", "user.email", "test@localhost"]).unwrap();
        git(&repo, &["config", "core.autocrlf", "false"]).unwrap();
        fs::write(repo.join("a.txt"), "first\nsecond\nthird\n").unwrap();
        fs::write(repo.join("u.txt"), "original\n").unwrap();
        fs::write(repo.join(".gitignore"), "cache/\n").unwrap();
        git(&repo, &["add", "."]).unwrap();
        git(&repo, &["commit", "-m", "fixture"]).unwrap();
        let data = LocalDataRoot::new(root.path().join("state"));
        Self {
            _root: root,
            repo,
            data,
        }
    }
    fn create(&self) -> ManagedWorktree {
        ManagedWorktree::create(&self.data, &self.repo, "child-1").unwrap()
    }
}
#[test]
fn dirty_inheritance_merge_preserves_index_head_and_stash() {
    let f = Fixture::new();
    fs::write(f.repo.join("u.txt"), "user staged\n").unwrap();
    git(&f.repo, &["add", "u.txt"]).unwrap();
    fs::write(f.repo.join("u.txt"), "user unstaged\n").unwrap();
    fs::write(f.repo.join("新文件.txt"), "未追踪\n").unwrap();
    let head = git(&f.repo, &["rev-parse", "HEAD"]).unwrap();
    let index = fs::read(f.repo.join(".git/index")).unwrap();
    let mut w = f.create();
    assert_eq!(fs::read(w.path.join("u.txt")).unwrap(), b"user unstaged\n");
    assert_eq!(
        fs::read(w.path.join("新文件.txt")).unwrap(),
        "未追踪\n".as_bytes()
    );
    fs::write(w.path.join("a.txt"), "agent\n").unwrap();
    let result = w.merge(&f.repo).unwrap();
    assert!(result.merged && result.cleaned);
    assert_eq!(fs::read(f.repo.join("u.txt")).unwrap(), b"user unstaged\n");
    assert_eq!(fs::read(f.repo.join("a.txt")).unwrap(), b"agent\n");
    assert_eq!(fs::read(f.repo.join(".git/index")).unwrap(), index);
    assert_eq!(git(&f.repo, &["rev-parse", "HEAD"]).unwrap(), head);
    assert!(git(&f.repo, &["stash", "list"]).unwrap().is_empty());
}
#[test]
fn two_children_conflict_keeps_target_and_source_exact() {
    let f = Fixture::new();
    let mut a = f.create();
    let mut b = f.create();
    fs::write(a.path.join("a.txt"), "one\n").unwrap();
    fs::write(b.path.join("a.txt"), "two\n").unwrap();
    assert!(a.merge(&f.repo).unwrap().merged);
    let before = git(&f.repo, &["diff", "--binary"]).unwrap();
    let result = b.merge(&f.repo).unwrap();
    assert!(!result.merged);
    assert_eq!(result.conflicts, vec!["a.txt"]);
    assert_eq!(git(&f.repo, &["diff", "--binary"]).unwrap(), before);
    assert_eq!(fs::read(b.path.join("a.txt")).unwrap(), b"two\n");
}
#[test]
fn separate_files_and_same_file_nonoverlap_merge() {
    let f = Fixture::new();
    let mut a = f.create();
    let mut b = f.create();
    fs::write(a.path.join("a.txt"), "one\nsecond\nthird\n").unwrap();
    fs::write(b.path.join("u.txt"), "two\n").unwrap();
    assert!(a.merge(&f.repo).unwrap().merged);
    assert!(b.merge(&f.repo).unwrap().merged);
    assert_eq!(fs::read(f.repo.join("u.txt")).unwrap(), b"two\n");
}
#[test]
fn no_change_cleanup_and_followup_recreation() {
    let f = Fixture::new();
    let mut w = f.create();
    let path = w.path.clone();
    assert_eq!(w.finish().unwrap().worktree.state, "cleaned");
    assert!(!path.exists());
    w.ensure_checkout().unwrap();
    assert!(path.join("a.txt").exists());
    assert!(w.cleanup().unwrap());
}
#[test]
fn cleanup_preserves_edits_commits_and_ignored_files() {
    let f = Fixture::new();
    let mut w = f.create();
    fs::write(w.path.join("new.txt"), "work").unwrap();
    assert!(w.cleanup().is_err());
    fs::remove_file(w.path.join("new.txt")).unwrap();
    fs::create_dir(w.path.join("cache")).unwrap();
    fs::write(w.path.join("cache/only-copy"), "precious").unwrap();
    assert!(w.cleanup().is_err());
    assert!(w.path.exists());
}
#[test]
fn rejects_non_git_and_never_lists_user_worktrees() {
    let f = Fixture::new();
    let plain = f._root.path().join("plain");
    fs::create_dir(&plain).unwrap();
    assert!(
        ManagedWorktree::create(&f.data, &plain, "x")
            .unwrap_err()
            .contains("Git repository")
    );
    let user = f._root.path().join("user-checkout");
    git(
        &f.repo,
        &["worktree", "add", "-b", "user-work", user.to_str().unwrap()],
    )
    .unwrap();
    let mut w = f.create();
    assert_eq!(ManagedWorktree::list(&f.data, &f.repo).unwrap().len(), 1);
    w.cleanup().unwrap();
    assert!(user.exists());
    assert!(ManagedWorktree::for_path(&user).unwrap().is_none());
}
#[test]
fn binary_unicode_rename_delete_and_restart() {
    let f = Fixture::new();
    let w = f.create();
    fs::rename(w.path.join("a.txt"), w.path.join("移动.txt")).unwrap();
    fs::remove_file(w.path.join("u.txt")).unwrap();
    fs::write(w.path.join("image.bin"), [0, 255, 1, 2, 3]).unwrap();
    let mut reopened = ManagedWorktree::for_path(&w.path).unwrap().unwrap();
    assert_eq!(reopened.view().unwrap().files.len(), 4);
    assert!(reopened.merge(&f.repo).unwrap().merged);
    assert!(!f.repo.join("a.txt").exists());
    assert!(!f.repo.join("u.txt").exists());
    assert_eq!(
        fs::read(f.repo.join("image.bin")).unwrap(),
        [0, 255, 1, 2, 3]
    );
    assert!(f.repo.join("移动.txt").exists());
}

#[test]
fn normal_build_caches_auto_clean_other_ignored_content_requires_choice() {
    let f = Fixture::new();
    fs::write(
        f.repo.join(".gitignore"),
        "target/\nnode_modules/\ncache/\n",
    )
    .unwrap();
    let mut w = f.create();
    for path in ["target/debug", "desktop/node_modules/pkg"] {
        fs::create_dir_all(w.path.join(path)).unwrap();
        fs::write(w.path.join(path).join("generated"), "cache").unwrap();
    }
    assert!(w.finish().unwrap().worktree.state == "cleaned");
    assert!(!w.path.exists());
    let mut w = f.create();
    fs::create_dir_all(w.path.join("cache")).unwrap();
    fs::write(w.path.join("cache/only-copy"), "output").unwrap();
    assert!(w.cleanup().is_err());
    assert!(w.cleanup_with_ignored(true).unwrap());
}
#[test]
fn active_lease_blocks_destructive_operations_and_releases_after_turn() {
    let f = Fixture::new();
    let mut w = f.create();
    let lease = w.lease().unwrap();
    assert!(w.cleanup().unwrap_err().contains("busy"));
    assert!(w.merge(&f.repo).unwrap_err().contains("busy"));
    drop(lease);
    assert!(w.cleanup().unwrap());
}
#[test]
fn monorepo_subdirectory_preserves_binding_and_never_merges_siblings() {
    let f = Fixture::new();
    let sub = f.repo.join("packages/client");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("a"), "initial").unwrap();
    let mut w = ManagedWorktree::create(&f.data, &sub, "child").unwrap();
    assert_eq!(w.path, w.checkout_path.join("packages/client"));
    assert_eq!(ManagedWorktree::list(&f.data, &sub).unwrap().len(), 1);
    let child = crate::RepositoryBinding::new(&w.path).unwrap();
    let parent = crate::RepositoryBinding::new(&sub).unwrap();
    assert!(binding_belongs_to(&child, &parent, "child"));
    fs::write(w.path.join("a"), "changed").unwrap();
    assert!(w.merge(&sub).unwrap().merged);
    assert_eq!(fs::read(sub.join("a")).unwrap(), b"changed");
    assert!(crate::RepositoryBinding::for_history(&w.path).is_ok());
    w.ensure_checkout().unwrap();
    fs::write(w.checkout_path.join("u.txt"), "escaped").unwrap();
    assert!(w.merge(&sub).unwrap_err().contains("outside"));
    assert_eq!(fs::read(f.repo.join("u.txt")).unwrap(), b"original\n");
}
#[test]
fn inherited_default_permissions_move_only_workspace_and_full_access_remains_explicit() {
    let f = Fixture::new();
    let w = f.create();
    let permissions = crate::permissions::PermissionSettings::default()
        .resolve(&f.repo, &[])
        .unwrap();
    let isolated = permissions.for_isolated_worktree(&w.path).unwrap();
    assert_eq!(dunce::simplified(isolated.workspace()), w.path);
    assert!(isolated.can_write_declared(&w.path.join("a.txt")));
    assert!(!isolated.can_write_declared(&f.repo.join("a.txt")));
    let full = crate::permissions::EffectivePermissions::unrestricted(f.repo.clone())
        .for_isolated_worktree(&w.path)
        .unwrap();
    assert!(full.is_unrestricted());
    assert_eq!(dunce::simplified(full.workspace()), w.path);
}
#[test]
fn abnormal_missing_checkout_cleanup_removes_only_its_git_registration() {
    let f = Fixture::new();
    let mut w = f.create();
    let other = f.create();
    fs::remove_dir_all(&w.checkout_path).unwrap();
    assert!(w.cleanup().unwrap());
    assert!(!w.is_registered().unwrap());
    assert!(other.is_registered().unwrap());
    assert!(other.path.exists());
}
#[tokio::test]
async fn retained_background_command_blocks_cleanup_but_not_result_collection_turn() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let f = Fixture::new();
    let mut w = f.create();
    let done = Arc::new(AtomicBool::new(false));
    let status = done.clone();
    let execution = w
        .execution_lease(Some(Arc::new(move || status.load(Ordering::SeqCst))))
        .unwrap();
    drop(execution);
    assert!(w.cleanup().is_err());
    let continuation = w.execution_lease(None).unwrap();
    drop(continuation);
    done.store(true, Ordering::SeqCst);
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if let Ok(lease) = w.lease() {
                drop(lease);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(w.cleanup().unwrap());
}

#[test]
fn same_file_nonoverlapping_changes_merge_without_staging_target() {
    let f = Fixture::new();
    let original = (0..20).map(|i| format!("line {i}\n")).collect::<String>();
    fs::write(f.repo.join("a.txt"), &original).unwrap();
    let mut a = f.create();
    let mut b = f.create();
    fs::write(
        a.path.join("a.txt"),
        original.replace("line 1\n", "first agent\n"),
    )
    .unwrap();
    fs::write(
        b.path.join("a.txt"),
        original.replace("line 18\n", "second agent\n"),
    )
    .unwrap();
    let index = fs::read(f.repo.join(".git/index")).unwrap();
    assert!(a.merge(&f.repo).unwrap().merged);
    assert!(b.merge(&f.repo).unwrap().merged);
    let result = fs::read_to_string(f.repo.join("a.txt")).unwrap();
    assert!(result.contains("first agent\n") && result.contains("second agent\n"));
    assert_eq!(fs::read(f.repo.join(".git/index")).unwrap(), index);
}

#[tokio::test]
async fn worktree_task_lease_covers_rewind_and_durable_terminal() {
    use crate::{
        Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, RunObservation,
        RunObserver, SessionIdentity, TraceEvent,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct Edit(PathBuf);
    impl Model for Edit {
        async fn sample(
            &mut self,
            _: ModelRequest,
        ) -> std::result::Result<ModelResponse, ModelError> {
            fs::write(self.0.join("a.txt"), "isolated change\n").unwrap();
            Ok(ModelResponse::final_text("done"))
        }
    }
    struct Check {
        worktree: ManagedWorktree,
        thread_path: PathBuf,
        checked: Arc<AtomicUsize>,
    }
    impl RunObserver for Check {
        fn observe(
            &mut self,
            event: &RunObservation,
        ) -> std::result::Result<(), crate::ObservationDeliveryError> {
            if let RunObservation::Trace(record) = event {
                match record.event() {
                    TraceEvent::TurnStarted { .. } | TraceEvent::TurnCompleted => {
                        assert!(self.worktree.path.exists());
                        assert!(
                            self.worktree.lease().is_err(),
                            "cleanup must not race either Rewind boundary"
                        );
                        if matches!(record.event(), TraceEvent::TurnCompleted) {
                            let snapshots = crate::rewind::RewindStore::new(
                                &self.thread_path,
                                &self.worktree.path,
                            )
                            .list()
                            .unwrap();
                            assert_eq!(
                                snapshots.len(),
                                1,
                                "after-image is durable before terminal publication"
                            );
                        }
                        self.checked.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => {}
                }
            }
            Ok(())
        }
    }
    let f = Fixture::new();
    let mut w = f.create();
    let binding = crate::RepositoryBinding::new(&w.path).unwrap();
    let thread_path = f._root.path().join("state/lease.jsonl");
    fs::create_dir_all(thread_path.parent().unwrap()).unwrap();
    let id = SessionIdentity::new("worktree-rewind", "lease-test").unwrap();
    let store =
        crate::JsonlThreadStore::create(&thread_path, id.thread_id().as_str(), &binding).unwrap();
    let checked = Arc::new(AtomicUsize::new(0));
    let mut agent = Agent::with_tool_executor(
        Edit(w.path.clone()),
        crate::ToolRegistry::new(binding),
        AgentLimits::new(1, 100000).unwrap(),
        id,
    )
    .with_thread_store(store)
    .unwrap()
    .with_run_observer(Check {
        worktree: w.clone(),
        thread_path,
        checked: checked.clone(),
    });
    assert!(w.cleanup().unwrap());
    assert!(!w.path.exists());
    agent.run_turn("edit isolated checkout").await.unwrap();
    assert_eq!(checked.load(Ordering::SeqCst), 2);
    assert!(
        w.lease().is_ok(),
        "normal terminal releases the existing lease"
    );
    assert_eq!(
        fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "first\nsecond\nthird\n"
    );
}

#[test]
fn canonical_bindings_and_legacy_record_paths_keep_exact_ownership() {
    let f = Fixture::new();
    let source = fs::canonicalize(&f.repo).unwrap();
    let parent = crate::RepositoryBinding::new(&source).unwrap();
    let mut w = ManagedWorktree::create(&f.data, parent.root(), "child").unwrap();
    let child = crate::RepositoryBinding::new(&w.path).unwrap();
    let path = fs::canonicalize(&w.path).unwrap();
    assert_eq!(ManagedWorktree::for_path(&path).unwrap().unwrap().id, w.id);
    assert_eq!(
        ManagedWorktree::list(&f.data, parent.root()).unwrap().len(),
        1
    );
    assert!(binding_belongs_to(&child, &parent, "child"));
    assert!(!binding_belongs_to(&child, &parent, "another-owner"));

    // Existing records may contain fs::canonicalize's verbatim Windows paths.
    let mut old = w.clone();
    old.source = fs::canonicalize(&old.source).unwrap();
    old.git_root = fs::canonicalize(&old.git_root).unwrap();
    old.checkout_path = fs::canonicalize(&old.checkout_path).unwrap();
    old.path = fs::canonicalize(&old.path).unwrap();
    old.save().unwrap();
    w = ManagedWorktree::for_path(child.root()).unwrap().unwrap();
    assert_eq!(w.source, dunce::simplified(parent.root()));
    fs::write(w.path.join("a.txt"), "canonical path edit\n").unwrap();
    assert!(w.merge(parent.root()).unwrap().merged);
    assert!(!w.path.exists());
    assert_eq!(ManagedWorktree::for_path(&path).unwrap().unwrap().id, w.id);
    w.ensure_checkout().unwrap();
    assert!(w.cleanup().unwrap());
    assert_eq!(
        fs::read(f.repo.join("a.txt")).unwrap(),
        b"canonical path edit\n"
    );
}

#[test]
fn normalized_lookup_still_rejects_tampered_marker_and_binding_scope() {
    let f = Fixture::new();
    let mut w = f.create();
    let path = fs::canonicalize(&w.path).unwrap();
    let valid = w.clone();
    w.branch = "not-clew-owned".into();
    w.save().unwrap();
    assert!(
        ManagedWorktree::for_path(&path)
            .unwrap_err()
            .contains("marker")
    );
    w = valid.clone();
    w.path = w.checkout_path.join("escaped-scope");
    w.save().unwrap();
    assert!(
        ManagedWorktree::for_path(&path)
            .unwrap_err()
            .contains("marker")
    );
    valid.save().unwrap();
    let mut w = ManagedWorktree::for_path(&path).unwrap().unwrap();
    let unrelated = f._root.path().join("other");
    fs::create_dir(&unrelated).unwrap();
    assert!(
        w.merge(&fs::canonicalize(&unrelated).unwrap())
            .unwrap_err()
            .contains("originating")
    );
    assert!(w.cleanup().unwrap());
}
