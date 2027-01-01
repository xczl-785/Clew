//! Current parent's existing read facade; never attaches/restores a child.
use crate::desktop_data::clip;
use crate::subagent_tools::view::{ChildViewEntry, ChildViewState, CollaborationView};
use serde_json::{Value, json};
fn child(row: ChildViewEntry) -> Value {
    json!({"id":row.id,"name":clip(&row.name,180),"state":match row.state {
        ChildViewState::Creating=>"creating",ChildViewState::Running=>"running",ChildViewState::Idle=>"idle",ChildViewState::Failed=>"failed",ChildViewState::Closing=>"closing",ChildViewState::Unloaded=>"restorable",ChildViewState::Unavailable=>"unavailable",ChildViewState::Closed=>"closed"},
        "model":row.model.map(|v|clip(&v,180)),"task":row.task.map(|v|clip(&v,4096)),"reason":row.reason.map(|v|clip(&v,500))})
}
pub(super) async fn read(
    view: Option<&(String, CollaborationView)>,
    parent: &str,
    id: Option<String>,
    before: Option<usize>,
) -> Result<Value, &'static str> {
    let (bound, view) = view.ok_or("collaboration_unavailable")?;
    if bound != parent {
        return Err("collaboration_scope_mismatch");
    }
    if id.as_ref().is_some_and(|v| v.is_empty() || v.len() > 240) {
        return Err("invalid_child");
    }
    let operation = async {
        if let Some(id) = id {
            let snapshot = view
                .read(id)
                .await
                .map_err(|_| "child_history_unavailable")?;
            let end = before.unwrap_or(snapshot.history.entries.len());
            if end > snapshot.history.entries.len() {
                return Err("invalid_cursor");
            }
            let from = end.saturating_sub(16);
            Ok(
                json!({"child":child(snapshot.child),"entries":super::activity::history_page(&snapshot.history.entries,from,end),"before":(from>0).then_some(from),"authority":"parent_runtime_view","sequence":snapshot.history.sequence,"compatibilityWarning":snapshot.history.compatibility_warning,"partialTail":snapshot.history.partial_tail}),
            )
        } else {
            let rows = view.list().await.map_err(|_| "child_catalog_unavailable")?;
            let truncated = rows.len() > 256;
            Ok(
                json!({"items":rows.into_iter().take(256).map(child).collect::<Vec<_>>(),"truncated":truncated,"authority":"parent_runtime_view"}),
            )
        }
    };
    // A display refresh must not hold the command lane indefinitely.
    tokio::time::timeout(std::time::Duration::from_millis(750), operation)
        .await
        .map_err(|_| "child_view_timeout")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn parent_scope_and_missing_records_are_not_runtime_or_closed() {
        use crate::{
            app_config::AppConfig, model_runtime::SessionFactory,
            subagent_tools::CollaborationOwner,
        };
        use clew::{ConversationCatalog, RepositoryBinding};
        let base = std::env::temp_dir().join(crate::new_runtime_id("child-view-read-test"));
        std::fs::create_dir_all(base.join("repo")).unwrap();
        let repository = RepositoryBinding::new(base.join("repo")).unwrap();
        let catalog = ConversationCatalog::at(base.join("state"), repository.clone()).unwrap();
        let settings = AppConfig::parse(include_str!("../../config.example.json")).unwrap();
        let runtime = settings.execution_runtime();
        let factory = SessionFactory::new(repository, settings, runtime, false);
        let mut owner = CollaborationOwner::default();
        let session = owner.attach("parent", &factory, &catalog);
        let view = ("parent".into(), owner.view("parent").unwrap());
        assert_eq!(
            read(None, "parent", None, None).await.unwrap_err(),
            "collaboration_unavailable"
        );
        assert_eq!(
            read(Some(&view), "other", None, None).await.unwrap_err(),
            "collaboration_scope_mismatch"
        );
        assert_eq!(
            read(Some(&view), "parent", Some("".into()), None)
                .await
                .unwrap_err(),
            "invalid_child"
        );
        assert_eq!(
            read(Some(&view), "parent", Some("missing".into()), None)
                .await
                .unwrap_err(),
            "child_history_unavailable"
        );
        let rows = read(Some(&view), "parent", None, None).await.unwrap();
        assert_eq!(rows["items"], json!([]));
        assert_eq!(rows["authority"], "parent_runtime_view");
        owner.shutdown().await;
        drop(view);
        drop(session);
        std::fs::remove_dir_all(base).unwrap();
    }
}
