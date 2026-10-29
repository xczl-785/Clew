//! Host resolution tests, not a substitute for MXC's native enforcement tests.
#![cfg(windows)]

use codebase_agent::permissions::{PermissionError, PermissionSettings};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    junctions: Vec<PathBuf>,
}

impl Fixture {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("local/permission-boundaries")
            .join(format!(
                "{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        std::fs::create_dir_all(root.join("workspace")).unwrap();
        Self {
            root: std::fs::canonicalize(root).unwrap(),
            junctions: Vec::new(),
        }
    }

    fn workspace(&self) -> PathBuf {
        self.root.join("workspace")
    }

    fn junction(&mut self, name: &str, target: &Path) -> PathBuf {
        let link = self.workspace().join(name);
        let output = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&link)
            .arg(target)
            .output()
            .expect("test junction creation process");
        assert!(
            output.status.success(),
            "fixture junction creation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        self.junctions.push(link.clone());
        link
    }

    fn settings(&self) -> PermissionSettings {
        PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Remove only each junction itself before the owned fixture tree. Never
        // recursively remove through a link, even when its target is also owned.
        for link in &self.junctions {
            let _ = std::fs::remove_dir(link);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn case_variants_of_existing_paths_have_one_effective_deny() {
    let fixture = Fixture::new();
    let protected = fixture.workspace().join("ProtectedData");
    std::fs::create_dir(&protected).unwrap();
    let mut settings = fixture.settings();
    settings.readonly.push(protected.clone());
    settings
        .readwrite
        .push(fixture.workspace().join("PROTECTEDDATA"));
    settings
        .denied
        .push(fixture.workspace().join("protecteddata"));
    let snapshot = settings.resolve(&fixture.workspace(), &[]).unwrap();
    assert_eq!(snapshot.denied(), [protected]);
    assert_eq!(snapshot.readwrite(), [fixture.workspace()]);
    assert_eq!(snapshot.readonly(), [fixture.workspace().join(".codex")]);
}

#[test]
fn junction_and_missing_suffix_cannot_reopen_host_protection() {
    let mut fixture = Fixture::new();
    let protected = fixture.root.join("application-state");
    std::fs::create_dir(&protected).unwrap();
    let alias = fixture.junction("app-alias", &protected);
    let mut settings = fixture.settings();
    settings.readwrite.push(alias.join("not-created-yet"));
    assert_eq!(
        settings
            .resolve(&fixture.workspace(), &[protected])
            .unwrap_err(),
        PermissionError::ProtectedPathConflict
    );
}

#[test]
fn gitdir_junction_resolves_to_external_target_and_denied_cwd_stays_denied() {
    let mut fixture = Fixture::new();
    let gitdir = fixture.root.join("external-git");
    std::fs::create_dir(&gitdir).unwrap();
    fixture.junction("git-alias", &gitdir);
    std::fs::write(fixture.workspace().join(".git"), "gitdir: git-alias").unwrap();
    let snapshot = fixture
        .settings()
        .resolve(&fixture.workspace(), &[])
        .unwrap();
    assert!(snapshot.readonly().contains(&gitdir));
    let mut settings = fixture.settings();
    settings.denied.push(gitdir);
    let denied = settings.resolve(&fixture.workspace(), &[]).unwrap();
    assert_eq!(
        denied
            .resolve_cwd(Some(Path::new("git-alias")))
            .unwrap_err(),
        PermissionError::InvalidCwd
    );
}
