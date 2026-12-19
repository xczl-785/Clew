use clew_workspace::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "clew-workspace-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }
    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn root(f: &Fixture) -> &Path {
    &f.0
}

#[test]
fn browse_only_selected_workspace_and_regular_entries() {
    let f = Fixture::new();
    fs::create_dir(f.0.join(".git")).unwrap();
    fs::create_dir(f.0.join("src")).unwrap();
    fs::write(f.0.join("src/会话.rs"), "fn main() {}").unwrap();
    fs::write(f.0.join("README.md"), "# Readme").unwrap();
    assert_eq!(
        list_files(root(&f), "").unwrap().items,
        [
            FileEntry {
                path: "src".into(),
                kind: EntryKind::Directory
            },
            FileEntry {
                path: "README.md".into(),
                kind: EntryKind::File
            }
        ]
    );
    assert_eq!(
        list_files(root(&f), "src").unwrap().items[0].path,
        "src/会话.rs"
    );
    for invalid in ["../", "/etc", ".git", "src/../src", "C:/Windows", "src\\x"] {
        assert_eq!(
            list_files(root(&f), invalid).unwrap_err(),
            Error::Blocked,
            "{invalid}"
        );
    }
}

#[test]
fn git_review_shows_staged_unstaged_and_untracked_without_writes() {
    let f = Fixture::new();
    assert_eq!(review_files(root(&f)).unwrap().kind, ReviewKind::NotRepo);
    f.git(&["init", "-q"]);
    fs::write(f.0.join("old.txt"), "old\n").unwrap();
    f.git(&["add", "old.txt"]);
    assert!(
        review_patch(root(&f), "old.txt")
            .unwrap()
            .patch
            .contains("+old")
    );
    f.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "initial",
    ]);
    fs::write(f.0.join("old.txt"), "stage\n").unwrap();
    f.git(&["add", "old.txt"]);
    fs::write(f.0.join("old.txt"), "final\n").unwrap();
    fs::create_dir(f.0.join("new")).unwrap();
    fs::write(f.0.join("new/a.txt"), "untracked\n").unwrap();
    fs::write(f.0.join("new/b.bin"), [1, 0, 2]).unwrap();
    let index = fs::read(f.0.join(".git/index")).unwrap();
    let r = review_files(root(&f)).unwrap();
    assert_eq!(r.kind, ReviewKind::Git);
    assert!(
        r.files
            .iter()
            .any(|item| item.path == "old.txt" && item.staged && item.unstaged)
    );
    let patch = review_patch(root(&f), "old.txt").unwrap().patch;
    assert!(patch.contains("-old\n+final"));
    assert!(!patch.contains("+stage"));
    assert!(
        review_patch(root(&f), "new/a.txt")
            .unwrap()
            .patch
            .contains("--- /dev/null\n+++ b/new/a.txt\n@@ -0,0 +1,1 @@\n+untracked")
    );
    assert!(review_patch(root(&f), "new/b.bin").unwrap().binary);
    assert!(review_patch(root(&f), "new").is_err());
    assert_eq!(
        review_files(&f.0.join("new")).unwrap().kind,
        ReviewKind::NotRepo
    );
    assert_eq!(fs::read(f.0.join(".git/index")).unwrap(), index);
}

#[test]
#[cfg(unix)]
fn symlinks_and_configured_external_tools_are_not_followed() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let external = Fixture::new();
    fs::write(external.0.join("outside.txt"), "external secret").unwrap();
    symlink(&external.0, f.0.join("outside")).unwrap();
    assert_eq!(
        list_files(&f.0.join("outside"), "").unwrap_err(),
        Error::Blocked
    );
    assert!(list_files(root(&f), "").unwrap().items.is_empty());
    assert_eq!(list_files(root(&f), "outside").unwrap_err(), Error::Blocked);
    f.git(&["init", "-q"]);
    fs::write(f.0.join("data.txt"), "v1\n").unwrap();
    f.git(&["add", "data.txt"]);
    f.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "initial",
    ]);
    fs::write(
        f.0.join(".gitattributes"),
        "*.txt filter=outside diff=outside\n",
    )
    .unwrap();
    for key in [
        "filter.outside.clean",
        "diff.outside.command",
        "diff.outside.textconv",
        "core.fsmonitor",
    ] {
        f.git(&["config", key, "touch SHOULD-NOT-EXIST; cat"]);
    }
    fs::write(f.0.join("data.txt"), "v2\n").unwrap();
    assert!(
        review_patch(root(&f), "data.txt")
            .unwrap()
            .patch
            .contains("+v2")
    );
    assert!(!f.0.join("SHOULD-NOT-EXIST").exists());
    let patch = review_patch(root(&f), "outside").unwrap().patch;
    assert!(patch.contains("symbolic link"));
    assert!(!patch.contains("external secret"));
}

#[test]
fn directory_and_diff_limits_are_reported() {
    let f = Fixture::new();
    for n in 0..405 {
        fs::write(f.0.join(format!("file{n}.txt")), "").unwrap();
    }
    let list = list_files(root(&f), "").unwrap();
    assert!(list.limited);
    assert_eq!(list.items.len(), 400);
    assert!(list.items.windows(2).all(|pair| {
        let n = |path: &str| path[4..path.len() - 4].parse::<usize>().unwrap();
        n(&pair[0].path) < n(&pair[1].path)
    }));
    f.git(&["init", "-q"]);
    fs::write(f.0.join("big.txt"), "a".repeat(250 * 1024)).unwrap();
    let delta = review_patch(root(&f), "big.txt").unwrap();
    assert!(delta.truncated && !delta.binary);
    assert!(delta.patch.len() < 200 * 1024);
    assert!(delta.patch.starts_with("--- /dev/null\n+++ b/big.txt"));
}

#[test]
fn find_files_matches_unopened_nested_paths_with_electron_ranking() {
    let fixture = Fixture::new();
    for dir in ["src/nested", "node_modules/vendor"] {
        fs::create_dir_all(fixture.0.join(dir)).unwrap();
    }
    for name in [
        "report.md",
        "src/nested/report.md",
        "src/report-guide.md",
        "node_modules/vendor/report.md",
    ] {
        fs::write(fixture.0.join(name), "").unwrap();
    }
    let result = find_files(root(&fixture), "REPORT.md").unwrap();
    let paths: Vec<_> = result.items.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(paths, ["report.md", "src/nested/report.md"]);
    assert!(result.limited);
    assert_eq!(
        find_files(root(&fixture), "src\\nested").unwrap().items[0].path,
        "src/nested/report.md"
    );
}
