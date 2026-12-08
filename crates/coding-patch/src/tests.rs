use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct MemoryFileSystem {
    files: Mutex<BTreeMap<PathBuf, String>>,
    fail_write: Mutex<Option<PathBuf>>,
    fail_remove: Mutex<Option<PathBuf>>,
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
    fn get_metadata(&self, path: &Path, _: bool) -> io::Result<FileMetadata> {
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
fn later_conflict_retains_committed_prefix() {
    let root = root();
    let fs = MemoryFileSystem::default();
    fs.set(&root.join("b"), "different\n");
    let failure=apply_patch("*** Begin Patch\n*** Add File: a\n+saved\n*** Update File: b\n@@\n-missing\n+new\n*** End Patch", &root, &fs).unwrap_err();
    assert!(failure.delta().is_exact());
    assert_eq!(failure.delta().changes().len(), 1);
    assert_eq!(fs.text(&root.join("a")), "saved\n");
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
