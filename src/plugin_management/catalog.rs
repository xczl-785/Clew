//! Explicit catalog operations. A snapshot is inert, separate from installed
//! inventory, and never used to admit tools or bypass package confirmation.
use super::{Reply, document, external, load, save};
use crate::{
    config_store::{ConfigSnapshot, ConfigStore},
    mcp_auth::McpAuthVault,
};
use clew::{
    external_plugin_package::catalog::{self, Source},
    local_data_root::LocalDataRoot,
};
use serde_json::json;

fn response(snapshot: &ConfigSnapshot) -> Reply {
    let items = document(snapshot)?
        .plugins
        .catalogs
        .values()
        .map(|catalog| {
            let entries = catalog
                .entries
                .iter()
                .map(|entry| {
                    json!({
                        "id": entry.id, "name": entry.name, "description": entry.description,
                    })
                })
                .collect::<Vec<_>>();
            json!({"id": catalog.id, "name": catalog.name, "entries": entries, "diagnostics":catalog.diagnostics})
        })
        .collect::<Vec<_>>();
    Ok(json!({"version": snapshot.desktop_revision(), "catalogs": items}))
}

fn save_bounded(
    store: &ConfigStore,
    snapshot: &ConfigSnapshot,
    config: &crate::app_config::ConfigFile,
) -> Reply {
    // Cached listings duplicate source paths and are only convenience data.
    // Keep their aggregate below the desktop config egress/ingress ceiling.
    let cache = serde_json::to_vec_pretty(&config.plugins.catalogs)
        .map_err(|_| "invalid_plugin_registry")?;
    let full = serde_json::to_vec_pretty(config).map_err(|_| "invalid_configuration")?;
    if cache.len() > 1024 * 1024 || full.len() > 4 * 1024 * 1024 - 4096 {
        return Err("plugin_package_too_large");
    }
    response(&save(store, snapshot, config)?)
}

pub(crate) fn list(store: &ConfigStore) -> Reply {
    response(&load(store, None)?)
}

async fn load_source(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    source: &Source,
) -> Result<catalog::Catalog, &'static str> {
    store.ensure_writable().map_err(|_| "protected_path")?;
    let vault = McpAuthVault::system(root, store);
    catalog::inspect(
        source,
        || external::gate_current(store, version),
        || vault.github_package_access(true),
    )
    .await
    .map_err(|error| external::intake_failure(store, version, error))
}

pub(crate) async fn add(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    source: &Source,
) -> Reply {
    let snapshot = load(store, Some(version))?;
    let mut config = document(&snapshot)?.clone();
    let source = source.normalized().map_err(|error| error.code())?;
    let entries = &mut config.plugins.catalogs;
    let id = catalog::identity(&source);
    if entries.contains_key(&id) {
        return Err("plugin_catalog_exists");
    }
    if entries.len() >= catalog::CATALOG_LIMIT {
        return Err("plugin_catalog_limit");
    }
    let catalog = load_source(store, root, version, &source).await?;
    let current = load(store, None)?;
    let mut config = document(&current)?.clone();
    if config.plugins.catalogs.contains_key(&id) {
        return Err("version_conflict");
    }
    if config.plugins.catalogs.len() >= catalog::CATALOG_LIMIT {
        return Err("plugin_catalog_limit");
    }
    config.plugins.catalogs.insert(id, catalog);
    save_bounded(store, &current, &config)
}

pub(crate) async fn refresh(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
) -> Reply {
    let snapshot = load(store, Some(version))?;
    let mut config = document(&snapshot)?.clone();
    let saved = config
        .plugins
        .catalogs
        .get_mut(id)
        .ok_or("plugin_catalog_missing")?;
    // Network or validation failure leaves the last browsable snapshot intact.
    let replacement = load_source(store, root, version, &saved.source).await?;
    let current = load(store, None)?;
    let mut next = document(&current)?.clone();
    if serde_json::to_value(next.plugins.catalogs.get(id)).ok()
        != serde_json::to_value(config.plugins.catalogs.get(id)).ok()
    {
        return Err("version_conflict");
    }
    next.plugins.catalogs.insert(id.into(), replacement);
    save_bounded(store, &current, &next)
}

pub(crate) fn remove(store: &ConfigStore, version: &str, id: &str) -> Reply {
    let snapshot = load(store, Some(version))?;
    let mut config = document(&snapshot)?.clone();
    config
        .plugins
        .catalogs
        .remove(id)
        .ok_or("plugin_catalog_missing")?;
    response(&save(store, &snapshot, &config)?)
}

pub(crate) fn select(store: &ConfigStore, version: &str, id: &str, entry_id: &str) -> Reply {
    let snapshot = load(store, None)?;
    let entry = document(&snapshot)?
        .plugins
        .catalogs
        .get(id)
        .ok_or("plugin_catalog_missing")?
        .entries
        .iter()
        .find(|item| item.id == entry_id)
        .ok_or("plugin_catalog_entry_missing")?;
    Ok(json!({"version": version, "source": entry.source}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_catalog_lifecycle_select_is_read_only_and_stale_refresh_does_not_replace_snapshot()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        let root = LocalDataRoot::new(path.join("app"));
        std::fs::create_dir(root.path()).unwrap();
        let store = ConfigStore::new(root.config_path(), None).unwrap();
        let market = path.join("market");
        std::fs::create_dir(&market).unwrap();
        std::fs::write(
            market.join("marketplace.json"),
            br#"{"name":"fixture","plugins":[{"name":"one","source":"./plugins/one"}]}"#,
        )
        .unwrap();
        let initial = list(&store).unwrap();
        let rev = initial["version"].as_str().unwrap();
        assert_eq!(initial["catalogs"], json!([]));
        let made = add(
            &store,
            &root,
            rev,
            &Source::Local {
                path: market.clone(),
            },
        )
        .await
        .unwrap();
        let rev = made["version"].as_str().unwrap();
        let id = made["catalogs"][0]["id"].as_str().unwrap();
        let picked = select(&store, rev, id, "one").unwrap();
        assert_eq!(picked["source"]["subdirectory"], "plugins/one");
        let doc = load(&store, None).unwrap();
        assert!(document(&doc).unwrap().plugins.external.is_empty());
        assert_eq!(doc.desktop_revision(), rev);
        // A broken index cannot erase the saved snapshot.
        std::fs::write(market.join("marketplace.json"), "{ broken").unwrap();
        assert_eq!(
            refresh(&store, &root, rev, id).await,
            Err("invalid_plugin_registry")
        );
        assert_eq!(list(&store).unwrap(), made);
        // A valid index with one unsafe entry isolates that entry and updates
        // the healthy listing. The rejected source cannot be selected.
        std::fs::write(
            market.join("marketplace.json"),
            br#"{"name":"fixture","plugins":[{"name":"escape","source":"../escape"},
                {"name":"two","source":"./plugins/two"}]}"#,
        )
        .unwrap();
        let changed = refresh(&store, &root, rev, id).await.unwrap();
        assert_eq!(changed["catalogs"][0]["entries"][0]["id"], "two");
        assert_eq!(
            changed["catalogs"][0]["diagnostics"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(remove(&store, rev, id), Err("version_conflict"));
        let rev = changed["version"].as_str().unwrap();
        assert_eq!(
            select(&store, rev, id, "one"),
            Err("plugin_catalog_entry_missing")
        );
        assert_eq!(
            select(&store, rev, id, "escape"),
            Err("plugin_catalog_entry_missing")
        );
        assert_eq!(
            select(&store, rev, id, "two").unwrap()["source"]["subdirectory"],
            "plugins/two"
        );
        assert_eq!(remove(&store, rev, id).unwrap()["catalogs"], json!([]));
    }
}
