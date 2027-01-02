use clew::RepositoryError;
use clew::permissions::{EffectivePermissions, PermissionSettings};
use clew::project_instructions::{InstructionScope, load_global, load_project};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PROJECT_BUDGET: usize = 32 * 1024;

#[test]
fn custom_markers_replace_defaults_and_use_the_nearest_root() {
    use clew::project_instructions::{InstructionDiscovery, load_project_with_discovery};
    let f = Fixture::new();
    f.write("repo/.project-root", "");
    f.git("repo/src");
    f.write("repo/AGENTS.md", "ROOT");
    f.write("repo/src/AGENTS.md", "SOURCE");
    let cwd = f.path("repo/src/feature");
    let custom: InstructionDiscovery =
        serde_json::from_str(r#"{"root_markers":[".project-root"]}"#).unwrap();
    let load = |discovery: &InstructionDiscovery| {
        load_project_with_discovery(&cwd, &f.permissions(&cwd), discovery)
            .unwrap()
            .into_iter()
            .map(|doc| doc.content)
            .collect::<Vec<_>>()
    };
    assert_eq!(load(&custom), ["ROOT", "SOURCE"]);
    let both = serde_json::from_str(r#"{"root_markers":[".project-root",".git"]}"#).unwrap();
    assert_eq!(load(&both), ["SOURCE"]);
    let empty = serde_json::from_str(r#"{"root_markers":[]}"#).unwrap();
    assert!(load(&empty).is_empty());
}

#[test]
fn fallback_selection_preserves_standard_precedence_empty_shadowing_and_global_rules() {
    use clew::project_instructions::{InstructionDiscovery, load_project_with_discovery};
    let f = Fixture::new();
    let discovery: InstructionDiscovery = serde_json::from_str(
        r#"{"root_markers":[],"fallback_filenames":["TEAM.md","TEAM.md","OTHER.md","AGENTS.md"]}"#,
    )
    .unwrap();
    assert_eq!(
        discovery.candidate_filenames(),
        ["AGENTS.override.md", "AGENTS.md", "TEAM.md", "OTHER.md"]
    );
    let cwd = f.path("repo");
    let load = || load_project_with_discovery(&cwd, &f.permissions(&cwd), &discovery).unwrap();
    f.write("repo/TEAM.md", "TEAM");
    f.write("repo/OTHER.md", "OTHER");
    assert_eq!(load()[0].content, "TEAM");
    f.write("repo/AGENTS.md", "STANDARD");
    assert_eq!(load()[0].content, "STANDARD");
    f.write("repo/AGENTS.override.md", " ");
    assert_eq!(load()[0].content, " ");
    f.write("application/TEAM.md", "NOT_GLOBAL");
    assert!(
        load_global(&f.path("application"), &f.permissions(&cwd))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn opted_in_registry_refreshes_and_withdraws_unreadable_guidance() {
    use clew::{RepositoryBinding, ToolExecutor, ToolRegistry};
    let f = Fixture::new();
    let cwd = f.path("repo");
    let mut undiscovering = ToolRegistry::new(RepositoryBinding::new(&cwd).unwrap());
    let mut rules = ToolRegistry::new(RepositoryBinding::new(&cwd).unwrap())
        .with_permissions(f.permissions(&cwd))
        .unwrap()
        .with_project_instructions()
        .unwrap();
    assert!(rules.project_instructions().is_none());
    f.write("repo/AGENTS.md", "first version");
    assert!(rules.project_instructions().is_none());
    rules.refresh_project_instructions().unwrap();
    assert_eq!(
        rules.project_instructions().unwrap().documents[0].content,
        "first version"
    );
    undiscovering.refresh_project_instructions().unwrap();
    assert!(undiscovering.project_instructions().is_none());

    f.write("repo/AGENTS.override.md", "changed version");
    assert_eq!(
        rules.project_instructions().unwrap().documents[0].content,
        "first version"
    );
    rules.refresh_project_instructions().unwrap();
    assert_eq!(
        rules.project_instructions().unwrap().documents[0].content,
        "changed version"
    );
    fs::write(f.path("repo/AGENTS.override.md"), [0xff]).unwrap();
    assert_eq!(
        rules.refresh_project_instructions().unwrap_err().cause,
        RepositoryError::BinaryFile
    );
    // A caller receives the actual error and the unreadable optional
    // guidance is no longer current; neither stale text nor fallback leaks.
    assert!(rules.project_instructions().is_none());
    assert!(rules.project_instruction_provenance().is_empty());
    f.write("repo/AGENTS.override.md", " ");
    rules.refresh_project_instructions().unwrap();
    assert_eq!(
        rules.project_instructions().unwrap().documents[0].content,
        " "
    );
    fs::remove_file(f.path("repo/AGENTS.override.md")).unwrap();
    rules.refresh_project_instructions().unwrap();
    assert_eq!(
        rules.project_instructions().unwrap().documents[0].content,
        "first version"
    );
    fs::remove_file(f.path("repo/AGENTS.md")).unwrap();
    rules.refresh_project_instructions().unwrap();
    assert!(rules.project_instructions().is_none());
}

#[cfg(unix)]
#[test]
fn provenance_records_the_selected_alias_and_exact_authorized_target_without_changing_rendering() {
    use clew::project_instructions::GlobalInstructionSource;
    use clew::{RepositoryBinding, ToolExecutor, ToolRegistry};
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let cwd = f.path("repo");
    let project_alias = f.path("repo/AGENTS.md");
    let project_first = f.path("repo/first-guidance.txt");
    let project_second = f.path("repo/second-guidance.txt");
    let global_alias = f.path("application/AGENTS.md");
    let global_target = f.path("application/global-guidance.txt");
    f.write("repo/first-guidance.txt", "first direction");
    f.write("repo/second-guidance.txt", "second direction");
    f.write("application/global-guidance.txt", "global direction");
    symlink(&project_first, &project_alias).unwrap();
    symlink(&global_target, &global_alias).unwrap();
    let mut tools = ToolRegistry::new(RepositoryBinding::new(&cwd).unwrap())
        .with_permissions(f.permissions(&cwd))
        .unwrap()
        .with_global_instruction_source(GlobalInstructionSource::Directory(f.path("application")))
        .unwrap();
    let documents = &tools.project_instructions().unwrap().documents;
    let provenance = tools.project_instruction_provenance();
    assert_eq!(documents.len(), 2);
    assert_eq!(provenance.len(), documents.len());
    assert_eq!(documents[0].source, global_target);
    assert_eq!(provenance[0].logical, global_alias);
    assert_eq!(provenance[0].target, global_target);
    assert_eq!(documents[1].source, project_alias);
    assert_eq!(provenance[1].logical, project_alias);
    assert_eq!(provenance[1].target, project_first);

    fs::remove_file(&project_alias).unwrap();
    symlink(&project_second, &project_alias).unwrap();
    assert_eq!(
        tools.project_instruction_provenance()[1].target,
        project_first
    );
    tools.refresh_project_instructions().unwrap();
    let snapshot = tools.project_instructions().unwrap();
    assert_eq!(snapshot.documents[1].content, "second direction");
    assert_eq!(
        tools.project_instruction_provenance()[1].target,
        project_second
    );
    assert!(!snapshot.render().contains("second-guidance.txt"));
}

#[test]
fn children_use_frozen_first_task_then_check_the_live_host_source_on_followup() {
    use clew::project_instructions::{FrozenGlobalInstructions, GlobalInstructionSource};
    use clew::{RepositoryBinding, ToolExecutor, ToolRegistry};
    let f = Fixture::new();
    let parent_root = f.path("repo");
    let child_root = f.path("repo/src");
    let override_path = f.path("application/AGENTS.override.md");
    f.write("application/AGENTS.md", "inherited first");
    f.write("repo/AGENTS.md", "parent-only project");
    f.write("repo/src/AGENTS.md", "child-only project");
    let mut parent = ToolRegistry::new(RepositoryBinding::new(&parent_root).unwrap())
        .with_permissions(f.permissions(&parent_root))
        .unwrap()
        .with_global_instruction_source(GlobalInstructionSource::Directory(f.path("application")))
        .unwrap();
    let inherited = FrozenGlobalInstructions::from_applied(
        parent.project_instructions(),
        parent.project_instruction_provenance(),
    );
    let child = |permissions| {
        ToolRegistry::new(RepositoryBinding::new(&child_root).unwrap())
            .with_permissions(permissions)
            .unwrap()
            .with_global_instruction_source(GlobalInstructionSource::ChildStart {
                root: f.path("application"),
                initial: inherited.clone(),
            })
            .unwrap()
    };
    let mut loaded = child(f.permissions(&child_root));
    let mut denied = child(
        PermissionSettings {
            denied: vec![override_path.clone()],
            include_temp: false,
            ..Default::default()
        }
        .resolve(&child_root, &[])
        .unwrap(),
    );
    let contents = |registry: &ToolRegistry| {
        registry
            .project_instructions()
            .unwrap()
            .documents
            .iter()
            .map(|doc| doc.content.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(contents(&loaded), ["inherited first", "child-only project"]);

    f.write("application/AGENTS.override.md", "inherited next");
    loaded.refresh_project_instructions().unwrap();
    assert_eq!(contents(&loaded), ["inherited first", "child-only project"]);
    // A parent's separate project error cannot inject its text into the child.
    fs::write(f.path("repo/AGENTS.md"), [0xff]).unwrap();
    assert_eq!(
        parent.refresh_project_instructions().unwrap_err().cause,
        RepositoryError::BinaryFile
    );
    assert_eq!(
        contents(&child(f.permissions(&child_root))),
        ["inherited first", "child-only project"]
    );

    // Independently started followup reloads the same authorized global source
    // without requiring a new parent task.

    assert_eq!(contents(&loaded), ["inherited first", "child-only project"]);
    loaded.refresh_project_instructions().unwrap();
    assert_eq!(contents(&loaded), ["inherited next", "child-only project"]);
    assert_eq!(
        contents(&child(f.permissions(&child_root))),
        ["inherited first", "child-only project"]
    );
    denied.refresh_project_instructions().unwrap(); // frozen old target is still allowed
    let error = denied.refresh_project_instructions().unwrap_err();
    assert_eq!(
        (error.path, error.cause),
        (override_path.clone(), RepositoryError::AccessDenied)
    );

    fs::remove_file(override_path).unwrap();
    fs::remove_file(f.path("application/AGENTS.md")).unwrap();
    loaded.refresh_project_instructions().unwrap();
    assert_eq!(contents(&loaded), ["child-only project"]);
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cba-instruction-discovery-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ));
        fs::create_dir_all(path.join("repo/src/feature")).unwrap();
        fs::create_dir_all(path.join("application")).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.path(path), text).unwrap();
    }

    fn permissions(&self, cwd: &Path) -> EffectivePermissions {
        PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(cwd, &[])
        .unwrap()
    }

    fn git(&self, path: &str) {
        fs::create_dir(self.path(path).join(".git")).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn project_chain_is_root_to_cwd_without_expanding_workspace_write_access() {
    let f = Fixture::new();
    f.git("repo");
    f.write("AGENTS.md", "OUTSIDE_PROJECT");
    f.write("repo/AGENTS.md", "ROOT");
    f.write("repo/src/AGENTS.md", "SOURCE");
    f.write("repo/src/feature/AGENTS.md", "FEATURE");
    fs::create_dir(f.path("repo/src/feature/deeper")).unwrap();
    f.write("repo/src/feature/deeper/AGENTS.md", "NOT_DISCOVERED");
    let cwd = f.path("repo/src/feature");
    let permissions = f.permissions(&cwd);
    let documents = load_project(&cwd, &permissions).unwrap();
    assert_eq!(
        documents
            .iter()
            .map(|doc| doc.content.as_str())
            .collect::<Vec<_>>(),
        ["ROOT", "SOURCE", "FEATURE"]
    );
    assert_eq!(documents[0].source, f.path("repo/AGENTS.md"));
    assert_eq!(
        documents[0].scope,
        InstructionScope::Directory(f.path("repo"))
    );
    assert!(
        !permissions
            .write_snapshot()
            .unwrap()
            .can_write(&f.path("repo/AGENTS.md"))
    );
    assert!(
        permissions
            .write_snapshot()
            .unwrap()
            .can_write(&cwd.join("new.txt"))
    );
}

#[test]
fn nearest_marker_stops_discovery_and_git_pointer_file_is_a_marker() {
    let f = Fixture::new();
    f.git("repo");
    f.write("repo/AGENTS.md", "OUTER_ROOT");
    f.write("repo/src/.git", "gitdir: unused-in-this-discovery-test\n");
    f.write("repo/src/AGENTS.md", "INNER_ROOT");
    f.write("repo/src/feature/AGENTS.md", "CWD");
    let cwd = f.path("repo/src/feature");
    let documents = load_project(&cwd, &f.permissions(&cwd)).unwrap();
    assert_eq!(
        documents
            .iter()
            .map(|doc| doc.content.as_str())
            .collect::<Vec<_>>(),
        ["INNER_ROOT", "CWD"]
    );
}

#[test]
fn no_project_marker_loads_only_cwd() {
    let f = Fixture::new();
    f.write("repo/AGENTS.md", "ANCESTOR");
    f.write("repo/src/feature/AGENTS.md", "CWD");
    let cwd = f.path("repo/src/feature");
    let documents = load_project(&cwd, &f.permissions(&cwd)).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].content, "CWD");
}

#[test]
fn project_override_wins_even_when_empty_and_directories_are_not_candidates() {
    let f = Fixture::new();
    f.git("repo");
    f.write("repo/AGENTS.override.md", "");
    f.write("repo/AGENTS.md", "IGNORED_DEFAULT");
    fs::create_dir(f.path("repo/src/AGENTS.override.md")).unwrap();
    f.write("repo/src/AGENTS.md", "SOURCE_DEFAULT");
    let cwd = f.path("repo/src");
    let documents = load_project(&cwd, &f.permissions(&cwd)).unwrap();
    assert_eq!(documents.len(), 2);
    assert_eq!(documents[0].source, f.path("repo/AGENTS.override.md"));
    assert!(documents[0].content.is_empty());
    assert_eq!(documents[1].content, "SOURCE_DEFAULT");
}

#[test]
fn global_override_is_preferred_but_empty_override_falls_back() {
    let f = Fixture::new();
    let root = f.path("application");
    let permissions = f.permissions(&f.path("repo"));
    assert!(load_global(&root, &permissions).unwrap().is_empty());
    f.write("application/AGENTS.md", "GLOBAL_DEFAULT");
    f.write("application/AGENTS.override.md", "GLOBAL_OVERRIDE");
    let documents = load_global(&root, &permissions).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].scope, InstructionScope::Global);
    assert_eq!(documents[0].content, "GLOBAL_OVERRIDE");
    f.write("application/AGENTS.override.md", " \r\n\t");
    let documents = load_global(&root, &permissions).unwrap();
    assert_eq!(documents[0].source, f.path("application/AGENTS.md"));
    assert_eq!(documents[0].content, "GLOBAL_DEFAULT");
}

#[test]
fn shared_project_budget_marks_truncated_and_unread_sources_without_invalid_utf8() {
    let f = Fixture::new();
    f.git("repo");
    f.write("repo/AGENTS.md", &"r".repeat(PROJECT_BUDGET - 1));
    f.write("repo/src/AGENTS.md", "你x");
    f.write("repo/src/feature/AGENTS.md", "LATER");
    let cwd = f.path("repo/src/feature");
    let documents = load_project(&cwd, &f.permissions(&cwd)).unwrap();
    assert_eq!(documents.len(), 3);
    assert_eq!(documents[0].content.len(), PROJECT_BUDGET - 1);
    assert!(!documents[0].truncated);
    assert!(documents[1].content.is_empty());
    assert!(documents[1].truncated);
    assert!(documents[2].content.is_empty());
    assert!(documents[2].truncated);
}

#[test]
fn exact_project_budget_is_complete_while_global_oversize_is_an_error() {
    let f = Fixture::new();
    f.write("repo/AGENTS.md", &"p".repeat(PROJECT_BUDGET));
    let cwd = f.path("repo");
    let permissions = f.permissions(&cwd);
    let project = load_project(&cwd, &permissions).unwrap();
    assert_eq!(project[0].content.len(), PROJECT_BUDGET);
    assert!(!project[0].truncated);
    f.write("application/AGENTS.md", &"g".repeat(PROJECT_BUDGET + 1));
    let error = load_global(&f.path("application"), &permissions).unwrap_err();
    assert_eq!(error.path, f.path("application/AGENTS.md"));
    assert_eq!(error.cause, RepositoryError::FileTooLarge);
}

#[test]
fn read_denial_stops_loading_without_falling_back_or_changing_permissions() {
    let f = Fixture::new();
    f.write("repo/AGENTS.override.md", "OVERRIDE");
    f.write("repo/AGENTS.md", "NOT_A_FALLBACK");
    let cwd = f.path("repo");
    let denied = f.path("repo/AGENTS.override.md");
    let permissions = PermissionSettings {
        denied: vec![denied.clone()],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&cwd, &[])
    .unwrap();
    let before = permissions.clone();
    let error = load_project(&cwd, &permissions).unwrap_err();
    assert_eq!(error.path, denied);
    assert_eq!(error.cause, RepositoryError::AccessDenied);
    assert_eq!(permissions, before);
}

#[test]
fn invalid_text_is_not_silently_replaced_and_global_errors_do_not_fall_back() {
    let f = Fixture::new();
    let cwd = f.path("repo");
    let permissions = f.permissions(&cwd);
    for bytes in [vec![0xff], vec![b'a', 0]] {
        fs::write(f.path("repo/AGENTS.md"), &bytes).unwrap();
        assert_eq!(
            load_project(&cwd, &permissions).unwrap_err().cause,
            RepositoryError::BinaryFile
        );
        fs::write(f.path("application/AGENTS.override.md"), bytes).unwrap();
        f.write("application/AGENTS.md", "NOT_A_FALLBACK");
        assert_eq!(
            load_global(&f.path("application"), &permissions)
                .unwrap_err()
                .cause,
            RepositoryError::BinaryFile
        );
    }
}

#[cfg(unix)]
#[test]
fn symlink_sources_preserve_logical_scope_but_cannot_bypass_target_denial() {
    let f = Fixture::new();
    f.write("outside.md", "EXTERNAL_TARGET");
    std::os::unix::fs::symlink(f.path("outside.md"), f.path("repo/AGENTS.md")).unwrap();
    let cwd = f.path("repo");
    let documents = load_project(&cwd, &f.permissions(&cwd)).unwrap();
    assert_eq!(documents[0].source, f.path("repo/AGENTS.md"));
    assert_eq!(documents[0].scope, InstructionScope::Directory(cwd.clone()));
    let permissions = PermissionSettings {
        denied: vec![f.path("outside.md")],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&cwd, &[])
    .unwrap();
    assert_eq!(
        load_project(&cwd, &permissions).unwrap_err().cause,
        RepositoryError::AccessDenied
    );
}
