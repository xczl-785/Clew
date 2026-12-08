use codebase_agent::subagent_catalog::{SavedModelIdentity, SubagentCatalog, SubagentRecordState};
use codebase_agent::subagent_context::{ForkHistory, SubagentOrigin};
use codebase_agent::{
    ConversationCatalog, JsonlThreadStore, ModelProtocol, ReasoningPolicy, RepositoryBinding,
};
use std::{fs, path::PathBuf};

struct Fixture {
    root: PathBuf,
    catalog: ConversationCatalog,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "m4-catalog-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("repo")).unwrap();
        let catalog = ConversationCatalog::at(
            root.join("data"),
            RepositoryBinding::new(root.join("repo")).unwrap(),
        )
        .unwrap();
        fs::create_dir(catalog.workspace_dir().join("subagents")).unwrap();
        Self { root, catalog }
    }
    fn child(&self, id: &str, parent: &str) -> PathBuf {
        let path = self
            .catalog
            .workspace_dir()
            .join("subagents")
            .join(format!("{id}.jsonl"));
        drop(
            JsonlThreadStore::create_subagent(
                &path,
                id,
                self.catalog.repository(),
                SubagentOrigin::from_history(parent, "reader", ForkHistory::None, &[]).unwrap(),
            )
            .unwrap(),
        );
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn model() -> SavedModelIdentity {
    SavedModelIdentity {
        profile_name: "profile".into(),
        service_id: "service".into(),
        model: "model".into(),
        protocol: ModelProtocol::ChatCompletions,
        reasoning: ReasoningPolicy::Off,
    }
}

#[test]
fn discovery_is_read_only_and_legacy_is_not_restorable() {
    let f = Fixture::new();
    let path = f.child("child", "parent");
    f.child("other", "different");
    let before = fs::read(&path).unwrap();
    let catalog = SubagentCatalog::new(&f.catalog);
    let entries = catalog.list("parent").unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, SubagentRecordState::Legacy);
    assert_eq!(before, fs::read(path).unwrap());
}
#[test]
fn registration_closure_and_missing_metadata_preserve_boundaries() {
    let f = Fixture::new();
    let path = f.child("child", "parent");
    let catalog = SubagentCatalog::new(&f.catalog);
    catalog
        .register("parent", "child", "reader", model())
        .unwrap();
    assert_eq!(
        catalog.lookup("parent", "child").unwrap().state,
        SubagentRecordState::Restorable
    );
    assert!(catalog.lookup("wrong", "child").is_err());
    assert!(catalog.lookup("parent", "../child").is_err());
    let active = JsonlThreadStore::open(&path).unwrap();
    assert!(catalog.close("parent", "child", true).is_err());
    catalog.close("parent", "child", false).unwrap();
    drop(active);
    assert_eq!(
        SubagentCatalog::new(&f.catalog)
            .lookup("parent", "child")
            .unwrap()
            .state,
        SubagentRecordState::Closed
    );
    assert!(
        catalog
            .register("parent", "child", "reader", model())
            .is_err()
    );
}

#[test]
fn corrupt_or_mismatched_metadata_never_defaults_to_restorable() {
    let f = Fixture::new();
    let path = f.child("child", "parent");
    let catalog = SubagentCatalog::new(&f.catalog);
    catalog
        .register("parent", "child", "reader", model())
        .unwrap();
    let metadata = path.with_extension("lifecycle.json");
    let good = fs::read(&metadata).unwrap();
    fs::write(&metadata, b"broken").unwrap();
    assert!(matches!(
        catalog.lookup("parent", "child").unwrap().state,
        SubagentRecordState::Unavailable(_)
    ));
    assert!(catalog.close("parent", "child", true).is_err());
    let mut value: serde_json::Value = serde_json::from_slice(&good).unwrap();
    value["parent_thread_id"] = "other".into();
    fs::write(&metadata, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(matches!(
        catalog.list("parent").unwrap()[0].state,
        SubagentRecordState::Unavailable(_)
    ));
    fs::remove_file(metadata).unwrap();
    assert_eq!(
        catalog.lookup("parent", "child").unwrap().state,
        SubagentRecordState::Legacy
    );
}

#[test]
fn damaged_known_child_is_unavailable_without_attributing_other_parents() {
    let f = Fixture::new();
    let path = f.child("child", "parent");
    let catalog = SubagentCatalog::new(&f.catalog);
    catalog
        .register("parent", "child", "reader", model())
        .unwrap();
    fs::write(&path, b"invalid\n").unwrap();
    let children = catalog.list("parent").unwrap();
    assert_eq!(children.len(), 1);
    assert!(matches!(
        children[0].state,
        SubagentRecordState::Unavailable(_)
    ));
    assert!(catalog.list("other").unwrap().is_empty());
    fs::remove_file(path).unwrap();
    assert!(matches!(
        catalog.list("parent").unwrap()[0].state,
        SubagentRecordState::Unavailable(_)
    ));
}
