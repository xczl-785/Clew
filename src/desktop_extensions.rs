//! Read-only projections of the existing skills and parent/child owners.
//! Bundled skills are initialized by the shared catalog discovery entry.
//! No watcher, writer, execution handle, credential or inherited replay prompt is exposed.
use crate::config_store::ConfigStore;
use clew::{
    ConversationCatalog, JsonlThreadStore, RepositoryBinding, TurnCancellation, desktop_catalog,
    local_data_root::LocalDataRoot,
    skills::{self, SkillCatalog, SkillSelection, SkillSource},
    subagent_catalog::{SubagentCatalog, SubagentRecordState},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

type Reply = Result<Value, &'static str>;
const MAX_VISIBLE_CHILDREN: usize = 256;
const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) fn skills(root: &LocalDataRoot, repo: &RepositoryBinding) -> Reply {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .ok_or("home_unavailable")?;
    skills_in(root, repo, &home)
}

fn skill_context(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    home: &Path,
) -> Result<
    (
        ConfigStore,
        crate::config_store::ConfigSnapshot,
        SkillCatalog,
    ),
    &'static str,
> {
    let path = root.config_path();
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file() || m.len() > 4 * 1024 * 1024) {
        return Err("protected_path");
    }
    let store = ConfigStore::new(path, Some(repo.root())).map_err(|_| "protected_path")?;
    store.ensure_writable().map_err(|_| "protected_path")?;
    let snapshot = store
        .load_unobserved()
        .map_err(|_| "settings_unavailable")?;
    let config = &snapshot
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .skills;
    let roots = skills::discover_roots(repo, repo.root(), home, root, &config.extra_roots)
        .map_err(|_| "skills_unavailable")?;
    let catalog = SkillCatalog::discover(
        &roots,
        &config.disabled,
        Default::default(),
        &TurnCancellation::new(),
    )
    .map_err(|_| "skills_unavailable")?;
    Ok((store, snapshot, catalog))
}

fn skills_in(root: &LocalDataRoot, repo: &RepositoryBinding, home: &Path) -> Reply {
    let (_, snapshot, catalog) = skill_context(root, repo, home)?;
    let mut items: Vec<_> = catalog.entries().iter().map(|entry| {
        let p = &entry.package;
        let origin = p.root().file_name().and_then(|name| name.to_str()).map(|name| {
            name.chars().filter(|ch| !ch.is_control()).take(100).collect::<String>()
        });
        let external = clew::plugins::external_skill_identity(p.root());
        let plugin_id = (entry.source == SkillSource::Plugin)
            .then(|| external.map(|(id, _)| id).or_else(|| clew::plugins::skill_identity(p.root()).map(|(plugin, _)| plugin.id)))
            .flatten();
        json!({"id":SkillSelection::from_entry(entry).reference_id(),
            "name":p.name().chars().take(180).collect::<String>(),
            "displayName":p.display_name().chars().take(128).collect::<String>(),
            "shortDescription":p.short_description().chars().take(480).collect::<String>(),
            "description":p.short_description().chars().take(480).collect::<String>(),
            "source":match entry.source {SkillSource::System=>"system",SkillSource::User=>"user",SkillSource::Application=>"application",SkillSource::Plugin=>"plugin",SkillSource::Project=>"project",SkillSource::Extra=>"extra"},
            "origin":origin,"pluginId":plugin_id,"pluginOrigin":plugin_id.map(|_| if external.is_some() {"external"} else {"builtin"}),
            "enabled":entry.enabled,"implicit":p.allows_implicit_invocation()})
    }).collect();
    items.sort_by(|a, b| {
        a["name"]
            .as_str()
            .cmp(&b["name"].as_str())
            .then_with(|| a["source"].as_str().cmp(&b["source"].as_str()))
    });
    Ok(
        json!({"version":snapshot.desktop_revision(),"items":items,"complete":catalog.is_complete(),"diagnosticCount":catalog.diagnostics().len()}),
    )
}

pub(crate) fn set_skill_enabled(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    id: &str,
    enabled: bool,
    version: &str,
) -> Reply {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .ok_or("home_unavailable")?;
    set_skill_enabled_in(root, repo, &home, id, enabled, version)
}
fn set_skill_enabled_in(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    home: &Path,
    id: &str,
    enabled: bool,
    version: &str,
) -> Reply {
    let (store, snapshot, catalog) = skill_context(root, repo, home)?;
    if snapshot.desktop_revision() != version {
        return Err("version_conflict");
    }
    let identity = catalog
        .entries()
        .iter()
        .map(SkillSelection::from_entry)
        .find(|selection| selection.reference_id() == id)
        .ok_or("skill_selection_unavailable")?
        .id;
    let mut manager = crate::model_management::ModelManagement::new_desktop(store, snapshot);
    manager
        .set_skill_enabled(identity, enabled)
        .map_err(|_| "settings_unavailable")?;
    skills_in(root, repo, home)
}

fn selected_children(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    parent: &str,
) -> Result<SubagentCatalog, &'static str> {
    // Validate that the parent is a real root in the existing partition before opening
    // the core catalog. A stale/cross-project id cannot discover children or create storage.
    desktop_catalog::selected_path(root, repo, parent).map_err(|_| "thread_not_found")?;
    let cat = ConversationCatalog::with_data_root(root, repo.clone())
        .map_err(|_| "history_unavailable")?;
    Ok(SubagentCatalog::new(&cat))
}

pub(crate) fn children(root: &LocalDataRoot, repo: &RepositoryBinding, parent: &str) -> Reply {
    let cat = selected_children(root, repo, parent)?;
    let all = cat
        .list_for_view(parent)
        .map_err(|_| "history_unavailable")?;
    let truncated = all.len() > MAX_VISIBLE_CHILDREN;
    let items=all.into_iter().take(MAX_VISIBLE_CHILDREN).map(|c| json!({
        "id":c.thread_id,"name":c.name.chars().take(180).collect::<String>(),
        "state":match c.state {SubagentRecordState::Restorable=>"restorable",SubagentRecordState::Closed=>"closed",SubagentRecordState::Legacy=>"legacy",SubagentRecordState::Unavailable(_)=>"unavailable"},
        "model":c.model.map(|m|m.model.chars().take(180).collect::<String>()),
    })).collect::<Vec<_>>();
    Ok(json!({"items":items,"truncated":truncated,"authority":"read_only_snapshot"}))
}

pub(crate) fn child_history(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    parent: &str,
    child: &str,
    before: Option<usize>,
    limit: usize,
) -> Reply {
    if child.len() > 240 || !(1..=60).contains(&limit) {
        return Err("invalid_request");
    }
    let cat = selected_children(root, repo, parent)?;
    let row = cat
        .lookup_for_view(parent, child)
        .map_err(|_| "thread_not_found")?;
    let m = fs::symlink_metadata(&row.path).map_err(|_| "history_unavailable")?;
    if !m.is_file() {
        return Err("protected_path");
    }
    if m.len() > MAX_SNAPSHOT_BYTES {
        return Err("snapshot_too_large");
    }
    let s =
        JsonlThreadStore::read_display_snapshot(&row.path).map_err(|_| "history_unavailable")?;
    if &s.repository != repo
        || s.thread_id != child
        || !s
            .subagent_origin
            .as_ref()
            .is_some_and(|o| o.parent_thread_id() == parent)
    {
        return Err("protected_path");
    }
    let end = before.unwrap_or(s.entries.len());
    if end > s.entries.len() {
        return Err("invalid_cursor");
    }
    let from = end.saturating_sub(limit);
    let entries = crate::app_server::activity::history_page(&s.entries, from, end);
    Ok(
        json!({"entries":entries,"before":(from>0).then_some(from),"partialTail":s.partial_tail,"authority":"read_only_snapshot","sequence":s.sequence}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);
    struct Fixture {
        base: PathBuf,
        home: PathBuf,
        root: LocalDataRoot,
        repo: RepositoryBinding,
    }
    impl Fixture {
        fn new() -> Self {
            let base = std::env::temp_dir().join(format!(
                "cba-ext-{}-{}",
                std::process::id(),
                NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(base.join("project")).unwrap();
            let home = base.join("fixture-home");
            let root = LocalDataRoot::new(home.join(".clew"));
            fs::create_dir_all(root.path()).unwrap();
            let repo = RepositoryBinding::new(base.join("project")).unwrap();
            Self {
                base,
                home,
                root,
                repo,
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }
    #[test]
    fn skills_are_real_metadata_without_bodies_or_credentials() {
        let f = Fixture::new();
        let owner = f.repo.root().join(".agents/skills/one");
        fs::create_dir_all(&owner).unwrap();
        let file = owner.join("SKILL.md");
        fs::write(
            &file,
            "---\nname: cool\ndescription: little helper\n---\nPRIVATE BODY",
        )
        .unwrap();
        let config = json!({"skills":{"disabled":[file.canonicalize().unwrap()]}});
        fs::write(f.root.config_path(), config.to_string()).unwrap();
        let result = skills_in(&f.root, &f.repo, &f.home).unwrap();
        assert_eq!(result["items"].as_array().unwrap().len(), 2);
        let entry = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == "cool")
            .unwrap();
        let system = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == "clew-docs")
            .unwrap();
        assert_eq!(system["source"], "system");
        assert_eq!(system["enabled"], true);
        assert!(
            !result
                .to_string()
                .contains("This is the bundled documentation entry point.")
        );
        assert_eq!(entry["source"], "project");
        assert_eq!(entry["enabled"], false);
        assert_eq!(entry["description"], "little helper");
        assert!(!result.to_string().contains("PRIVATE BODY"));
        assert!(
            !result
                .to_string()
                .contains(&f.base.to_string_lossy().to_string())
        );
    }
    #[test]
    fn external_skill_settings_report_owner_without_exposing_body_or_source_path() {
        use clew::external_plugin_package::{PackageOrigin, read_installed};

        let f = Fixture::new();
        let root = LocalDataRoot::new(f.root.path().canonicalize().unwrap());
        let source = f.base.join("fixture-original");
        let main = source.join("skills/external-guide/SKILL.md");
        fs::create_dir_all(main.parent().unwrap()).unwrap();
        fs::write(
            source.join("plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"fixture-owner"}"#,
        )
        .unwrap();
        fs::write(
            &main,
            "---
name: external-guide
description: External method
---
BODY NOT IN SETTINGS",
        )
        .unwrap();
        let source = source.canonicalize().unwrap();
        let package = read_installed(
            &source,
            PackageOrigin::Local {
                path: source.clone(),
            },
        )
        .unwrap();
        let destination = clew::plugins::external_directory(&root, &package.id, &package.digest);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::rename(source, destination).unwrap();
        fs::write(
            root.config_path(),
            json!({"plugins":{"external":{"fixture-owner":{
                "origin":{"kind":"local","path":f.base.join("PRIVATE SOURCE DIRECTORY")},
                "enabled":true,"materialized":true,"digest":package.digest
            }}}})
            .to_string(),
        )
        .unwrap();
        let result = skills_in(&root, &f.repo, &f.home).unwrap();
        let skill = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|skill| skill["name"] == "external-guide")
            .unwrap();
        assert_eq!(skill["source"], "plugin");
        assert_eq!(skill["pluginOrigin"], "external");
        assert_eq!(skill["pluginId"], "fixture-owner");
        assert_eq!(skill["implicit"], false);
        assert_eq!(skill["enabled"], true);
        assert!(!result.to_string().contains("BODY NOT IN SETTINGS"));
        assert!(!result.to_string().contains("PRIVATE SOURCE DIRECTORY"));
    }

    #[test]
    fn skill_toggle_uses_exact_identity_and_rejects_stale_version() {
        let f = Fixture::new();
        let owner = f.repo.root().join(".agents/skills/clew-docs");
        fs::create_dir_all(&owner).unwrap();
        fs::write(
            owner.join("SKILL.md"),
            "---\nname: clew-docs\ndescription: Project docs\n---\nBody",
        )
        .unwrap();
        let before = skills_in(&f.root, &f.repo, &f.home).unwrap();
        let item = before["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["source"] == "project")
            .unwrap();
        let id = item["id"].as_str().unwrap();
        let version = before["version"].as_str().unwrap();
        let result = set_skill_enabled_in(&f.root, &f.repo, &f.home, id, false, version).unwrap();
        assert!(
            result["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["source"] == "system")
                .unwrap()["enabled"]
                == true
        );
        assert!(
            result["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["source"] == "project")
                .unwrap()["enabled"]
                == false
        );
        assert_eq!(
            set_skill_enabled_in(&f.root, &f.repo, &f.home, id, true, version).unwrap_err(),
            "version_conflict"
        );
        let version = result["version"].as_str().unwrap();
        assert_eq!(
            set_skill_enabled_in(&f.root, &f.repo, &f.home, "wrong", true, version).unwrap_err(),
            "skill_selection_unavailable"
        );
        let result = set_skill_enabled_in(&f.root, &f.repo, &f.home, id, true, version).unwrap();
        assert!(
            result["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["enabled"] == true)
        );
    }
    #[test]
    fn system_name_collision_is_visible_without_rebinding_desktop_selection() {
        let f = Fixture::new();
        let owner = f.repo.root().join(".agents/skills/clew-docs");
        fs::create_dir_all(&owner).unwrap();
        fs::write(
            owner.join("SKILL.md"),
            "---\nname: clew-docs\ndescription: Project docs\n---\nProject body",
        )
        .unwrap();
        let result = skills_in(&f.root, &f.repo, &f.home).unwrap();
        let entries = result["items"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|entry| entry["name"] == "clew-docs"));
        assert!(entries.iter().any(|entry| entry["source"] == "system"));
        assert!(entries.iter().any(|entry| entry["source"] == "project"));
        assert_ne!(entries[0]["id"], entries[1]["id"]);
        assert!(
            entries
                .iter()
                .all(|entry| entry["id"].as_str().unwrap().len() == 64)
        );
    }

    #[test]
    fn child_read_is_parent_scoped_and_preserves_active_child_writer() {
        let f = Fixture::new();
        let catalog = ConversationCatalog::with_data_root(&f.root, f.repo.clone()).unwrap();
        drop(catalog.create("first-parent").unwrap());
        drop(catalog.create("second-parent").unwrap());
        let dir = catalog.workspace_dir().join("subagents");
        fs::create_dir(&dir).unwrap();
        let path = dir.join("child.jsonl");
        let _writer = JsonlThreadStore::create_subagent(
            &path,
            "child",
            &f.repo,
            SubagentOrigin::from_history("first-parent", "reviewer", ForkHistory::None, &[])
                .unwrap(),
        )
        .unwrap();
        let before = fs::read(&path).unwrap();
        let first = children(&f.root, &f.repo, "first-parent").unwrap();
        assert_eq!(first["items"][0]["state"], "legacy");
        assert_eq!(first["items"][0]["name"], "reviewer");
        assert_eq!(
            children(&f.root, &f.repo, "second-parent").unwrap()["items"],
            json!([])
        );
        let log = child_history(&f.root, &f.repo, "first-parent", "child", None, 16).unwrap();
        assert_eq!(log["authority"], "read_only_snapshot");
        assert!(child_history(&f.root, &f.repo, "second-parent", "child", None, 16).is_err());
        assert!(child_history(&f.root, &f.repo, "first-parent", "../child", None, 16).is_err());
        assert_eq!(before, fs::read(&path).unwrap());
        let other = f.base.join("other-project");
        fs::create_dir(&other).unwrap();
        assert!(
            children(
                &f.root,
                &RepositoryBinding::new(other).unwrap(),
                "first-parent"
            )
            .is_err()
        );
    }
}

// Presentation adapter; the worker, cache, search ranking and cancellation are
// shared with the terminal. Keep the selected popup data inside this live binding.
use crate::file_completion_ui::{FilePopupStatus, FileResults, FileSearchUi};
use clew::{
    ToolExecutionRuntime,
    file_search::{FileIndex, FileMatch, FileSearchSource},
};
#[derive(Default)]
struct FilesView {
    query: String,
    include: bool,
    status: FilePopupStatus,
    rows: Vec<FileMatch>,
}
impl FileResults for FilesView {
    fn query(&self) -> Option<&str> {
        (!self.query.is_empty()).then_some(&self.query)
    }
    fn includes_ignored(&self) -> bool {
        self.include
    }
    fn rank(index: &FileIndex, query: &str) -> Vec<FileMatch> {
        index.search_desktop_mentions(query, 8)
    }
    fn set_status(&mut self, status: FilePopupStatus) {
        self.rows.clear();
        self.status = status
    }
    fn set_results(&mut self, q: &str, rows: Vec<FileMatch>, s: FilePopupStatus) {
        if self.query == q {
            self.status = s;
            self.rows = rows
        }
    }
}
#[derive(Default)]
pub(crate) struct FileSuggestions {
    worker: FileSearchUi,
    view: FilesView,
}
impl FileSuggestions {
    pub(crate) fn new(source: Option<(FileSearchSource, ToolExecutionRuntime)>) -> Self {
        Self {
            worker: FileSearchUi::new(source),
            view: Default::default(),
        }
    }
    pub(crate) async fn quiesce(&mut self) {
        self.worker.quiesce().await;
        self.view = Default::default();
        self.worker.service(&mut self.view, false);
    }
    pub(crate) fn poll(&mut self, query: String, include: bool) -> Result<Value, &'static str> {
        if query.chars().count() > clew::file_search::MAXIMUM_QUERY_CHARACTERS
            || query
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err("invalid_file_query");
        }
        let include = include && !query.is_empty();
        if self.view.query != query || self.view.include != include {
            self.view.query = query;
            self.view.include = include;
            self.view.set_status(if self.view.query.is_empty() {
                FilePopupStatus::Empty
            } else {
                FilePopupStatus::Searching
            });
        }
        self.worker.service(&mut self.view, true);
        let status = match self.view.status {
            FilePopupStatus::Empty => "empty",
            FilePopupStatus::Searching => "searching",
            FilePopupStatus::Ready => "ready",
            FilePopupStatus::Limited => "limited",
            FilePopupStatus::Deferred => "deferred",
            FilePopupStatus::Failed => "failed",
            FilePopupStatus::Restricted => "restricted",
        };
        Ok(
            json!({"status":status,"items":self.view.rows.iter().map(|r|json!({"path":r.path,"isDirectory":r.is_directory})).collect::<Vec<_>>()}),
        )
    }
}
