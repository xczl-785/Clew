//! The portable wire shape is an allowlisted projection, never a serialized AppConfig.
//! No disk, network, credential store, or installation authority is reachable here.

use clew::{
    external_plugin_package::{valid_digest, valid_plugin_id, valid_server_id, valid_tool},
    plugins::{self, ExternalOrigin, PluginOptions, SettingsKind},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const FORMAT: &str = "clew-plugin-desired-state";
const VERSION: u32 = 1;
// The Desktop query frame also carries the JSON as an escaped string.
pub(crate) const MAX_PORTABLE_BYTES: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PortableFile {
    format: String,
    format_version: u32,
    plugins: Vec<PortablePlugin>,
    #[serde(skip)]
    rejected: Vec<(String, &'static str)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum PortablePlugin {
    Builtin {
        id: String,
        enabled: bool,
        #[serde(default, skip_serializing_if = "PluginOptions::is_empty")]
        options: PluginOptions,
    },
    External {
        id: String,
        enabled: bool,
        source: PortableSource,
        tools: Vec<PortableToolSelection>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum PortableSource {
    Github {
        repository: String,
        commit: String,
        digest: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subdirectory: Option<String>,
    },
    Local {
        digest: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PortableToolSelection {
    pub server_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enabled_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied_tools: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ImportDisposition {
    Add,
    Update,
    Skip,
    Conflict,
    NeedsReviewUpdate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImportPlan {
    pub rows: Vec<ImportRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImportRow {
    pub id: String,
    pub disposition: ImportDisposition,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desired: Option<PortablePlugin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<PortablePlugin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

fn looks_like_credential(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    // Prevent common credential formats from masquerading as a package identity.
    // This is not a secret scanner: structural projection is the security boundary.
    [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "ya29.",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
        || lower.starts_with("sk-") && value.len() >= 24
        || value.starts_with("eyJ") && value.bytes().filter(|&b| b == b'.').count() == 2
}

fn contains_credentials(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(s) => looks_like_credential(s),
        serde_json::Value::Array(values) => values.iter().any(contains_credentials),
        serde_json::Value::Object(values) => values.iter().any(|(key, value)| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "token"
                    | "access_token"
                    | "refresh_token"
                    | "apikey"
                    | "api_key"
                    | "secret"
                    | "password"
                    | "authorization"
                    | "credentials"
                    | "pat"
                    | "bearer_ref"
                    | "authreceipt"
            ) || contains_credentials(value)
        }),
        _ => false,
    }
}

impl PortableSource {
    pub(crate) fn digest(&self) -> &str {
        match self {
            Self::Github { digest, .. } | Self::Local { digest } => digest,
        }
    }

    fn is_valid(&self) -> bool {
        if !valid_digest(self.digest()) {
            return false;
        }
        match self {
            Self::Github {
                repository,
                commit,
                reference,
                subdirectory,
                ..
            } => {
                ExternalOrigin::valid_github_lock(repository, commit, reference.as_deref())
                    && subdirectory.as_deref().is_none_or(|path| {
                        clew::external_plugin_package::valid_subdirectory(path)
                            && path.split('/').all(|part| !looks_like_credential(part))
                    })
                    && repository
                        .trim_start_matches("https://github.com/")
                        .split('/')
                        .all(|part| !looks_like_credential(part))
            }
            Self::Local { .. } => true,
        }
    }
}

impl PortablePlugin {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Builtin { id, .. } | Self::External { id, .. } => id,
        }
    }

    fn validate_and_normalize(&mut self) -> Result<(), &'static str> {
        match self {
            Self::Builtin { id, options, .. } => {
                let builtin = plugins::by_id(id).ok_or("unknown_builtin_plugin")?;
                if !builtin.options_valid(options) {
                    return Err("invalid_builtin_options");
                }
                // Freeze effective, closed options; omitted defaults and their explicit
                // equivalents should not create a spurious change in an import preview.
                match builtin.settings {
                    SettingsKind::None => {}
                    SettingsKind::ReadOnly => {
                        options.readonly = Some(options.readonly.unwrap_or(true));
                    }
                    SettingsKind::GitHub => {
                        options.readonly = Some(options.readonly.unwrap_or(true));
                        options.toolsets = Some(builtin.toolsets(options));
                    }
                    SettingsKind::WorkspaceServices => {
                        options.drive = Some(options.drive_enabled());
                        options.gmail = Some(options.gmail_enabled());
                        // Portable write intent is never local proof of an authorized scope.
                        options.drive_write = Some(options.drive_write_requested());
                        options.gmail_write = Some(options.gmail_write_requested());
                    }
                }
            }
            Self::External {
                id, source, tools, ..
            } => {
                if !valid_plugin_id(id)
                    || looks_like_credential(id)
                    || plugins::by_id(id).is_some()
                    || plugins::by_server(id).is_some()
                {
                    return Err("invalid_external_plugin_id");
                }
                if let PortableSource::Github { repository, .. } = source {
                    let trimmed = repository.trim_end_matches('/');
                    *repository = trimmed.strip_suffix(".git").unwrap_or(trimmed).to_owned();
                }
                if !source.is_valid() {
                    return Err("invalid_external_plugin_source");
                }
                let mut servers = BTreeSet::new();
                for selection in tools.iter_mut() {
                    if !valid_server_id(&selection.server_id)
                        || looks_like_credential(&selection.server_id)
                        || !servers.insert(selection.server_id.to_ascii_lowercase())
                        || (selection.enabled_tools.is_empty() == selection.denied_tools.is_none())
                    {
                        return Err("invalid_external_tool_selection");
                    }
                    let names = selection
                        .denied_tools
                        .as_mut()
                        .unwrap_or(&mut selection.enabled_tools);
                    if names
                        .iter()
                        .any(|tool| !valid_tool(tool) || looks_like_credential(tool))
                    {
                        return Err("invalid_external_tool_selection");
                    }
                    names.sort_unstable();
                    if names.windows(2).any(|pair| pair[0] == pair[1]) {
                        return Err("invalid_external_tool_selection");
                    }
                }
                tools.sort_unstable_by(|a, b| a.server_id.cmp(&b.server_id));
            }
        }
        Ok(())
    }
}

impl PortableFile {
    pub(crate) fn new(plugins: Vec<PortablePlugin>) -> Result<Self, &'static str> {
        Self {
            format: FORMAT.into(),
            format_version: VERSION,
            plugins,
            rejected: Vec::new(),
        }
        .validate_and_normalize()
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > MAX_PORTABLE_BYTES {
            return Err("plugin_state_too_large");
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Input {
            format: String,
            format_version: u32,
            plugins: Vec<serde_json::Value>,
        }
        let input: Input = clew::external_plugin_package::strict_json(
            bytes,
            clew::external_plugin_package::IntakeError::InvalidPackage,
        )
        .map_err(|_| "invalid_plugin_state")?;
        if input.format != FORMAT || input.format_version != VERSION {
            return Err("unsupported_plugin_state_format");
        }
        let mut plugins = Vec::new();
        let mut rejected = Vec::new();
        let mut ids = BTreeSet::new();
        let reserved: BTreeSet<_> = input
            .plugins
            .iter()
            .filter_map(|v| v.get("id").and_then(|v| v.as_str()).map(str::to_owned))
            .collect();
        let diagnostic_id = |index: usize| {
            let mut id = format!("invalid-entry-{}", index + 1);
            while reserved.contains(&id) {
                id.push_str("-x");
            }
            id
        };
        for (index, mut node) in input.plugins.into_iter().enumerate() {
            let id = node
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|id| valid_plugin_id(id) && !looks_like_credential(id))
                .map(str::to_owned)
                .unwrap_or_else(|| diagnostic_id(index));
            if !ids.insert(id.clone()) {
                rejected.push((diagnostic_id(index), "duplicate_plugin_id"));
                continue;
            }
            // Unknown future fields are ignored, but cannot carry credential-shaped data.
            let result = if contains_credentials(&node) {
                Err("plugin_state_contains_credentials")
            } else {
                // The portable read boundary is forward-compatible, but the
                // local plugin-options edit API remains a closed vocabulary.
                if let Some(options) = node.get_mut("options").and_then(|v| v.as_object_mut()) {
                    options.retain(|key, _| {
                        matches!(
                            key.as_str(),
                            "readonly"
                                | "toolsets"
                                | "drive"
                                | "gmail"
                                | "drive_write"
                                | "gmail_write"
                        )
                    });
                }
                serde_json::from_value::<PortablePlugin>(node)
                    .map_err(|_| "invalid_plugin_entry")
                    .and_then(|mut entry| {
                        entry.validate_and_normalize()?;
                        Ok(entry)
                    })
            };
            match result {
                Ok(entry) => plugins.push(entry),
                Err(reason) => rejected.push((id, reason)),
            }
        }
        plugins.sort_unstable_by(|a, b| a.id().cmp(b.id()));
        Ok(Self {
            format: input.format,
            format_version: input.format_version,
            plugins,
            rejected,
        })
    }

    fn validate_and_normalize(mut self) -> Result<Self, &'static str> {
        if self.format != FORMAT || self.format_version != VERSION {
            return Err("unsupported_plugin_state_format");
        }
        let mut ids = BTreeSet::new();
        for entry in &mut self.plugins {
            entry.validate_and_normalize()?;
            if !ids.insert(entry.id().to_owned()) {
                return Err("duplicate_plugin_id");
            }
        }
        self.plugins.sort_unstable_by(|a, b| a.id().cmp(b.id()));
        Ok(self)
    }

    pub(crate) fn to_json(&self) -> Result<String, &'static str> {
        // Use the same byte bound in both directions, including formatting overhead.
        let mut json =
            serde_json::to_string_pretty(self).map_err(|_| "plugin_state_write_failed")?;
        json.push('\n');
        if json.len() > MAX_PORTABLE_BYTES {
            return Err("plugin_state_too_large");
        }
        Ok(json)
    }

    pub(crate) fn entries(&self) -> &[PortablePlugin] {
        &self.plugins
    }

    /// Only incoming records receive rows: an absent entry never means removal.
    /// `blocked` carries read-only occupancy facts from the one authoritative config snapshot.
    pub(crate) fn diff(
        &self,
        current: &Self,
        blocked: &BTreeMap<String, &'static str>,
    ) -> ImportPlan {
        let current: BTreeMap<_, _> = current
            .entries()
            .iter()
            .map(|entry| (entry.id(), entry))
            .collect();
        let mut rows: Vec<_> = self
            .entries()
            .iter()
            .map(|entry| {
                let previous = current.get(entry.id()).copied();
                let (disposition, reason) = match (blocked.get(entry.id()), previous) {
                    (Some(&"needs_review_update"), _) => (
                        ImportDisposition::NeedsReviewUpdate,
                        Some("needs_review_update"),
                    ),
                    (Some(reason), _) => (ImportDisposition::Conflict, Some(*reason)),
                    (None, Some(old)) if old == entry => (ImportDisposition::Skip, None),
                    (None, Some(_)) => (ImportDisposition::Update, None),
                    (None, None) => (ImportDisposition::Add, None),
                };
                ImportRow {
                    id: entry.id().to_owned(),
                    disposition,
                    desired: Some(entry.clone()),
                    previous: previous.cloned(),
                    reason,
                }
            })
            .collect();
        rows.extend(self.rejected.iter().map(|(id, reason)| ImportRow {
            id: id.clone(),
            disposition: ImportDisposition::Conflict,
            desired: None,
            previous: None,
            reason: Some(reason),
        }));
        ImportPlan { rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn builtin(id: &str, enabled: bool) -> PortablePlugin {
        PortablePlugin::Builtin {
            id: id.into(),
            enabled,
            options: PluginOptions::default(),
        }
    }

    fn external(id: &str, source: PortableSource) -> PortablePlugin {
        PortablePlugin::External {
            id: id.into(),
            enabled: true,
            source,
            tools: vec![PortableToolSelection {
                server_id: "demo_service".into(),
                enabled_tools: vec!["search".into(), "get.doc".into()],
                denied_tools: None,
            }],
        }
    }

    fn local() -> PortableSource {
        PortableSource::Local {
            digest: "ab".repeat(32),
        }
    }

    fn github() -> PortableSource {
        PortableSource::Github {
            repository: "https://github.com/demo/example.repo".into(),
            commit: "fc".repeat(20),
            digest: "33".repeat(32),
            reference: None,
            subdirectory: None,
        }
    }

    fn with_one(entry: Value) -> Value {
        json!({"format": FORMAT, "formatVersion": VERSION, "plugins": [entry]})
    }

    fn decode(value: &Value) -> Result<PortableFile, &'static str> {
        PortableFile::parse(&serde_json::to_vec(value).unwrap())
    }

    #[test]
    fn egress_is_a_closed_projection_and_reimports_normalized() {
        let google = PortablePlugin::Builtin {
            id: "google-workspace".into(),
            enabled: true,
            options: PluginOptions {
                drive: Some(false),
                gmail: Some(true),
                ..PluginOptions::default()
            },
        };
        let file = PortableFile::new(vec![
            builtin("notion", false),
            google,
            external("sample-local", local()),
            external("sample-github", github()),
        ])
        .unwrap();
        let json = file.to_json().unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value,
            json!({"format": FORMAT, "formatVersion": VERSION, "plugins": [
                {"kind":"builtin","id":"google-workspace","enabled":true,"options":{"drive":false,"gmail":true,"drive_write":false,"gmail_write":false}},
                {"kind":"builtin","id":"notion","enabled":false,"options":{"readonly":true}},
                {"kind":"external","id":"sample-github","enabled":true,
                    "source":{"kind":"github","repository":"https://github.com/demo/example.repo","commit":"fc".repeat(20),"digest":"33".repeat(32)},
                    "tools":[{"serverId":"demo_service","enabledTools":["get.doc","search"]}]},
                {"kind":"external","id":"sample-local","enabled":true,"source":{"kind":"local","digest":"ab".repeat(32)},
                    "tools":[{"serverId":"demo_service","enabledTools":["get.doc","search"]}]}
            ]})
        );
        for forbidden in [
            "token",
            "bearer",
            "credential",
            "apiKey",
            "authReceipt",
            "endpoint",
            "/Users/",
            "C:\\",
        ] {
            assert!(
                !json.contains(forbidden),
                "unexpected portable field {forbidden}"
            );
        }
        assert_eq!(PortableFile::parse(json.as_bytes()).unwrap(), file);
    }

    #[test]
    fn strict_input_rejects_secret_fields_wrong_types_and_versions() {
        let source = serde_json::to_value(local()).unwrap();
        let entry =
            json!({"kind":"external","id":"demo","enabled":true,"source":source,"tools":[]});
        for forbidden in [
            "api_key",
            "pat",
            "access_token",
            "refresh_token",
            "bearer_ref",
            "authReceipt",
        ] {
            let mut payload = entry.clone();
            payload[forbidden] = json!("not-exportable");
            let decoded = decode(&with_one(payload)).unwrap();
            assert!(decoded.entries().is_empty(), "{forbidden}");
            assert_eq!(decoded.rejected[0].1, "plugin_state_contains_credentials");
        }
        let mut absolute = entry.clone();
        absolute["source"]["path"] = json!("/Users/example/local-plugin");
        let decoded = decode(&with_one(absolute)).unwrap();
        assert!(!decoded.to_json().unwrap().contains("/Users/"));
        let mut cross_owner = entry;
        cross_owner["source"] = json!({"kind":"github","repository":"https://alice:token@evil.test/example",
            "commit":"10".repeat(20),"digest":"10".repeat(32)});
        assert_eq!(
            decode(&with_one(cross_owner)).unwrap().rejected[0].1,
            "invalid_external_plugin_source"
        );
        let mut future = with_one(json!({"kind":"builtin","id":"github","enabled":true}));
        future["formatVersion"] = json!(2);
        assert_eq!(decode(&future), Err("unsupported_plugin_state_format"));
        future["formatVersion"] = json!("1");
        assert_eq!(decode(&future), Err("invalid_plugin_state"));
        assert_eq!(
            PortableFile::parse(br#"{"format":"clew-plugin-desired-state","formatVersion":1,"formatVersion":1,"plugins":[]}"#),
            Err("invalid_plugin_state")
        );
        assert_eq!(
            PortableFile::parse(&vec![b' '; MAX_PORTABLE_BYTES + 1]),
            Err("plugin_state_too_large")
        );
    }

    #[test]
    fn names_lock_and_allowlists_never_accept_paths_wildcards_or_duplicates() {
        for id in [
            "../demo",
            "CONTEXT7",
            "context7",
            "clew_github",
            "ghp_credential",
        ] {
            assert_eq!(
                PortableFile::new(vec![external(id, local())]),
                Err("invalid_external_plugin_id")
            );
        }
        let mut entry = external("example", github());
        let PortablePlugin::External { source, .. } = &mut entry else {
            unreachable!()
        };
        let PortableSource::Github { commit, .. } = source else {
            unreachable!()
        };
        *commit = "refs/heads/main".into();
        assert_eq!(
            PortableFile::new(vec![entry]),
            Err("invalid_external_plugin_source")
        );
        for values in [
            vec!["*"],
            vec!["get.*"],
            vec!["read", "read"],
            vec!["C:/Users/pat"],
            vec!["github_pat_credential"],
        ] {
            let mut entry = external("example", local());
            let PortablePlugin::External { tools, .. } = &mut entry else {
                unreachable!()
            };
            tools[0].enabled_tools = values.into_iter().map(str::to_owned).collect();
            assert_eq!(
                PortableFile::new(vec![entry]),
                Err("invalid_external_tool_selection")
            );
        }
        assert_eq!(
            PortableFile::new(vec![builtin("github", true), builtin("github", false)]),
            Err("duplicate_plugin_id")
        );
    }

    #[test]
    fn closed_builtin_options_keep_existing_presets_and_ignore_implicit_default_differences() {
        let defaults = PortableFile::new(vec![builtin("github", true)]).unwrap();
        let mut declared = with_one(json!({
            "kind":"builtin", "id":"github", "enabled":true,
            "options":{"readonly":true,"toolsets":["pull_requests","issues","repos"]}
        }));
        let explicit = decode(&declared).unwrap();
        assert_eq!(defaults, explicit);
        assert_eq!(
            explicit.diff(&defaults, &BTreeMap::new()).rows[0].disposition,
            ImportDisposition::Skip
        );
        declared["plugins"][0]["options"]["token"] = json!("do-not-import");
        assert_eq!(
            decode(&declared).unwrap().rejected[0].1,
            "plugin_state_contains_credentials"
        );

        let workspace = with_one(json!({
            "kind":"builtin", "id":"google-workspace", "enabled":true,
            "options":{"drive":false,"gmail":false}
        }));
        assert_eq!(
            decode(&workspace).unwrap().rejected[0].1,
            "invalid_builtin_options"
        );
    }

    #[test]
    fn old_workspace_files_default_both_write_intents_off_without_receipts() {
        let old = with_one(json!({
            "kind":"builtin", "id":"google-workspace", "enabled":true,
            "options":{"drive":true,"gmail":true}
        }));
        let previous = decode(&old).unwrap();
        let written: Value = serde_json::from_str(&previous.to_json().unwrap()).unwrap();
        assert_eq!(
            written["plugins"][0]["options"]["drive_write"],
            json!(false)
        );
        assert_eq!(
            written["plugins"][0]["options"]["gmail_write"],
            json!(false)
        );

        let mut desired = written;
        desired["plugins"][0]["options"]["gmail_write"] = json!(true);
        let desired = decode(&desired).unwrap();
        let PortablePlugin::Builtin { options, .. } = &desired.entries()[0] else {
            unreachable!("the entry was explicitly a built-in")
        };
        assert!(options.gmail_write_requested());
        assert!(!options.drive_write_requested());
        let plugin = plugins::by_id("google-workspace").unwrap();
        assert!(
            !plugin
                .tools(options)
                .iter()
                .any(|tool| tool == "create_draft")
        );
        assert!(
            plugin
                .tools_with_workspace_write(options, false, true)
                .iter()
                .any(|tool| tool == "create_draft")
        );
        assert_eq!(
            desired.diff(&previous, &BTreeMap::new()).rows[0].disposition,
            ImportDisposition::Update
        );

        let other = with_one(json!({
            "kind":"builtin", "id":"notion", "enabled":true,
            "options":{"gmail_write":true}
        }));
        assert_eq!(
            decode(&other).unwrap().rejected[0].1,
            "invalid_builtin_options"
        );
    }

    #[test]
    fn server_id_case_aliases_cannot_both_appear_in_a_portable_allowlist() {
        let mut entry = external("example", local());
        let PortablePlugin::External { tools, .. } = &mut entry else {
            unreachable!("the entry was explicitly external")
        };
        tools.push(PortableToolSelection {
            server_id: "DEMO_SERVICE".into(),
            enabled_tools: vec!["find".into()],
            denied_tools: None,
        });
        let raw = with_one(serde_json::to_value(&entry).unwrap());
        assert_eq!(
            decode(&raw).unwrap().rejected[0].1,
            "invalid_external_tool_selection"
        );
        assert_eq!(
            PortableFile::new(vec![entry]),
            Err("invalid_external_tool_selection")
        );
    }

    #[test]
    fn github_location_is_not_an_open_url_or_plaintext_token_channel() {
        for repository in [
            "https://github.com/example/project/",
            "https://github.com/example/project.git",
            "https://github.com/example/project.git/",
        ] {
            let file = PortableFile::new(vec![external(
                "external",
                PortableSource::Github {
                    repository: repository.into(),
                    commit: "ba".repeat(20),
                    digest: "af".repeat(32),
                    reference: None,
                    subdirectory: None,
                },
            )])
            .unwrap();
            let value: Value = serde_json::from_str(&file.to_json().unwrap()).unwrap();
            assert_eq!(
                value["plugins"][0]["source"]["repository"],
                "https://github.com/example/project"
            );
        }
        for repository in [
            "https://github.com/example/project.git.git",
            "https://github.com/example/project?api_key=secret",
            "https://github.com/example/project#token",
            "https://example@github.com/example/project",
            "https://github.com/example/project/../../",
            "https://github.com/example/github_pat_credential",
        ] {
            assert_eq!(
                PortableFile::new(vec![external(
                    "external",
                    PortableSource::Github {
                        repository: repository.into(),
                        commit: "ba".repeat(20),
                        digest: "af".repeat(32),
                        reference: None,
                        subdirectory: None,
                    }
                )]),
                Err("invalid_external_plugin_source")
            );
        }
    }

    #[test]
    fn git_tracking_reference_is_bounded_non_secret_and_cannot_redirect_a_pin() {
        let mut draft = with_one(json!({
            "kind":"external","id":"demo","enabled":true,"tools":[],
            "source":{"kind":"github","repository":"https://github.com/org/pkg",
                "commit":"fc".repeat(20),"digest":"dd".repeat(32)}
        }));
        let accepted = decode(&draft).unwrap();
        assert!(!accepted.to_json().unwrap().contains("reference"));
        for good in [
            "release/v2".to_string(),
            "v1.2.3".to_string(),
            "fc".repeat(20),
        ] {
            draft["plugins"][0]["source"]["reference"] = json!(good);
            let accepted = decode(&draft).unwrap();
            let wire: Value = serde_json::from_str(&accepted.to_json().unwrap()).unwrap();
            assert_eq!(wire["plugins"][0]["source"]["reference"], good);
        }
        for bad in [
            "".to_string(),
            "release/../main".to_string(),
            "https://other.example/main".to_string(),
            "main?token=not-a-ref".to_string(),
            "release/github_pat_not-a-ref".to_string(),
            "ad".repeat(20),
            "x".repeat(201),
        ] {
            draft["plugins"][0]["source"]["reference"] = json!(bad);
            assert_eq!(
                decode(&draft).unwrap().rejected[0].1,
                "invalid_external_plugin_source"
            );
        }
    }

    #[test]
    fn github_catalog_subdirectory_round_trips_and_old_files_keep_the_root() {
        let mut draft = with_one(json!({
            "kind":"external","id":"demo","enabled":true,"tools":[],
            "source":{"kind":"github","repository":"https://github.com/org/pkg",
                "commit":"fc".repeat(20),"digest":"dd".repeat(32)}
        }));
        assert!(
            !decode(&draft)
                .unwrap()
                .to_json()
                .unwrap()
                .contains("subdirectory")
        );
        draft["plugins"][0]["source"]["subdirectory"] = json!("plugins/demo");
        let wire: Value =
            serde_json::from_str(&decode(&draft).unwrap().to_json().unwrap()).unwrap();
        assert_eq!(wire["plugins"][0]["source"]["subdirectory"], "plugins/demo");
        for path in [
            "plugins/../demo",
            "plugins/%2e%2e",
            "plugins/github_pat_secret",
        ] {
            draft["plugins"][0]["source"]["subdirectory"] = json!(path);
            assert_eq!(
                decode(&draft).unwrap().rejected[0].1,
                "invalid_external_plugin_source"
            );
        }
    }

    #[test]
    fn preview_does_not_remove_or_modify_current_and_explains_all_dispositions() {
        let current = PortableFile::new(vec![
            builtin("github", false),
            builtin("notion", true),
            builtin("context7", true),
        ])
        .unwrap();
        let incoming = PortableFile::new(vec![
            builtin("github", true),
            builtin("notion", true),
            external("local-copy", local()),
            external("remote-copy", github()),
        ])
        .unwrap();
        let blocked = BTreeMap::from([("remote-copy".into(), "manual_mcp_conflict")]);
        let plan = incoming.diff(&current, &blocked);
        assert_eq!(
            plan.rows
                .iter()
                .map(|row| (row.id.as_str(), row.disposition, row.reason))
                .collect::<Vec<_>>(),
            [
                ("github", ImportDisposition::Update, None),
                ("local-copy", ImportDisposition::Add, None),
                ("notion", ImportDisposition::Skip, None),
                (
                    "remote-copy",
                    ImportDisposition::Conflict,
                    Some("manual_mcp_conflict")
                )
            ]
        );
        assert_eq!(
            plan.rows[0].previous.as_ref(),
            current
                .entries()
                .iter()
                .find(|entry| entry.id() == "github")
        );
        assert_eq!(
            plan.rows[0].desired.as_ref().unwrap(),
            incoming
                .entries()
                .iter()
                .find(|entry| entry.id() == "github")
                .unwrap()
        );
        assert_eq!(current.entries()[0], builtin("context7", true));
    }
    #[test]
    fn future_fields_and_short_sk_names_survive_while_bad_entries_are_isolated() {
        let input = json!({"format":FORMAT,"formatVersion":VERSION,"future":{"revision":2},"plugins":[
            {"kind":"external","id":"sk-learn","enabled":true,
             "source":{"kind":"github","repository":"https://github.com/demo/example.git/",
                "commit":"a".repeat(40),"digest":"b".repeat(64),"future":true},"tools":[],"future":"value"},
            {"kind":"builtin","id":"notion","enabled":"wrong"},
            {"kind":"external","id":"secret-entry","enabled":true,"apiKey":"never-copy",
                "source":{"kind":"local","digest":"b".repeat(64)},"tools":[]},
            {"kind":"builtin","id":"context7","enabled":true,"options":{"future_option":"ordinary"}}
        ]});
        let file = decode(&input).unwrap();
        assert_eq!(file.entries().len(), 2);
        assert_eq!(file.rejected.len(), 2);
        let plan = file.diff(&PortableFile::new(vec![]).unwrap(), &BTreeMap::new());
        assert_eq!(
            plan.rows
                .iter()
                .filter(|r| r.disposition == ImportDisposition::Add)
                .count(),
            2
        );
        assert_eq!(
            plan.rows
                .iter()
                .filter(|r| r.disposition == ImportDisposition::Conflict)
                .count(),
            2
        );
        let encoded = file.to_json().unwrap();
        assert!(!encoded.contains("never-copy"));
        assert!(!encoded.contains("future_option"));
        assert!(
            serde_json::from_value::<PluginOptions>(json!({"Authorization":"Bearer never-copy"}))
                .is_err()
        );
        for name in ["sk-learn", "sk-utils", "sk-docs"] {
            assert!(!looks_like_credential(name));
        }
        assert!(looks_like_credential(
            "sk-abcdefghijklmnopqrstuvwxyz0123456789"
        ));
    }
}
