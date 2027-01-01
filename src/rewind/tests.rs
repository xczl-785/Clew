use super::*;
fn fixture(git: bool) -> (tempfile::TempDir, PathBuf, RewindStore) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    fs::create_dir(&root).unwrap();
    if git {
        assert!(
            Command::new("git")
                .arg("init")
                .arg(&root)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let path = temp.path().join("state/thread.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let store = RewindStore::new(&path, &root);
    (temp, root, store)
}
fn begin(s: &RewindStore, n: u64) -> TurnCheckpoint {
    TurnCheckpoint::begin(
        &s.dir.with_extension("jsonl"),
        &s.root,
        &s.dir.display().to_string(),
        "session",
        n,
    )
    .unwrap()
}
fn edit(s: &RewindStore, n: u64, path: &str, value: &str) {
    before_edit(
        &s.dir.display().to_string(),
        "session",
        n,
        &s.root.join(path),
    )
    .unwrap();
    fs::write(s.root.join(path), value).unwrap();
}
fn restore(s: &RewindStore, id: &str) {
    let p = s.preview(id).unwrap();
    s.restore(id, &p.token, false).unwrap();
}
#[test]
fn git_dirty_apply_and_shell_preserve_index_head_stash_and_ignored() {
    let (_t, r, s) = fixture(true);
    fs::write(r.join("U"), "user dirty").unwrap();
    fs::write(r.join("A"), "before\r\n").unwrap();
    fs::write(r.join(".gitignore"), "cache/\n").unwrap();
    fs::create_dir(r.join("cache")).unwrap();
    fs::write(r.join("cache/build"), "build").unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&r)
        .args(["add", "."])
        .output()
        .unwrap();
    let index = fs::read(r.join(".git/index")).unwrap();
    let head = fs::read(r.join(".git/HEAD")).unwrap();
    let turn = begin(&s, 1);
    edit(&s, 1, "A", "patch after");
    fs::write(r.join("B"), "shell generated").unwrap();
    turn.finish().unwrap();
    drop(turn);
    let points = s.list().unwrap();
    assert_eq!(points.len(), 1);
    let p = s.preview(&points[0].id).unwrap();
    assert_eq!(p.files.len(), 2);
    assert!(p.conflicts.is_empty());
    restore(&s, &points[0].id);
    assert_eq!(fs::read_to_string(r.join("A")).unwrap(), "before\r\n");
    assert!(!r.join("B").exists());
    assert_eq!(fs::read_to_string(r.join("U")).unwrap(), "user dirty");
    assert_eq!(fs::read(r.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(r.join(".git/HEAD")).unwrap(), head);
    assert_eq!(fs::read_to_string(r.join("cache/build")).unwrap(), "build");
    assert!(!r.join(".git/refs/stash").exists());
    let undo = s.list().unwrap()[0].id.clone();
    restore(&s, &undo);
    assert_eq!(fs::read_to_string(r.join("A")).unwrap(), "patch after");
    assert!(r.join("B").exists());
}
#[test]
fn plain_restart_conflicts_preview_and_undo() {
    let (_t, r, s) = fixture(false);
    fs::write(r.join("a"), "old").unwrap();
    let turn = begin(&s, 1);
    edit(&s, 1, "a", "new");
    edit(&s, 1, "b", "created");
    turn.finish().unwrap();
    drop(turn);
    let s = RewindStore::new(&s.dir.with_extension("jsonl"), &r);
    let id = s.list().unwrap()[0].id.clone();
    let old = s.preview(&id).unwrap();
    fs::write(r.join("a"), "manual").unwrap();
    assert!(s.restore(&id, &old.token, true).is_err());
    let p = s.preview(&id).unwrap();
    assert_eq!(p.conflicts, vec!["a"]);
    assert!(s.restore(&id, &p.token, false).is_err());
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "manual");
    let undo = s.restore(&id, &p.token, true).unwrap();
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "old");
    assert!(!r.join("b").exists());
    restore(&s, &undo);
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "manual");
}
#[test]
fn no_change_does_not_consume_retention_and_current_diff_tracks_shell() {
    let (_t, r, s) = fixture(true);
    let t = begin(&s, 1);
    assert!(
        current_diff(&s.dir.display().to_string(), "session", 1)
            .unwrap()
            .files
            .is_empty()
    );
    t.finish().unwrap();
    drop(t);
    assert!(s.list().unwrap().is_empty());
    let t = begin(&s, 2);
    fs::write(r.join("command"), "from shell").unwrap();
    assert_eq!(
        current_diff(&s.dir.display().to_string(), "session", 2)
            .unwrap()
            .files
            .len(),
        1
    );
    t.finish().unwrap();
    drop(t);
    assert_eq!(s.load().unwrap().retain, 100);
}
#[test]
fn retention_configurable_and_historical_restores_later_paths_only() {
    let (_t, r, s) = fixture(false);
    fs::write(r.join("a"), "0").unwrap();
    for n in 1..=3 {
        let t = begin(&s, n);
        edit(&s, n, "a", &n.to_string());
        if n == 3 {
            edit(&s, n, "b", "3");
        }
        t.finish().unwrap();
    }
    let points = s.list().unwrap();
    fs::write(r.join("untouched"), "mine").unwrap();
    restore(&s, &points[1].id);
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "1");
    assert!(!r.join("b").exists());
    assert_eq!(fs::read_to_string(r.join("untouched")).unwrap(), "mine");
    s.set_retention(1).unwrap();
    assert_eq!(s.list().unwrap().len(), 1);
    assert!(s.set_retention(0).is_err());
}
#[test]
fn git_attributes_do_not_normalize_checkpoint_bytes() {
    let (_t, r, s) = fixture(true);
    fs::write(r.join(".gitattributes"), "*.txt text eol=lf\n").unwrap();
    fs::write(r.join("crlf.txt"), b"exact\r\nbytes\r\n").unwrap();
    let t = begin(&s, 1);
    fs::write(r.join("crlf.txt"), "after\n").unwrap();
    t.finish().unwrap();
    drop(t);
    restore(&s, &s.list().unwrap()[0].id);
    assert_eq!(fs::read(r.join("crlf.txt")).unwrap(), b"exact\r\nbytes\r\n");
}
#[test]
fn manual_changes_between_turns_remain_conflicts_even_after_later_agent_edit() {
    let (_t, r, s) = fixture(false);
    fs::write(r.join("a"), "zero").unwrap();
    let t = begin(&s, 1);
    edit(&s, 1, "a", "one");
    t.finish().unwrap();
    drop(t);
    fs::write(r.join("a"), "manual between").unwrap();
    let t = begin(&s, 2);
    edit(&s, 2, "a", "two");
    t.finish().unwrap();
    drop(t);
    let id = s.list().unwrap()[1].id.clone();
    assert_eq!(s.preview(&id).unwrap().conflicts, vec!["a"]);
}

#[test]
fn git_subdirectory_binding_captures_only_bound_paths() {
    let (temp, repo, _) = fixture(true);
    let root = repo.join("pkg");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a"), "before").unwrap();
    fs::write(repo.join("outside"), "user").unwrap();
    let store = RewindStore::new(&temp.path().join("state/nested.jsonl"), &root);
    let t = begin(&store, 1);
    fs::write(root.join("a"), "after").unwrap();
    fs::write(root.join("b"), "shell").unwrap();
    fs::write(repo.join("outside"), "external").unwrap();
    let live = current_diff(&store.dir.display().to_string(), "session", 1).unwrap();
    assert_eq!(live.files.len(), 2);
    assert!(live.files.iter().all(|f| f.path == "a" || f.path == "b"));
    t.finish().unwrap();
    drop(t);
    restore(&store, &store.list().unwrap()[0].id);
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "before");
    assert!(!root.join("b").exists());
    assert_eq!(
        fs::read_to_string(repo.join("outside")).unwrap(),
        "external"
    );
}

#[test]
fn unified_diff_is_net_hunks_not_duplicate_full_files() {
    let (_t, r, s) = fixture(false);
    let before = (0..5000).map(|i| format!("line {i}\n")).collect::<String>();
    fs::write(r.join("large.txt"), &before).unwrap();
    let t = begin(&s, 1);
    edit(
        &s,
        1,
        "large.txt",
        &before.replace("line 2500\n", "changed (current)\n"),
    );
    let diff = current_diff(&s.dir.display().to_string(), "session", 1)
        .unwrap()
        .diff;
    assert!(diff.len() < 1000);
    assert!(diff.contains("@@"));
    assert!(diff.contains("+changed (current)"));
    assert!(!diff.contains("line 1\n"));
    t.finish().unwrap();
}
#[test]
fn interrupted_plain_turn_keeps_durable_preimages_and_requires_confirmation() {
    let (_t, r, s) = fixture(false);
    fs::write(r.join("a"), "before").unwrap();
    let t = begin(&s, 1);
    edit(&s, 1, "a", "interrupted");
    drop(t);
    let reopened = RewindStore::new(&s.dir.with_extension("jsonl"), &r);
    let points = reopened.list().unwrap();
    assert!(points[0].incomplete);
    let p = reopened.preview(&points[0].id).unwrap();
    assert_eq!(p.conflicts, vec!["a"]);
    assert!(reopened.restore(&p.id, &p.token, false).is_err());
    reopened.restore(&p.id, &p.token, true).unwrap();
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "before");
}
#[test]
fn historical_git_restore_uses_selected_full_baseline_and_flags_later_external_additions() {
    let (_t, r, s) = fixture(true);
    fs::write(r.join("a"), "a0").unwrap();
    let t = begin(&s, 1);
    fs::write(r.join("a"), "a1").unwrap();
    t.finish().unwrap();
    drop(t);
    fs::write(r.join("b"), "manual added between turns").unwrap();
    let t = begin(&s, 2);
    fs::write(r.join("b"), "agent changed later").unwrap();
    t.finish().unwrap();
    drop(t);
    let points = s.list().unwrap();
    let p = s.preview(&points[1].id).unwrap();
    assert!(p.conflicts.contains(&"b".into()));
    s.restore(&p.id, &p.token, true).unwrap();
    assert!(!r.join("b").exists());
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "a0");
}

#[test]
fn canonical_repository_and_state_paths_support_git_snapshots_and_restore() {
    let (temp, root, _) = fixture(true);
    // std canonicalize deliberately produces the Windows verbatim prefix, as
    // RepositoryBinding does in production. Keep it through filesystem access.
    let root = fs::canonicalize(root).unwrap();
    let state = fs::canonicalize(temp.path().join("state")).unwrap();
    let store = RewindStore::new(&state.join("thread.jsonl"), &root);
    fs::write(root.join("a.txt"), "before").unwrap();
    let turn = begin(&store, 1);
    fs::write(root.join("a.txt"), "after").unwrap();
    turn.finish().unwrap();
    drop(turn);
    assert!(store.load().unwrap().git);
    // Prefix spelling alone must not make an existing snapshot foreign.
    let normalized = RewindStore::new(&state.join("thread.jsonl"), dunce::simplified(&root));
    assert_eq!(normalized.list().unwrap().len(), 1);
    restore(&store, &store.list().unwrap()[0].id);
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "before");
}

#[test]
fn restore_notice_is_consumed_once_without_losing_protection_checkpoint() {
    let (_temp, root, store) = fixture(false);
    fs::write(root.join("a"), "before").unwrap();
    let turn = begin(&store, 1);
    edit(&store, 1, "a", "after");
    turn.finish().unwrap();
    drop(turn);
    restore(&store, &store.list().unwrap()[0].id);
    let protection = store.list().unwrap()[0].id.clone();
    let abandoned = begin(&store, 2);
    assert!(abandoned.notice.is_some());
    // A prepared task that never consumes the reminder must leave it for retry.
    drop(abandoned);
    let failed = begin(&store, 3);
    assert!(failed.notice.is_some());
    failed.finish().unwrap();
    drop(failed);
    let successful = begin(&store, 4);
    assert!(successful.notice.is_some());
    successful.finish().unwrap();
    successful.acknowledge_notice().unwrap();
    drop(successful);
    assert!(store.load().unwrap().last_restore.is_none());
    let next = begin(&store, 5);
    assert!(next.notice.is_none());
    next.finish().unwrap();
    drop(next);
    assert!(
        store
            .list()
            .unwrap()
            .iter()
            .any(|p| p.id == protection && p.protection)
    );
    restore(&store, &protection);
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "after");
    assert!(store.load().unwrap().last_restore.is_some());
}

#[test]
fn oversized_files_are_excluded_without_mistaking_them_for_deletions() {
    for git in [false, true] {
        let (_temp, root, store) = fixture(git);
        fs::write(root.join("small"), "before").unwrap();
        fs::write(root.join("growing"), "must not be restored over large file").unwrap();
        let large = fs::File::create(root.join("large")).unwrap();
        large.set_len(MAX_FILE_BYTES + 1).unwrap();
        drop(large);
        let turn = begin(&store, 1);
        edit(&store, 1, "small", "after");
        before_edit(
            &store.dir.display().to_string(),
            "session",
            1,
            &root.join("growing"),
        )
        .unwrap();
        fs::File::create(root.join("growing"))
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        turn.finish().unwrap();
        drop(turn);
        let id = store.list().unwrap()[0].id.clone();
        let preview = store.preview(&id).unwrap();
        assert_eq!(preview.files.len(), 1);
        assert_eq!(preview.files[0].path, "small");
        store.restore(&id, &preview.token, false).unwrap();
        assert_eq!(fs::read_to_string(root.join("small")).unwrap(), "before");
        assert_eq!(
            fs::metadata(root.join("growing")).unwrap().len(),
            MAX_FILE_BYTES + 1
        );
        assert_eq!(
            fs::metadata(root.join("large")).unwrap().len(),
            MAX_FILE_BYTES + 1
        );
    }
}

#[test]
fn large_current_file_cannot_be_overwritten_without_a_protection_image() {
    let (_temp, root, store) = fixture(false);
    fs::write(root.join("a"), "before").unwrap();
    let turn = begin(&store, 1);
    edit(&store, 1, "a", "after");
    turn.finish().unwrap();
    drop(turn);
    let id = store.list().unwrap()[0].id.clone();
    let preview = store.preview(&id).unwrap();
    fs::File::create(root.join("a"))
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    let error = store.restore(&id, &preview.token, true).unwrap_err();
    assert_eq!(service::error_code(&error), "rewind_file_too_large");
    assert_eq!(
        fs::metadata(root.join("a")).unwrap().len(),
        MAX_FILE_BYTES + 1
    );
}

#[test]
fn malformed_pending_checkpoint_is_preserved_outside_the_active_slot() {
    let (_temp, _root, store) = fixture(false);
    fs::create_dir_all(&store.dir).unwrap();
    fs::write(store.dir.join("pending.json"), b"{broken\n").unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(!store.dir.join("pending.json").exists());
    let quarantined: Vec<_> = fs::read_dir(&store.dir)
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("pending-corrupt-")
        })
        .collect();
    assert_eq!(quarantined.len(), 1);
    assert_eq!(fs::read(quarantined[0].path()).unwrap(), b"{broken\n");
    let turn = begin(&store, 1);
    turn.finish().unwrap();
}

#[test]
fn git_process_timeout_is_bounded_and_classified() {
    let mut command = Command::new("git");
    // A Git alias gives a deterministic sleeping child without changing global config.
    command.args(["-c", "alias.clew-timeout=!sleep 3", "clew-timeout"]);
    let start = Instant::now();
    let error = command_output(&mut command, None, Duration::from_millis(30)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert_eq!(service::error_code(&error), "rewind_git_timeout");
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn large_text_diff_is_bounded_without_losing_restore_bytes() {
    let (_temp, root, store) = fixture(false);
    let original = "original\n".repeat(MAX_DIFF_INPUT / 8);
    fs::write(root.join("large-text"), &original).unwrap();
    let turn = begin(&store, 1);
    edit(&store, 1, "large-text", &"new\n".repeat(MAX_DIFF_INPUT / 3));
    turn.finish().unwrap();
    drop(turn);
    let id = store.list().unwrap()[0].id.clone();
    let preview = store.preview(&id).unwrap();
    assert!(preview.diff.len() <= MAX_DIFF_BYTES + 100);
    assert!(preview.diff.contains("large text"));
    store.restore(&id, &preview.token, false).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("large-text")).unwrap(),
        original
    );
}

#[test]
fn unchanged_turn_does_not_scan_and_remove_objects() {
    let (_temp, _root, store) = fixture(true);
    let turn = begin(&store, 1);
    let orphan = store.dir.join("objects/ab/orphan");
    fs::create_dir_all(orphan.parent().unwrap()).unwrap();
    fs::write(&orphan, b"gc sentinel").unwrap();
    turn.finish().unwrap();
    assert!(orphan.exists());
    drop(turn);
    store.set_retention(1).unwrap();
    assert!(!orphan.exists());
}

#[cfg(windows)]
#[test]
fn windows_directory_symlink_restore_uses_directory_kind_or_preserves_original() {
    let (_temp, root, store) = fixture(false);
    fs::create_dir(root.join("target")).unwrap();
    let target = root.join("link");
    fs::write(&target, "original").unwrap();
    let bytes = b"target";
    fs::create_dir_all(store.dir.join("blobs")).unwrap();
    let key = hash(bytes);
    fs::write(store.dir.join("blobs").join(&key), bytes).unwrap();
    let image = Image {
        blob: format!("raw:{key}"),
        mode: 0o120000,
        directory_link: true,
    };
    match store.write_image(Path::new("link"), Some(&image)) {
        Ok(()) => {
            assert!(target.is_dir());
            assert!(
                fs::symlink_metadata(&target)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }
        Err(e) => {
            assert_eq!(service::error_code(&e), "rewind_symlink_privilege_required");
            assert_eq!(fs::read_to_string(&target).unwrap(), "original");
        }
    }
}

#[test]
fn prepared_restore_rechecks_intervening_workspace_changes_without_replanning() {
    let (_temp, root, store) = fixture(false);
    fs::write(root.join("a"), "before").unwrap();
    let turn = begin(&store, 1);
    edit(&store, 1, "a", "after");
    turn.finish().unwrap();
    drop(turn);
    let id = store.list().unwrap()[0].id.clone();
    let preview = store.preview(&id).unwrap();
    let prepared = store.prepare_restore(&id, &preview.token, false).unwrap();
    fs::write(root.join("a"), "user change while fork was materialized").unwrap();
    let error = store.restore_prepared(prepared).unwrap_err();
    assert_eq!(service::error_code(&error), "rewind_preview_changed");
    assert_eq!(
        fs::read_to_string(root.join("a")).unwrap(),
        "user change while fork was materialized"
    );
    assert!(!store.list().unwrap().iter().any(|point| point.protection));
}

#[test]
fn aggregate_diff_budget_preserves_full_file_list_and_utf8() {
    let (_temp, _root, store) = fixture(false);
    let turn = begin(&store, 1);
    for n in 0..6 {
        edit(
            &store,
            1,
            &format!("file-{n}"),
            &"中文 line\n".repeat(25_000),
        );
    }
    turn.finish().unwrap();
    drop(turn);
    let id = store.list().unwrap()[0].id.clone();
    let preview = store.preview(&id).unwrap();
    assert_eq!(preview.files.len(), 6);
    assert!(preview.diff.len() <= MAX_DIFF_BYTES + 100);
    assert!(
        preview
            .diff
            .ends_with("[Diff preview truncated; file list and restore data are complete]\n")
    );
}

#[cfg(unix)]
#[test]
fn directory_symlink_is_snapshotted_as_link_not_traversed_or_skipped() {
    let (_temp, root, store) = fixture(true);
    fs::create_dir(root.join("first-target")).unwrap();
    fs::create_dir(root.join("second-target")).unwrap();
    std::os::unix::fs::symlink("first-target", root.join("link")).unwrap();
    let turn = begin(&store, 1);
    fs::remove_file(root.join("link")).unwrap();
    std::os::unix::fs::symlink("second-target", root.join("link")).unwrap();
    turn.finish().unwrap();
    drop(turn);
    let id = store.list().unwrap()[0].id.clone();
    let preview = store.preview(&id).unwrap();
    assert_eq!(preview.files.len(), 1);
    assert_eq!(preview.files[0].path, "link");
    store.restore(&id, &preview.token, false).unwrap();
    assert_eq!(
        fs::read_link(root.join("link")).unwrap(),
        PathBuf::from("first-target")
    );
    assert!(root.join("first-target").is_dir() && root.join("second-target").is_dir());
}
