use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use codebase_agent::{RepositoryBinding, RepositoryError};

static NEXT_TEMP_DIRECTORY: AtomicU64 = AtomicU64::new(1);

struct TempRepository {
    base: PathBuf,
    root: PathBuf,
    outside: PathBuf,
}

impl TempRepository {
    fn new() -> Self {
        let unique = NEXT_TEMP_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!(
            "codebase-agent-repository-test-{}-{unique}",
            std::process::id()
        ));
        let root = base.join("repository");
        let outside = base.join("outside");
        fs::create_dir_all(&root).expect("test repository root should be created");
        fs::create_dir_all(&outside).expect("outside test directory should be created");
        Self {
            base,
            root,
            outside,
        }
    }
}

impl Drop for TempRepository {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.base).expect("temporary repository should be removable");
    }
}

#[test]
fn binding_requires_an_existing_directory_and_canonicalizes_it() {
    let repository = TempRepository::new();
    let binding = RepositoryBinding::new(&repository.root)
        .expect("an existing repository directory should bind");

    assert!(binding.root().is_absolute());
    assert_eq!(binding.root(), fs::canonicalize(&repository.root).unwrap());

    let missing = repository.base.join("missing");
    assert_eq!(
        RepositoryBinding::new(missing),
        Err(RepositoryError::RootNotFound)
    );

    let file = repository.base.join("not-a-directory.txt");
    fs::write(&file, "content").unwrap();
    assert_eq!(
        RepositoryBinding::new(file),
        Err(RepositoryError::RootNotDirectory)
    );
}

#[test]
fn resolves_only_existing_relative_paths_inside_the_repository() {
    let repository = TempRepository::new();
    let source_directory = repository.root.join("src");
    fs::create_dir(&source_directory).unwrap();
    let source_file = source_directory.join("main.rs");
    fs::write(&source_file, "fn main() {}\n").unwrap();
    let binding = RepositoryBinding::new(&repository.root).unwrap();

    let resolved = binding
        .resolve("src/./main.rs")
        .expect("an existing root-relative path should resolve");

    assert_eq!(resolved.relative_path(), Path::new("src/main.rs"));
    assert_eq!(
        resolved.canonical_path(),
        fs::canonicalize(source_file).unwrap()
    );
    assert_eq!(
        binding.resolve("src/missing.rs"),
        Err(RepositoryError::NotFound)
    );
}

#[test]
fn rejects_absolute_paths_and_parent_traversal_before_resolution() {
    let repository = TempRepository::new();
    let binding = RepositoryBinding::new(&repository.root).unwrap();

    assert_eq!(
        binding.resolve(&repository.outside),
        Err(RepositoryError::AbsolutePathNotAllowed)
    );
    assert_eq!(
        binding.resolve("src/../outside.txt"),
        Err(RepositoryError::ParentTraversalNotAllowed)
    );
}

#[test]
fn allows_internal_symlinks_and_rejects_external_symlinks() {
    let repository = TempRepository::new();
    let internal_target = repository.root.join("inside.txt");
    let external_target = repository.outside.join("secret.txt");
    fs::write(&internal_target, "inside").unwrap();
    fs::write(&external_target, "outside").unwrap();
    create_file_symlink(&internal_target, &repository.root.join("inside-link.txt"));
    create_file_symlink(&external_target, &repository.root.join("outside-link.txt"));
    let binding = RepositoryBinding::new(&repository.root).unwrap();

    let internal = binding
        .resolve("inside-link.txt")
        .expect("a symlink whose target remains inside the repository should resolve");
    assert_eq!(
        internal.canonical_path(),
        fs::canonicalize(internal_target).unwrap()
    );
    assert_eq!(
        binding.resolve("outside-link.txt"),
        Err(RepositoryError::PathEscapesRepository)
    );
}

#[cfg(unix)]
fn create_file_symlink(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).expect("symlink test requires symlink support");
}

#[cfg(windows)]
fn create_file_symlink(target: &Path, link: &Path) {
    std::os::windows::fs::symlink_file(target, link)
        .expect("symlink test requires Windows symlink permission");
}
