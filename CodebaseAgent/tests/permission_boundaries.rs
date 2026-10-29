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
    for name in [".git", ".agents", ".codex", ".aws"] {
        assert!(
            snapshot
                .readonly()
                .contains(&fixture.workspace().join(name))
        );
    }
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

#[test]
fn read_access_checks_canonical_target_of_alias_and_missing_children() {
    let mut fixture = Fixture::new();
    let target = fixture.root.join("private");
    std::fs::create_dir(&target).unwrap();
    let alias = fixture.junction("alias", &target);
    let mut settings = fixture.settings();
    settings.denied.push(alias.clone());
    let snapshot = settings.resolve(&fixture.workspace(), &[]).unwrap();
    assert!(!snapshot.can_read(&target.join("not-created")));
    assert!(!snapshot.can_read(&std::fs::canonicalize(&alias).unwrap()));
    assert!(!snapshot.can_read(dunce::simplified(&target)));
    assert!(snapshot.can_read(&fixture.workspace().join(".git/config")));
}

#[test]
#[ignore = "native MXC probe requires MXC_TEST_HELPER and MXC_TEST_FIXTURE"]
fn native_literal_and_canonical_carveouts_share_existing_dto() {
    use restricted_execution_mxc::{
        execution::Execution,
        protocol::ExecutionFact,
        request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode},
    };
    use std::time::Duration;
    let mut fixture = Fixture::new();
    let target = fixture.workspace().join("target");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("data"), "original").unwrap();
    let alias = fixture.junction("alias", &target);
    let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
    let executable = PathBuf::from(std::env::var_os("MXC_TEST_FIXTURE").expect("MXC_TEST_FIXTURE"));
    for denied in [false, true] {
        let mut filesystem = FileSystemPolicy::default();
        filesystem
            .readwrite
            .push(fixture.workspace().to_str().unwrap().into());
        filesystem.readonly.extend([
            executable.parent().unwrap().to_str().unwrap().into(),
            std::env::var("SystemRoot").unwrap(),
        ]);
        let carveouts = if denied {
            &mut filesystem.denied
        } else {
            &mut filesystem.readonly
        };
        carveouts.extend([
            alias.to_str().unwrap().into(),
            target.to_str().unwrap().into(),
        ]);
        for path in [&alias, &target] {
            let request = ExecutionRequest {
                argv: vec![
                    executable.to_str().unwrap().into(),
                    if denied { "read" } else { "write" }.into(),
                    path.join("data").to_str().unwrap().into(),
                ],
                cwd: fixture.workspace().to_str().unwrap().into(),
                environment: Environment::Explicit(vec![format!(
                    "SystemRoot={}",
                    std::env::var("SystemRoot").unwrap()
                )]),
                filesystem: filesystem.clone(),
                network: NetworkMode::Deny,
            };
            let mut execution = Execution::start(&helper, &request, 1024).unwrap();
            let result = execution.observe(Duration::from_secs(10)).unwrap();
            if !result.resources_reclaimed {
                let _ = execution.cancel();
                let _ = execution.observe(Duration::from_secs(5));
            }
            assert!(result.resources_reclaimed, "{result:?}");
            assert_eq!(
                result.fact,
                ExecutionFact::RootExited(if denied { 18 } else { 17 }),
                "{result:?}"
            );
        }
    }
    assert_eq!(
        std::fs::read_to_string(target.join("data")).unwrap(),
        "original"
    );
}

#[test]
#[ignore = "native MXC probe requires MXC_TEST_HELPER"]
fn native_missing_readonly_creation_and_existing_object_protection() {
    // Characterize the accepted MXC behavior, also observed in the reference
    // Codex sandbox: missing readonly names do not prohibit first creation.
    use restricted_execution_mxc::{
        execution::Execution,
        protocol::ExecutionFact,
        request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode},
    };
    use std::time::Duration;
    let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
    let system_root = std::env::var("SystemRoot").unwrap();
    let shell = Path::new(&system_root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut failures = Vec::new();
    for name in [".git", ".agents", ".codex", ".aws", "explicit-deny"] {
        let operations: &[&str] = if name == "explicit-deny" {
            &["create-file-read"]
        } else {
            &[
                "create-directory",
                "create-file",
                "mkdir-write-child",
                "write-host-created",
                "write-host-file",
            ]
        };
        for &operation in operations {
            let fixture = Fixture::new();
            let path = fixture.workspace().join(name);
            let mut settings = fixture.settings();
            if name == "explicit-deny" {
                settings.denied.push(path.clone());
            }
            let permissions = settings.resolve(&fixture.workspace(), &[]).unwrap();
            let destination = if operation == "write-host-created" {
                std::fs::create_dir(&path).unwrap();
                std::fs::write(path.join("data"), "original").unwrap();
                path.join("data")
            } else if operation == "write-host-file" {
                std::fs::write(&path, "original").unwrap();
                path.clone()
            } else {
                path.clone()
            };
            let literal = format!(
                "'{}'",
                dunce::simplified(&destination)
                    .to_str()
                    .unwrap()
                    .replace('\'', "''")
            );
            let action = if operation == "create-directory" {
                format!("[IO.Directory]::CreateDirectory({literal})")
            } else if operation == "mkdir-write-child" {
                format!(
                    "[IO.Directory]::CreateDirectory({literal}); [IO.File]::WriteAllText([IO.Path]::Combine({literal}, 'data'), 'bad')"
                )
            } else if operation == "create-file-read" {
                format!(
                    "[IO.File]::WriteAllText({literal}, 'bad'); [IO.File]::ReadAllText({literal})"
                )
            } else {
                format!("[IO.File]::WriteAllText({literal}, 'bad')")
            };
            let external_read = fixture.root.join("external-readable");
            std::fs::write(&external_read, "readable").unwrap();
            let ps = |p: &Path| {
                format!(
                    "'{}'",
                    dunce::simplified(p).to_str().unwrap().replace('\'', "''")
                )
            };
            let mut command = format!(
                "try {{ [IO.File]::WriteAllText({}, 'normal'); [IO.File]::ReadAllText({}) }} catch {{ exit 85 }}; ",
                ps(&fixture.workspace().join("normal")),
                ps(&external_read)
            );
            if operation.starts_with("write-host") {
                command.push_str(&format!(
                    "try {{ [IO.File]::ReadAllText({literal}) }} catch {{ exit 84 }}; "
                ));
            }
            command.push_str(&format!("try {{ {action}; exit 82 }} catch {{ exit 0 }}"));
            let mut filesystem = FileSystemPolicy::default();
            filesystem.readwrite = permissions
                .readwrite()
                .iter()
                .map(|p| dunce::simplified(p).to_str().unwrap().into())
                .collect();
            filesystem.readonly = permissions
                .readonly()
                .iter()
                .map(|p| dunce::simplified(p).to_str().unwrap().into())
                .collect();
            filesystem.readonly.push(system_root.clone());
            filesystem
                .readonly
                .push(external_read.to_str().unwrap().into());
            filesystem.denied = permissions
                .denied()
                .iter()
                .map(|p| dunce::simplified(p).to_str().unwrap().into())
                .collect();
            let request = ExecutionRequest {
                argv: vec![
                    shell.to_str().unwrap().into(),
                    "-NoLogo".into(),
                    "-NoProfile".into(),
                    "-NonInteractive".into(),
                    "-Command".into(),
                    command,
                ],
                cwd: fixture.workspace().to_str().unwrap().into(),
                environment: Environment::Explicit(vec![format!("SystemRoot={system_root}")]),
                filesystem,
                network: NetworkMode::Deny,
            };
            let mut execution = Execution::start(&helper, &request, 2048).unwrap();
            let result = execution.observe(Duration::from_secs(15)).unwrap();
            if !result.resources_reclaimed {
                let _ = execution.cancel();
                let _ = execution.observe(Duration::from_secs(5));
            }
            assert!(result.resources_reclaimed, "{result:?}");
            eprintln!("{name} {operation}: {:?}", result.fact);
            if name == "explicit-deny" {
                eprintln!("explicit-deny file exists after attempt: {}", path.exists());
            }
            let expected_exit = if name == "explicit-deny" || operation.starts_with("write-host") {
                0
            } else {
                82
            };
            if result.fact != ExecutionFact::RootExited(expected_exit) {
                failures.push(format!(
                    "{name} {operation}: {:?}, expected {expected_exit}",
                    result.fact
                ));
            }
            let normal = std::fs::read_to_string(fixture.workspace().join("normal"));
            if normal.as_deref().ok() != Some("normal") {
                failures.push(format!(
                    "{name} {operation}: normal file content {normal:?}"
                ));
            }
            if operation.starts_with("write-host") {
                let preserved = std::fs::read_to_string(&destination);
                if preserved.as_deref().ok() != Some("original") {
                    failures.push(format!(
                        "{name} {operation}: protected content changed: {preserved:?}"
                    ));
                }
            } else if name == "explicit-deny" {
                if std::fs::symlink_metadata(&path).is_ok() {
                    failures.push(format!("{name} {operation}: forbidden path was created"));
                }
            } else if operation == "create-directory" {
                if !path.is_dir() {
                    failures.push(format!("{name}: expected newly created directory"));
                }
            } else {
                let created = if operation == "mkdir-write-child" {
                    path.join("data")
                } else {
                    path.clone()
                };
                let content = std::fs::read_to_string(created);
                if content.as_deref().ok() != Some("bad") {
                    failures.push(format!(
                        "{name} {operation}: expected newly written content, got {content:?}"
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "readonly creation / existing protection characterization failures: {failures:?}"
    );
}
