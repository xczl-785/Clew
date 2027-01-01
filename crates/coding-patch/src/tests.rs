use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct MemoryFileSystem {
    files: Mutex<BTreeMap<PathBuf, String>>,
    fail_write: Mutex<Option<PathBuf>>,
    fail_remove: Mutex<Option<PathBuf>>,
    denied_remove: Mutex<Option<PathBuf>>,
    denied_write: Mutex<Option<PathBuf>>,
    directories: Mutex<Vec<PathBuf>>,
    case_insensitive: bool,
}
impl MemoryFileSystem {
    fn set(&self, path: &Path, text: &str) {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_path_buf(), text.to_owned());
    }
    fn text(&self, path: &Path) -> String {
        self.files.lock().unwrap()[path].clone()
    }
}
impl PatchFileSystem for MemoryFileSystem {
    fn read_file_text(&self, path: &Path, _: bool) -> io::Result<String> {
        self.files
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
    fn write_file(&self, path: &Path, bytes: Vec<u8>, _: bool) -> io::Result<()> {
        if self.fail_write.lock().unwrap().as_deref() == Some(path) {
            self.set(path, "partial");
            return Err(io::Error::from_raw_os_error(5));
        }
        self.set(path, &String::from_utf8(bytes).unwrap());
        Ok(())
    }
    fn create_directory(&self, _: &Path, _: bool, _: bool) -> io::Result<()> {
        Ok(())
    }
    fn preflight_remove(&self, path: &Path, _: bool) -> io::Result<()> {
        if self.denied_remove.lock().unwrap().as_deref() == Some(path) {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(())
        }
    }
    fn preflight_write(&self, path: &Path, _: &[u8], _: bool) -> io::Result<()> {
        if self.denied_write.lock().unwrap().as_deref() == Some(path) {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(())
        }
    }
    fn paths_same_file(&self, source: &Path, destination: &Path, _: bool) -> io::Result<bool> {
        Ok(source == destination
            || self.case_insensitive
                && source
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&destination.to_string_lossy()))
    }
    fn get_metadata(&self, path: &Path, _: bool) -> io::Result<FileMetadata> {
        if self.directories.lock().unwrap().contains(&path.to_owned()) {
            return Ok(FileMetadata {
                is_file: false,
                is_directory: true,
                is_symlink: false,
            });
        }

        if self.files.lock().unwrap().contains_key(path) {
            Ok(FileMetadata {
                is_file: true,
                is_directory: false,
                is_symlink: false,
            })
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }
    fn remove(&self, path: &Path, _: bool) -> io::Result<()> {
        if self.fail_remove.lock().unwrap().as_deref() == Some(path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.files
            .lock()
            .unwrap()
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}
fn root() -> PathBuf {
    std::env::temp_dir().join("coding-patch-memory")
}
fn update(name: &str, before: &str, after: &str) -> String {
    format!("*** Begin Patch\n*** Update File: {name}\n@@\n-{before}\n+{after}\n*** End Patch")
}
#[test]
fn multiple_files_and_existing_add_are_real_deltas() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "user\n");
    let delta = apply_patch(
        "*** Begin Patch\n*** Add File: a\n+new\n*** Add File: b\n+second\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap();
    assert!(delta.is_exact());
    assert_eq!(delta.changes().len(), 2);
    assert_eq!(fs.text(&root.join("a")), "new\n");
    assert!(
        matches!(&delta.changes()[0].change, AppliedPatchFileChange::Add { overwritten_content: Some(old), .. } if old == "user\n")
    );
}
#[test]
fn later_conflict_preflights_before_any_write() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("b"), "different\n");
    let failure=apply_patch("*** Begin Patch\n*** Add File: a\n+saved\n*** Update File: b\n@@\n-missing\n+new\n*** End Patch", &root, &fs).unwrap_err();
    assert!(failure.delta().is_exact());
    assert!(failure.delta().is_empty());
    assert!(fs.read_file_text(&root.join("a"), false).is_err());
    assert_eq!(fs.text(&root.join("b")), "different\n");
    assert!(matches!(
        failure.into_parts().0,
        ApplyPatchError::ComputeReplacements(_)
    ));
}
#[test]
fn failed_write_preserves_failure_code_and_invalidates_tracker() {
    let root = root();
    let fs = MemoryFileSystem::default();
    *fs.fail_write.lock().unwrap() = Some(root.join("b"));
    let failure = apply_patch(
        "*** Begin Patch\n*** Add File: a\n+saved\n*** Add File: b\n+new\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap_err();
    assert!(!failure.delta().is_exact());
    assert_eq!(failure.delta().changes().len(), 1);
    assert_eq!(fs.text(&root.join("b")), "partial");
    let (error, delta) = failure.into_parts();
    match error {
        ApplyPatchError::IoError(error) => assert_eq!(error.io_error().raw_os_error(), Some(5)),
        other => panic!("{other:?}"),
    }
    let mut tracker = TurnDiffTracker::new();
    tracker.track_delta("", &delta);
    assert!(!tracker.is_valid());
    assert!(tracker.get_unified_diff().is_none());
}
#[test]
fn cumulative_diff_cancels_restoration_and_keeps_environment_scope() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "old\n");
    let mut tracker = TurnDiffTracker::with_environment_display_roots([("".into(), root.clone())]);
    let first = apply_patch(&update("a", "old", "new"), &root, &fs).unwrap();
    tracker.track_delta("", &first);
    assert!(tracker.get_unified_diff().unwrap().contains("+new"));
    let second = apply_patch(&update("a", "new", "old"), &root, &fs).unwrap();
    tracker.track_delta("", &second);
    assert!(tracker.is_valid());
    assert!(tracker.get_unified_diff().is_none());
    let mut independent = TurnDiffTracker::new();
    independent.track_delta("child", &first);
    assert!(independent.get_unified_diff().is_some());
    assert!(tracker.get_unified_diff().is_none());
}
#[test]
fn whitespace_unicode_and_mixed_line_endings_keep_upstream_matching() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "context\r\n  old  \nkeep\r\n");
    apply_patch(
        "*** Begin Patch\n*** Update File: a\n@@\n context\n-old\n+new\n keep\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap();
    assert_eq!(fs.text(&root.join("a")), "context\r\nnew\r\nkeep\r\n");
    fs.set(&root.join("a"), "old\nold\n");
    apply_patch(&update("a", "old", "new"), &root, &fs).unwrap();
    assert_eq!(fs.text(&root.join("a")), "new\nold\n");
}
#[test]
fn move_failure_retains_destination_and_parser_recognizes_full_grammar() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "old\n");
    *fs.fail_remove.lock().unwrap() = Some(root.join("a"));
    let patch =
        "*** Begin Patch\n*** Update File: a\n*** Move to: b\n@@\n-old\n+new\n*** End Patch";
    assert!(matches!(
        &parse_patch(patch).unwrap().hunks[0],
        Hunk::UpdateFile {
            move_path: Some(_),
            ..
        }
    ));
    let failure = apply_patch(patch, &root, &fs).unwrap_err();
    assert!(failure.delta().is_exact());
    assert_eq!(failure.delta().changes().len(), 1);
    assert_eq!(fs.text(&root.join("a")), "old\n");
    assert_eq!(fs.text(&root.join("b")), "new\n");
}

#[test]
fn unicode_context_and_bom_preserve_source_bytes() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "\u{feff}header\r\nleft\u{2013}right\r\n");
    apply_patch(&update("a", "left-right", "new"), &root, &fs).unwrap();
    assert_eq!(fs.text(&root.join("a")), "\u{feff}header\r\nnew\r\n");
}
#[test]
fn identical_paths_in_different_environments_are_not_merged() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "old\n");
    let first = apply_patch(&update("a", "old", "new"), &root, &fs).unwrap();
    let second = apply_patch(&update("a", "new", "old"), &root, &fs).unwrap();
    let mut tracker = TurnDiffTracker::with_environment_display_roots([
        ("parent".into(), root.clone()),
        ("child".into(), root),
    ]);
    tracker.track_delta("parent", &first);
    tracker.track_delta("child", &first);
    tracker.track_delta("parent", &second);
    let diff = tracker.get_unified_diff().unwrap();
    assert!(diff.contains("child/a"));
    assert!(!diff.contains("parent/a"));
}

#[test]
fn external_edit_between_real_patch_deltas_invalidates_cumulative_diff() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "old\n");
    let mut tracker = TurnDiffTracker::new();
    let first = apply_patch(&update("a", "old", "new"), &root, &fs).unwrap();
    tracker.track_delta("", &first);
    fs.set(&root.join("a"), "new\nuser work\n");
    let second = apply_patch(&update("a", "new", "latest"), &root, &fs).unwrap();
    tracker.track_delta("", &second);
    assert_eq!(fs.text(&root.join("a")), "latest\nuser work\n");
    assert!(!tracker.is_valid());
    assert!(tracker.get_unified_diff().is_none());
}
#[test]
fn external_add_overwrite_or_delete_invalidates_cumulative_diff() {
    let root = root();
    for external_text in [Some("external\n"), None] {
        let fs = MemoryFileSystem::default();
        let mut tracker = TurnDiffTracker::new();
        let add = "*** Begin Patch\n*** Add File: a\n+first\n*** End Patch";
        tracker.track_delta("", &apply_patch(add, &root, &fs).unwrap());
        match external_text {
            Some(text) => fs.set(&root.join("a"), text),
            None => {
                fs.remove(&root.join("a"), false).unwrap();
            }
        }
        tracker.track_delta("", &apply_patch(add, &root, &fs).unwrap());
        assert!(!tracker.is_valid());
        assert!(tracker.get_unified_diff().is_none());
    }
}
#[test]
fn known_absence_survives_add_delete_and_detects_external_recreation() {
    let root = root();
    for external_recreation in [false, true] {
        let fs = MemoryFileSystem::default();
        let mut tracker = TurnDiffTracker::new();
        let add = "*** Begin Patch\n*** Add File: a\n+first\n*** End Patch";
        tracker.track_delta("", &apply_patch(add, &root, &fs).unwrap());
        let delete = "*** Begin Patch\n*** Delete File: a\n*** End Patch";
        tracker.track_delta("", &apply_patch(delete, &root, &fs).unwrap());
        assert!(tracker.is_valid());
        assert!(tracker.get_unified_diff().is_none());
        if external_recreation {
            fs.set(&root.join("a"), "external\n");
        }
        tracker.track_delta("", &apply_patch(add, &root, &fs).unwrap());
        assert_eq!(tracker.is_valid(), !external_recreation);
    }
}

#[test]
fn moving_over_an_externally_changed_known_destination_invalidates_diff() {
    let root = root();
    let fs = MemoryFileSystem::default();
    let mut tracker = TurnDiffTracker::new();
    let setup =
        "*** Begin Patch\n*** Add File: a\n+source\n*** Add File: b\n+destination\n*** End Patch";
    tracker.track_delta("", &apply_patch(setup, &root, &fs).unwrap());
    fs.set(&root.join("b"), "external\n");
    let moved =
        "*** Begin Patch\n*** Update File: a\n*** Move to: b\n@@\n-source\n+moved\n*** End Patch";
    let delta = apply_patch(moved, &root, &fs).unwrap();
    assert!(delta.is_exact());
    tracker.track_delta("", &delta);
    assert!(!tracker.is_valid());
    assert!(tracker.get_unified_diff().is_none());
}

#[test]
fn preflight_checks_all_destinations_and_source_delete_permission() {
    for deny_remove in [false, true] {
        let root = root();
        let fs = MemoryFileSystem::default();
        fs.set(&root.join("a"), "old\n");
        fs.set(&root.join("b"), "target\n");
        if deny_remove {
            *fs.denied_remove.lock().unwrap() = Some(root.join("a"));
        } else {
            *fs.denied_write.lock().unwrap() = Some(root.join("b"));
        }
        let failure = apply_patch("*** Begin Patch\n*** Add File: first\n+first\n*** Update File: a\n*** Move to: b\n*** End Patch", &root, &fs).unwrap_err();
        assert!(failure.delta().is_exact());
        assert!(failure.delta().is_empty());
        assert!(fs.read_file_text(&root.join("first"), false).is_err());
        assert_eq!(fs.text(&root.join("a")), "old\n");
        assert_eq!(fs.text(&root.join("b")), "target\n");
    }
}

#[test]
fn preflight_rejects_directory_sources_targets_and_staged_file_parents() {
    for tail in [
        "*** Update File: dir\n*** Move to: target",
        "*** Add File: dir\n+new",
        "*** Delete File: dir",
        "*** Add File: first/child\n+child",
    ] {
        let root = root();
        let fs = MemoryFileSystem::default();
        fs.directories.lock().unwrap().push(root.join("dir"));
        let failure = apply_patch(
            &format!("*** Begin Patch\n*** Add File: first\n+first\n{tail}\n*** End Patch"),
            &root,
            &fs,
        )
        .unwrap_err();
        assert!(failure.delta().is_empty());
        assert!(fs.files.lock().unwrap().is_empty());
    }
}

#[test]
fn preflight_overlay_preserves_ordered_add_update_move_delete_dependencies() {
    let root = root();
    let fs = MemoryFileSystem::default();
    let delta = apply_patch("*** Begin Patch\n*** Add File: a\n+old\n*** Update File: a\n@@\n-old\n+new\n*** Update File: a\n*** Move to: b\n*** Update File: b\n*** Move to: c\n*** Delete File: c\n*** End Patch", &root, &fs).unwrap();
    assert_eq!(delta.changes().len(), 5);
    assert!(fs.files.lock().unwrap().is_empty());
    let mut tracker = TurnDiffTracker::new();
    tracker.track_delta("", &delta);
    assert!(tracker.is_valid());
    assert!(tracker.get_unified_diff().is_none());
}

#[test]
fn self_move_and_case_only_alias_update_in_place_without_removal() {
    for destination in ["Foo.rs", "foo.rs"] {
        let root = root();
        let fs = MemoryFileSystem {
            case_insensitive: true,
            ..Default::default()
        };
        fs.set(&root.join("Foo.rs"), "old\n");
        *fs.fail_remove.lock().unwrap() = Some(root.join("Foo.rs"));
        let delta = apply_patch(&format!("*** Begin Patch\n*** Update File: Foo.rs\n*** Move to: {destination}\n@@\n-old\n+new\n*** End Patch"), &root, &fs).unwrap();
        assert_eq!(fs.files.lock().unwrap().len(), 1);
        assert_eq!(fs.text(&root.join("Foo.rs")), "new\n");
        assert_eq!(delta.changes()[0].path, root.join("Foo.rs"));
        assert!(matches!(
            &delta.changes()[0].change,
            AppliedPatchFileChange::Update {
                move_path: None,
                ..
            }
        ));
    }
}

#[test]
fn case_sensitive_files_are_moved_and_pure_move_preserves_bytes() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("Foo.rs"), "\u{feff}unterminated");
    apply_patch(
        "*** Begin Patch\n*** Update File: Foo.rs\n*** Move to: foo.rs\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap();
    assert!(fs.read_file_text(&root.join("Foo.rs"), false).is_err());
    assert_eq!(fs.text(&root.join("foo.rs")), "\u{feff}unterminated");
}

#[test]
fn anchor_only_insert_goes_after_anchor_not_eof() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "anchor\ntail\n");
    apply_patch(
        "*** Begin Patch\n*** Update File: a\n@@ anchor\n+inserted\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap();
    assert_eq!(fs.text(&root.join("a")), "anchor\ninserted\ntail\n");
}

#[test]
fn missing_single_blank_line_never_degenerates_into_empty_pattern() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "not blank\n");
    let failure = apply_patch(
        "*** Begin Patch\n*** Update File: a\n@@\n-\n+replacement\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap_err();
    assert!(failure.delta().is_empty());
    assert_eq!(fs.text(&root.join("a")), "not blank\n");
}

#[test]
fn bom_first_line_matches_and_bom_survives_replacement_and_empty_file() {
    for (before, after, expected) in [
        ("header", "new", "\u{feff}new\r\n"),
        ("header", "", "\u{feff}\r\n"),
    ] {
        let root = root();
        let fs = MemoryFileSystem::default();
        fs.set(&root.join("a"), "\u{feff}header\r\n");
        apply_patch(&update("a", before, after), &root, &fs).unwrap();
        assert_eq!(fs.text(&root.join("a")), expected);
    }
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "\u{feff}");
    apply_patch(
        "*** Begin Patch\n*** Update File: a\n@@\n+new\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap();
    assert_eq!(fs.text(&root.join("a")), "\u{feff}new\n");
}

#[test]
fn unified_ranges_and_blank_separators_are_not_text_anchors() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "one\ntwo\nthree\n");
    apply_patch("*** Begin Patch\n\n*** Update File: a\n@@ -1,1 +1,1 @@ section\n-one\n+ONE\n\n@@ -3 +3 @@\n-three\n+THREE\n\n*** Add File: b\n+added\n\n*** End Patch", &root, &fs).unwrap();
    assert_eq!(fs.text(&root.join("a")), "ONE\ntwo\nTHREE\n");
}

#[test]
fn case_only_alias_followed_by_update_uses_preflight_overlay() {
    let root = root();
    let fs = MemoryFileSystem {
        case_insensitive: true,
        ..Default::default()
    };
    fs.set(&root.join("Foo.rs"), "old\n");
    let delta = apply_patch("*** Begin Patch\n*** Update File: Foo.rs\n*** Move to: foo.rs\n@@\n-old\n+new\n*** Update File: foo.rs\n@@\n-new\n+latest\n*** End Patch", &root, &fs).unwrap();
    assert_eq!(fs.text(&root.join("Foo.rs")), "latest\n");
    assert_eq!(fs.files.lock().unwrap().len(), 1);
    assert!(
        delta
            .changes()
            .iter()
            .all(|change| change.path == root.join("Foo.rs"))
    );
}

#[test]
fn preflight_detects_implicit_directory_conflicts_in_both_orders() {
    let nested = "*** Add File: a/b.txt\n+nested";
    let file = "*** Add File: a\n+file";
    for operations in [
        format!("{nested}\n{file}"),
        format!("{file}\n{nested}"),
        format!("{nested}\n*** Delete File: a/b.txt\n{file}"),
    ] {
        let root = root();
        let fs = MemoryFileSystem::default();
        let failure = apply_patch(
            &format!("*** Begin Patch\n{operations}\n*** End Patch"),
            &root,
            &fs,
        )
        .unwrap_err();
        assert!(failure.delta().is_exact());
        assert!(failure.delta().is_empty());
        assert!(fs.files.lock().unwrap().is_empty());
    }
}

#[test]
fn repeated_ordinary_update_of_case_aliases_uses_one_overlay() {
    let root = root();
    let fs = MemoryFileSystem {
        case_insensitive: true,
        ..Default::default()
    };
    fs.set(&root.join("Foo.rs"), "old\n");
    let delta = apply_patch("*** Begin Patch\n*** Update File: Foo.rs\n@@\n-old\n+new\n*** Update File: foo.rs\n@@\n-new\n+latest\n*** End Patch", &root, &fs).unwrap();
    assert_eq!(fs.text(&root.join("Foo.rs")), "latest\n");
    assert_eq!(fs.files.lock().unwrap().len(), 1);
    assert!(
        delta
            .changes()
            .iter()
            .all(|change| change.path == root.join("Foo.rs"))
    );
}

#[test]
fn similarly_spelled_files_on_case_sensitive_filesystem_are_distinct() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("Foo.rs"), "old\n");
    fs.set(&root.join("foo.rs"), "other\n");
    apply_patch("*** Begin Patch\n*** Update File: Foo.rs\n@@\n-old\n+new\n*** Update File: foo.rs\n@@\n-other\n+latest\n*** End Patch", &root, &fs).unwrap();
    assert_eq!(fs.text(&root.join("Foo.rs")), "new\n");
    assert_eq!(fs.text(&root.join("foo.rs")), "latest\n");
}

#[test]
fn unified_range_context_free_insert_uses_exact_coordinate() {
    for (range, expected) in [
        ("-1,0 +2,1", "one\ninserted\ntwo\n"),
        ("-0,0 +1,1", "inserted\none\ntwo\n"),
        ("-2,0 +3,1", "one\ntwo\ninserted\n"),
    ] {
        let root = root();
        let fs = MemoryFileSystem::default();
        fs.set(&root.join("a"), "one\ntwo\n");
        apply_patch(
            &format!(
                "*** Begin Patch\n*** Update File: a\n@@ {range} @@\n+inserted\n*** End Patch"
            ),
            &root,
            &fs,
        )
        .unwrap();
        assert_eq!(fs.text(&root.join("a")), expected);
    }
}

#[test]
fn unified_range_matches_declared_position_and_invalid_range_fails_preflight() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("a"), "repeat\nrepeat\n");
    apply_patch(
        "*** Begin Patch\n*** Update File: a\n@@ -2 +2 @@\n-repeat\n+updated\n*** End Patch",
        &root,
        &fs,
    )
    .unwrap();
    assert_eq!(fs.text(&root.join("a")), "repeat\nupdated\n");
    for range in ["-3,0 +4,1", "-1,1 +1,2"] {
        let failure = apply_patch(&format!("*** Begin Patch\n*** Add File: b\n+first\n*** Update File: a\n@@ {range} @@\n+misplaced\n*** End Patch"), &root, &fs).unwrap_err();
        assert!(failure.delta().is_empty());
        assert!(fs.read_file_text(&root.join("b"), false).is_err());
    }
}
