//! Trusted, compiled-in Agent Plugins 1.0 catalog and package/skill identities.
use crate::{
    local_data_root::LocalDataRoot,
    mcp::{McpGitHubToolset, McpPluginHeaders},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub(crate) mod external;
pub(crate) use external::external_skill_snapshot;
pub use external::{
    ExternalCredential, ExternalInstall, ExternalOrigin, ExternalRecovery, external_directory,
    external_skill_enabled, external_skill_identity, external_skill_roots, external_trials,
    external_verified, record_external_success,
};

const MANIFEST: &str = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json";
const MCP_SCHEMA: &str = "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthKind {
    OptionalKey,
    GithubDevice,
    Oauth,
    GoogleWorkspace,
}

#[derive(Clone, Copy, Debug)]
pub enum SettingsKind {
    None,
    ReadOnly,
    GitHub,
    WorkspaceServices,
}

pub struct Builtin {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub description: &'static str,
    pub description_zh: &'static str,
    pub homepage: &'static str,
    pub version: &'static str,
    pub server: &'static str,
    pub endpoint: &'static str,
    pub auth: AuthKind,
    pub settings: SettingsKind,
    pub local_cli: bool,
    pub skill: &'static str,
    pub skill_description: &'static str,
    files: [&'static str; 3],
    pub tools: &'static [ToolGroup],
}
enum ToolGate {
    Always,
    GitHub(McpGitHubToolset),
    WorkspaceDrive,
    WorkspaceGmail,
}
pub struct ToolGroup {
    gate: ToolGate,
    pub read: &'static [&'static str],
    pub write: &'static [&'static str],
}
macro_rules! package {
    ($id:literal, $skill:literal) => {
        package!($id, $skill, "mcp.json")
    };
    ($id:literal, $skill:literal, $component:literal) => {
        [
            include_str!(concat!("../assets/plugins/", $id, "/plugin.json")),
            include_str!(concat!("../assets/plugins/", $id, "/", $component)),
            include_str!(concat!(
                "../assets/plugins/",
                $id,
                "/skills/",
                $skill,
                "/SKILL.md"
            )),
        ]
    };
}
pub static CATALOG: &[Builtin] = &[
    Builtin {
        id: "context7",
        name: "Context7",
        icon: "context7",
        version: "1.0.0",
        description: "Look up the latest official docs and code examples for open-source libraries and frameworks in real time, with no setup.",
        description_zh: "无需配置，即可实时查阅开源库与框架的最新官方文档和代码示例。",
        homepage: "https://context7.com",
        server: "clew_context7",
        endpoint: "https://mcp.context7.com/mcp",
        auth: AuthKind::OptionalKey,
        settings: SettingsKind::None,
        local_cli: false,
        skill: "context7-documentation",
        skill_description: "Verify current library APIs, framework behavior and code examples against versioned documentation before making changes.",
        files: package!("context7", "context7-documentation"),
        tools: &[ToolGroup {
            gate: ToolGate::Always,
            read: &["resolve-library-id", "query-docs"],
            write: &[],
        }],
    },
    Builtin {
        id: "github",
        name: "GitHub",
        icon: "github",
        version: "1.0.0",
        description: "Work with GitHub repositories, issues, and pull requests.",
        description_zh: "查看 GitHub 仓库、Issue 和 PR，需要时也可编辑。",
        homepage: "https://github.com",
        server: "clew_github",
        endpoint: "https://api.githubcopilot.com/mcp/",
        auth: AuthKind::GithubDevice,
        settings: SettingsKind::GitHub,
        local_cli: true,
        skill: "github-workflow",
        skill_description: "Review repositories, investigate issues, and work through pull requests.",
        files: package!("github", "github-workflow"),
        tools: &[
            ToolGroup {
                gate: ToolGate::GitHub(McpGitHubToolset::Repos),
                read: &[
                    "get_file_contents",
                    "get_commit",
                    "list_commits",
                    "list_branches",
                    "search_repositories",
                ],
                write: &[],
            },
            ToolGroup {
                gate: ToolGate::Always,
                read: &["get_me"],
                write: &[],
            },
            ToolGroup {
                gate: ToolGate::GitHub(McpGitHubToolset::Issues),
                read: &["issue_read", "list_issues", "search_issues"],
                write: &["issue_write", "add_issue_comment"],
            },
            ToolGroup {
                gate: ToolGate::GitHub(McpGitHubToolset::PullRequests),
                read: &[
                    "pull_request_read",
                    "list_pull_requests",
                    "search_pull_requests",
                ],
                write: &["create_pull_request", "update_pull_request"],
            },
        ],
    },
    Builtin {
        id: "notion",
        name: "Notion",
        icon: "notion",
        version: "1.0.0",
        description: "Search and read your Notion workspace. Editing is opt-in.",
        description_zh: "搜索和阅读 Notion 工作区，需要时也可编辑。",
        homepage: "https://www.notion.com",
        server: "clew_notion",
        endpoint: "https://mcp.notion.com/mcp",
        auth: AuthKind::Oauth,
        settings: SettingsKind::ReadOnly,
        local_cli: false,
        skill: "notion-workspace",
        skill_description: "Use Notion for workspace research, page reading, and explicit user-approved updates.",
        files: package!("notion", "notion-workspace"),
        tools: &[ToolGroup {
            gate: ToolGate::Always,
            read: &[
                "notion-search",
                "notion-fetch",
                "notion-get-self",
                "notion-get-users",
                "notion-get-comments",
            ],
            write: &[
                "notion-create-pages",
                "notion-update-page",
                "notion-create-comment",
            ],
        }],
    },
    Builtin {
        id: "google-workspace",
        name: "Google Workspace",
        icon: "google-workspace",
        version: "1.0.0",
        description: "Access selected Google Drive and Gmail tools using Google OAuth. Starts read-only.",
        description_zh: "通过 Google 授权 使用 Drive 和 Gmail 工具，默认只读。",
        homepage: "https://developers.google.com/workspace",
        server: "clew_google_workspace",
        endpoint: "",
        auth: AuthKind::GoogleWorkspace,
        settings: SettingsKind::WorkspaceServices,
        local_cli: false,
        skill: "google-workspace-read",
        skill_description: "Find and read Google Drive documents and Gmail threads through the enabled read-only Clew tools.",
        files: package!("google-workspace", "google-workspace-read", "google.json"),
        tools: &[
            ToolGroup {
                gate: ToolGate::WorkspaceDrive,
                read: &["search_files", "read_file_content"],
                write: &["create_file", "upload_file"],
            },
            ToolGroup {
                gate: ToolGate::WorkspaceGmail,
                read: &["search_threads", "get_thread", "extract_attachment"],
                write: &["create_draft", "send_message", "reply"],
            },
        ],
    },
];
pub fn by_id(id: &str) -> Option<&'static Builtin> {
    CATALOG.iter().find(|d| d.id == id)
}
pub fn by_server(id: &str) -> Option<&'static Builtin> {
    CATALOG.iter().find(|d| d.server == id)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Cleanup {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub remove_package: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retired_bearers: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub retire_oauth: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub external_credentials: Vec<ExternalCredential>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub external_digests: Vec<String>,
}
impl Cleanup {
    pub fn is_empty(&self) -> bool {
        !self.remove_package
            && self.retired_bearers.is_empty()
            && !self.retire_oauth
            && self.external_credentials.is_empty()
            && self.external_digests.is_empty()
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PluginSettings {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub invalid: BTreeMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub catalogs: BTreeMap<String, crate::external_plugin_package::catalog::Catalog>,
    pub installed: BTreeMap<String, PluginInstall>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub external: BTreeMap<String, ExternalInstall>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cleanup: BTreeMap<String, Cleanup>,
}
impl<'de> Deserialize<'de> for PluginSettings {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Stored {
            catalogs: BTreeMap<String, serde_json::Value>,
            installed: BTreeMap<String, serde_json::Value>,
            external: BTreeMap<String, serde_json::Value>,
            cleanup: BTreeMap<String, serde_json::Value>,
            invalid: BTreeMap<String, serde_json::Value>,
            retired_credentials: Vec<String>,
            cleanup_pending: bool,
        }
        let Stored {
            catalogs,
            installed,
            external,
            cleanup,
            mut invalid,
            retired_credentials,
            cleanup_pending,
        } = Stored::deserialize(deserializer)?;
        fn decode<T: serde::de::DeserializeOwned>(
            values: BTreeMap<String, serde_json::Value>,
            section: &str,
            invalid: &mut BTreeMap<String, serde_json::Value>,
            valid: impl Fn(&str, &T) -> bool,
        ) -> BTreeMap<String, T> {
            values
                .into_iter()
                .filter_map(
                    |(id, value)| match serde_json::from_value::<T>(value.clone()) {
                        Ok(item) if valid(&id, &item) => Some((id, item)),
                        _ => {
                            invalid.insert(format!("{section}:{id}"), value);
                            None
                        }
                    },
                )
                .collect()
        }
        let catalogs = decode(
            catalogs,
            "catalogs",
            &mut invalid,
            |id, item: &crate::external_plugin_package::catalog::Catalog| {
                crate::external_plugin_package::catalog::valid_saved(&BTreeMap::from([(
                    id.to_owned(),
                    item.clone(),
                )]))
            },
        );
        let installed = decode(
            installed,
            "installed",
            &mut invalid,
            |id, item: &PluginInstall| by_id(id).is_some_and(|p| p.options_valid(&item.options)),
        );
        let external = decode(
            external,
            "external",
            &mut invalid,
            |id, item: &ExternalInstall| {
                by_id(id).is_none() && external::valid_id(id) && item.well_formed()
            },
        );
        let mut cleanup = decode(cleanup, "cleanup", &mut invalid, |_, _: &Cleanup| true);
        if cleanup_pending || !retired_credentials.is_empty() {
            let old = cleanup.entry("context7".into()).or_default();
            old.remove_package |= cleanup_pending;
            old.retired_bearers.extend(retired_credentials);
            old.retired_bearers.sort();
            old.retired_bearers.dedup();
        }
        Ok(Self {
            invalid,
            catalogs,
            installed,
            external,
            cleanup,
        })
    }
}
impl PluginSettings {
    pub fn is_empty(&self) -> bool {
        self.invalid.is_empty()
            && self.catalogs.is_empty()
            && self.installed.is_empty()
            && self.external.is_empty()
            && self.cleanup.is_empty()
    }
    pub fn enabled(&self, id: &str) -> bool {
        self.installed.get(id).is_some_and(|x| x.enabled)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PluginInstall {
    pub enabled: bool,
    #[serde(skip_serializing_if = "PluginOptions::is_empty")]
    pub options: PluginOptions,
}

// Closed vocabulary: no arbitrary header, free-text option or secret-bearing field.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readonly: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolsets: Option<Vec<McpGitHubToolset>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gmail: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_write: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gmail_write: Option<bool>,
}
impl PluginOptions {
    pub fn is_empty(&self) -> bool {
        self.readonly.is_none()
            && self.toolsets.is_none()
            && self.drive.is_none()
            && self.gmail.is_none()
            && self.drive_write.is_none()
            && self.gmail_write.is_none()
    }
    pub fn drive_enabled(&self) -> bool {
        self.drive.unwrap_or(true)
    }
    pub fn gmail_enabled(&self) -> bool {
        self.gmail.unwrap_or(true)
    }
    pub fn drive_write_requested(&self) -> bool {
        self.drive_write == Some(true)
    }
    pub fn gmail_write_requested(&self) -> bool {
        self.gmail_write == Some(true)
    }
    pub fn workspace_services(&self) -> (bool, bool) {
        (self.drive_enabled(), self.gmail_enabled())
    }
    pub fn patch(&mut self, patch: Self) {
        self.readonly = patch.readonly.or(self.readonly);
        if let Some(toolsets) = patch.toolsets {
            self.toolsets = Some(toolsets);
        }
        self.drive = patch.drive.or(self.drive);
        self.gmail = patch.gmail.or(self.gmail);
        self.drive_write = patch.drive_write.or(self.drive_write);
        self.gmail_write = patch.gmail_write.or(self.gmail_write);
    }
}
const DEFAULT_SETS: &[McpGitHubToolset] = &[
    McpGitHubToolset::Repos,
    McpGitHubToolset::Issues,
    McpGitHubToolset::PullRequests,
];

impl Builtin {
    pub fn options_valid(&self, options: &PluginOptions) -> bool {
        if !matches!(self.settings, SettingsKind::WorkspaceServices)
            && (options.drive_write.is_some() || options.gmail_write.is_some())
        {
            return false;
        }
        match self.settings {
            SettingsKind::None => options.is_empty(),
            SettingsKind::ReadOnly => {
                options.toolsets.is_none() && options.drive.is_none() && options.gmail.is_none()
            }
            SettingsKind::GitHub => {
                options.drive.is_none()
                    && options.gmail.is_none()
                    && options.toolsets.as_ref().is_none_or(|sets| {
                        !sets.is_empty()
                            && sets.len() <= DEFAULT_SETS.len()
                            && sets
                                .iter()
                                .enumerate()
                                .all(|(i, set)| !sets[..i].contains(set))
                    })
            }
            SettingsKind::WorkspaceServices => {
                options.readonly.is_none()
                    && options.toolsets.is_none()
                    && (options.drive_enabled() || options.gmail_enabled())
            }
        }
    }
    pub fn toolsets(&self, options: &PluginOptions) -> Vec<McpGitHubToolset> {
        let selected = options.toolsets.as_deref().unwrap_or(DEFAULT_SETS);
        DEFAULT_SETS
            .iter()
            .filter(|set| selected.contains(set))
            .cloned()
            .collect()
    }
    pub fn tools(&self, options: &PluginOptions) -> Vec<String> {
        self.tools_with_workspace_write(options, false, false)
    }

    pub fn tools_with_workspace_write(
        &self,
        options: &PluginOptions,
        can_drive_write: bool,
        can_gmail_write: bool,
    ) -> Vec<String> {
        let toolsets = self.toolsets(options);
        self.tools
            .iter()
            .filter(|group| match &group.gate {
                ToolGate::Always => true,
                ToolGate::GitHub(set) => toolsets.contains(set),
                ToolGate::WorkspaceDrive => options.drive_enabled(),
                ToolGate::WorkspaceGmail => options.gmail_enabled(),
            })
            .flat_map(|group| {
                let write = match group.gate {
                    ToolGate::WorkspaceDrive => can_drive_write && options.drive_write_requested(),
                    ToolGate::WorkspaceGmail => can_gmail_write && options.gmail_write_requested(),
                    _ => options.readonly == Some(false),
                };
                group
                    .read
                    .iter()
                    .chain(if write { group.write } else { &[] })
            })
            .map(|tool| (*tool).into())
            .collect()
    }
    pub fn headers(&self, options: &PluginOptions) -> Option<McpPluginHeaders> {
        matches!(self.settings, SettingsKind::GitHub).then(|| McpPluginHeaders {
            custom: BTreeMap::new(),
            readonly: options.readonly.unwrap_or(true),
            toolsets: self.toolsets(options),
        })
    }
    pub fn directory(&self, root: &LocalDataRoot) -> PathBuf {
        root.path().join("plugins").join(self.id)
    }
    pub fn skill_root(&self, root: &LocalDataRoot) -> PathBuf {
        self.directory(root).join("skills").join(self.skill)
    }
    fn component_name(&self) -> &'static str {
        if self.auth == AuthKind::GoogleWorkspace {
            "google.json"
        } else {
            "mcp.json"
        }
    }
    pub fn package(&self) -> [(PathBuf, &'static str); 3] {
        [
            ("plugin.json".into(), self.files[0]),
            (self.component_name().into(), self.files[1]),
            (
                Path::new("skills").join(self.skill).join("SKILL.md"),
                self.files[2],
            ),
        ]
    }
    pub fn valid_package(&self) -> bool {
        let (Ok(manifest), Ok(mcp)) = (
            serde_json::from_str::<serde_json::Value>(self.files[0]),
            serde_json::from_str::<serde_json::Value>(self.files[1]),
        ) else {
            return false;
        };
        if manifest["$schema"] != MANIFEST
            || manifest["name"] != self.id
            || manifest["version"] != self.version
        {
            return false;
        }
        if self.auth == AuthKind::GoogleWorkspace {
            // This Clew bridge is not a portable stdio server supplied by Google.
            return mcp
                == serde_json::json!({"formatVersion":1,"kind":"google-workspace","profile":self.id});
        }
        mcp["$schema"] == MCP_SCHEMA
            && mcp["mcpServers"]
                .as_object()
                .is_some_and(|servers| servers.len() == 1)
            && mcp["mcpServers"][self.server]["type"] == "streamable-http"
            && mcp["mcpServers"][self.server]["url"] == self.endpoint
    }
    pub fn skill_present(&self, root: &LocalDataRoot) -> bool {
        matches_file(&self.skill_root(root).join("SKILL.md"), self.files[2])
            && (matches_file(&self.directory(root).join("plugin.json"), self.files[0])
                || self.legacy_google_package(root))
    }
    // Accept only the exact bundled v1 package on existing installations. Its metadata never supplies commands or credentials.
    fn legacy_google_package(&self, root: &LocalDataRoot) -> bool {
        if self.auth != AuthKind::GoogleWorkspace {
            return false;
        }
        [
            (
                "plugin.json",
                [
                    164, 61, 63, 137, 151, 120, 69, 135, 178, 158, 27, 190, 155, 234, 245, 189,
                    174, 225, 43, 165, 153, 199, 99, 43, 9, 182, 14, 244, 4, 91, 244, 211,
                ],
            ),
            (
                "guided-cli.json",
                [
                    89, 155, 139, 200, 87, 10, 74, 130, 5, 215, 9, 86, 183, 248, 211, 96, 122, 112,
                    9, 6, 88, 192, 120, 144, 147, 51, 23, 196, 70, 16, 228, 3,
                ],
            ),
        ]
        .iter()
        .all(|(file, digest)| {
            let path = self.directory(root).join(file);
            direct_file(&path, 65536)
                && fs::read_to_string(path).is_ok_and(|v| {
                    ring::digest::digest(&ring::digest::SHA256, v.replace("\r\n", "\n").as_bytes())
                        .as_ref()
                        == digest
                })
        })
    }
    pub fn mcp_present(&self, root: &LocalDataRoot) -> bool {
        self.legacy_google_package(root)
            || matches_file(
                &self.directory(root).join(self.component_name()),
                self.files[1],
            )
    }
}
pub fn is_direct(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let mut anchor = path;
    for ancestor in path.ancestors() {
        if ancestor.file_name().is_some_and(|name| name == "plugins") {
            anchor = ancestor;
        }
    }
    // The OS-owned data-root ancestors can contain /var aliases or directory junctions.
    // Package-owned descendants must still be ordinary nodes; never follow an embedded link.
    let mut current = anchor.to_path_buf();
    let ordinary = |p: &Path| {
        fs::symlink_metadata(p).is_ok_and(|m| {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                !m.file_type().is_symlink() && m.file_attributes() & 0x400 == 0
            }
            #[cfg(not(windows))]
            {
                !m.file_type().is_symlink()
            }
        })
    };
    if !ordinary(&current) {
        return false;
    }
    let Ok(tail) = path.strip_prefix(anchor) else {
        return false;
    };
    for part in tail.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return false;
        }
        current.push(part);
        if !ordinary(&current) {
            return false;
        }
    }
    true
}

pub fn same_skill_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        dunce::simplified(a)
            .to_string_lossy()
            .eq_ignore_ascii_case(&dunce::simplified(b).to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub fn skill_path_within(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        let path = dunce::simplified(path);
        let root = dunce::simplified(root);
        let prefix: Vec<_> = root.components().collect();
        let parts: Vec<_> = path.components().collect();
        parts.len() >= prefix.len()
            && parts.iter().zip(prefix).all(|(a, b)| {
                a.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
            })
    }
    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
}

fn direct_file(path: &Path, max_bytes: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= max_bytes) && is_direct(path)
}
fn matches_file(path: &Path, expected: &str) -> bool {
    direct_file(path, 64 * 1024)
        && fs::read_to_string(path).is_ok_and(|data| {
            data == expected || data.replace("\r\n", "\n") == expected.replace("\r\n", "\n")
        })
}
pub fn skill_identity(path: &Path) -> Option<(&'static Builtin, &Path)> {
    let builtin = by_id(path.ancestors().nth(2)?.file_name()?.to_str()?)?;
    (path.file_name()?.to_str()? == builtin.skill
        && path.parent()?.file_name()?.to_str()? == "skills"
        && path.ancestors().nth(3)?.file_name()?.to_str()? == "plugins")
        .then_some((builtin, path.ancestors().nth(4)?))
}
pub(crate) fn skill_config(path: &Path) -> Option<PathBuf> {
    skill_identity(path).map(|(_, root)| root.join("config.json"))
}
pub(crate) fn skill_enabled(path: &Path) -> bool {
    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        plugins: PluginSettings,
    }
    let Some((builtin, root)) = skill_identity(path) else {
        return false;
    };
    let config = root.join("config.json");
    direct_file(&config, 4 * 1024 * 1024)
        && fs::read(&config)
            .ok()
            .and_then(|data| serde_json::from_slice::<Config>(&data).ok())
            .is_some_and(|doc| doc.plugins.enabled(builtin.id))
        && builtin.skill_present(&LocalDataRoot::new(root))
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn invalid_installed_entry_keeps_healthy_plugin_and_preserves_raw_for_repair() {
        let raw = json!({
            "future": true,
            "installed":{"context7":{"enabled":true,"future":1},"notion":{"enabled":"broken"}},
            "external":{"bad":{"enabled":true}},
            "cleanup":{}
        });
        let settings: PluginSettings = serde_json::from_value(raw).unwrap();
        assert!(settings.enabled("context7"));
        assert_eq!(settings.invalid.len(), 2);
        let reread: PluginSettings =
            serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert!(reread.enabled("context7"));
        assert_eq!(reread.invalid.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn host_parent_alias_allowed_but_links_inside_managed_package_rejected() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("real/plugins/example/skills")).unwrap();
        fs::write(root.join("real/plugins/example/skills/SKILL.md"), b"inert").unwrap();
        symlink(root.join("real"), root.join("alias")).unwrap();
        assert!(is_direct(
            &root.join("alias/plugins/example/skills/SKILL.md")
        ));
        symlink(
            root.join("real/plugins/example/skills"),
            root.join("real/plugins/example/linked"),
        )
        .unwrap();
        assert!(!is_direct(
            &root.join("alias/plugins/example/linked/SKILL.md")
        ));
    }
}
