//! Built-in Agent Plugins 1.0 package and application-owned local skill projection.
use crate::local_data_root::LocalDataRoot;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const CONTEXT7: &str = "context7";
pub const CONTEXT7_SERVER: &str = "clew_context7";
pub const CONTEXT7_ENDPOINT: &str = "https://mcp.context7.com/mcp";
pub const CONTEXT7_TOOLS: &[&str] = &["resolve-library-id", "query-docs"];
pub const CONTEXT7_SKILL: &str = "context7-documentation";
pub const CONTEXT7_SKILL_DESCRIPTION: &str = "Verify current library APIs, framework behavior and code examples against versioned documentation before making changes.";

pub const CONTEXT7_FILES: &[(&str, &str)] = &[
    (
        "plugin.json",
        include_str!("../assets/plugins/context7/plugin.json"),
    ),
    (
        "mcp.json",
        include_str!("../assets/plugins/context7/mcp.json"),
    ),
    (
        "skills/context7-documentation/SKILL.md",
        include_str!("../assets/plugins/context7/skills/context7-documentation/SKILL.md"),
    ),
];

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginSettings {
    pub installed: BTreeMap<String, PluginInstall>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retired_credentials: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub cleanup_pending: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl PluginSettings {
    pub fn is_empty(&self) -> bool {
        self.installed.is_empty() && self.retired_credentials.is_empty() && !self.cleanup_pending
    }
    pub fn enabled(&self, id: &str) -> bool {
        self.installed.get(id).is_some_and(|item| item.enabled)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginInstall {
    pub enabled: bool,
}

pub fn directory(root: &LocalDataRoot) -> PathBuf {
    root.path().join("plugins").join(CONTEXT7)
}

pub fn skill_root(root: &LocalDataRoot) -> PathBuf {
    directory(root).join("skills").join(CONTEXT7_SKILL)
}

pub fn is_direct(path: &Path) -> bool {
    #[cfg(windows)]
    {
        dunce::canonicalize(path).is_ok_and(|canonical| canonical == dunce::simplified(path))
    }
    #[cfg(not(windows))]
    {
        fs::canonicalize(path).is_ok_and(|canonical| canonical == path)
    }
}

pub fn direct_file(path: &Path, max_bytes: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= max_bytes) && is_direct(path)
}

pub fn skill_present(root: &LocalDataRoot) -> bool {
    let file = skill_root(root).join("SKILL.md");
    direct_file(&file, 64 * 1024)
        && fs::read_to_string(file).is_ok_and(|content| content == CONTEXT7_FILES[2].1)
        && direct_file(&directory(root).join("plugin.json"), 64 * 1024)
        && fs::read_to_string(directory(root).join("plugin.json"))
            .is_ok_and(|manifest| manifest == CONTEXT7_FILES[0].1)
}

pub(crate) fn skill_config(root: &Path) -> Option<PathBuf> {
    (root.file_name()?.to_str()? == CONTEXT7_SKILL)
        .then(|| root.ancestors().nth(4).map(|app| app.join("config.json")))
        .flatten()
}

// The catalog reads the one durable desired-state document at each existing refresh boundary.
// No separate mount marker can become stale after a crash or a version conflict.
pub(crate) fn skill_enabled(path: &Path) -> bool {
    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        plugins: PluginSettings,
    }
    let Some(config) = skill_config(path) else {
        return false;
    };
    let Some(root) = config.parent() else {
        return false;
    };
    direct_file(&config, 4 * 1024 * 1024)
        && fs::read(&config)
            .ok()
            .and_then(|data| serde_json::from_slice::<Config>(&data).ok())
            .is_some_and(|doc| doc.plugins.enabled(CONTEXT7))
        && skill_present(&LocalDataRoot::new(root))
}

/// The only server component supported by the embedded M1 package. No OAuth,
/// header templates, executables, or remote registry data are interpreted.
pub fn context7_endpoint(package: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Package {
        #[serde(rename = "$schema")]
        schema: String,
        mcp_servers: BTreeMap<String, Server>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Server {
        #[serde(rename = "type")]
        transport: String,
        url: String,
    }
    let package: Package = serde_json::from_str(package).ok()?;
    if package.schema != "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json"
        || package.mcp_servers.len() != 1
    {
        return None;
    }
    let server = package.mcp_servers.get(CONTEXT7_SERVER)?;
    (server.transport == "streamable-http" && server.url == CONTEXT7_ENDPOINT)
        .then(|| server.url.clone())
}

pub fn mcp_present(root: &LocalDataRoot) -> bool {
    let path = directory(root).join("mcp.json");
    direct_file(&path, 64 * 1024)
        && fs::read_to_string(&path)
            .ok()
            .and_then(|text| context7_endpoint(&text))
            .is_some()
}
